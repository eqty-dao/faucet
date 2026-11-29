#!/usr/bin/env python3
"""Serve real tested archives over loopback for isolated package-manager CI.

Only test copies of generated manifests get local URLs. Published definitions
continue to reference immutable GitHub Releases and retain SHA256 checks.
"""
import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--channels", type=Path, required=True)
    parser.add_argument("--repository", type=Path, required=True)
    parser.add_argument("--ready", type=Path, required=True)
    args = parser.parse_args()
    metadata = json.loads((args.channels / "release.json").read_text())
    server = ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=str(args.artifacts.resolve())))
    url = f"http://127.0.0.1:{server.server_port}"
    repository = args.repository.resolve()
    (repository / "Formula").mkdir(parents=True)
    (repository / "bucket").mkdir()
    formula = (args.channels / "Formula/eqty-faucet.rb").read_text()
    for entry in metadata["artifacts"].values():
        formula = formula.replace(entry["url"], f"{url}/{entry['filename']}")
    (repository / "Formula/eqty-faucet.rb").write_text(formula, encoding="utf-8")
    manifest = json.loads((args.channels / "bucket/eqty-faucet.json").read_text())
    entry = metadata["artifacts"]["x86_64-pc-windows-msvc"]
    manifest["architecture"]["64bit"]["url"] = f"{url}/{entry['filename']}"
    (repository / "bucket/eqty-faucet.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    subprocess.run(["git", "init", "--initial-branch=main", str(repository)], check=True)
    subprocess.run(["git", "add", "."], cwd=repository, check=True)
    subprocess.run(["git", "-c", "user.name=EQTY CI", "-c", "user.email=ci@example.invalid", "commit", "-m", "Test package-manager installation of actual archives"], cwd=repository, check=True)
    args.ready.write_text(json.dumps({"url": url, "repository": str(repository)}), encoding="utf-8")
    try:
        server.serve_forever()
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
