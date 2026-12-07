# Snowflake Ossie fixture, round 1 (2026-12-07)

`snowflake-ossie-fixture.sql`, run on Snowflake through dbt's `snowflake` target.
The full results file stays on the Mac at /tmp/ossie-fixture/; this is what it showed.

## Export (`SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW`)

Every export is `version: 0.1.1`, one `semantic_model`, every expression in the
`SNOWFLAKE` dialect only (no `ANSI_SQL`). Names come out upper-cased.

| Feature | What the export holds |
|---|---|
| Tables | `datasets`: `source` = fully qualified table, `primary_key` list, table `COMMENT` as `description`, table synonyms in the dataset's SNOWFLAKE extension |
| Dimensions | fields with `dimension: {}` (no `is_time`, even for a DATE column) |
| Facts | fields with no `dimension` key |
| Synonyms | SNOWFLAKE extension `{"synonyms": [...]}` on the field. **`ai_context` is never written**, at any level |
| Member TAG | SNOWFLAKE extension `tags: [{name: {database, schema, tag}, value}]` |
| SAMPLE_VALUES, PRIVATE | SNOWFLAKE extension `sample_values`, `access_modifier` (`public_access` / `private_access`) on every field and metric |
| `LABELS = (FILTER)` | Ossie `label: filter` |
| Table-scoped metrics | **not Ossie metrics**: the dataset's SNOWFLAKE extension `metrics: [{name, expr, synonyms?, description?}]` |
| View-level (derived) metric | `metrics:` entry, `description: ""` when none |
| View COMMENT | model `description` |
| AI_SQL_GENERATION | model SNOWFLAKE extension `{"module_custom_instructions": {"sql_generation": ...}}` |
| Relationship | `from`/`to`/`from_columns`/`to_columns`, name kept |
| NON ADDITIVE BY (E2) | **lost** (the metric's extension has only name and expr) |
| USING (E3) | **lost**; both relationships kept, the two metrics read identically |
| ASOF (E4) | **only the equality column kept** (`CUSTOMER_ID` -> `CUST_ID`); the ASOF column silently dropped |
| Range relationship (E5) | `from_columns: []`, `to_columns: []`; the table's `DISTINCT RANGE` constraint in the dataset extension `constraints: [{name, distinct_range: {start_column, end_column}}]`; the BETWEEN columns themselves lost |
| Window metric (E6) | kept verbatim as `expr` in the dataset extension |
| LOD (E7) | not tested: `o.metric AS ... FIXED DIMENSIONS` is a syntax error (LOD goes on view-level facts/metrics); redone in round 2 |
| Query-table source (E8) | `source:` holds the raw SQL (`SELECT * FROM ox_orders WHERE paid`) |

E1 export (tables, relationship, facts, dims, metrics, synonyms, tag, labels):

```yaml
version: 0.1.1
semantic_model:
  - name: OX_BASIC
    description: Ossie export probe
    datasets:
      - name: C
        source: S_LAYER.SV_OSSIE_FIXTURE.OX_CUSTOMERS
        primary_key: [ID]
        fields:
          - name: CUSTOMER_NAME
            expression: {dialects: [{dialect: SNOWFLAKE, expression: name}]}
            dimension: {}
            custom_extensions: [{vendor_name: SNOWFLAKE, data: '{"access_modifier":"public_access"}'}]
      - name: O
        source: S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS
        primary_key: [ORDER_ID]
        description: Orders
        fields:
          - name: IS_PAID          # LABELS = (FILTER)
            dimension: {}
            label: filter
          - name: ORDER_DATE       # DATE column: still `dimension: {}`
            dimension: {}
            description: Order date
          - name: REGION
            dimension: {}
            custom_extensions:
              - vendor_name: SNOWFLAKE
                data: '{"synonyms":["territory"],"access_modifier":"public_access","tags":[{"name":{"database":"S_LAYER","schema":"SV_OSSIE_FIXTURE","tag":"S_LAYER_KIND"},"value":"category"}],"sample_values":["North","South"]}'
          - name: AMOUNT_FACT      # fact: no `dimension`
            description: Order amount
            custom_extensions: [{vendor_name: SNOWFLAKE, data: '{"synonyms":["order value"],"access_modifier":"public_access"}'}]
          - name: SECRET_FACT
            custom_extensions: [{vendor_name: SNOWFLAKE, data: '{"access_modifier":"private_access"}'}]
        custom_extensions:
          - vendor_name: SNOWFLAKE
            data: '{"synonyms":["sales orders"],"metrics":[{"name":"ORDER_COUNT","expr":"COUNT(o.order_id)"},{"synonyms":["sales"],"name":"REVENUE","description":"Total order value","expr":"SUM(o.amount_fact)"}]}'
    relationships:
      - {name: ORDERS_TO_CUSTOMERS, from: O, to: C, from_columns: [CUSTOMER_ID], to_columns: [ID]}
    metrics:
      - name: AVG_ORDER
        expression: {dialects: [{dialect: SNOWFLAKE, expression: o.revenue / o.order_count}]}
        description: ""
    custom_extensions:
      - vendor_name: SNOWFLAKE
        data: '{"module_custom_instructions":{"sql_generation":"Answer in USD"}}'
```

(Field expressions and the repeated `access_modifier` extensions are abridged
above; each field has `expression.dialects: [{dialect: SNOWFLAKE, expression: <col>}]`.)

## Import (`SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML`)

I1, I2 and I3 all failed on the same thing before anything else was checked:
error 392400 "Invalid OSI YAML format: Cannot deserialize value of type
`java.lang.String` from Object value" at `semantic_model[0].ai_context`.
**Snowflake accepts only a string `ai_context` on the semantic model**, although
the 0.1.1 schema allows `{instructions, synonyms, examples}` there too. I1a-c
failed only because I1 made no view. Round 2 (`snowflake-ossie-fixture-2.sql`)
retries with a string.
