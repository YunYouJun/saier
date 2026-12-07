"""Pure Python stdlib HTTP client for the local Saier Studio Blender Bridge."""

from __future__ import annotations

import json
import urllib.error
import urllib.parse
import urllib.request
from typing import Any


def build_base_url(host: str, port: int) -> str:
    clean_host = (host or "127.0.0.1").strip()
    return f"http://{clean_host}:{int(port)}"


def check_health(host: str, port: int, timeout: float = 2.0) -> dict[str, Any]:
    url = f"{build_base_url(host, port)}/v1/health"
    req = urllib.request.Request(url, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = resp.read().decode("utf-8")
            return json.loads(data)
    except urllib.error.URLError as exc:
        raise ConnectionError(f"Cannot reach Saier Studio at {url}: {exc}") from exc


def push_sync(host: str, port: int, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
    url = f"{build_base_url(host, port)}/v1/sync"
    body = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=body,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        err_body = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"Saier Bridge HTTP {exc.code}: {err_body}") from exc
    except urllib.error.URLError as exc:
        raise ConnectionError(f"Failed to push sync to {url}: {exc}") from exc


def pull_canvas(
    host: str,
    port: int,
    mode: str = "composite",
    timeout: float = 15.0,
) -> bytes:
    query = urllib.parse.urlencode({"mode": mode})
    url = f"{build_base_url(host, port)}/v1/canvas?{query}"
    req = urllib.request.Request(url, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.read()
    except urllib.error.HTTPError as exc:
        err_body = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"Saier Canvas Pull HTTP {exc.code}: {err_body}") from exc
    except urllib.error.URLError as exc:
        raise ConnectionError(f"Failed to pull canvas from {url}: {exc}") from exc
