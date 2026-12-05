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
parser.add_argument('--asset', choices=['eqty','eth'], default='eqty')
parser.add_argument('--image', required=True)
parser.add_argument('--revision', required=True)
parser.add_argument('--version', required=True)
args = parser.parse_args()
prefix = '/api/v2' if args.asset == 'eth' else '/api/v1'
root = Path(__file__).resolve().parents[1]
name = 'eqty-faucet-smoke-' + uuid.uuid4().hex[:12]
network, database, app, restored = (name + suffix for suffix in ('-network', '-db', '-app', '-restored'))
volume = name + '-data'
fixtures = name + '-fixtures'
created = []
temporary = tempfile.TemporaryDirectory(prefix=name)
directory = Path(temporary.name)
composition = directory / 'compose.json'
compose = ['docker', 'compose', '--project-name', name, '-f', str(composition)]
definition = None

def docker(*command, **kwargs):
    return subprocess.run(['docker', *command], check=True, capture_output=True, **kwargs)

def compose_run(*command):
    result = subprocess.run([*compose, *command], capture_output=True)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors='replace')[-3000:])

def sql(statement):
    return docker('exec', database, 'psql', '-U', 'faucet', '-d', 'faucet', '-Atc', statement).stdout.decode().strip()

def prepare_composition():
    (directory / 'secrets').mkdir()
    (directory / 'secrets/postgres-password').write_text('faucet-image-fixture-only\n')
    (directory / 'runtime.env').write_text(
        'FAUCET_DATABASE_URL=postgres://faucet:faucet-image-fixture-only@db:5432/faucet\n'
        'FAUCET_CHALLENGE_KEY=' + '13' * 32 + '\n')
    (directory / 'image.env').write_text('FAUCET_IMAGE=' + args.image + '\n')
    value = json.loads(docker('compose', '--project-directory', str(directory), '--env-file', str(directory / 'image.env'), '-f', str(root / ('deploy/compose-native.yaml' if args.asset == 'eth' else 'deploy/compose.yaml')), 'config', '--format', 'json').stdout)
    value['name'] = name
    value['networks']['database']['name'] = name + '-database'
    value['networks']['proxy']['name'] = network
    value['volumes']['database'] = {'external': True, 'name': volume}
    value['volumes']['fixtures'] = {'external': True, 'name': fixtures}
    value.pop('secrets', None)
    db = value['services']['db']
    db['container_name'] = database
    db.pop('secrets', None)
    db['volumes'].append({'type': 'volume', 'source': 'fixtures', 'target': '/run/secrets', 'read_only': True})
    service = value['services']['service']
    service['container_name'] = app
    service['ports'] = ['127.0.0.1::8080']
    service['volumes'] = [{'type': 'volume', 'source': 'fixtures', 'target': '/config', 'read_only': True}]
    # This controlled fixture deliberately has no RPC or signer. All production
    # healthchecks, limits, networks, tmpfs and other hardening remain unchanged.
    service['environment'].pop('FAUCET_PAYOUT_POLICY_FILE')
    service['environment'].pop('FAUCET_SIGNER_KEY_FILE')
    return value

def request(origin, path, body=None, token=None):
    headers = {'Content-Type': 'application/json'}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    data = None if body is None else json.dumps(body).encode()
    with urllib.request.urlopen(urllib.request.Request(origin + path.replace('/api/v1', prefix), data=data, headers=headers), timeout=5) as response:
        return json.load(response)

def start(container, target):
    definition['services']['service']['container_name'] = container
    definition['services']['service']['environment']['FAUCET_DATABASE_URL'] = f'postgres://faucet:faucet-image-fixture-only@db:5432/{target}'
    composition.write_text(json.dumps(definition))
    compose_run('up', '-d', '--no-deps', '--wait', '--wait-timeout', '90', 'service')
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
    policy = json.loads((root / 'crates/service/examples/policy.fixture.json').read_text())
    if args.asset == 'eth':
        policy['asset'].update(token=None, symbol='ETH', decimals=18)
    (directory / 'policy.json').write_text(json.dumps(policy))
    docker('cp', str(directory / 'policy.json'), helper + ':/fixtures/policy.json')
    (directory / 'postgres_password').write_text('faucet-image-fixture-only\n')
    docker('cp', str(directory / 'postgres_password'), helper + ':/fixtures/postgres_password')
    docker('rm', helper)
    created.remove(helper)
    definition = prepare_composition()
    composition.write_text(json.dumps(definition))
    compose_run('up', '-d', '--wait', '--wait-timeout', '90', 'db')
    origin = start(app, 'faucet')
    session = request(origin, '/api/v1/sessions', {'asset_id': 'eqty-base-sepolia', 'recipient': '0x' + '09' * 20})
    # Controlled accounting fixture. No RPC, signer or actual token transfer is configured here.
    sql("UPDATE faucet_sessions SET earned=7; UPDATE faucet_assets SET liability=7")
    assert request(origin, '/api/v1/sessions/' + session['session_id'], token=session['resume_token'])['balance']['available'] == '7'
    docker('stop', '--time', '30', app)
    assert docker('inspect', '--format', '{{.State.ExitCode}}', app).stdout.strip() == b'0', 'SIGTERM was not handled gracefully'
    dump = docker('exec', database, 'pg_dump', '-U', 'faucet', '-d', 'faucet', '--format=custom').stdout
    sql('CREATE DATABASE faucet_restored')
    docker('exec', '-i', database, 'pg_restore', '-U', 'faucet', '-d', 'faucet_restored', '--exit-on-error', input=dump)
    restored_origin = start(restored, 'faucet_restored')
    assert request(restored_origin, '/api/v1/sessions/' + session['session_id'], token=session['resume_token'])['balance']['available'] == '7'
    # The image must carry matching complete source and notices, rather than a mutable URL.
    identity = json.loads(docker('exec', restored, 'cat', '/usr/share/eqty-faucet/BUILD-INFO.json').stdout)
    assert identity['revision'] == args.revision
    docker('exec', restored, 'test', '-s', '/usr/share/eqty-faucet/CORRESPONDING-SOURCE.tar.gz')
    docker('exec', restored, 'test', '-s', '/usr/share/eqty-faucet/HashWX-COPYING')
    print(json.dumps({'revision': args.revision, 'version': args.version, 'image': args.image, 'result': 'actual production Compose startup/hardening, readiness, source identity, private metrics, authenticated persisted credit, graceful SIGTERM and pg_dump/restore passed', 'scope': 'isolated Compose accounting fixture; no RPC, signer or real transfers'}))
except BaseException:
    # This fixture has no operator secrets or RPC. Keep failure diagnostics useful.
    for container in [database, app, restored]:
        state = subprocess.run(['docker', 'inspect', '--format', '{{json .State}}', container], capture_output=True, text=True)
        print(container + ': ' + state.stdout.strip())
        logs = subprocess.run(['docker', 'logs', '--tail', '8', container], capture_output=True, text=True)
        print(logs.stderr.strip())
    raise
finally:
    if composition.exists():
        subprocess.run([*compose, 'down', '--remove-orphans'], capture_output=True)
    for container in reversed(created):
        subprocess.run(['docker', 'rm', '-f', container], capture_output=True)
    subprocess.run(['docker', 'network', 'rm', network], capture_output=True)
    subprocess.run(['docker', 'volume', 'rm', volume], capture_output=True)
    subprocess.run(['docker', 'volume', 'rm', fixtures], capture_output=True)
    temporary.cleanup()
