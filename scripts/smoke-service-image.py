#!/usr/bin/env python3
"""Exercise the actual service image, private metrics, SIGTERM and PostgreSQL backup restoration."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import uuid

parser = argparse.ArgumentParser()
parser.add_argument('--image', required=True)
parser.add_argument('--revision', required=True)
parser.add_argument('--version', required=True)
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
name = 'eqty-faucet-smoke-' + uuid.uuid4().hex[:12]
network, database, app, restored = (name + suffix for suffix in ('-network', '-db', '-app', '-restored'))
volume = name + '-data'
fixtures = name + '-fixtures'
created = []

def docker(*command, **kwargs):
    return subprocess.run(['docker', *command], check=True, capture_output=True, **kwargs)

def sql(statement):
    return docker('exec', database, 'psql', '-U', 'postgres', '-d', 'faucet', '-Atc', statement).stdout.decode().strip()

def request(origin, path, body=None, token=None):
    headers = {'Content-Type': 'application/json'}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    data = None if body is None else json.dumps(body).encode()
    with urllib.request.urlopen(urllib.request.Request(origin + path, data=data, headers=headers), timeout=5) as response:
        return json.load(response)

def start(container, target):
    created.append(container)
    docker('create', '--name', container, '--network', network, '--read-only', '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges', '--tmpfs', '/tmp:rw,size=16m', '--mount', f'type=volume,source={fixtures},target=/fixtures,readonly', '-p', '127.0.0.1::8080', '-e', f'FAUCET_DATABASE_URL=postgres://postgres:faucet-image-fixture-only@{database}:5432/{target}', '-e', 'FAUCET_POLICY_FILE=/fixtures/policy.fixture.json', '-e', 'FAUCET_CHALLENGE_KEY=' + '13' * 32, args.image)
    docker('start', container)
    port = docker('port', container, '8080/tcp').stdout.decode().strip()
    origin = 'http://' + port
    for _ in range(60):
        try:
            request(origin, '/api/v1/health/ready')
            break
        except (OSError, ValueError):
            time.sleep(1)
    else:
        raise RuntimeError('image readiness failed; inspect redacted container startup logs')
    build = request(origin, '/api/v1/build')
    assert build['source_revision'] == args.revision and build['version'] == args.version
    assert request(origin, '/api/v1/status')['available'] is False
    try:
        request(origin, '/metrics')
    except urllib.error.HTTPError as error:
        assert error.code == 400
    else:
        raise AssertionError('operator metrics leaked onto the public API')
    telemetry = docker('exec', container, 'curl', '--fail', '--silent', 'http://127.0.0.1:9090/metrics').stdout.decode()
    assert 'eqty_faucet_credit_liability_base_units' in telemetry
    assert 'session_id' not in telemetry
    return origin

try:
    docker('network', 'create', network)
    docker('volume', 'create', volume)
    docker('volume', 'create', fixtures)
    # Populate a Docker-managed volume before attaching it read-only to the service.
    # This works with remote daemons and preserves the actual read-only root filesystem.
    helper = name + '-fixtures-copy'
    created.append(helper)
    docker('create', '--name', helper, '--mount', f'type=volume,source={fixtures},target=/fixtures', '--entrypoint', '/bin/true', args.image)
    docker('cp', str(root / 'crates/service/examples/policy.fixture.json'), helper + ':/fixtures/policy.fixture.json')
    docker('rm', helper)
    created.remove(helper)
    created.append(database)
    docker('run', '-d', '--name', database, '--network', network, '--mount', f'type=volume,source={volume},target=/var/lib/postgresql/data', '-e', 'POSTGRES_PASSWORD=faucet-image-fixture-only', '-e', 'POSTGRES_DB=faucet', 'postgres@sha256:721873c34ceb9f8d8fc265984940dc982404c105f19ad51be9fdc5970a6080ea')
    for _ in range(60):
        if subprocess.run(['docker', 'exec', database, 'pg_isready', '-U', 'postgres', '-d', 'faucet'], capture_output=True).returncode == 0:
            break
        time.sleep(1)
    else:
        raise RuntimeError('fixture database did not start')
    origin = start(app, 'faucet')
    session = request(origin, '/api/v1/sessions', {'asset_id': 'eqty-base-sepolia', 'recipient': '0x' + '09' * 20})
    # Controlled accounting fixture. No RPC, signer or actual token transfer is configured here.
    sql("UPDATE faucet_sessions SET earned=7; UPDATE faucet_assets SET liability=7")
    assert request(origin, '/api/v1/sessions/' + session['session_id'], token=session['resume_token'])['balance']['available'] == '7'
    docker('stop', '--time', '30', app)
    assert docker('inspect', '--format', '{{.State.ExitCode}}', app).stdout.strip() == b'0', 'SIGTERM was not handled gracefully'
    dump = docker('exec', database, 'pg_dump', '-U', 'postgres', '-d', 'faucet', '--format=custom').stdout
    sql('CREATE DATABASE faucet_restored')
    docker('exec', '-i', database, 'pg_restore', '-U', 'postgres', '-d', 'faucet_restored', '--exit-on-error', input=dump)
    restored_origin = start(restored, 'faucet_restored')
    assert request(restored_origin, '/api/v1/sessions/' + session['session_id'], token=session['resume_token'])['balance']['available'] == '7'
    # The image must carry matching complete source and notices, rather than a mutable URL.
    identity = json.loads(docker('exec', restored, 'cat', '/usr/share/eqty-faucet/BUILD-INFO.json').stdout)
    assert identity['revision'] == args.revision
    docker('exec', restored, 'test', '-s', '/usr/share/eqty-faucet/CORRESPONDING-SOURCE.tar.gz')
    docker('exec', restored, 'test', '-s', '/usr/share/eqty-faucet/HashWX-COPYING')
    print(json.dumps({'revision': args.revision, 'version': args.version, 'image': args.image, 'result': 'ready, source identity, private metrics, authenticated persisted credit, graceful SIGTERM and pg_dump/restore passed', 'scope': 'controlled image fixture; no real transfers'}))
finally:
    for container in reversed(created):
        subprocess.run(['docker', 'rm', '-f', container], capture_output=True)
    subprocess.run(['docker', 'network', 'rm', network], capture_output=True)
    subprocess.run(['docker', 'volume', 'rm', volume], capture_output=True)
    subprocess.run(['docker', 'volume', 'rm', fixtures], capture_output=True)
