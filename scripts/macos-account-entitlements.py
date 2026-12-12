"""Build entitlements for the signed native macOS app only."""

import datetime
import json
import plistlib
import sys
from pathlib import Path


def account_entitlements(profile, info, base, association):
    """Check the supplied Developer ID profile against the app and its site."""
    grants = profile["Entitlements"]
    identifier = grants["com.apple.application-identifier"]
    team = grants["com.apple.developer.team-identifier"]
    domain = "webcredentials:saier.yunle.fun"
    domains = grants.get("com.apple.developer.associated-domains", [])
    if isinstance(domains, str):
        domains = [domains]
    if not profile.get("ProvisionsAllDevices") or grants.get("com.apple.security.get-task-allow"):
        raise ValueError("A Developer ID distribution profile is required")
    if "OSX" not in profile.get("Platform", []):
        raise ValueError("The profile must authorize macOS")
    if profile["ExpirationDate"] <= datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None):
        raise ValueError("The native macOS profile expired")
    if team not in profile["TeamIdentifier"] or identifier != f'{team}.{info["CFBundleIdentifier"]}':
        raise ValueError("The profile must match the native bundle and team")
    if identifier not in association["webcredentials"]["apps"]:
        raise ValueError("The native application is missing from the Apple site association")
    if domain not in domains and "*" not in domains:
        raise ValueError("The profile does not authorize associated domains")
    return {
        **base,
        "com.apple.application-identifier": identifier,
        "com.apple.developer.team-identifier": team,
        "com.apple.developer.associated-domains": [domain],
    }


if __name__ == "__main__":
    profile_path, info_path, base_path, site_path, output_path = map(Path, sys.argv[1:])
    entitlements = account_entitlements(
        plistlib.loads(profile_path.read_bytes()),
        plistlib.loads(info_path.read_bytes()),
        plistlib.loads(base_path.read_bytes()),
        json.loads(site_path.read_text()),
    )
    output_path.write_bytes(plistlib.dumps(entitlements))
