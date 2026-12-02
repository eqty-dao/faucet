#!/usr/bin/env python3
"""Publish the exact tested tag using the CI job's short-lived crates.io token."""

import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import time
import tomllib
import urllib.error
import urllib.request


CRATES = {
    "eqty-faucet-protocol": "crates/protocol",
    "eqty-faucet-pow": "crates/pow",
    "eqty-faucet-client": "crates/client",
    "eqty-faucet": "crates/cli",
}


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root, text=True).strip()


def release_identity(root, environment):
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    tag = "v" + version
    revision = git(root, "rev-parse", "HEAD")
    if (environment.get("GITHUB_REPOSITORY") != "eqty-dao/faucet"
            or environment.get("GITHUB_REF") != "refs/tags/" + tag
            or environment.get("GITHUB_SHA") != revision
            or git(root, "rev-parse", "refs/tags/" + tag + "^{commit}") != revision
            or git(root, "status", "--porcelain")):
        raise ValueError("publication requires the exact clean release tag in eqty-dao/faucet")
    subprocess.run(["git", "merge-base", "--is-ancestor", revision, "origin/main"], cwd=root, check=True)
    return version, revision


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "EQTY-Faucet-CI (github.com/eqty-dao/faucet)"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read()


def registry_version(crate, version):
    try:
        return json.loads(fetch(f"https://crates.io/api/v1/crates/{crate}/{version}"))["version"]
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def verify(crate, version, revision, record):
    if record["crate"] != crate or record["num"] != version or record["yanked"]:
        raise ValueError(f"incorrect or yanked registry version: {crate} {version}")
    archive = fetch(f"https://static.crates.io/crates/{crate}/{crate}-{version}.crate")
    if hashlib.sha256(archive).hexdigest() != record["checksum"]:
        raise ValueError(f"registry checksum mismatch: {crate}")
    with tarfile.open(fileobj=io.BytesIO(archive)) as bundle:
        prefix = f"{crate}-{version}/"
        vcs = json.load(bundle.extractfile(prefix + ".cargo_vcs_info.json"))
        manifest = tomllib.loads(bundle.extractfile(prefix + "Cargo.toml").read().decode())
    if (vcs["git"]["sha1"] != revision or vcs["git"].get("dirty", False)
            or vcs["path_in_vcs"] != CRATES[crate]
            or manifest["package"]["name"] != crate or manifest["package"]["version"] != version):
        raise ValueError(f"registry source identity mismatch: {crate}")


def wait_for_version(crate, version):
    for attempt in range(12):
        record = registry_version(crate, version)
        if record is not None:
            return record
        if attempt < 11:
            time.sleep(5)
    raise RuntimeError(f"publication not visible: {crate}; reconcile registry state before retrying")


def publish(root, version, revision):
    # Check every existing version before making any irreversible registry write.
    existing = {}
    for crate in CRATES:
        existing[crate] = registry_version(crate, version)
        if existing[crate] is not None:
            verify(crate, version, revision, existing[crate])
    for crate, record in existing.items():
        if record is None:
            # Never blindly retry a failed upload: it may already have reached the registry.
            subprocess.run(["cargo", "publish", "--locked", "--registry", "crates-io", "-p", crate], cwd=root, check=True)
            record = wait_for_version(crate, version)
            verify(crate, version, revision, record)
        print(f"Verified {crate} {version} at {revision}", flush=True)


def main():
    root = Path(__file__).resolve().parents[1]
    version, revision = release_identity(root, os.environ)
    if not os.environ.get("CARGO_REGISTRY_TOKEN"):
        raise ValueError("the trusted publishing job must supply a short-lived registry token")
    publish(root, version, revision)


if __name__ == "__main__":
    main()
