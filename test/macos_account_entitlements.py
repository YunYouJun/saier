"""Test the native signing policy without a real certificate or profile."""

import datetime
import json
import plistlib
import runpy
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
generate = runpy.run_path(str(ROOT / "scripts/macos-account-entitlements.py"))["account_entitlements"]
DOMAIN_KEY = "com.apple.developer.associated-domains"
DOMAIN = "webcredentials:saier.yunle.fun"


class NativeProfileTests(unittest.TestCase):
    def setUp(self):
        self.association = json.loads((ROOT / "site/public/.well-known/apple-app-site-association").read_text())
        self.base = plistlib.loads((ROOT / "scripts/macos-entitlements.plist").read_bytes())
        self.info = {"CFBundleIdentifier": "fun.yunle.saier.native"}
        self.grants = {
            "com.apple.application-identifier": "QT792GAY4C.fun.yunle.saier.native",
            "com.apple.developer.team-identifier": "QT792GAY4C",
            DOMAIN_KEY: ["*"],
        }
        self.profile = {
            "Platform": ["OSX"],
            "ProvisionsAllDevices": True,
            "ExpirationDate": datetime.datetime.max,
            "TeamIdentifier": ["QT792GAY4C"],
            "Entitlements": self.grants,
        }

    def build(self):
        return generate(self.profile, self.info, self.base, self.association)

    def test_narrows_grant_without_changing_other_shells(self):
        for grant in (["*"], "*", [DOMAIN]):
            self.grants[DOMAIN_KEY] = grant
            self.assertEqual(self.build()[DOMAIN_KEY], [DOMAIN])
        self.assertNotIn(DOMAIN_KEY, self.base)

    def test_rejects_wrong_profile(self):
        for key, value in [
            ("Platform", ["iOS"]),
            ("ProvisionsAllDevices", False),
            ("ExpirationDate", datetime.datetime.min),
            ("TeamIdentifier", ["OTHERTEAM"]),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                generate({**self.profile, key: value}, self.info, self.base, self.association)

    def test_requires_native_app_and_site_approval(self):
        with self.assertRaises(ValueError):
            generate(self.profile, {"CFBundleIdentifier": "fun.yunle.saier"}, self.base, self.association)
        with self.assertRaises(ValueError):
            generate(self.profile, self.info, self.base, {"webcredentials": {"apps": []}})
        self.grants[DOMAIN_KEY] = ["webcredentials:other.example"]
        with self.assertRaises(ValueError):
            self.build()
        del self.grants[DOMAIN_KEY]
        with self.assertRaises(ValueError):
            self.build()


if __name__ == "__main__":
    unittest.main()
