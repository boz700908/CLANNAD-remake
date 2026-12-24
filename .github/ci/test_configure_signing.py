"""Check signing configuration with synthetic bytes and no network operations."""
from hashlib import sha256
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import configure_signing


class ConfigureSigningTests(unittest.TestCase):
    def test_defaults_follow_the_public_repository_policy(self):
        args = configure_signing.arguments([])
        self.assertEqual(args.repository, configure_signing.SIGNING_POLICY["repository"])
        self.assertIsNone(args.config)

    def test_wrong_alias_is_rejected_before_export_or_upload(self):
        identity = SimpleNamespace(keystore=Path("unused.p12"), password_file=Path("unused.txt"), alias="wrong")
        with patch.object(configure_signing, "signing_identity", return_value=identity), \
             patch.object(configure_signing.subprocess, "check_output") as openssl, \
             patch.object(configure_signing.subprocess, "run") as upload:
            with self.assertRaisesRegex(SystemExit, "alias"):
                configure_signing.main([])
            openssl.assert_not_called()
            upload.assert_not_called()

    def test_wrong_certificate_is_rejected_before_secret_upload(self):
        identity = SimpleNamespace(keystore=Path("unused.p12"), password_file=Path("unused.txt"),
                                   alias=configure_signing.SIGNING_POLICY["alias"])
        with patch.object(configure_signing, "signing_identity", return_value=identity), \
             patch.object(configure_signing.subprocess, "check_output", side_effect=[b"fixture", b"different certificate"]), \
             patch.object(configure_signing.subprocess, "run") as upload:
            with self.assertRaisesRegex(SystemExit, "Certificate"):
                configure_signing.main([])
            upload.assert_not_called()

    def test_verified_fixture_uses_fork_repository_and_stdin_for_secrets(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            key, password = root / "fixture.p12", root / "password.txt"
            key.write_bytes(b"synthetic test data, not a private key")
            password.write_text("synthetic fixture password\n", encoding="utf-8")
            identity = SimpleNamespace(keystore=key, password_file=password,
                                       alias=configure_signing.SIGNING_POLICY["alias"])
            der = b"synthetic public certificate fixture"
            with patch.object(configure_signing, "signing_identity", return_value=identity), \
                 patch.object(configure_signing, "CERTIFICATE_SHA256", sha256(der).hexdigest()), \
                 patch.object(configure_signing.subprocess, "check_output", side_effect=[b"certificate fixture", der]), \
                 patch.object(configure_signing.subprocess, "run") as upload:
                configure_signing.main([])
                self.assertEqual(upload.call_count, 2)
                for call in upload.call_args_list:
                    argv = call.args[0]
                    self.assertEqual(argv[-2:], ["--repo", configure_signing.SIGNING_POLICY["repository"]])
                    self.assertNotIn("synthetic fixture password", " ".join(argv))
                    self.assertIn("input", call.kwargs)


if __name__ == "__main__":
    unittest.main()
