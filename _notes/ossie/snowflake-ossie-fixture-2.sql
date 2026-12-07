-- Ossie (OSI) fixture, round 2. Round 1 (snowflake-ossie-fixture.sql, run
-- 2026-12-07) answered the export side, but every import failed first on a
-- model-level ai_context object: Snowflake's parser wants a string there
-- (0.1.1's schema allows either). This round passes a string at model level and
-- repeats the imports, adds I4 (field ai_context as plain strings, in case the
-- object form fails on fields too), and redoes E7 with the LOD syntax Snowflake
-- documents: FIXED DIMENSIONS only on view-level facts and metrics (round 1's
-- table-scoped `o.metric AS ... FIXED DIMENSIONS` was a syntax error).
-- Run with run_snowflake_fixture.py, like round 1.

CREATE OR REPLACE SCHEMA S_LAYER.SV_OSSIE_FIXTURE;
USE SCHEMA S_LAYER.SV_OSSIE_FIXTURE;

CREATE TABLE ox_customers (id INT, name VARCHAR, region VARCHAR);
CREATE TABLE ox_orders (order_id INT, customer_id INT, amount NUMBER(10,2), region VARCHAR, order_date DATE, paid BOOLEAN);
CREATE TABLE ox_addresses (cust_id INT, start_date DATE, city VARCHAR);
CREATE TABLE ox_events (e_id INT, e_ts TIMESTAMP_NTZ, v INT);
CREATE TABLE ox_periods (period_id INT, start_ts TIMESTAMP_NTZ, end_ts TIMESTAMP_NTZ, label VARCHAR);
CREATE TABLE ox_balances (acct INT, snap_date DATE, balance NUMBER(10,2));
CREATE TABLE ox_airports (code VARCHAR, city VARCHAR);
CREATE TABLE ox_flights (f_id INT, dep VARCHAR, arr VARCHAR);
INSERT INTO ox_customers VALUES (1, 'Acme', 'North'), (2, 'Globex', 'South');
INSERT INTO ox_orders VALUES (1, 1, 100, 'North', '2024-01-05', TRUE), (2, 2, 50, 'South', '2024-02-01', FALSE);

CREATE TAG IF NOT EXISTS S_LAYER_KIND;

-- E7: LOD expressions (FIXED DIMENSIONS), as a view-level fact and metric
CREATE OR REPLACE SEMANTIC VIEW ox_lod
  TABLES (o AS ox_orders PRIMARY KEY (order_id), c AS ox_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (
    o.amount_fact AS amount,
    orders_per_customer AS COUNT(o.order_id) FIXED DIMENSIONS (c.customer_id)
  )
  DIMENSIONS (c.customer_id AS id, c.region AS region)
  METRICS (
    o.order_count AS COUNT(o.order_id),
    avg_orders AS AVG(orders_per_customer),
    avg_orders_inline AS AVG(COUNT(o.order_id) FIXED DIMENSIONS (c.customer_id))
  );

-- E7
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_LOD');

-- I1: a valid Ossie 0.1.1 document from s-layer-semantic-formats write_ossie():
-- COMMON s_layer entries on a fact, a dimension and a metric, ai_context
-- synonyms, a string ai_context, an Ossie `label`, a SNOWFLAKE extension with
-- synonyms on the metric, a model-level COMMON entry, and a field written only
-- in the DATABRICKS dialect (docs say it is silently skipped).
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_OSSIE_FIXTURE', $$
version: 0.1.1
semantic_model:
- name: OSSIE_IMPORT_COMMON
  description: Ossie import probe
  ai_context: Answer in USD
  datasets:
  - name: orders
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS
    primary_key:
    - order_id
    fields:
    - name: order_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_id
      dimension:
        is_time: false
    - name: customer_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: customer_id
    - name: amount
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: amount
      label: Finance
      description: Order amount
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"display":{"grouping":true,"negative":"minus"},"value":{"currency":"USD","kind":"currency"}}}'
      ai_context:
        synonyms:
        - order value
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
      dimension:
        is_time: false
      ai_context:
        instructions: Sales territory
        synonyms:
        - territory
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"label":"Region","value":{"kind":"category"}}}'
    - name: order_date
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_date
      dimension:
        is_time: true
    - name: dbx_only
      expression:
        dialects:
        - dialect: DATABRICKS
          expression: amount * 2
  - name: customers
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_CUSTOMERS
    primary_key:
    - id
    fields:
    - name: id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: id
    - name: name
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: name
      dimension:
        is_time: false
  relationships:
  - name: orders_to_customers
    from: orders
    to: customers
    from_columns:
    - customer_id
    to_columns:
    - id
  metrics:
  - name: revenue
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(orders.amount)
    description: Total order value
    custom_extensions:
    - vendor_name: SNOWFLAKE
      data: '{"synonyms": ["sales"]}'
    - vendor_name: COMMON
      data: '{"s_layer":{"display":{"decimals":[0,0],"grouping":true,"negative":"minus"},"label":"Revenue","value":{"currency":"USD","kind":"currency"}}}'
  custom_extensions:
  - vendor_name: COMMON
    data: '{"s_layer_probe": true}'
$$);

-- I1a: what the imported view holds
DESCRIBE SEMANTIC VIEW S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_COMMON;

-- I1b: does a re-export keep the COMMON entries, ai_context and label?
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_COMMON');

-- I1c: the imported view as native YAML
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_COMMON');

-- I2: the same document with a vendor_name outside 0.1.1's list (S_LAYER):
-- does Snowflake enforce the schema's enum?
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_OSSIE_FIXTURE', $$
version: 0.1.1
semantic_model:
- name: OSSIE_IMPORT_BADVENDOR
  description: Ossie import probe
  ai_context: Answer in USD
  datasets:
  - name: orders
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS
    primary_key:
    - order_id
    fields:
    - name: order_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_id
      dimension:
        is_time: false
    - name: customer_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: customer_id
    - name: amount
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: amount
      label: Finance
      description: Order amount
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"display":{"grouping":true,"negative":"minus"},"value":{"currency":"USD","kind":"currency"}}}'
      ai_context:
        synonyms:
        - order value
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
      dimension:
        is_time: false
      ai_context:
        instructions: Sales territory
        synonyms:
        - territory
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"label":"Region","value":{"kind":"category"}}}'
    - name: order_date
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_date
      dimension:
        is_time: true
    - name: dbx_only
      expression:
        dialects:
        - dialect: DATABRICKS
          expression: amount * 2
  - name: customers
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_CUSTOMERS
    primary_key:
    - id
    fields:
    - name: id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: id
    - name: name
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: name
      dimension:
        is_time: false
  relationships:
  - name: orders_to_customers
    from: orders
    to: customers
    from_columns:
    - customer_id
    to_columns:
    - id
  metrics:
  - name: revenue
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(orders.amount)
    description: Total order value
    custom_extensions:
    - vendor_name: SNOWFLAKE
      data: '{"synonyms": ["sales"]}'
    - vendor_name: COMMON
      data: '{"s_layer":{"display":{"decimals":[0,0],"grouping":true,"negative":"minus"},"label":"Revenue","value":{"currency":"USD","kind":"currency"}}}'
  custom_extensions:
  - vendor_name: S_LAYER
    data: '{"s_layer_probe": true}'
$$);

-- I3: version 0.3.0.dev0 (docs list only 0.1.1)
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_OSSIE_FIXTURE', $$
version: 0.3.0.dev0
semantic_model:
- name: OSSIE_IMPORT_V030
  description: Ossie import probe
  ai_context: Answer in USD
  datasets:
  - name: orders
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS
    primary_key:
    - order_id
    fields:
    - name: order_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_id
      dimension:
        is_time: false
    - name: customer_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: customer_id
    - name: amount
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: amount
      label: Finance
      description: Order amount
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"display":{"grouping":true,"negative":"minus"},"value":{"currency":"USD","kind":"currency"}}}'
      ai_context:
        synonyms:
        - order value
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
      dimension:
        is_time: false
      ai_context:
        instructions: Sales territory
        synonyms:
        - territory
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"label":"Region","value":{"kind":"category"}}}'
    - name: order_date
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_date
      dimension:
        is_time: true
    - name: dbx_only
      expression:
        dialects:
        - dialect: DATABRICKS
          expression: amount * 2
  - name: customers
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_CUSTOMERS
    primary_key:
    - id
    fields:
    - name: id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: id
    - name: name
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: name
      dimension:
        is_time: false
  relationships:
  - name: orders_to_customers
    from: orders
    to: customers
    from_columns:
    - customer_id
    to_columns:
    - id
  metrics:
  - name: revenue
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(orders.amount)
    description: Total order value
    custom_extensions:
    - vendor_name: SNOWFLAKE
      data: '{"synonyms": ["sales"]}'
    - vendor_name: COMMON
      data: '{"s_layer":{"display":{"decimals":[0,0],"grouping":true,"negative":"minus"},"label":"Revenue","value":{"currency":"USD","kind":"currency"}}}'
  custom_extensions:
  - vendor_name: COMMON
    data: '{"s_layer_probe": true}'
$$);

-- I4: I1's document with each field ai_context a plain string (no synonyms)
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_OSSIE_FIXTURE', $$
version: 0.1.1
semantic_model:
- name: OSSIE_IMPORT_STR
  description: Ossie import probe
  ai_context: Answer in USD
  datasets:
  - name: orders
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS
    primary_key:
    - order_id
    fields:
    - name: order_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_id
      dimension:
        is_time: false
    - name: customer_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: customer_id
    - name: amount
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: amount
      label: Finance
      description: Order amount
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"display":{"grouping":true,"negative":"minus"},"value":{"currency":"USD","kind":"currency"}}}'
      ai_context: Order value
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
      dimension:
        is_time: false
      ai_context: Sales territory
      custom_extensions:
      - vendor_name: COMMON
        data: '{"s_layer":{"label":"Region","value":{"kind":"category"}}}'
    - name: order_date
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_date
      dimension:
        is_time: true
    - name: dbx_only
      expression:
        dialects:
        - dialect: DATABRICKS
          expression: amount * 2
  - name: customers
    source: S_LAYER.SV_OSSIE_FIXTURE.OX_CUSTOMERS
    primary_key:
    - id
    fields:
    - name: id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: id
    - name: name
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: name
      dimension:
        is_time: false
  relationships:
  - name: orders_to_customers
    from: orders
    to: customers
    from_columns:
    - customer_id
    to_columns:
    - id
  metrics:
  - name: revenue
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(orders.amount)
    description: Total order value
    custom_extensions:
    - vendor_name: SNOWFLAKE
      data: '{"synonyms": ["sales"]}'
    - vendor_name: COMMON
      data: '{"s_layer":{"display":{"decimals":[0,0],"grouping":true,"negative":"minus"},"label":"Revenue","value":{"currency":"USD","kind":"currency"}}}'
  custom_extensions:
  - vendor_name: COMMON
    data: '{"s_layer_probe": true}'
$$);

-- I4a
DESCRIBE SEMANTIC VIEW S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_STR;

-- I4b
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_STR');

DROP SCHEMA S_LAYER.SV_OSSIE_FIXTURE;
