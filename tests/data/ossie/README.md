# Apache Ossie JSON Schemas

The Ossie export tests (`tests/ossie_export_proptest.rs`) validate every
document `READ_OSSIE_YAML_FROM_SEMANTIC_VIEW` writes against Apache Ossie's own
core JSON Schemas, kept here unchanged under the Apache License 2.0:

- `ossie-0.1.1.schema.json`: `core-spec/osi-schema.json` at tag
  `osi-0.1.1-rc1` of https://github.com/apache/ossie (released Ossie 0.1.1,
  from when the project was named Open Semantic Interchange). That tag's
  `LICENSE` and `NOTICE` are `LICENSE-ossie-0.1.1` and `NOTICE-ossie-0.1.1`.
- `ossie-0.3.0.dev0.schema.json`: `core-spec/ossie-schema.json` on the `main`
  branch as of 7 December 2026 (the unreleased 0.3.0 draft, `version:
  0.3.0.dev0`). `main`'s `LICENSE` and `NOTICE` are `LICENSE-ossie-0.3.0.dev0`
  and `NOTICE-ossie-0.3.0.dev0`.

Replace a schema, don't edit it, when Ossie moves on: when 0.3.0 is released,
swap the draft for the released schema and update the export to match.

## Documents other tools write

The import tests (`src/import_ossie.rs`) read these:

- `snowflake-export-ox_basic.yaml`: Snowflake's
  `SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW` export of a view using tables,
  a relationship, facts, dimensions, table and view-level metrics, synonyms,
  a tag, sample values, `PRIVATE`, a filter label and SQL-generation
  instructions (7 December 2026). The file's header says what was filled in.
- `dbt-core-1.12-osi_document.json`: the `target/osi_document.json` dbt Core
  1.12 writes for a small jaffle-shop style project of ours (7 December 2026).
