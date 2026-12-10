#!/usr/bin/env python3
"""
Check that the community-extensions registry serves semantic_views for a DuckDB release.

The registry builds every extension for its default DuckDB from the commit in
description.yml's `repo.ref`. When DuckDB ships a release that commit doesn't compile
against, the registry quietly has no build for it: v0.20.0 didn't compile against
DuckDB 2.0.1, so `INSTALL semantic_views FROM community` failed on 2.0.1 for days and
nothing here noticed. `RegistryWatch.yml` runs this daily for the latest DuckDB release
and opens an issue when a platform's build is still missing after a grace period.

Usage:
    registry_watch.py platforms <description.yml>
        Print the platforms the registry should serve us, one per line: the platforms
        it builds, minus description.yml's `excluded_platforms`.
    registry_watch.py check <duckdb-version> <description.yml> <published> <now>
                            <grace-days> [<base-url>]
        Probe `<base-url>/<duckdb-version>/<platform>/semantic_views.duckdb_extension.gz`
        for each platform and print a JSON object: `status` is `ok` (every platform
        served), `waiting` (some missing, but the release is younger than <grace-days>)
        or `missing` (some still missing after that), with the `missing` and `present`
        platform lists. <published> and <now> are ISO 8601 times. Exit 2, with the
        reason on stderr, when a probe fails for any reason other than "not found", so
        a network fault fails the run rather than filing a false issue.
"""

from __future__ import annotations

import json
import re
import sys
import urllib.error
import urllib.request
from datetime import datetime, timedelta

DEFAULT_BASE = "https://community-extensions.duckdb.org"

# The platforms the registry builds for a DuckDB 2.0 release (its build.yml matrix).
# description.yml's `excluded_platforms` takes ours out of this list.
REGISTRY_PLATFORMS = (
    "linux_amd64",
    "linux_arm64",
    "linux_amd64_musl",
    "linux_arm64_musl",
    "osx_amd64",
    "osx_arm64",
    "windows_amd64",
    "windows_arm64",
    "windows_amd64_mingw",
    "windows_amd64_rtools",
    "wasm_mvp",
    "wasm_eh",
    "wasm_threads",
)

EXCLUDED = re.compile(r"^\s*excluded_platforms:\s*['\"]?([^'\"\n]*)['\"]?\s*$", re.M)


def platforms(description: str) -> list[str]:
    m = EXCLUDED.search(description)
    excluded = {p.strip() for p in m.group(1).split(";") if p.strip()} if m else set()
    return [p for p in REGISTRY_PLATFORMS if p not in excluded]


def served(url: str) -> bool:
    """True when `url` is served, False when it is not found; raise on anything else."""
    req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "registry-watch"})
    try:
        with urllib.request.urlopen(req, timeout=30):
            return True
    except urllib.error.HTTPError as e:
        if e.code in (403, 404):  # S3 answers 403 for a missing key without list access
            return False
        raise
    except urllib.error.URLError as e:
        # A file:// base (the tests) reports a missing file this way.
        if url.startswith("file:") and isinstance(e.reason, (FileNotFoundError, OSError)):
            return False
        raise


def parse_time(s: str) -> datetime:
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def check(
    version: str,
    description: str,
    published: str,
    now: str,
    grace_days: str,
    base: str = DEFAULT_BASE,
) -> dict:
    if not re.fullmatch(r"v\d+\.\d+\.\d+", version):
        sys.exit(f"unexpected DuckDB version {version!r} (want vX.Y.Z)")
    present, missing = [], []
    for p in platforms(description):
        url = f"{base.rstrip('/')}/{version}/{p}/semantic_views.duckdb_extension.gz"
        try:
            ok = served(url)
        except Exception as e:  # noqa: BLE001 - any other failure stops the run
            print(f"probe of {url} failed: {e}", file=sys.stderr)
            sys.exit(2)
        (present if ok else missing).append(p)
    if not missing:
        status = "ok"
    elif parse_time(now) - parse_time(published) < timedelta(days=float(grace_days)):
        status = "waiting"
    else:
        status = "missing"
    return {"version": version, "status": status, "missing": missing, "present": present}


def main(argv: list[str]) -> None:
    if len(argv) == 2 and argv[0] == "platforms":
        print("\n".join(platforms(open(argv[1], encoding="utf-8").read())))
    elif argv and argv[0] == "check" and len(argv) in (6, 7):
        version, desc_path, published, now, grace = argv[1:6]
        base = argv[6] if len(argv) == 7 else DEFAULT_BASE
        desc = open(desc_path, encoding="utf-8").read()
        print(json.dumps(check(version, desc, published, now, grace, base)))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
