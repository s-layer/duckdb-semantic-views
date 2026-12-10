#!/usr/bin/env python3
"""
Cut a patch release that only carries a DuckDB bump, for `PatchRelease.yml`.

When DuckDB ships a release the last tag doesn't compile against, the community
registry has no build of the extension for it until we publish one. `main` usually
holds unreleased work by then, so the patch is cut from the last release instead:
the release line's branch (`release/vX.Y.x`, made from the `vX.Y.Z` tag on first
use) gets only the commits that moved the DuckDB pin, and is published as `vX.Y.Z+1`.

Usage (run inside the checkout):
    patch_release.py plan <commit>...
        Print a JSON plan for cherry-picking <commit>... (main commits, oldest first)
        onto the last release: `skip` (a reason, or null), `blocked` (true when the
        skip needs a person: a stale release branch holds untagged commits), `tag` (the
        release the line was cut from), `branch`, `base` (the branch's tip if it exists on
        origin and holds the tag, else the tag), `remote` (the branch's tip on origin, or "",
        for the push's lease), `restarted` (true when a stale branch is restarted
        from the tag), `version` (the patch to cut), `pin` (DuckDB pin of the last commit)
        and `base_pin`. It skips when the commits don't raise the pin above the base's.
    patch_release.py apply <base> <branch> <pin> <commit>...
        Check out <branch> at <base>, cherry-pick <commit>... without their CHANGELOG
        changes (they edit main's [Unreleased] section), add a "Built for DuckDB
        <pin>." bullet, and commit. Exit 1, listing the conflicting files and leaving
        nothing committed, when a commit doesn't apply cleanly.
    patch_release.py backport <version> <release-changelog> <release-description> <pin>
        On main, after the patch is published: copy the `[<version>]` section from
        <release-changelog> under main's [Unreleased] section, with its link, and drop
        the Version Monitor's "DuckDB version pin bumped to `<pin>`." bullet from
        [Unreleased]. Set Cargo.toml and Cargo.lock to <version>, and description.yml's
        `version` and `repo:` block to <release-description>'s, so main records what
        the registry builds and the publish workflow's next run on main counts from
        the patch rather than cutting the same version again.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys

CHANGELOG = "CHANGELOG.md"
PLACEHOLDER = "_No unreleased changes yet._"
TAG = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
PIN = re.compile(r"^v(\d+)\.(\d+)\.(\d+)(-.+)?$")


def git(*args: str, check: bool = True) -> str:
    out = subprocess.run(["git", *args], capture_output=True, text=True)
    if check and out.returncode != 0:
        sys.exit(f"git {' '.join(args)} failed: {out.stderr.strip()}")
    return out.stdout.strip()


def pin_key(pin: str) -> tuple:
    m = PIN.match(pin)
    if not m:
        sys.exit(f"unexpected DuckDB pin {pin!r}")
    # A release is newer than a pre-release of the same version.
    return (*map(int, m.groups()[:3]), m.group(4) is None)


def pin_at(rev: str) -> str:
    return git("show", f"{rev}:.duckdb-version").strip()


def plan(commits: list[str]) -> dict:
    first, last = commits[0], commits[-1]
    tag = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*.[0-9]*.[0-9]*", f"{first}^")
    m = TAG.match(tag)
    if not m:
        sys.exit(f"the last release tag {tag!r} is not vX.Y.Z")
    major, minor = int(m.group(1)), int(m.group(2))
    branch = f"release/v{major}.{minor}.x"
    remote = git("rev-parse", "--verify", "--quiet", f"refs/remotes/origin/{branch}", check=False)
    # Build on the release branch only while it still holds the last release. When
    # main was released on the same line after the branch's last patch (vX.Y.Z+1 cut
    # on main), the branch is stale: building on it would drop that release's
    # changes. Restart the line from the tag instead; every commit the branch held
    # is behind a tag, and the push leases the old tip (`remote`) so it replaces
    # only what plan saw.
    on_branch = bool(remote) and (
        subprocess.run(["git", "merge-base", "--is-ancestor", tag, remote]).returncode == 0
    )
    base = remote if on_branch else tag
    skip = None
    blocked = bool(remote) and not on_branch and not git("tag", "--contains", remote)
    if blocked:
        # The branch holds commits no release carries (a fix pushed straight to it, or
        # an earlier run whose publish was refused). Restarting would discard them.
        skip = (
            f"{branch} doesn't hold {tag} but its tip {remote[:12]} is untagged; "
            "publish or drop its commits, then dispatch this workflow"
        )
    line_tags = [t for t in git("tag", "--list", f"v{major}.{minor}.*").split() if TAG.match(t)]
    patch = max(int(TAG.match(t).group(3)) for t in line_tags) + 1
    pin, base_pin = pin_at(last), pin_at(base)
    if skip is None and pin_key(pin) <= pin_key(base_pin):
        skip = f"{base} is already built for DuckDB {base_pin} (the commits pin {pin})"
    return {
        "skip": skip,
        "blocked": blocked,
        "tag": tag,
        "branch": branch,
        "base": base,
        "remote": remote,
        "restarted": bool(remote) and not on_branch,
        "version": f"{major}.{minor}.{patch}",
        "pin": pin,
        "base_pin": base_pin,
    }


def apply(base: str, branch: str, pin: str, commits: list[str]) -> None:
    git("checkout", "-q", "-B", branch, base)
    for c in commits:
        out = subprocess.run(
            ["git", "cherry-pick", "--no-commit", c], capture_output=True, text=True
        )
        conflicts = [
            f for f in git("diff", "--name-only", "--diff-filter=U").split() if f != CHANGELOG
        ]
        if out.returncode != 0 and (conflicts or CHANGELOG not in out.stdout + out.stderr):
            git("reset", "-q", "--hard", "HEAD")
            git("cherry-pick", "--quit", check=False)
            sys.exit(
                f"{c} does not apply to {base}: "
                + (", ".join(conflicts) if conflicts else out.stderr.strip())
            )
        # main's [Unreleased] edits don't belong on the release line.
        git("checkout", "HEAD", "--", CHANGELOG)
        git("cherry-pick", "--quit", check=False)
    subprocess.run(
        [sys.executable, "scripts/changelog_add_bullet.py", "Changed", f"Built for DuckDB {pin}."],
        check=True,
        capture_output=True,
    )
    git("add", "-A")
    shorts = ", ".join(git("rev-parse", "--short", c) for c in commits)
    git("commit", "-q", "-m", f"Build for DuckDB {pin}\n\nCherry-picked from main: {shorts}.")


def section(lines: list[str], version: str) -> list[str]:
    head = f"## [{version}]"
    start = next((i for i, ln in enumerate(lines) if ln.startswith(head)), None)
    if start is None:
        sys.exit(f"no '{head}' section in the release changelog")
    end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("## [")), len(lines))
    body = lines[start:end]
    while body and not body[-1].strip():
        body.pop()
    return body


def drop_bullet(block: list[str], bullet: str) -> list[str]:
    block = [ln for ln in block if ln.strip() != bullet]
    # Drop ### headings left empty, then restore the placeholder if nothing remains.
    out: list[str] = []
    for i, ln in enumerate(block):
        if ln.startswith("### "):
            nxt = next((x for x in block[i + 1 :] if x.strip()), "")
            if not nxt or nxt.startswith("### "):
                continue
        out.append(ln)
    if not any(ln.strip() for ln in out):
        return ["", PLACEHOLDER, ""]
    # One blank line between blocks, and around the whole.
    tidy: list[str] = []
    for ln in out:
        if not ln.strip() and (not tidy or not tidy[-1].strip()):
            continue
        tidy.append(ln)
    while tidy and not tidy[-1].strip():
        tidy.pop()
    return [""] + tidy + [""]


def backport(version: str, release_changelog: str, release_description: str, pin: str) -> None:
    rel = section(open(release_changelog, encoding="utf-8").read().split("\n"), version)
    lines = open(CHANGELOG, encoding="utf-8").read().split("\n")
    if any(ln.startswith(f"## [{version}]") for ln in lines):
        sys.exit(f"main's CHANGELOG already has a [{version}] section")
    start = next(i for i, ln in enumerate(lines) if ln.strip() == "## [Unreleased]")
    end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("## [")), len(lines))
    unreleased = drop_bullet(lines[start + 1 : end], f"- DuckDB version pin bumped to `{pin}`.")
    lines = lines[: start + 1] + unreleased + rel + [""] + lines[end:]

    ur = next(i for i, ln in enumerate(lines) if ln.startswith("[Unreleased]:"))
    m = re.match(r"\[Unreleased\]:\s*(\S+?)/compare/", lines[ur])
    if not m:
        sys.exit(f"unexpected [Unreleased] link format: {lines[ur]!r}")
    prev = re.sub(r"\.\d+$", lambda d: f".{int(d.group(0)[1:]) - 1}", version)
    lines.insert(ur + 1, f"[{version}]: {m.group(1)}/compare/v{prev}...v{version}")
    open(CHANGELOG, "w", encoding="utf-8").write("\n".join(lines))

    def sub(path: str, pattern: str, repl: str, flags: int = 0, count: int = 1) -> None:
        text = open(path, encoding="utf-8").read()
        new, n = re.subn(pattern, repl, text, count=count, flags=flags)
        if n == 0:
            sys.exit(f"{path}: no match for {pattern!r}")
        open(path, "w", encoding="utf-8").write(new)

    sub("Cargo.toml", r'^version = "[^"]*"', f'version = "{version}"', re.M)
    sub("Cargo.lock", r'(name = "semantic_views"\nversion = )"[^"]*"', rf'\1"{version}"')
    sub("description.yml", r"^  version: .*$", f"  version: {version}", re.M)
    # The repo: block, down to the next top-level key, as the release published it.
    block = re.compile(r"^repo:\n(?:[ \t]+.*\n|\n)*?(?=^\S)", re.M)
    rel_desc = open(release_description, encoding="utf-8").read()
    m = block.search(rel_desc)
    if not m:
        sys.exit(f"{release_description}: no repo: block")
    sub("description.yml", block.pattern, m.group(0).replace("\\", "\\\\"), re.M)


def main(argv: list[str]) -> None:
    if len(argv) >= 2 and argv[0] == "plan":
        print(json.dumps(plan(argv[1:])))
    elif len(argv) >= 5 and argv[0] == "apply":
        apply(argv[1], argv[2], argv[3], argv[4:])
    elif len(argv) == 5 and argv[0] == "backport":
        backport(*argv[1:])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
