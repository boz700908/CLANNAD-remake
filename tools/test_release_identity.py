"""Publisher identity is separate from original source authorship and is pinned publicly."""
import json
from pathlib import Path
import tempfile
import unittest

from release_metadata import metadata, signing_policy


class PublisherIdentityTests(unittest.TestCase):
    def test_fork_signature_does_not_change_source_author(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text('[package]\nversion="2.2.0"\nauthors=["Original author"]\n')
            self.assertEqual(metadata(root).publisher, "Original author")
            policy = root / ".github/signing/publisher.json"
            policy.parent.mkdir(parents=True)
            policy.write_text(json.dumps({"schema": 1, "publisher": "Fork publisher",
                                           "certificate_sha256": "a" * 64}))
            self.assertEqual(metadata(root).publisher, "Fork publisher")
            self.assertIn('authors=["Original author"]', (root / "Cargo.toml").read_text())
            policy.write_text(json.dumps({"schema": 1, "certificate_sha256": "not-a-fingerprint"}))
            with self.assertRaisesRegex(ValueError, "signing identity"):
                signing_policy(root)


if __name__ == "__main__":
    unittest.main()
