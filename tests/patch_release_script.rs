//! Guards for `scripts/patch_release.py`, which `PatchRelease.yml` runs when a
//! DuckDB bump lands on `main`: it cuts a patch of the last release carrying only
//! the bump, so the community registry gets a build for the new DuckDB without
//! shipping `main`'s unreleased work.
//!
//! Nothing else exercises it: it runs only in that workflow, and what it commits
//! is tagged and published without a person reading it first. The failure modes
//! that matter are publishing `main`'s unreleased changes in a patch, reusing a
//! version that is already tagged, and leaving `main` counting from the old
//! version so its next publish cuts the same patch again. The tests build a
//! throwaway git repo shaped like this one: a tagged release, a feature commit
//! after it, and a Version Monitor bump commit.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A fresh scratch directory, removed first so a crashed previous run cannot
/// leak state into this one.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sv-patch-release-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn script(dir: &Path, args: &[&str]) -> Output {
    Command::new("python3")
        .arg(repo_root().join("scripts/patch_release.py"))
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("run python3 (is it on PATH?)")
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

const LINKS: &str =
    "[Unreleased]: https://github.com/s-layer/duckdb-semantic-views/compare/v0.20.0...HEAD\n\
[0.20.0]: https://github.com/s-layer/duckdb-semantic-views/compare/v0.19.0...v0.20.0\n";

const MONITOR_BULLET: &str = "- DuckDB version pin bumped to `v2.0.1`.";

const DESCRIPTION: &str = "extension:\n  name: semantic_views\n  version: 0.20.0\n\n\
repo:\n  github: s-layer/duckdb-semantic-views\n  ref: 1111111111111111111111111111111111111111\n  \
variegata: 71ea4f11e76c6ad2542bbc77c8669ac491ebc2a4\n\ndocs:\n  hello_world: |\n    SELECT 1;\n";

/// A repo shaped like this one. Returns (feature commit, bump commit).
///
/// - `v0.20.0`: pin v2.0.0, `src.txt` "base", `shim.txt` "old api".
/// - feature: `src.txt` "feature", an [Unreleased] Added bullet.
/// - bump (the Version Monitor's): pin v2.0.1, `shim.txt` "new api", its
///   [Unreleased] bullet. With `bump_touches_src`, it also rewrites the line
///   the feature changed, so it can't apply without the feature.
fn fixture(dir: &Path, bump_touches_src: bool) -> (String, String) {
    git(dir, &["init", "-q", "-b", "main"]);
    write(dir, ".duckdb-version", "v2.0.0\n");
    write(dir, "src.txt", "base\n");
    write(dir, "shim.txt", "old api\n");
    write(dir, "Cargo.toml", "[package]\nname = \"semantic_views\"\nversion = \"0.20.0\"\n\n[dependencies]\nfoo = { version = \"1\" }\n");
    write(dir, "Cargo.lock", "[[package]]\nname = \"foo\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"semantic_views\"\nversion = \"0.20.0\"\n");
    write(dir, "description.yml", DESCRIPTION);
    write(
        dir,
        "CHANGELOG.md",
        &format!(
            "# Changelog\n\n## [Unreleased]\n\n_No unreleased changes yet._\n\n## [0.20.0] - 2026-11-18\n\n### Added\n\n- Old entry.\n\n{LINKS}"
        ),
    );
    write(
        dir,
        "scripts/changelog_add_bullet.py",
        &std::fs::read_to_string(repo_root().join("scripts/changelog_add_bullet.py")).unwrap(),
    );
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "chore: release v0.20.0"]);
    git(dir, &["tag", "v0.20.0"]);

    write(dir, "src.txt", "feature\n");
    write(
        dir,
        "CHANGELOG.md",
        &format!(
            "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- A new feature.\n\n## [0.20.0] - 2026-11-18\n\n### Added\n\n- Old entry.\n\n{LINKS}"
        ),
    );
    git(dir, &["commit", "-q", "-am", "feature"]);
    let feature = git(dir, &["rev-parse", "HEAD"]);

    write(dir, ".duckdb-version", "v2.0.1\n");
    write(dir, "shim.txt", "new api\n");
    if bump_touches_src {
        write(dir, "src.txt", "feature, new api\n");
    }
    write(
        dir,
        "CHANGELOG.md",
        &format!(
            "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- A new feature.\n\n### Changed\n\n{MONITOR_BULLET}\n\n## [0.20.0] - 2026-11-18\n\n### Added\n\n- Old entry.\n\n{LINKS}"
        ),
    );
    git(
        dir,
        &["commit", "-q", "-am", "chore: bump DuckDB to v2.0.1"],
    );
    let bump = git(dir, &["rev-parse", "HEAD"]);
    (feature, bump)
}

fn plan(dir: &Path, commits: &[&str]) -> serde_json::Value {
    let mut args = vec!["plan"];
    args.extend(commits);
    let out = script(dir, &args);
    assert!(
        out.status.success(),
        "plan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("plan prints JSON")
}

#[test]
fn plan_cuts_the_next_patch_of_the_last_release_from_its_tag() {
    let dir = scratch("plan");
    let (_, bump) = fixture(&dir, false);
    let p = plan(&dir, &[&bump]);
    assert_eq!(p["skip"], serde_json::Value::Null);
    assert_eq!(p["tag"], "v0.20.0");
    assert_eq!(p["branch"], "release/v0.20.x");
    assert_eq!(p["base"], "v0.20.0");
    assert_eq!(p["remote"], "");
    assert_eq!(p["restarted"], false);
    assert_eq!(p["version"], "0.20.1");
    assert_eq!(p["pin"], "v2.0.1");
    assert_eq!(p["base_pin"], "v2.0.0");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_never_reuses_a_patch_already_tagged_on_the_line() {
    let dir = scratch("plan-next");
    let (_, bump) = fixture(&dir, false);
    // An earlier patch exists on the release branch, not on main.
    git(
        &dir,
        &["checkout", "-q", "-b", "release/v0.20.x", "v0.20.0"],
    );
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "0.20.1"]);
    git(&dir, &["tag", "v0.20.1"]);
    let tip = git(&dir, &["rev-parse", "HEAD"]);
    git(
        &dir,
        &["update-ref", "refs/remotes/origin/release/v0.20.x", &tip],
    );
    git(&dir, &["checkout", "-q", "main"]);
    let p = plan(&dir, &[&bump]);
    assert_eq!(p["version"], "0.20.2");
    assert_eq!(p["base"], tip, "builds on the release branch, not the tag");
    assert_eq!(p["remote"], tip);
    assert_eq!(p["restarted"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_restarts_a_release_branch_that_main_released_past() {
    let dir = scratch("plan-stale");
    let (feature, bump) = fixture(&dir, false);
    // v0.20.1 was a patch on the release branch; then main itself was released
    // as v0.20.2 (the feature), so the branch no longer holds the last release.
    git(
        &dir,
        &["checkout", "-q", "-b", "release/v0.20.x", "v0.20.0"],
    );
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "0.20.1"]);
    git(&dir, &["tag", "v0.20.1"]);
    let tip = git(&dir, &["rev-parse", "HEAD"]);
    git(
        &dir,
        &["update-ref", "refs/remotes/origin/release/v0.20.x", &tip],
    );
    git(&dir, &["checkout", "-q", "main"]);
    git(&dir, &["tag", "v0.20.2", &feature]);
    let p = plan(&dir, &[&bump]);
    assert_eq!(p["tag"], "v0.20.2");
    assert_eq!(
        p["base"], "v0.20.2",
        "building on the stale branch would drop v0.20.2's changes"
    );
    assert_eq!(p["version"], "0.20.3");
    assert_eq!(p["remote"], tip, "the push leases the tip it replaces");
    assert_eq!(p["restarted"], true);
    assert_eq!(p["blocked"], false, "v0.20.1 carries the old tip");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_refuses_to_restart_a_branch_with_unreleased_commits() {
    let dir = scratch("plan-stale-untagged");
    let (feature, bump) = fixture(&dir, false);
    // The release branch has a commit no tag carries (say, a run whose publish was
    // refused), and main was then released as v0.20.2.
    git(
        &dir,
        &["checkout", "-q", "-b", "release/v0.20.x", "v0.20.0"],
    );
    git(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "unpublished fix"],
    );
    let tip = git(&dir, &["rev-parse", "HEAD"]);
    git(
        &dir,
        &["update-ref", "refs/remotes/origin/release/v0.20.x", &tip],
    );
    git(&dir, &["checkout", "-q", "main"]);
    git(&dir, &["tag", "v0.20.2", &feature]);
    let p = plan(&dir, &[&bump]);
    assert!(
        p["skip"].as_str().is_some_and(|s| s.contains("untagged")),
        "restarting would discard {tip}: {p}"
    );
    assert_eq!(p["blocked"], true, "a person has to sort the branch out");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_skips_when_the_base_already_has_the_pin() {
    let dir = scratch("plan-skip");
    let (feature, _) = fixture(&dir, false);
    // The feature commit doesn't move the pin above the tag's.
    let p = plan(&dir, &[&feature]);
    assert!(p["skip"]
        .as_str()
        .unwrap()
        .contains("already built for DuckDB v2.0.0"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn apply_carries_the_bump_and_nothing_else_from_main() {
    let dir = scratch("apply");
    let (_, bump) = fixture(&dir, false);
    let out = script(
        &dir,
        &["apply", "v0.20.0", "release/v0.20.x", "v2.0.1", &bump],
    );
    assert!(
        out.status.success(),
        "apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "release/v0.20.x"
    );
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD^"]),
        git(&dir, &["rev-parse", "v0.20.0"])
    );
    assert_eq!(read(&dir, ".duckdb-version"), "v2.0.1\n");
    assert_eq!(read(&dir, "shim.txt"), "new api\n");
    assert_eq!(
        read(&dir, "src.txt"),
        "base\n",
        "main's feature leaked into the patch"
    );
    let changelog = read(&dir, "CHANGELOG.md");
    let unreleased = changelog.split("## [0.20.0]").next().unwrap();
    assert!(
        unreleased.contains("### Changed\n\n- Built for DuckDB v2.0.1.\n"),
        "{unreleased}"
    );
    assert!(!unreleased.contains("A new feature"), "{unreleased}");
    assert!(!unreleased.contains("version pin bumped"), "{unreleased}");
    assert!(
        !unreleased.contains("_No unreleased changes yet._"),
        "{unreleased}"
    );
    assert_eq!(
        git(&dir, &["status", "--porcelain"]),
        "",
        "left uncommitted changes"
    );
    let short = git(&dir, &["rev-parse", "--short", &bump]);
    assert!(git(&dir, &["log", "-1", "--format=%B"]).contains(&short));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn apply_refuses_a_bump_that_needs_mains_other_changes() {
    let dir = scratch("apply-conflict");
    let (_, bump) = fixture(&dir, true);
    let out = script(
        &dir,
        &["apply", "v0.20.0", "release/v0.20.x", "v2.0.1", &bump],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("src.txt"), "{err}");
    assert!(
        !err.contains("CHANGELOG"),
        "named main's changelog as the conflict: {err}"
    );
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        git(&dir, &["rev-parse", "v0.20.0"])
    );
    assert_eq!(
        git(&dir, &["status", "--porcelain"]),
        "",
        "left a half-applied tree"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A release branch as `PatchRelease.yml` leaves it after publishing 0.20.1, and
/// main checked out. Returns the release commit's description.yml path.
fn published(dir: &Path) -> PathBuf {
    let (_, bump) = fixture(dir, false);
    let out = script(
        dir,
        &["apply", "v0.20.0", "release/v0.20.x", "v2.0.1", &bump],
    );
    assert!(out.status.success());
    // What PublishExtension's roll and description.yml sync do on the branch.
    let changelog = read(dir, "CHANGELOG.md").replace(
        "## [Unreleased]\n\n### Changed",
        "## [Unreleased]\n\n_No unreleased changes yet._\n\n## [0.20.1] - 2026-12-07\n\n### Changed",
    );
    write(dir, "CHANGELOG.md", &changelog);
    write(
        dir,
        "description.yml",
        &DESCRIPTION
            .replace("version: 0.20.0", "version: 0.20.1")
            .replace(
                "1111111111111111111111111111111111111111",
                "2222222222222222222222222222222222222222",
            ),
    );
    git(dir, &["commit", "-q", "-am", "chore: release v0.20.1"]);
    let rel = dir.join("release");
    std::fs::create_dir_all(&rel).unwrap();
    std::fs::copy(dir.join("CHANGELOG.md"), rel.join("CHANGELOG.md")).unwrap();
    std::fs::copy(dir.join("description.yml"), rel.join("description.yml")).unwrap();
    git(dir, &["checkout", "-q", "main"]);
    rel
}

#[test]
fn backport_records_the_patch_on_main_and_keeps_mains_unreleased_work() {
    let dir = scratch("backport");
    let rel = published(&dir);
    let out = script(
        &dir,
        &[
            "backport",
            "0.20.1",
            rel.join("CHANGELOG.md").to_str().unwrap(),
            rel.join("description.yml").to_str().unwrap(),
            "v2.0.1",
        ],
    );
    assert!(
        out.status.success(),
        "backport failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let changelog = read(&dir, "CHANGELOG.md");
    let expected_top = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- A new feature.\n\n\
## [0.20.1] - 2026-12-07\n\n### Changed\n\n- Built for DuckDB v2.0.1.\n\n## [0.20.0] - 2026-11-18\n";
    assert!(changelog.starts_with(expected_top), "{changelog}");
    assert!(!changelog.contains("version pin bumped"), "{changelog}");
    assert!(changelog.contains(
        "[Unreleased]: https://github.com/s-layer/duckdb-semantic-views/compare/v0.20.0...HEAD\n\
[0.20.1]: https://github.com/s-layer/duckdb-semantic-views/compare/v0.20.0...v0.20.1\n\
[0.20.0]: "
    ), "{changelog}");
    assert!(read(&dir, "Cargo.toml")
        .contains("version = \"0.20.1\"\n\n[dependencies]\nfoo = { version = \"1\" }"));
    assert!(read(&dir, "Cargo.lock").contains("name = \"foo\"\nversion = \"1.0.0\""));
    assert!(read(&dir, "Cargo.lock").contains("name = \"semantic_views\"\nversion = \"0.20.1\""));
    let desc = read(&dir, "description.yml");
    assert!(desc.contains("  version: 0.20.1\n"), "{desc}");
    assert!(
        desc.contains("  ref: 2222222222222222222222222222222222222222\n  variegata: 71ea4f1"),
        "{desc}"
    );
    assert!(
        desc.contains("docs:\n  hello_world: |\n    SELECT 1;\n"),
        "{desc}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backport_leaves_the_placeholder_when_the_bump_was_mains_only_change() {
    let dir = scratch("backport-empty");
    let rel = published(&dir);
    // main's [Unreleased] holds only the monitor's bullet.
    write(
        &dir,
        "CHANGELOG.md",
        &format!(
            "# Changelog\n\n## [Unreleased]\n\n### Changed\n\n{MONITOR_BULLET}\n\n## [0.20.0] - 2026-11-18\n\n### Added\n\n- Old entry.\n\n{LINKS}"
        ),
    );
    let out = script(
        &dir,
        &[
            "backport",
            "0.20.1",
            rel.join("CHANGELOG.md").to_str().unwrap(),
            rel.join("description.yml").to_str().unwrap(),
            "v2.0.1",
        ],
    );
    assert!(
        out.status.success(),
        "backport failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let changelog = read(&dir, "CHANGELOG.md");
    assert!(
        changelog.starts_with(
            "# Changelog\n\n## [Unreleased]\n\n_No unreleased changes yet._\n\n## [0.20.1] - 2026-12-07\n"
        ),
        "{changelog}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backport_refuses_a_version_main_already_records() {
    let dir = scratch("backport-twice");
    let rel = published(&dir);
    let (cl, desc) = (rel.join("CHANGELOG.md"), rel.join("description.yml"));
    let args = [
        "backport",
        "0.20.1",
        cl.to_str().unwrap(),
        desc.to_str().unwrap(),
        "v2.0.1",
    ];
    assert!(script(&dir, &args).status.success());
    let before = read(&dir, "CHANGELOG.md");
    let out = script(&dir, &args);
    assert!(!out.status.success());
    assert_eq!(read(&dir, "CHANGELOG.md"), before);
    let _ = std::fs::remove_dir_all(&dir);
}
