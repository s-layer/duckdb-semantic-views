# Gap Report

**Generated:** 2026-12-08, branch `claude/dsv-0.22.0-prep-*` (on the fix branch of #402, origin/main `a1934230`, v0.22.0 release prep) against `v0.21.0`
**Source root:** src/ (plus cpp/src/shim.cpp)
**Language:** rust
**Total undocumented symbols:** 0 user-facing
**Potentially stale pages:** 8 (scoped to this release's changes; see below)

Previous run (v0.20.0): 0 undocumented symbols. Nothing persists from it.

## Undocumented Symbols

None. The release adds one SQL function, `read_ossie_yaml_from_semantic_view` (#397), and the
`FROM OSSIE YAML [FILE]` form of `CREATE` (#398); both have reference pages and how-to guides that
landed with them, and the function is in `docs/reference/functions.rst`.

What the release changes, and where it was documented before this pass:

- #395: registry watch and patch-release workflows. Maintainer-facing, in MAINTAINER.md.
- #397, #398: Ossie export and import. Reference pages and how-tos landed with the PRs; navbar entries, the home page and README had none.
- #400: one member name on two tables. In the CREATE and SEMANTIC_VIEW references and the error reference; no how-to.
- #401: member expressions read dimensions by name; facts and metrics read other tables' dimensions. In the CREATE reference; the dimension-references how-to covered dimensions only.
- #402 (release fixes): IF NOT EXISTS ... FROM YAML FILE; a materialization naming two members of one name. CHANGELOG, error reference and CREATE reference updated in #402.

## Potentially Stale Pages

Narrowed by grepping docs/ for `ossie`, `YAML`, `ambiguous`, `dimension reference` and `SYSTEM$`, then checking each claim against the build:

- `docs/explanation/snowflake-comparison.rst` (called Snowflake's YAML interface `CREATE SEMANTIC VIEW FROM YAML`; said `custom_instructions` and `sample_values` have no DDL form)
- `docs/how-to/yaml-definitions.rst`, `docs/reference/yaml-format.rst` (didn't say the format is this extension's own, not Snowflake's)
- `docs/how-to/ossie-export.rst`, `docs/reference/read-ossie-yaml-from-semantic-view.rst` (release review F4: two cases a reader ignoring the extension reads differently)
- `docs/how-to/dimension-references.rst` (facts and metrics reading another table's dimension; own-table dimension names)
- `docs/how-to/index.rst`, `docs/index.rst`, `docs/conf.py` (no entries for shared names; no navbar entries for Ossie)

Outside docs/: README.md (no Ossie, no shared names), examples/ (no 0.22.0 example).
