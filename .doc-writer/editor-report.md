# Editor Report

**Generated:** 2026-12-06
**Scope:** v0.21.0 docs pass: pages that show `SHOW SEMANTIC *` or `DESCRIBE SEMANTIC VIEW` output (changed by #380), and CHANGELOG.md
**Files reviewed:** 38 docs pages that run `SHOW SEMANTIC` or `DESCRIBE SEMANTIC`, README.md, CHANGELOG.md
**Changes made:** 2
  - BLOCKING: 1
  - SUGGESTION: 1
  - NITPICK: 0

## Summary

v0.21.0 is a fix release: tables named by alias in `SHOW` / `DESCRIBE` (#380), quoted dotted member names (#384), DuckDB 2.0.1 (#385) and non-ASCII dollar-quote tags (#389). #380 updated the reference pages it changed. One how-to page still showed `DESCRIBE` naming the physical tables of a relationship, and the CHANGELOG's DuckDB line said only that the pin moved. #381 (window inner-query name check) needs no entry: `CREATE` cannot store the names it guards against, only the internal expand API can. No INTERNAL NOTES blocks were present.

Accuracy method: every page that runs `SHOW SEMANTIC` or `DESCRIBE SEMANTIC` had its SQL blocks run in order with the DuckDB 2.0.1 Python package against a debug build of main (`bd9bccc`), and each result table that follows such a statement compared cell by cell. Pages whose blocks do not create their own tables (the reference pages, materializations, metadata annotations) were checked by reading their output against their `TABLES` aliases. The examples run in CI (`just test-examples`) and are green on main.

---

## BLOCKING

| File | Section | Description | Fix |
|------|---------|-------------|-----|
| how-to/asof-and-range-relationships.rst | Inspect the Relationship | `DESCRIBE` output showed `TABLE signups` and `REF_TABLE campaigns`; since #380 these name the aliases, `s` and `c`. | Rows replaced with the build's output. |

## SUGGESTION

| File | Section | Description | Fix |
|------|---------|-------------|-----|
| CHANGELOG.md | Unreleased, Changed | "DuckDB version pin bumped to `v2.0.1`" didn't say why a user would care: the registry had no build for 2.0.1. | States that the release is built for 2.0.1 and that installing on 2.0.1 failed before. |
