"""Test optional Google Drive OAuth Info.plist injection without real credentials."""

import runpy
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
apply_oauth = runpy.run_path(str(ROOT / "scripts/macos-google-drive-plist.py"))[
    "apply_google_drive_oauth"
]
CLIENT_ID_KEY = "SaierGoogleDriveClientID"
REDIRECT_URI_KEY = "SaierGoogleDriveRedirectURI"


class GoogleDrivePlistTests(unittest.TestCase):
    def setUp(self):
        self.info = {"CFBundleIdentifier": "fun.yunle.saier.native"}
        self.client_id = "1234567890-example.apps.googleusercontent.com"
        self.redirect_uri = "com.googleusercontent.apps.1234567890-example:/oauth2redirect"

    def test_empty_inputs_leave_info_plist_unchanged(self):
        result = apply_oauth(self.info, "", "   ")
        self.assertEqual(result, self.info)
        self.assertNotIn(CLIENT_ID_KEY, result)
        self.assertNotIn(REDIRECT_URI_KEY, result)
        self.assertNotIn("CFBundleURLTypes", result)

    def test_injects_keys_and_url_scheme_idempotently(self):
        first = apply_oauth(self.info, self.client_id, self.redirect_uri)
        self.assertEqual(first[CLIENT_ID_KEY], self.client_id)
        self.assertEqual(first[REDIRECT_URI_KEY], self.redirect_uri)
        self.assertEqual(
            first["CFBundleURLTypes"],
            [
                {
                    "CFBundleTypeRole": "Viewer",
                    "CFBundleURLName": "fun.yunle.saier.native.google-drive-oauth",
                    "CFBundleURLSchemes": ["com.googleusercontent.apps.1234567890-example"],
                }
            ],
        )
        second = apply_oauth(first, self.client_id, self.redirect_uri)
        self.assertEqual(second["CFBundleURLTypes"], first["CFBundleURLTypes"])

    def test_preserves_existing_url_types_and_skips_duplicate_scheme(self):
        existing = {
            "CFBundleTypeRole": "Editor",
            "CFBundleURLName": "fun.yunle.saier.custom",
            "CFBundleURLSchemes": ["saier"],
        }
        info = {**self.info, "CFBundleURLTypes": [existing]}
        result = apply_oauth(info, self.client_id, self.redirect_uri)
        self.assertEqual(len(result["CFBundleURLTypes"]), 2)
        self.assertEqual(result["CFBundleURLTypes"][0], existing)

        same_scheme = {
            "CFBundleTypeRole": "Viewer",
            "CFBundleURLName": "other.entry",
            "CFBundleURLSchemes": ["com.googleusercontent.apps.1234567890-example"],
        }
        deduped = apply_oauth(
            {**self.info, "CFBundleURLTypes": [same_scheme]},
            self.client_id,
            self.redirect_uri,
        )
        self.assertEqual(deduped["CFBundleURLTypes"], [same_scheme])

    def test_rejects_partial_or_invalid_inputs(self):
        cases = [
            (self.client_id, ""),
            ("", self.redirect_uri),
            ("not-a-google-client-id", self.redirect_uri),
            (self.client_id, "https://example.com/oauth2redirect"),
            (self.client_id, "http://127.0.0.1:8080/callback"),
            (self.client_id, "javascript:alert(1)"),
            (self.client_id, "com.googleusercontent.apps.1234567890-example:/oauth2redirect?foo=bar"),
            (self.client_id, "com.googleusercontent.apps.1234567890-example:/oauth2redirect#frag"),
            (self.client_id, "com.googleusercontent.apps.1234567890-example:/bad path"),
            (self.client_id, "badscheme"),
        ]
        for client_id, redirect_uri in cases:
            with self.subTest(client_id=client_id, redirect_uri=redirect_uri):
                with self.assertRaises(ValueError):
                    apply_oauth(self.info, client_id, redirect_uri)


if __name__ == "__main__":
    unittest.main()
