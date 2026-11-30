#!/usr/bin/env python3
"""Prepare a clean, vendored corresponding-source archive as the only Docker code input."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile

parser = argparse.ArgumentParser()
parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[1])
parser.add_argument('--output', type=Path, required=True)
args = parser.parse_args()
root = args.root.resolve()
output = args.output.resolve()
if output.exists():
    raise SystemExit('output must be a new directory')
output.mkdir(parents=True)
subprocess.run(['python3', str(root / 'scripts/release.py'), 'source', '--root', str(root), '--output', str(output / 'archives')], check=True)
archives = list((output / 'archives').glob('*-source.tar.gz'))
assert len(archives) == 1
archive = archives[0]
context = output / 'context'
context.mkdir()
with tarfile.open(archive) as source:
    names = {member.name.split('/')[0] for member in source.getmembers()}
    assert len(names) == 1
    prefix = names.pop() + '/'
    identity = json.load(source.extractfile(prefix + 'BUILD-INFO.json'))
    (context / 'Dockerfile').write_bytes(source.extractfile(prefix + 'Dockerfile').read())
revision = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()
assert identity['revision'] == revision
shutil.copyfile(archive, context / 'CORRESPONDING-SOURCE.tar.gz')
result = {'revision': revision, 'version': identity['version'], 'context': str(context), 'source_archive': str(archive), 'source_sha256': hashlib.sha256(archive.read_bytes()).hexdigest()}
(output / 'service-source.json').write_text(json.dumps(result, indent=2) + '\n')
print(json.dumps(result))
