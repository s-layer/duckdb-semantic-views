# Snowflake Ossie fixture, rounds 2 and 3 (2026-12-07)

`snowflake-ossie-fixture-2.sql` and `-3.sql`, run on Snowflake through dbt's
`snowflake` target. Round 1 is in `snowflake-ossie-results-1.md`.

## Import (`SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML`)

| Probe | Result |
|---|---|
| `ai_context` as an object (`{instructions, synonyms}`) on the model **or on a field** | **refused** (392400 "Cannot deserialize value of type String from Object"). 0.1.1's schema allows the object; Snowflake takes only a string |
| `ai_context` as a string (model, field) | kept; re-exported as given |
| `ai_context` string on a metric | dropped |
| Field synonyms in a SNOWFLAKE extension `{"synonyms": [...]}` (the shape Snowflake itself exports) | **not applied** (READ_YAML shows no synonyms); only stored and re-exported as an extra SNOWFLAKE entry |
| Metric synonyms in a SNOWFLAKE extension | dropped |
| COMMON `s_layer` entry on a **field** | **kept** (stored in DESCRIBE's `EXTENSION / OSI` row, re-exported unchanged) |
| COMMON entry on a **metric** | **dropped**, with every other metric extension |
| COMMON entry on the model | kept |
| Model-level `vendor_name: S_LAYER` (outside 0.1.1's enum) | accepted |
| `version: 0.3.0.dev0` | refused: "Currently supported version is '[0.1.1]'" |
| Field with only a `DATABRICKS` dialect expression | silently left out |
| Ossie `label: Finance` on a field | dropped |
| Fields without `dimension` | become FACTs; `dimension: {is_time: true}` becomes a time dimension |
| Ossie metrics | become view-level DERIVED_METRICs |
| Re-exported dialect | `SNOWFLAKE` (the `ANSI_SQL` input is not kept) |
| Snowflake's own export of a view with table-scoped metrics, re-imported (I6) | **fails**: `invalid identifier 'O.REVENUE'` (table-scoped metrics only live in the dataset's SNOWFLAKE extension, which the importer ignores, so a derived metric over them can't resolve) |

So there is **no way to import synonyms into Snowflake through Ossie**, and a
document that carries them in `ai_context.synonyms` (as Ossie defines, and as
`s_layer_semantic_formats.write_ossie` writes) is refused outright.

## LOD export (E7, E7b)

Still no LOD view to export. `FIXED DIMENSIONS` must aggregate facts or
dimensions, not bare columns (010943), and `SUM(o.amount_fact) FIXED
DIMENSIONS (c.region)` as a top-level metric is a syntax error at `FIXED`.
Low priority: LOD has no Ossie slot either way.
