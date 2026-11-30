#!/usr/bin/env python3
"""Build release archives and channel metadata from one exact source revision."""

import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile


REPOSITORY = "https://github.com/eqty-dao/faucet"
TARGETS = {
    "x86_64-unknown-linux-gnu": "tar.gz",
    "aarch64-unknown-linux-gnu": "tar.gz",
    "x86_64-apple-darwin": "tar.gz",
    "aarch64-apple-darwin": "tar.gz",
    "x86_64-pc-windows-msvc": "zip",
}


def run(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, value):
    Path(path).write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def archive(directory, destination, epoch, prefix=""):
    """Stable ordering, metadata and compression; reject source symlinks."""
    paths = sorted(p for p in Path(directory).rglob("*") if p.is_file())
    if any(p.is_symlink() for p in Path(directory).rglob("*")):
        raise ValueError("release material must not contain symlinks")
    if str(destination).endswith(".zip"):
        with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED) as output:
            for path in paths:
                item = zipfile.ZipInfo(prefix + path.relative_to(directory).as_posix())
                item.compress_type = zipfile.ZIP_DEFLATED
                item.external_attr = (0o100755 if os.access(path, os.X_OK) else 0o100644) << 16
                output.writestr(item, path.read_bytes())
    else:
        with Path(destination).open("wb") as raw:
            with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode="w") as output:
                    for path in paths:
                        item = output.gettarinfo(path, arcname=prefix + path.relative_to(directory).as_posix())
                        item.uid = item.gid = 0
                        item.uname = item.gname = ""
                        item.mtime = epoch
                        item.mode = 0o755 if item.mode & 0o111 else 0o644
                        with path.open("rb") as content:
                            output.addfile(item, content)


def source(root, output):
    if run("git", "status", "--porcelain", cwd=root):
        raise ValueError("source packaging requires a clean committed checkout")
    revision = run("git", "rev-parse", "HEAD", cwd=root)
    epoch = int(run("git", "show", "-s", "--format=%ct", "HEAD", cwd=root))
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?", version):
        raise ValueError("unsupported release version")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temporary:
        stage = Path(temporary) / "source"
        stage.mkdir()
        committed = subprocess.check_output(["git", "archive", "HEAD"], cwd=root)
        with tarfile.open(fileobj=io.BytesIO(committed)) as snapshot:
            snapshot.extractall(stage, filter="data")
        config = run("cargo", "vendor", "--locked", "--versioned-dirs", "vendor", cwd=stage)
        (stage / ".cargo").mkdir(exist_ok=True)
        (stage / ".cargo" / "config.toml").write_text(config + "\n", encoding="utf-8")
        metadata = json.loads(run("cargo", "metadata", "--offline", "--locked", "--format-version", "1", cwd=stage))
        inventory = [{key: package.get(key) for key in ("name", "version", "license", "license_file", "source")} for package in metadata["packages"]]
        # Absolute build paths are not part of release metadata. Original license
        # files remain in the complete vendored source for every dependency.
        for package in inventory:
            if package["license_file"]:
                package["license_file"] = Path(package["license_file"]).name
        write_json(stage / "DEPENDENCIES.json", sorted(inventory, key=lambda p: (p["name"], p["version"])))
        info = {"version": version, "revision": revision, "epoch": epoch, "repository": REPOSITORY}
        write_json(stage / "BUILD-INFO.json", info)
        filename = f"eqty-faucet-{version}-source.tar.gz"
        archive(stage, output / filename, epoch, prefix=f"eqty-faucet-{version}/")
    print(output / filename)


def source_info(path):
    with tarfile.open(path) as bundle:
        members = [m for m in bundle.getmembers() if m.name.endswith("/BUILD-INFO.json") and m.name.count("/") == 1]
        if len(members) != 1:
            raise ValueError("source archive has no unique build identity")
        return json.load(bundle.extractfile(members[0]))


def dependency_notices(root, output):
    """Carry upstream notices with every executable, not only the source download."""
    for package in sorted((root / "vendor").iterdir()):
        declared = tomllib.loads((package / "Cargo.toml").read_text(encoding="utf-8")).get("package", {}).get("license-file")
        files = set()
        if declared:
            path = (package / declared).resolve()
            if not path.is_relative_to(package.resolve()) or not path.is_file():
                raise ValueError("dependency license file is missing or outside its source package")
            files.add(path)
        for path in package.rglob("*"):
            if path.is_file() and path.name.lower().startswith(("license", "licence", "copying", "notice", "authors", "copyright")):
                files.add(path.resolve())
        for path in sorted(files):
            destination = output / package.name / path.relative_to(package.resolve())
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, destination)


def binary(root, executable, source_path, target, output):
    info = json.loads((root / "BUILD-INFO.json").read_text())
    if info != source_info(source_path):
        raise ValueError("binary source identity differs from the corresponding-source archive")
    version = info["version"]
    expected = f"eqty-faucet {version}"
    if run(str(executable.resolve()), "--version") != expected:
        raise ValueError("binary version differs from its source")
    host = next(line.removeprefix("host: ") for line in run("rustc", "-vV").splitlines() if line.startswith("host: "))
    if host != target:
        raise ValueError("release binaries must be built and tested on their native target")
    info.update({"target": target, "source_archive": source_path.name, "source_sha256": digest(source_path), "rustc": run("rustc", "--version")})
    if target.endswith("msvc"):
        info["target_rustflags"] = os.environ.get("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS", "")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temporary:
        stage = Path(temporary)
        name = "eqty-faucet.exe" if target.endswith("msvc") else "eqty-faucet"
        shutil.copy2(executable, stage / name)
        (stage / name).chmod(0o755)
        for source_file in ["LICENSE", "DEPENDENCIES.json", "docs/third-party.md", "docs/client.md"]:
            shutil.copy2(root / source_file, stage / Path(source_file).name)
        licenses = stage / "licenses"
        licenses.mkdir()
        dependency_notices(root, licenses / "dependencies")
        for name in ["LICENSE", "COPYING"]:
            shutil.copy2(root / "crates/pow/vendor/hashwx" / name, licenses / f"HashWX-{name}")
        source_url = f"{REPOSITORY}/releases/download/v{version}/{source_path.name}"
        (stage / "SOURCE.txt").write_text(
            f"Exact corresponding source and all vendored dependencies: {source_url}\n"
            f"SHA256: {info['source_sha256']}\nRevision: {info['revision']}\n\n"
            "The executable statically links LGPL-3.0-or-later HashWX. You may modify\n"
            "and rebuild/relink it. Extract the corresponding source, replace the\n"
            "HashWX source under crates/pow/vendor/hashwx and run:\n"
            "cargo build --offline --locked --release -p eqty-faucet\n"
            "Rust 1.97.1 and a C11 compiler are required. No private signing key is\n"
            "needed to rebuild or run a modified client. See third-party.md and licenses/.\n",
            encoding="utf-8",
        )
        write_json(stage / "BUILD-INFO.json", info)
        filename = f"eqty-faucet-{version}-{target}.{TARGETS[target]}"
        archive(stage, output / filename, info["epoch"])
    print(output / filename)


def binary_info(path):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as bundle:
            return json.loads(bundle.read("BUILD-INFO.json"))
    with tarfile.open(path) as bundle:
        return json.load(bundle.extractfile("BUILD-INFO.json"))


def manifests(artifacts, output):
    sources = list(artifacts.glob("eqty-faucet-*-source.tar.gz"))
    if len(sources) != 1:
        raise ValueError("expected one corresponding-source archive")
    source_path = sources[0]
    identity = source_info(source_path)
    version = identity["version"]
    base = f"{REPOSITORY}/releases/download/v{version}"
    entries = {}
    for target, extension in TARGETS.items():
        path = artifacts / f"eqty-faucet-{version}-{target}.{extension}"
        info = binary_info(path)
        if (info["revision"] != identity["revision"] or info["version"] != version
                or info["target"] != target or info["source_archive"] != source_path.name
                or info["source_sha256"] != digest(source_path)):
            raise ValueError("release contains mixed or incorrect source identities")
        entries[target] = {"url": f"{base}/{path.name}", "sha256": digest(path), "filename": path.name}
    output.mkdir(parents=True, exist_ok=True)
    write_json(output / "release.json", {**identity, "source_archive": source_path.name, "source_sha256": digest(source_path), "artifacts": entries})
    checksums = {source_path.name: digest(source_path), **{item["filename"]: item["sha256"] for item in entries.values()}}
    (output / "SHA256SUMS").write_text("".join(f"{value}  {key}\n" for key, value in sorted(checksums.items())), encoding="utf-8")
    formula = output / "Formula"
    formula.mkdir(exist_ok=True)
    blocks = []
    for system, suffix in [("macos", "apple-darwin"), ("linux", "unknown-linux-gnu")]:
        blocks.append(f"  on_{system} do\n")
        for arch, target_arch in [("arm", "aarch64"), ("intel", "x86_64")]:
            item = entries[f"{target_arch}-{suffix}"]
            blocks.append(f'    on_{arch} do\n      url "{item["url"]}"\n      sha256 "{item["sha256"]}"\n    end\n')
        blocks.append("  end\n")
    (formula / "eqty-faucet.rb").write_text(
        'class EqtyFaucet < Formula\n  desc "Headless CPU proof-of-work client for the test-EQTY faucet"\n'
        f'  homepage "{REPOSITORY}"\n  version "{version}"\n  license all_of: ["MIT", "LGPL-3.0-or-later"]\n'
        + "".join(blocks)
        + '\n  def install\n    bin.install "eqty-faucet"\n    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"\n    (share/"eqty-faucet/licenses").install Dir["licenses/*"]\n  end\n\n'
        + f'  test do\n    assert_match "eqty-faucet {version}", shell_output("#{{bin}}/eqty-faucet --version")\n  end\nend\n', encoding="utf-8")
    bucket = output / "bucket"
    bucket.mkdir(exist_ok=True)
    windows = entries["x86_64-pc-windows-msvc"]
    write_json(bucket / "eqty-faucet.json", {
        "version": version, "description": "Headless CPU proof-of-work client for the test-EQTY faucet",
        "homepage": REPOSITORY, "license": {"identifier": "MIT AND LGPL-3.0-or-later", "url": f"{REPOSITORY}/blob/v{version}/docs/third-party.md"},
        "architecture": {"64bit": {"url": windows["url"], "hash": windows["sha256"]}},
        "bin": "eqty-faucet.exe", "notes": "Test EQTY only, not native gas. Work runs only when you explicitly invoke mine. Corresponding source: see SOURCE.txt."
    })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    source_command = commands.add_parser("source")
    source_command.add_argument("--root", type=Path, default=Path.cwd())
    source_command.add_argument("--output", type=Path, required=True)
    binary_command = commands.add_parser("binary")
    binary_command.add_argument("--root", type=Path, default=Path.cwd())
    binary_command.add_argument("--executable", type=Path, required=True)
    binary_command.add_argument("--source", type=Path, required=True)
    binary_command.add_argument("--target", choices=TARGETS, required=True)
    binary_command.add_argument("--output", type=Path, required=True)
    manifest_command = commands.add_parser("manifests")
    manifest_command.add_argument("--artifacts", type=Path, required=True)
    manifest_command.add_argument("--output", type=Path, required=True)
    arguments = parser.parse_args()
    if arguments.command == "source":
        source(arguments.root.resolve(), arguments.output.resolve())
    elif arguments.command == "binary":
        binary(arguments.root.resolve(), arguments.executable.resolve(), arguments.source.resolve(), arguments.target, arguments.output.resolve())
    else:
        manifests(arguments.artifacts.resolve(), arguments.output.resolve())


if __name__ == "__main__":
    main()
