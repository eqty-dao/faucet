"""Debian packaging revisions must preserve the published upstream source."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

import release

spec = importlib.util.spec_from_file_location("debian_source", Path(__file__).with_name("debian-source.py"))
debian_source = importlib.util.module_from_spec(spec)
spec.loader.exec_module(debian_source)


class DebianSourceTests(unittest.TestCase):
    def test_packaging_revision_keeps_orig_and_selects_reviewed_templates(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            stage = root / "upstream"
            stage.mkdir()
            (stage / "LICENSE").write_text("Upstream license\n")
            release.write_json(stage / "BUILD-INFO.json", {
                "version": "0.1.1", "revision": "a" * 40, "epoch": 1,
            })
            old_templates = stage / "packaging/debian"
            old_templates.mkdir(parents=True)
            (old_templates / "control.in").write_text("original templates\n")
            archive = root / "source.tar.gz"
            release.archive(stage, archive, 1, prefix="eqty-faucet-0.1.1/")
            templates = Path(__file__).resolve().parents[1] / "packaging/debian"
            output = root / "prepared"
            debian_source.prepare(archive, output, "noble", "EQTY CI <ci@example.invalid>", 2, templates)
            self.assertEqual((output / "eqty-faucet_0.1.1.orig.tar.gz").read_bytes(), archive.read_bytes())
            prepared = output / "eqty-faucet-0.1.1"
            self.assertEqual((prepared / "packaging/debian/control.in").read_text(), "original templates\n")
            self.assertIn("ca-certificates", (prepared / "debian/control").read_text().split("Build-Depends:")[1].splitlines()[0])
            self.assertTrue((prepared / "debian/changelog").read_text().startswith("eqty-faucet (0.1.1-2~noble1) noble;"))
            self.assertEqual((prepared / "debian/rules").read_bytes(), (templates / "rules").read_bytes())

    def test_invalid_revision_is_rejected_before_creating_output(self):
        for revision in (0, -1, "2~noble1"):
            with self.subTest(revision=revision), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                with self.assertRaisesRegex(ValueError, "positive integer"):
                    debian_source.prepare(root / "absent.tar.gz", root / "output", "noble", "EQTY CI <ci@example.invalid>", revision)
                self.assertFalse((root / "output").exists())
