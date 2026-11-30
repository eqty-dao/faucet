#!/usr/bin/env python3
"""Prepare signed-source-ready Launchpad inputs. Signing/upload are explicit steps."""
import argparse
from email.utils import formatdate
import json
from pathlib import Path
import re
import shutil
import tarfile
import tempfile

import release


def prepare(source, output, series, maintainer, debian_revision=1, packaging_directory=None):
    if series not in {"noble", "resolute"}:
        raise ValueError("supported Ubuntu series are noble and resolute")
    if not re.fullmatch(r"[A-Za-z0-9 ._'-]+ <[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+>", maintainer):
        raise ValueError("provide the actual package maintainer as Name <email>")
    if not isinstance(debian_revision, int) or debian_revision < 1:
        raise ValueError("Debian revision must be a positive integer")
    info = release.source_info(source)
    version = info["version"]
    package_version = version.replace("-", "~", 1)
    output.mkdir(parents=True, exist_ok=True)
    root = output / f"eqty-faucet-{package_version}"
    if root.exists():
        raise ValueError("source output already exists; use a new directory")
    with tempfile.TemporaryDirectory() as temporary:
        with tarfile.open(source) as bundle:
            bundle.extractall(temporary, filter="data")
        extracted = Path(temporary) / f"eqty-faucet-{version}"
        shutil.copytree(extracted, root)
    # The orig archive is the exact tested, fully vendored corresponding source.
    orig = output / f"eqty-faucet_{package_version}.orig.tar.gz"
    if orig.exists() and release.digest(orig) != release.digest(source):
        raise ValueError("existing orig archive differs from the tested source")
    shutil.copy2(source, orig)
    debian = root / "debian"
    debian.mkdir()
    # A packaging-only revision may use reviewed downstream templates while
    # retaining the immutable upstream orig archive byte-for-byte.
    templates = packaging_directory or root / "packaging/debian"
    (debian / "control").write_text((templates / "control.in").read_text().replace("@MAINTAINER@", maintainer), encoding="utf-8")
    shutil.copy2(templates / "rules", debian / "rules")
    (debian / "rules").chmod(0o755)
    (debian / "source").mkdir()
    shutil.copy2(templates / "source-format", debian / "source/format")
    (debian / "changelog").write_text(
        f"eqty-faucet ({package_version}-{debian_revision}~{series}1) {series}; urgency=medium\n\n"
        f"  * Build tested source revision {info['revision']} with vendored dependencies.\n\n"
        f" -- {maintainer}  {formatdate(info['epoch'], localtime=False)}\n", encoding="utf-8")
    (debian / "copyright").write_text(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n"
        "Upstream-Name: EQTY Faucet\nSource: https://github.com/eqty-dao/faucet\n\n"
        "Files: *\nCopyright: 2026 EQTY DAO contributors\nLicense: MIT\n "
        + (root / "LICENSE").read_text().replace("\n\n", "\n.\n").replace("\n", "\n ")
        + "\n\nFiles: crates/pow/vendor/hashwx/*\nCopyright: 2020-2026 tevador\nLicense: LGPL-3.0+\n"
        " HashWX is licensed under LGPL version 3 or later. Full LGPL/GPL texts\n"
        " are installed in licenses/ and included in the corresponding source.\n\n"
        "Files: vendor/*\nCopyright: The respective upstream authors\nLicense: various\n"
        " The complete source, original notices, and license files are preserved\n"
        " per dependency. See DEPENDENCIES.json and licenses/dependencies/ in\n"
        " /usr/share/doc/eqty-faucet for the installed inventory and notices.\n", encoding="utf-8")
    print(root)


def notices(root, output):
    output.mkdir(parents=True, exist_ok=True)
    licenses = output / "licenses"
    licenses.mkdir(exist_ok=True)
    release.dependency_notices(root, licenses / "dependencies")
    for name in ["LICENSE", "COPYING"]:
        shutil.copy2(root / "crates/pow/vendor/hashwx" / name, licenses / f"HashWX-{name}")
    for name in ["DEPENDENCIES.json", "BUILD-INFO.json", "docs/third-party.md", "docs/client.md"]:
        shutil.copy2(root / name, output / Path(name).name)
    info = json.loads((root / "BUILD-INFO.json").read_text())
    (output / "SOURCE.txt").write_text(
        f"Source revision: {info['revision']}\n"
        "Retrieve the matching signed source package with apt-get source eqty-faucet.\n"
        "The orig archive includes all vendored dependencies, notices and build scripts.\n"
        "To rebuild/relink modified HashWX, replace crates/pow/vendor/hashwx source\n"
        "and run dpkg-buildpackage -b -us -uc after installing Build-Depends.\n",
        encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    create = sub.add_parser("prepare")
    create.add_argument("--source", type=Path, required=True)
    create.add_argument("--output", type=Path, required=True)
    create.add_argument("--series", choices=["noble", "resolute"], required=True)
    create.add_argument("--maintainer", required=True)
    create.add_argument("--debian-revision", type=int, default=1)
    create.add_argument("--packaging-directory", type=Path,
                        help="explicit reviewed Debian templates for a packaging-only revision")
    inventory = sub.add_parser("notices")
    inventory.add_argument("--root", type=Path, required=True)
    inventory.add_argument("--output", type=Path, required=True)
    arguments = parser.parse_args()
    if arguments.command == "prepare":
        prepare(arguments.source.resolve(), arguments.output.resolve(), arguments.series, arguments.maintainer,
                arguments.debian_revision,
                arguments.packaging_directory.resolve() if arguments.packaging_directory else None)
    else:
        notices(arguments.root.resolve(), arguments.output.resolve())


if __name__ == "__main__":
    main()
