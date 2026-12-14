"""Check published Windows files without executing or extracting downloaded code."""

import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import zipfile

REPO = "YunYouJun/saier"
PACKAGES = {
    "windows-studio": (
        "Saier-Studio-windows-x86_64-setup.exe",
        "Saier-Studio-windows-x86_64.zip",
    ),
    "headless-cli-windows-x86_64": ("saier-studio-cli-windows-x86_64.zip",),
}


def api(path):
    return subprocess.check_output(["gh", "api", f"repos/{REPO}/{path}"])


def digest(data):
    return hashlib.sha256(data).hexdigest()


def verify(run_id):
    if not re.fullmatch(r"[0-9]+", run_id):
        raise ValueError("Expected a numeric release run ID")
    run = json.loads(api(f"actions/runs/{run_id}"))
    tag = run["head_branch"]
    if not (
        run["event"] == "push"
        and run["path"] == ".github/workflows/studio-release.yml"
        and run["conclusion"] == "success"
        and run["head_repository"]["full_name"] == REPO
        and re.fullmatch(r"studio-v[0-9]+\.[0-9]+\.[0-9]+", tag)
    ):
        raise ValueError("Expected a successful, stable Studio Release tag run")
    commit = json.loads(api(f"commits/refs/tags/{tag}"))["sha"]
    release = json.loads(api(f"releases/tags/{tag}"))
    if commit != run["head_sha"] or release["draft"] or release["prerelease"]:
        raise ValueError("Release or tag does not match the original build")

    assets = {item["name"]: item for item in release["assets"]}
    items = json.loads(api(f"actions/runs/{run_id}/artifacts"))["artifacts"]
    cdn = f"https://dl.yunle.fun/saier/{tag}"
    checksums = []
    sources = {}
    for group, names in PACKAGES.items():
        artifact, = [a for a in items if a["name"] == group and not a["expired"]]
        archive = api(f"actions/artifacts/{artifact['id']}/zip")
        if f"sha256:{digest(archive)}" != artifact["digest"]:
            raise ValueError(f"Workflow artifact digest mismatch for {group}")
        sources[group] = {"id": artifact["id"], "digest": artifact["digest"]}
        with zipfile.ZipFile(io.BytesIO(archive)) as bundle:
            if sorted(bundle.namelist()) != sorted(names):
                raise ValueError(f"Unexpected contents in {group}")
            for name in names:
                expected = digest(bundle.read(name))
                if assets[name]["digest"] != f"sha256:{expected}":
                    raise ValueError(f"GitHub release mismatch for {name}")
                public = subprocess.check_output([
                    "curl", "--fail", "--silent", "--show-error", "--max-time", "60",
                    "--retry", "2", f"{cdn}/{name}",
                ])
                if digest(public) != expected:
                    raise ValueError(f"CDN mismatch for {name}")
                checksums.append(f"{expected}  {name}\n")
                print(f"Verified {name}  {expected}")

    return "".join(checksums), {
        "release": release["html_url"],
        "sourceCommit": commit,
        "buildRun": run["html_url"],
        "artifacts": sources,
        "distribution": cdn,
    }


if __name__ == "__main__":
    sums, evidence = verify(os.environ["RELEASE_RUN_ID"])
    Path("verified.sha256").write_text(sums, encoding="utf-8")
    Path("verification.json").write_text(json.dumps(evidence), encoding="utf-8")
