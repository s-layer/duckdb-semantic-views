//! Guards for `scripts/registry_watch.py`, which `RegistryWatch.yml` runs daily
//! to check that the community-extensions registry serves the extension for the
//! latest DuckDB release, and opens an issue when it doesn't.
//!
//! Nothing else exercises it: it runs only in that workflow, against the live
//! registry. v0.20.0 didn't compile against DuckDB 2.0.1, so the registry had no
//! build for 2.0.1 for over a week, and nothing noticed. A watch that reports
//! `ok` wrongly is that silence again; one that reports `missing` wrongly files a
//! false issue every day. The tests probe a `file://` tree laid out like the
//! registry's URLs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A fresh scratch directory, removed first so a crashed previous run cannot
/// leak state into this one.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sv-registry-watch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new("python3")
        .arg(repo_root().join("scripts/registry_watch.py"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run python3 (is it on PATH?)")
}

const DESCRIPTION: &str = "extension:\n  name: semantic_views\n  version: 0.20.0\n  \
    excluded_platforms: \"wasm_mvp;wasm_eh;wasm_threads;windows_amd64_rtools;windows_amd64_mingw;\
linux_amd64_musl;linux_arm64_musl;windows_arm64\"\n  maintainers:\n    - anentropic\n\nrepo:\n  \
    github: s-layer/duckdb-semantic-views\n  ref: abc\n";

/// The platforms `DESCRIPTION` leaves the registry to build.
const OURS: [&str; 5] = [
    "linux_amd64",
    "linux_arm64",
    "osx_amd64",
    "osx_arm64",
    "windows_amd64",
];

/// A registry tree under `dir/registry` serving `served` for `version`, and the
/// description.yml beside it. Returns the base URL.
fn registry(dir: &Path, version: &str, served: &[&str]) -> String {
    for p in served {
        let d = dir.join("registry").join(version).join(p);
        std::fs::create_dir_all(&d).expect("mkdir platform");
        std::fs::write(d.join("semantic_views.duckdb_extension.gz"), b"x").expect("write build");
    }
    std::fs::create_dir_all(dir.join("registry")).expect("mkdir registry");
    std::fs::write(dir.join("description.yml"), DESCRIPTION).expect("write description.yml");
    format!("file://{}", dir.join("registry").display())
}

/// `check` with the release published at `published` and now at `now`, grace 3 days.
fn check(dir: &Path, base: &str, published: &str, now: &str) -> serde_json::Value {
    let out = run(
        dir,
        &[
            "check",
            "v2.0.1",
            "description.yml",
            published,
            now,
            "3",
            base,
        ],
    );
    assert!(
        out.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("check prints JSON")
}

fn names(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .expect("a list")
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn platforms_are_the_registrys_minus_the_excluded_ones() {
    let dir = scratch("platforms");
    std::fs::write(dir.join("description.yml"), DESCRIPTION).unwrap();
    let out = run(&dir, &["platforms", "description.yml"]);
    assert!(out.status.success());
    let got: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, OURS);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_platform_served_is_ok() {
    let dir = scratch("ok");
    let base = registry(&dir, "v2.0.1", &OURS);
    let v = check(&dir, &base, "2026-11-26T10:00:00Z", "2026-12-06T10:00:00Z");
    assert_eq!(v["status"], "ok");
    assert!(names(&v["missing"]).is_empty());
    assert_eq!(names(&v["present"]), OURS);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_build_served_for_another_duckdb_does_not_count() {
    // The v2.0.1 gap: every build was there for v2.0.0, none for v2.0.1.
    let dir = scratch("other-version");
    let base = registry(&dir, "v2.0.0", &OURS);
    let v = check(&dir, &base, "2026-11-26T10:00:00Z", "2026-12-06T10:00:00Z");
    assert_eq!(v["status"], "missing");
    assert_eq!(names(&v["missing"]), OURS);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_missing_platform_is_named_after_the_grace_period() {
    let dir = scratch("one-missing");
    let base = registry(
        &dir,
        "v2.0.1",
        &["linux_amd64", "linux_arm64", "osx_arm64", "windows_amd64"],
    );
    let v = check(&dir, &base, "2026-11-26T10:00:00Z", "2026-12-06T10:00:00Z");
    assert_eq!(v["status"], "missing");
    assert_eq!(names(&v["missing"]), ["osx_amd64"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_build_within_the_grace_period_is_waiting() {
    let dir = scratch("waiting");
    let base = registry(&dir, "v2.0.1", &["linux_amd64"]);
    // 2 days 23 hours after the release: still inside 3 days.
    let v = check(&dir, &base, "2026-12-01T10:00:00Z", "2026-12-04T09:00:00Z");
    assert_eq!(v["status"], "waiting");
    assert_eq!(names(&v["missing"]).len(), 4);
    // Exactly 3 days after: the grace period is over.
    let v = check(&dir, &base, "2026-12-01T10:00:00Z", "2026-12-04T10:00:00Z");
    assert_eq!(v["status"], "missing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_excluded_platform_is_never_reported_missing() {
    let dir = scratch("excluded");
    let base = registry(&dir, "v2.0.1", &OURS);
    let v = check(&dir, &base, "2026-11-26T10:00:00Z", "2026-12-06T10:00:00Z");
    let all: Vec<String> = names(&v["missing"])
        .into_iter()
        .chain(names(&v["present"]))
        .collect();
    for excluded in ["windows_arm64", "wasm_eh", "linux_amd64_musl"] {
        assert!(!all.iter().any(|p| p == excluded), "{excluded} was probed");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_probe_that_fails_for_another_reason_stops_the_run() {
    // A refused connection must not read as "no build" and file an issue.
    let dir = scratch("unreachable");
    std::fs::write(dir.join("description.yml"), DESCRIPTION).unwrap();
    let out = run(
        &dir,
        &[
            "check",
            "v2.0.1",
            "description.yml",
            "2026-11-26T10:00:00Z",
            "2026-12-06T10:00:00Z",
            "3",
            "http://127.0.0.1:9",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        out.stdout.is_empty(),
        "printed a verdict: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("probe of"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_version_that_is_not_a_release_tag_is_refused() {
    let dir = scratch("bad-version");
    let base = registry(&dir, "v2.0.1", &OURS);
    let out = run(
        &dir,
        &[
            "check",
            "2.0.1",
            "description.yml",
            "2026-11-26T10:00:00Z",
            "2026-12-06T10:00:00Z",
            "3",
            &base,
        ],
    );
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
