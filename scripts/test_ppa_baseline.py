"""Reject tampered snapshots, identity ambiguity and unsafe archive paths."""
import hashlib
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('ppa_baseline', Path(__file__).with_name('ppa-baseline.py'))
baseline = importlib.util.module_from_spec(spec)
spec.loader.exec_module(baseline)


class PpaBaselineTests(unittest.TestCase):
    def test_signed_digest_rejects_modified_and_truncated_content(self):
        original = b'public PPA package'
        digest = hashlib.sha256(original).hexdigest()
        self.assertEqual(baseline.checked(original, len(original), digest), original)
        for data in [original[:-1], original.replace(b'public', b'forged')]:
            with self.assertRaises(ValueError):
                baseline.checked(data, len(original), digest)

    def test_repository_paths_cannot_escape_or_alias_output(self):
        for path in ['/etc/apt/sources.list', '../package', 'pool/../../secret', 'pool//file', './pool/file']:
            with self.assertRaises(ValueError):
                baseline.checked_path(path)

    def test_only_exact_package_version_and_architecture_is_selected(self):
        package = ('Package: eqty-faucet\nVersion: 0.1.3-1~noble1\nArchitecture: amd64\n'
                   'Filename: pool/main/e/eqty-faucet/eqty-faucet_0.1.3-1~noble1_amd64.deb\n\n').encode()
        self.assertEqual(baseline.package_record(package, '0.1.3-1~noble1')['Architecture'], 'amd64')
        for index in [package + package, package.replace(b'amd64\n', b'arm64\n'), package.replace(b'pool/main/e/eqty-faucet/', b'pool/main/u/unrelated/')]:
            with self.assertRaises(ValueError):
                baseline.package_record(index, '0.1.3-1~noble1')
        with self.assertRaises(ValueError):
            baseline.package_record(package, '0.1.3-1~resolute1')

    def test_upgrade_versions_are_compared_numerically(self):
        self.assertLess(baseline.version_tuple('0.1.9'), baseline.version_tuple('0.1.10'))
        for value in ['0.1', '0.1.3\n', '0.1.3 --allow-unauthenticated']:
            with self.assertRaises(ValueError):
                baseline.version_tuple(value)


if __name__ == '__main__':
    unittest.main()
