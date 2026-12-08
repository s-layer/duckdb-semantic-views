# Page Inventory -- v0.22.0 (Apache Ossie export and import, shared member names, member expressions that read dimensions)

**Generated:** 2026-12-08
**Mode:** Update: one new page, one new section, a content refresh
**Trigger:** `git log v0.21.0..origin/main`: #395 (workflows), #397 (Ossie export), #398 (Ossie import), #400 (member names on two tables), #401 (member expressions read dimensions), plus the release fixes in #402. Source of truth: CHANGELOG `[Unreleased]` and a debug build of the #402 branch (DuckDB 2.0.1).

Approval: the inventory was not put to the project author (no interactive session); every entry below was taken as approved, and the "no changes needed" entries as deselected.

Every SQL block on a new or changed page was run against the build with the DuckDB 2.0.1 Python package (scratch scripts outside the repo); output tables and error texts are the real outputs. The old-behaviour claim in the dimension-references `versionchanged` note was run against the v0.21.0 registry build.

## New Pages and Sections

| # | Type | Title | Key Sections | File Path |
|---|------|-------|--------------|-----------|
| 1 | how-to | How to Give Two Tables a Member of One Name | Set up; declare; query by table (`region`, `region_2`); bare name refused; what still needs distinct names; format 5 | docs/how-to/shared-member-names.rst |
| 2 | how-to (section) | Read a Related Table's Dimension in a Fact or Metric | `COUNT(DISTINCT customer.customer_region)`; own-table dimension name reads the dimension (versionchanged) | docs/how-to/dimension-references.rst |

## Content Refresh

| # | Type | Title | Discrepancies | File Path |
|---|------|-------|---------------|-----------|
| 3 | (refresh) | Snowflake Comparison | YAML procedure names; `custom_instructions` / `sample_values` DDL forms | docs/explanation/snowflake-comparison.rst |
| 4 | (refresh) | YAML Definitions, YAML Definition Format | Format is the extension's own; Ossie for moving models | docs/how-to/yaml-definitions.rst, docs/reference/yaml-format.rst |
| 5 | (refresh) | Ossie export how-to and reference | Two more cases a reader ignoring the extension reads differently (review F4) | docs/how-to/ossie-export.rst, docs/reference/read-ossie-yaml-from-semantic-view.rst |
| 6 | (refresh) | How-to index, home page, navbar | Entries for the new page; Ossie navbar entries; Ossie on the home page | docs/how-to/index.rst, docs/index.rst, docs/conf.py |

## Pages Verified -- No Changes Needed

| Title | Reason | File Path |
|-------|--------|-----------|
| Ossie import | Landed with #398; IF NOT EXISTS file behaviour covered in the reference by #402 | docs/how-to/ossie-import.rst |
| CREATE SEMANTIC VIEW | Member-name, reference and materialization rules updated by #400, #401, #402 | docs/reference/create-semantic-view.rst |
| SEMANTIC_VIEW(...) | Shared-name query rules landed with #400 | docs/reference/semantic-view-function.rst |
| Error Messages | Ambiguous-name and materialization entries current | docs/reference/error-messages.rst |
| Release notes | Includes CHANGELOG.md verbatim | docs/changelog.md |

## API Reference Status

Manual SQL reference (`api_reference: manual`). New anchors: `howto-shared-names` (+ sections), `howto-dimref-members`.

## Audience Targeting

Single persona: Data engineers exploring semantic views (intermediate).

## Coverage Gaps

None left in docs/. README.md and a new example (`examples/ossie_and_shared_member_names.py`) were added in the same pass.
