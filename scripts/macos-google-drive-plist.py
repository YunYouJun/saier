"""Inject optional Google Drive OAuth settings and URL scheme into Info.plist."""

import os
import plistlib
import re
import sys
from pathlib import Path
from urllib.parse import urlparse


CLIENT_ID_KEY = "SaierGoogleDriveClientID"
REDIRECT_URI_KEY = "SaierGoogleDriveRedirectURI"
URL_SCHEME_RE = re.compile(r"^[a-z][a-z0-9+.-]*$")
CLIENT_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*\.apps\.googleusercontent\.com$")
DISALLOWED_SCHEMES = {"http", "https", "file", "javascript", "data", "about", "ftp"}


def apply_google_drive_oauth(info, client_id, redirect_uri):
    """Return a copy of Info.plist dict with optional Google Drive OAuth keys."""
    client = (client_id or "").strip()
    redirect = (redirect_uri or "").strip()
    if not client and not redirect:
        return dict(info)
    if not client or not redirect:
        raise ValueError(
            "Both SAIER_GOOGLE_DRIVE_CLIENT_ID and SAIER_GOOGLE_DRIVE_REDIRECT_URI must be set together"
        )
    if not CLIENT_ID_RE.fullmatch(client):
        raise ValueError(
            "SAIER_GOOGLE_DRIVE_CLIENT_ID must be a valid *.apps.googleusercontent.com OAuth client ID"
        )
    if any(ch.isspace() for ch in redirect):
        raise ValueError("SAIER_GOOGLE_DRIVE_REDIRECT_URI must not contain whitespace")
    parsed = urlparse(redirect)
    scheme = parsed.scheme
    if not scheme or not URL_SCHEME_RE.fullmatch(scheme):
        raise ValueError("SAIER_GOOGLE_DRIVE_REDIRECT_URI must use a valid custom URL scheme")
    if scheme in DISALLOWED_SCHEMES:
        raise ValueError(
            f"SAIER_GOOGLE_DRIVE_REDIRECT_URI scheme '{scheme}' is not allowed for native OAuth callbacks"
        )
    if parsed.query or parsed.fragment:
        raise ValueError("SAIER_GOOGLE_DRIVE_REDIRECT_URI must not include query or fragment components")
    if not parsed.netloc and not parsed.path.startswith("/"):
        raise ValueError("SAIER_GOOGLE_DRIVE_REDIRECT_URI must include a host or path")

    updated = dict(info)
    updated[CLIENT_ID_KEY] = client
    updated[REDIRECT_URI_KEY] = redirect

    url_name = f'{updated["CFBundleIdentifier"]}.google-drive-oauth'
    existing_types = list(updated.get("CFBundleURLTypes") or [])
    filtered_types = [
        entry
        for entry in existing_types
        if entry.get("CFBundleURLName") != url_name
    ]
    already_registered = any(
        scheme in (entry.get("CFBundleURLSchemes") or [])
        for entry in filtered_types
    )
    if not already_registered:
        filtered_types.append(
            {
                "CFBundleTypeRole": "Viewer",
                "CFBundleURLName": url_name,
                "CFBundleURLSchemes": [scheme],
            }
        )
    updated["CFBundleURLTypes"] = filtered_types
    return updated


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(f"Usage: {sys.argv[0]} <Info.plist>")
    info_path = Path(sys.argv[1])
    original = plistlib.loads(info_path.read_bytes())
    result = apply_google_drive_oauth(
        original,
        os.environ.get("SAIER_GOOGLE_DRIVE_CLIENT_ID", ""),
        os.environ.get("SAIER_GOOGLE_DRIVE_REDIRECT_URI", ""),
    )
    info_path.write_bytes(plistlib.dumps(result))
