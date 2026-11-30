"""Release identity and archive tests; run with python3 -m unittest discover -s scripts."""
import hashlib
import json
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import release
from package_fixture import LoopbackServer
from http.server import SimpleHTTPRequestHandler


class ReleaseTests(unittest.TestCase):
    def test_loopback_archive_server_does_not_require_reverse_dns(self):
        with patch("socket.getfqdn", side_effect=AssertionError("unexpected DNS lookup")):
            with LoopbackServer(("127.0.0.1", 0), SimpleHTTPRequestHandler) as server:
                self.assertEqual(server.server_name, "127.0.0.1")
                self.assertGreater(server.server_port, 0)

    def test_binary_notices_include_nested_and_explicit_dependency_licenses(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            package = root / "vendor/dependency-1.0.0"
            (package / "legal").mkdir(parents=True)
            (package / "Cargo.toml").write_text('[package]\nname="dependency"\nversion="1.0.0"\nlicense-file="legal/custom.txt"\n')
            (package / "legal/custom.txt").write_text("custom attribution")
            (package / "legal/NOTICE").write_text("nested attribution")
            (package / "LICENSE-MIT").write_text("MIT attribution")
            release.dependency_notices(root, root / "notices")
            for relative in ["legal/custom.txt", "legal/NOTICE", "LICENSE-MIT"]:
                self.assertEqual((root / "notices/dependency-1.0.0" / relative).read_bytes(), (package / relative).read_bytes())

    def bundles(self, temporary):
        root = Path(temporary)
        artifacts = root / "artifacts"
        artifacts.mkdir()
        stage = root / "stage"
        stage.mkdir()
        identity = {"version": "0.1.0", "revision": "a" * 40, "epoch": 1, "repository": release.REPOSITORY}
        release.write_json(stage / "BUILD-INFO.json", identity)
        source = artifacts / "eqty-faucet-0.1.0-source.tar.gz"
        release.archive(stage, source, 1, prefix="eqty-faucet-0.1.0/")
        source_hash = hashlib.sha256(source.read_bytes()).hexdigest()
        for target, extension in release.TARGETS.items():
            release.write_json(stage / "BUILD-INFO.json", {**identity, "target": target, "source_archive": source.name, "source_sha256": source_hash})
            release.archive(stage, artifacts / f"eqty-faucet-0.1.0-{target}.{extension}", 1)
        return artifacts, source, stage

    def test_manifests_and_checksums_bind_all_channels_to_one_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            artifacts, source, _ = self.bundles(temporary)
            output = Path(temporary) / "metadata"
            release.manifests(artifacts, output)
            metadata = json.loads((output / "release.json").read_text())
            self.assertEqual(metadata["revision"], "a" * 40)
            self.assertEqual(metadata["source_sha256"], hashlib.sha256(source.read_bytes()).hexdigest())
            sums = (output / "SHA256SUMS").read_text().splitlines()
            self.assertEqual(len(sums), 6)
            for line in sums:
                expected, name = line.split("  ")
                self.assertEqual(expected, hashlib.sha256((artifacts / name).read_bytes()).hexdigest())
            scoop = json.loads((output / "bucket/eqty-faucet.json").read_text())
            windows = metadata["artifacts"]["x86_64-pc-windows-msvc"]
            self.assertEqual(scoop["architecture"]["64bit"], {"url": windows["url"], "hash": windows["sha256"]})
            self.assertEqual(scoop["bin"], "eqty-faucet.exe")
            self.assertNotIn("installer", scoop)
            formula = (output / "Formula/eqty-faucet.rb").read_text()
            for target, item in metadata["artifacts"].items():
                if "windows" not in target:
                    self.assertIn(item["url"], formula)
                    self.assertIn(item["sha256"], formula)
            self.assertIn("LGPL-3.0-or-later", formula)

    def test_mixed_source_revision_cannot_be_published(self):
        with tempfile.TemporaryDirectory() as temporary:
            artifacts, _, stage = self.bundles(temporary)
            target = "x86_64-pc-windows-msvc"
            path = artifacts / f"eqty-faucet-0.1.0-{target}.zip"
            with zipfile.ZipFile(path) as bundle:
                bad = json.loads(bundle.read("BUILD-INFO.json"))
            bad["revision"] = "b" * 40
            release.write_json(stage / "BUILD-INFO.json", bad)
            release.archive(stage, path, 1)
            with self.assertRaisesRegex(ValueError, "mixed or incorrect"):
                release.manifests(artifacts, Path(temporary) / "metadata")

    def test_archives_are_reproducible_and_preserve_executable_permissions(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            stage = root / "stage"
            stage.mkdir()
            binary = stage / "eqty-faucet"
            binary.write_bytes(b"binary fixture")
            binary.chmod(0o755)
            (stage / "LICENSE").write_text("license fixture")
            for extension in ["tar.gz", "zip"]:
                first, second = root / f"a.{extension}", root / f"b.{extension}"
                release.archive(stage, first, 1)
                release.archive(stage, second, 1)
                self.assertEqual(first.read_bytes(), second.read_bytes())
            with tarfile.open(root / "a.tar.gz") as bundle:
                self.assertEqual(bundle.getmember("eqty-faucet").mode & 0o777, 0o755)
                self.assertEqual(bundle.getmember("LICENSE").mode & 0o777, 0o644)


if __name__ == "__main__":
    unittest.main()
