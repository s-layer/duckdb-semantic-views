# Editor Report

**Generated:** 2026-12-08
**Scope:** v0.22.0 docs pass: the Ossie, YAML and Snowflake-comparison pages, the dimension-references how-to, the new shared-names how-to, README.md and CHANGELOG.md
**Files reviewed:** 11 docs pages, README.md, CHANGELOG.md
**Changes made:** 6
  - BLOCKING: 2
  - SUGGESTION: 4
  - NITPICK: 0

## Summary

v0.22.0 adds Apache Ossie export and import (#397, #398), member names shared by two tables (#400) and member expressions that read dimensions by name (#401). The reference pages landed with the PRs; the gaps were in how-tos, navigation and the pages that describe the YAML formats. No INTERNAL NOTES blocks were present.

Accuracy method: every SQL block on the new page and the new section was run in order with the DuckDB 2.0.1 Python package against a debug build of the #402 branch, and each result table and error text was taken from that run. The `versionchanged` claim (a dimension named after its column used to read the column) was run against the v0.21.0 registry build. The new example runs in CI (`just test-examples`) and passes against the same build. `sphinx-build -W` is clean.

---

## BLOCKING

| File | Section | Description | Fix |
|------|---------|-------------|-----|
| explanation/snowflake-comparison.rst | Note; A Note on Snowflake's YAML Spec | Named Snowflake's YAML interface `CREATE SEMANTIC VIEW FROM YAML` (it is the `SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML` procedure, with `SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW` for export) and said `custom_instructions` and `sample_values` have no DDL equivalent (they do: `AI_SQL_GENERATION`, `SAMPLE_VALUES`). | Procedures named; DDL forms named. |
| how-to/ossie-export.rst; reference/read-ossie-yaml-from-semantic-view.rst | What other tools keep; warning | Release review F4: a metric reading another table's dimension lands on that table for a reader ignoring the extension, and 0.1.1 writes two model metrics of one name for shared metric names. | Both cases listed. |

## SUGGESTION

| File | Section | Description | Fix |
|------|---------|-------------|-----|
| how-to/yaml-definitions.rst; reference/yaml-format.rst | Intro | Didn't say the YAML is this extension's own format, so readers expected Snowflake YAML to load. | Note added, pointing to Ossie for moving models. |
| how-to/dimension-references.rst | New section | Facts and metrics reading another table's dimension (#401) had no how-to, and the changed meaning of an own-table dimension name had no note. | Section and `versionchanged` note added. |
| how-to/shared-member-names.rst (new) | Whole page | #400 had reference coverage only. | New how-to, linked from the how-to index, navbar and home page. |
| README.md; docs/index.rst; docs/conf.py | Feature list, intro, navbar | No Ossie, no shared names; Ossie how-tos missing from the navbar. | Entries added. |

## Navigation (requested in review)

The how-to section had grown to 24 flat entries in the navbar menu. They are now in five groups, each with its own page (`tables-and-relationships`, `defining-members`, `advanced-metrics`, `querying`, `managing-views`); the navbar lists the groups and the sidebar nests the articles under them. Article files and URLs are unchanged, so existing links still work.
