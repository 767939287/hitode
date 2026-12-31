"""Exercise migration release checks without an Android SDK or a signing key."""

from dataclasses import replace
import unittest

from check_migration_apks import ApkIdentity, OLD_PACKAGE, TABLET_PACKAGE, identity, verify


class MigrationApkTests(unittest.TestCase):
    old = ApkIdentity(OLD_PACKAGE, 14, frozenset({"a" * 64}))
    exporter = replace(old, version=16)
    tablet = ApkIdentity(TABLET_PACKAGE, 16, frozenset({"b" * 64}))

    def test_separate_packages_and_matching_upgrade_signer(self):
        verify(self.old, self.exporter, self.tablet)
        verify(self.old, self.exporter, self.tablet, replace(self.tablet, version=15))

    def test_rejects_wrong_package_and_missing_importer_signature(self):
        with self.assertRaisesRegex(ValueError, OLD_PACKAGE):
            verify(self.old, self.tablet, self.tablet)
        with self.assertRaisesRegex(ValueError, TABLET_PACKAGE):
            verify(self.old, self.exporter, self.old)
        with self.assertRaisesRegex(ValueError, "signed"):
            verify(self.old, self.exporter, replace(self.tablet, signers=frozenset()))

    def test_rejects_signer_mismatches_on_both_upgrade_paths(self):
        with self.assertRaisesRegex(ValueError, "do not uninstall"):
            verify(self.old, replace(self.exporter, signers=self.tablet.signers), self.tablet)
        installed_tablet = replace(self.tablet, signers=self.old.signers, version=15)
        with self.assertRaisesRegex(ValueError, "do not uninstall"):
            verify(self.old, self.exporter, self.tablet, installed_tablet)

    def test_requires_version_increase_on_both_upgrade_paths(self):
        for version in (13, 14):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "higher version"):
                verify(self.old, replace(self.exporter, version=version), self.tablet)
        with self.assertRaisesRegex(ValueError, "higher version"):
            verify(self.old, self.exporter, self.tablet, self.tablet)

    def test_parses_certificate_digests_and_long_version_code(self):
        badging = f"package: name='{OLD_PACKAGE}' versionCode='14' versionCodeMajor='2' versionName='0.3.6'"
        certs = f"Signer #1 certificate SHA-256 digest: {'A' * 64}\nSigner #2 certificate SHA-256 digest: {'b' * 64}\n"
        self.assertEqual(identity(badging, certs), ApkIdentity(OLD_PACKAGE, (2 << 32) | 14,
                                                               frozenset({"a" * 64, "b" * 64})))

    def test_missing_metadata_fails_closed(self):
        badging = f"package: name='{OLD_PACKAGE}' versionCode='14'"
        with self.assertRaisesRegex(ValueError, "No verified signer"):
            identity(badging, "Verifies")
        with self.assertRaisesRegex(ValueError, "package record"):
            identity("", "")
        with self.assertRaisesRegex(ValueError, "invalid version"):
            identity(badging.replace("14", "-1"), "")


if __name__ == "__main__":
    unittest.main()
