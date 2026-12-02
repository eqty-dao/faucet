"""Exercise registry identity checks and partial-publication recovery without uploads."""

import hashlib
import io
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import urllib.error

import publish_crates as publisher


class PublishCratesTests(unittest.TestCase):
    def archive(self, revision="a" * 40, dirty=False):
        crate, version = "eqty-faucet-protocol", "0.1.7"
        files = {
            ".cargo_vcs_info.json": json.dumps({"git": {"sha1": revision, "dirty": dirty}, "path_in_vcs": "crates/protocol"}),
            "Cargo.toml": f'[package]\nname="{crate}"\nversion="{version}"\n',
        }
        output = io.BytesIO()
        with tarfile.open(fileobj=output, mode="w:gz") as bundle:
            for name, value in files.items():
                content = value.encode()
                item = tarfile.TarInfo(f"{crate}-{version}/{name}")
                item.size = len(content)
                bundle.addfile(item, io.BytesIO(content))
        archive = output.getvalue()
        return archive, {"crate": crate, "num": version, "yanked": False, "checksum": hashlib.sha256(archive).hexdigest()}

    def test_existing_version_requires_matching_checksum_and_clean_source(self):
        for revision, dirty, valid in [("a" * 40, False, True), ("b" * 40, False, False), ("a" * 40, True, False)]:
            archive, record = self.archive(revision, dirty)
            with self.subTest(revision=revision, dirty=dirty), patch.object(publisher, "fetch", return_value=archive):
                if valid:
                    publisher.verify("eqty-faucet-protocol", "0.1.7", "a" * 40, record)
                else:
                    with self.assertRaisesRegex(ValueError, "source identity mismatch"):
                        publisher.verify("eqty-faucet-protocol", "0.1.7", "a" * 40, record)

    def test_corrupted_or_yanked_archive_is_rejected(self):
        archive, record = self.archive()
        with patch.object(publisher, "fetch", return_value=archive + b"corrupt"):
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                publisher.verify("eqty-faucet-protocol", "0.1.7", "a" * 40, record)
        record["yanked"] = True
        with self.assertRaisesRegex(ValueError, "yanked"):
            publisher.verify("eqty-faucet-protocol", "0.1.7", "a" * 40, record)

    def test_mismatch_in_last_existing_crate_prevents_every_upload(self):
        with patch.object(publisher, "registry_version", side_effect=[None, None, None, {}]), \
                patch.object(publisher, "verify", side_effect=ValueError("source identity mismatch")), \
                patch.object(publisher.subprocess, "run") as command:
            with self.assertRaisesRegex(ValueError, "source identity mismatch"):
                publisher.publish(Path("."), "0.1.7", "a" * 40)
            command.assert_not_called()

    def test_partial_release_skips_verified_versions_and_keeps_dependency_order(self):
        with patch.object(publisher, "registry_version", side_effect=[{}, None, None, None]), \
                patch.object(publisher, "verify") as verify, \
                patch.object(publisher, "wait_for_version", return_value={}), \
                patch.object(publisher.subprocess, "run") as command:
            publisher.publish(Path("."), "0.1.7", "a" * 40)
            self.assertEqual([call.args[0][-1] for call in command.call_args_list], list(publisher.CRATES)[1:])
            self.assertEqual([call.args[0] for call in verify.call_args_list], list(publisher.CRATES))
            self.assertTrue(all(call.kwargs["check"] for call in command.call_args_list))

    def test_uncertain_upload_failure_is_not_retried_or_followed_by_another_upload(self):
        with patch.object(publisher, "registry_version", return_value=None), \
                patch.object(publisher.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "cargo")) as command, \
                patch.object(publisher, "wait_for_version") as wait:
            with self.assertRaises(subprocess.CalledProcessError):
                publisher.publish(Path("."), "0.1.7", "a" * 40)
            command.assert_called_once()
            wait.assert_not_called()

    def test_registry_auth_and_service_errors_are_not_treated_as_missing_versions(self):
        for code in [403, 404, 429, 503]:
            error = urllib.error.HTTPError("https://crates.io/", code, "fixture", {}, None)
            with self.subTest(code=code), patch.object(publisher, "fetch", side_effect=error):
                if code == 404:
                    self.assertIsNone(publisher.registry_version("eqty-faucet", "0.1.7"))
                else:
                    with self.assertRaises(urllib.error.HTTPError):
                        publisher.registry_version("eqty-faucet", "0.1.7")

    def test_publication_visibility_polling_is_bounded_and_read_only(self):
        with patch.object(publisher, "registry_version", return_value=None) as lookup, \
                patch.object(publisher.time, "sleep") as sleep:
            with self.assertRaisesRegex(RuntimeError, "reconcile registry state"):
                publisher.wait_for_version("eqty-faucet", "0.1.7")
            self.assertEqual(lookup.call_count, 12)
            self.assertEqual(sleep.call_count, 11)

    def test_branch_wrong_revision_and_dirty_checkout_cannot_publish(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion="0.1.7"\n')
            environment = {"GITHUB_REPOSITORY": "eqty-dao/faucet", "GITHUB_REF": "refs/tags/v0.1.7", "GITHUB_SHA": "a" * 40}
            for ref, sha, dirty in [("refs/heads/main", "a" * 40, ""), ("refs/tags/v0.1.7", "b" * 40, ""), ("refs/tags/v0.1.7", "a" * 40, " M Cargo.toml")]:
                with self.subTest(ref=ref, sha=sha, dirty=dirty), \
                        patch.object(publisher, "git", side_effect=lambda _, *args: dirty if args[0] == "status" else "a" * 40), \
                        patch.object(publisher.subprocess, "run") as command:
                    with self.assertRaisesRegex(ValueError, "exact clean release tag"):
                        publisher.release_identity(root, {**environment, "GITHUB_REF": ref, "GITHUB_SHA": sha})
                    command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
