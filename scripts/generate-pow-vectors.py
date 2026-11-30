#!/usr/bin/env python3
"""Regenerate protocol vectors independently of the Rust implementation."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import uuid

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM = ROOT / 'crates/pow/vendor/hashwx'
CHALLENGE = {
    'protocol_version': 1, 'algorithm': 'hashwx-v1', 'policy_version': 1,
    'session_id': str(uuid.UUID(int=1)), 'challenge_id': str(uuid.UUID(int=2)),
    'seed': '0x' + '03' * 32, 'chain_id': 84532,
    'token': '0x' + '04' * 20, 'recipient': '0x' + '05' * 20,
    'reward': '1000000000000', 'difficulty': '2', 'nonces_per_seed': 463,
    'max_proofs': 4, 'issued_at': 1000, 'expires_at': 1300,
}
preimage = b'eqty-faucet/pow/v1\0hashwx-v1\0'
preimage += struct.pack('>II', CHALLENGE['protocol_version'], CHALLENGE['policy_version'])
preimage += uuid.UUID(CHALLENGE['session_id']).bytes + uuid.UUID(CHALLENGE['challenge_id']).bytes
preimage += bytes.fromhex(CHALLENGE['seed'][2:]) + struct.pack('>Q', CHALLENGE['chain_id'])
preimage += bytes.fromhex(CHALLENGE['token'][2:]) + bytes.fromhex(CHALLENGE['recipient'][2:])
preimage += int(CHALLENGE['reward']).to_bytes(16, 'big')
preimage += struct.pack('>QIIQQ', int(CHALLENGE['difficulty']), CHALLENGE['nonces_per_seed'], CHALLENGE['max_proofs'], CHALLENGE['issued_at'], CHALLENGE['expires_at'])
digest = hashlib.sha256(preimage).digest()
harness = r'''
#include "hashwx.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char** argv) {
    if (argc != 3) return 2;
    uint8_t seed[32];
    for (int i=0; i<32; i++) {
        unsigned int v;
        if (sscanf(argv[1] + 2*i, "%2x", &v) != 1) return 3;
        seed[i] = (uint8_t)v;
    }
    hashwx_ctx* ctx = hashwx_alloc(HASHWX_INTERPRETED);
    if (!ctx || ctx == HASHWX_NOTSUPP) return 4;
    hashwx_make(ctx, seed);
    printf("%" PRIu64 "\n", hashwx_exec(ctx, strtoull(argv[2], NULL, 10)));
    hashwx_free(ctx);
    return 0;
}
'''
sources = ['compiler', 'compiler_a64', 'compiler_wasm', 'compiler_x86', 'context', 'hashwx', 'program', 'program_exec', 'siphash_rng', 'virtual_memory']
with tempfile.TemporaryDirectory() as tmp:
    c = Path(tmp) / 'vectors.c'; c.write_text(harness)
    binary = Path(tmp) / 'vectors'
    subprocess.run(['cc', '-std=c11', '-DHASHWX_STATIC', '-I'+str(UPSTREAM/'include'), str(c), *[str(UPSTREAM/'src'/(s+'.c')) for s in sources], '-o', str(binary)], check=True)
    vectors = []
    for nonce in [0, 1, 2, 462, 463, 464, 18446744073709551615]:
        seed = hashlib.sha256(digest + (nonce // 463).to_bytes(8, 'big')).digest()
        value = subprocess.check_output([str(binary), seed.hex(), str(nonce)], text=True).strip()
        vectors.append({'nonce': str(nonce), 'seed': '0x'+seed.hex(), 'hash': value, 'valid': int(value) < 2**63})
result = {'generator': 'Python canonical encoding + pinned upstream C interpreter, independent of Rust', 'challenge': CHALLENGE, 'canonical_hex': preimage.hex(), 'digest': '0x'+digest.hex(), 'proofs': vectors}
(ROOT/'crates/protocol/vectors/pow-v1.json').write_text(json.dumps(result, indent=2)+'\n')
print('Wrote crates/protocol/vectors/pow-v1.json')
