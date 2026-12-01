#!/usr/bin/env python3
"""Preserve a signed public PPA snapshot for real version-to-version APT tests."""
import argparse
import gzip
import hashlib
import json
import lzma
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tempfile
import urllib.request

ARCHIVE = 'https://ppa.launchpadcontent.net/arnolddaniels/eqty-faucet/ubuntu'
FINGERPRINT = 'FCD72D1DCA92F280C4EF7D84A42AD1D85A19B679'
KEYRING = Path('/usr/share/keyrings/eqty-faucet.gpg')


def checked_path(value):
    path = PurePosixPath(value)
    if path.is_absolute() or '..' in path.parts or str(path) != value:
        raise ValueError('Unsafe repository path')
    return Path(*path.parts)


def version_tuple(value):
    if not re.fullmatch(r'\d+\.\d+\.\d+', value):
        raise ValueError('Expected a stable upstream version')
    return tuple(map(int, value.split('.')))


def checked(data, size, digest):
    if len(data) != int(size) or hashlib.sha256(data).hexdigest() != digest:
        raise ValueError('Signed repository checksum/size mismatch')
    return data


def read_public(url, limit=32 * 1024 * 1024):
    with urllib.request.urlopen(url, timeout=30) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError('Repository response exceeds bound')
    return data


def release_entries(plain):
    section = False
    entries = {}
    for line in plain.splitlines():
        if not line.startswith(' '):
            section = line == 'SHA256:'
        elif section:
            digest, size, name = line.split()
            checked_path(name)
            if not re.fullmatch(r'[0-9a-f]{64}', digest) or not size.isdecimal():
                raise ValueError('Malformed signed checksum')
            entries[name] = (int(size), digest)
    if not entries:
        raise ValueError('Release lacks SHA256 entries')
    return entries


def package_record(index, package_version):
    matches = []
    for paragraph in index.decode().split('\n\n'):
        fields = dict(line.split(': ', 1) for line in paragraph.splitlines() if ': ' in line and not line.startswith(' '))
        if fields.get('Package') == 'eqty-faucet' and fields.get('Version') == package_version and fields.get('Architecture') == 'amd64':
            name = checked_path(fields['Filename'])
            if name.parts[:4] != ('pool', 'main', 'e', 'eqty-faucet') or name.suffix != '.deb':
                raise ValueError('Unexpected PPA package path')
            matches.append(fields)
    if len(matches) != 1:
        raise ValueError('Exact PPA package missing or ambiguous')
    return matches[0]


def authenticated_release(path):
    # No publisher/private key is needed. The keyring was obtained from the
    # public API; pin its only primary key before accepting its signatures.
    with tempfile.TemporaryDirectory(prefix='eqty-ppa-public-key-') as home:
        command = ['gpg', '--batch', '--homedir', home, '--no-default-keyring', '--keyring', str(KEYRING)]
        info = subprocess.check_output(command + ['--with-colons', '--show-keys', str(KEYRING)], text=True, stderr=subprocess.PIPE)
        primary = []; wanted = False
        for line in info.splitlines():
            fields = line.split(':')
            if fields[0] in ('pub', 'sub'):
                wanted = fields[0] == 'pub'
            elif fields[0] == 'fpr' and wanted:
                primary.append(fields[9]); wanted = False
        if primary != [FINGERPRINT]:
            raise ValueError('Unexpected archive verification keyring')
        return subprocess.check_output(command + ['--decrypt', str(path)], text=True, stderr=subprocess.PIPE)


def verify(directory, series):
    if series not in ('noble', 'resolute'):
        raise ValueError('Unsupported Ubuntu series')
    if directory.is_symlink() or any(path.is_symlink() or (path.is_file() and path.stat().st_nlink != 1) for path in directory.rglob('*')):
        raise ValueError('Snapshot must contain ordinary independent files')
    if (directory / 'baseline.json').stat().st_size > 4096:
        raise ValueError('Oversized baseline metadata')
    metadata = json.loads((directory / 'baseline.json').read_text())
    version_tuple(metadata['version'])
    if metadata['series'] != series or not re.fullmatch(re.escape(metadata['version']) + r'-[1-9][0-9]*~' + series + r'1', metadata['package_version']):
        raise ValueError('Baseline identity mismatch')
    dist = directory / 'dists' / series
    entries = release_entries(authenticated_release(dist / 'InRelease'))
    for name, (size, digest) in entries.items():
        if name.startswith('main/binary-amd64/'):
            checked((dist / checked_path(name)).read_bytes(), size, digest)
    index = dist / 'main/binary-amd64/Packages'
    if 'main/binary-amd64/Packages' not in entries:
        raise ValueError('Unsigned package index')
    package = package_record(index.read_bytes(), metadata['package_version'])
    checked((directory / checked_path(package['Filename'])).read_bytes(), package['Size'], package['SHA256'])
    return metadata


def capture(directory, series, version, package_version):
    if directory.exists():
        raise ValueError('Preserve existing baseline; choose an empty output')
    directory.mkdir(parents=True)
    dist = directory / 'dists' / series
    dist.mkdir(parents=True)
    (dist / 'InRelease').write_bytes(read_public(ARCHIVE + '/dists/' + series + '/InRelease'))
    entries = release_entries(authenticated_release(dist / 'InRelease'))
    def store(name, data):
        size, digest = entries[name]
        checked(data, size, digest)
        target = dist / checked_path(name); target.parent.mkdir(parents=True, exist_ok=True); target.write_bytes(data)
        # Preserve normal by-hash acquisition without changing signed metadata.
        for algorithm in ('SHA256', 'SHA512'):
            hashed = target.parent / 'by-hash' / algorithm / hashlib.new(algorithm.lower(), data).hexdigest()
            hashed.parent.mkdir(parents=True, exist_ok=True); hashed.write_bytes(data)
    index_name = 'main/binary-amd64/Packages'
    for name in entries:
        if name.startswith('main/binary-amd64/') and name != index_name:
            store(name, read_public(ARCHIVE + '/dists/' + series + '/' + name))
    # Launchpad advertises the plain index's hash but serves compressed files.
    # Decompression must reproduce those exact authenticated bytes.
    for suffix, decompress in [('.gz', gzip.decompress), ('.xz', lzma.decompress)]:
        compressed = dist / (index_name + suffix)
        if compressed.is_file():
            store(index_name, decompress(compressed.read_bytes()))
            break
    else:
        store(index_name, read_public(ARCHIVE + '/dists/' + series + '/' + index_name))
    package = package_record((dist / 'main/binary-amd64/Packages').read_bytes(), package_version)
    deb = directory / checked_path(package['Filename']); deb.parent.mkdir(parents=True, exist_ok=True)
    deb.write_bytes(checked(read_public(ARCHIVE + '/' + package['Filename']), package['Size'], package['SHA256']))
    (directory / 'baseline.json').write_text(json.dumps({'series': series, 'version': version, 'package_version': package_version}, indent=2) + '\n')
    verify(directory, series)


def install(directory, series, target_version, github_env):
    metadata = verify(directory, series)
    if version_tuple(metadata['version']) >= version_tuple(target_version):
        raise ValueError('Baseline must precede the current release')
    source = Path('/etc/apt/sources.list.d/eqty-faucet-baseline.sources')
    if source.exists():
        raise ValueError('Do not replace an existing APT source')
    source.write_text('Types: deb\nURIs: ' + directory.resolve().as_uri() + '\nSuites: ' + series + '\nComponents: main\nArchitectures: amd64\nSigned-By: ' + str(KEYRING) + '\n')
    try:
        subprocess.run(['apt-get', 'update', '-o', 'APT::Update::Error-Mode=any'], check=True)
        subprocess.run(['apt-get', 'install', '-y', 'eqty-faucet=' + metadata['package_version']], check=True)
        binary = Path('/tmp/eqty-faucet-previous')
        shutil.copy2('/usr/bin/eqty-faucet', binary)
        if subprocess.check_output([str(binary), '--version'], text=True).strip() != 'eqty-faucet ' + metadata['version']:
            raise ValueError('Installed baseline version mismatch')
        with github_env.open('a') as output:
            output.write('EQTY_FAUCET_OLD_BINARY=' + str(binary) + '\n')
    finally:
        source.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['capture', 'install', 'verify'])
    parser.add_argument('--directory', type=Path, required=True)
    parser.add_argument('--series', choices=['noble', 'resolute'], required=True)
    parser.add_argument('--version')
    parser.add_argument('--package-version')
    parser.add_argument('--github-env', type=Path)
    args = parser.parse_args()
    if args.action == 'capture':
        version_tuple(args.version)
        capture(args.directory, args.series, args.version, args.package_version)
    elif args.action == 'install':
        install(args.directory, args.series, args.version, args.github_env)
    else:
        print(json.dumps(verify(args.directory, args.series)))


if __name__ == '__main__':
    main()
