#!/usr/bin/env python3
"""Update only the faucet Compose project using an already tested immutable image digest."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument('--release', type=Path, required=True)
parser.add_argument('--image', required=True)
parser.add_argument('--asset', choices=['eqty','eth'], default='eqty')
parser.add_argument('--root', type=Path)
args = parser.parse_args()
if not re.fullmatch(r'ghcr\.io/eqty-dao/faucet-service@sha256:[a-f0-9]{64}', args.image):
    raise SystemExit('require the tested immutable faucet service digest')
root = (args.root or Path.home() / ('eqty-faucet-eth' if args.asset == 'eth' else 'eqty-faucet')).resolve()
root.mkdir(mode=0o700, parents=True, exist_ok=True)
# Operator provisioning owns these files; a code deployment must never overwrite them.
for name in ['runtime.env', 'policy.json', 'payout-policy.json', 'secrets/signer.key', 'secrets/postgres-password']:
    if not (root / name).is_file():
        raise SystemExit('missing operator-provisioned configuration: ' + name)
joint = (root / 'joint.enabled').is_file()
if joint:
    if args.asset != 'eqty':
        raise SystemExit('joint service owns both assets')
    for name in ['native-policy.json', 'native-payout-policy.json', 'secrets/native-signer.key']:
        if not (root / name).is_file():
            raise SystemExit('missing joint configuration: ' + name)
if args.asset == 'eth':
    native = json.loads((root / 'payout-policy.json').read_text())
    other = root.parent / 'eqty-faucet' / 'payout-policy.json'
    if native['token'] is not None:
        raise SystemExit('native deployment requires a native payout policy')
    if other.exists() and json.loads(other.read_text())['signer'].lower() == native['signer'].lower():
        raise SystemExit('native and EQTY deployments must use different signers')
with (root / 'deploy.lock').open('w') as lock:
    fcntl.flock(lock, fcntl.LOCK_EX)
    subprocess.run(['docker', 'network', 'inspect', 'eqty-proxy'], check=True, stdout=subprocess.DEVNULL)
    candidate = args.release.resolve() / ('deploy/compose-native.yaml' if args.asset == 'eth' else 'deploy/compose.yaml')
    interpolation = root / 'image.env'
    temporary = root / 'image.env.new'
    descriptor = os.open(temporary, os.O_CREAT | os.O_TRUNC | os.O_WRONLY, 0o600)
    with os.fdopen(descriptor, 'w') as output:
        output.write('FAUCET_IMAGE=' + args.image + '\n')
    # Validate before activating files. The explicit project directory resolves operator configuration.
    overrides = ['-f', str(args.release.resolve() / 'deploy/compose-joint.yaml')] if joint else []
    subprocess.run(['docker', 'compose', '--project-directory', str(root), '--env-file', str(temporary), '-f', str(candidate), *overrides, 'config', '--quiet'], check=True)
    if interpolation.exists():
        shutil.copyfile(interpolation, root / 'image.env.previous')
    shutil.copyfile(candidate, root / 'compose.yaml.new')
    os.replace(root / 'compose.yaml.new', root / 'compose.yaml')
    if joint:
        shutil.copyfile(args.release.resolve() / 'deploy/compose-joint.yaml', root / 'compose-joint.yaml')
    os.replace(temporary, interpolation)
    compose = ['docker', 'compose', '--project-directory', str(root), '--env-file', str(interpolation), '-f', str(root / 'compose.yaml')]
    if joint:
        compose += ['-f', str(root / 'compose-joint.yaml')]
    subprocess.run([*compose, 'pull', 'service', 'db'], check=True)
    subprocess.run([*compose, 'up', '-d', '--wait', 'db'], check=True)
    subprocess.run([*compose, 'up', '-d', '--no-deps', '--wait', 'service'], check=True)
    print('Faucet service/database updated; Hub and shared Caddy projects untouched.')
