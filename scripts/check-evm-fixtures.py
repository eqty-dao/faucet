#!/usr/bin/env python3
"""Verify compiled local EVM fixtures against their checked-in source and runtime."""
import hashlib
import json
from pathlib import Path

root = Path(__file__).resolve().parents[1] / 'crates/service/tests/evm'
source_hash = hashlib.sha256((root / 'src/Token.sol').read_bytes()).hexdigest()
for name in ('Token', 'Oracle'):
    saved = json.loads((root / f'{name.lower()}.runtime.json').read_text())
    built = json.loads((root / f'out/Token.sol/{name}.json').read_text())
    assert saved['source_sha256'] == source_hash, f'{name}: source changed'
    assert saved['runtime'] == built['deployedBytecode']['object'], f'{name}: runtime changed'
print('Local EVM fixture source and runtime match')
