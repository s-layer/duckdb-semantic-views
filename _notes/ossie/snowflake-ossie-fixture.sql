-- Ossie (OSI) fixture: what Snowflake's SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW
-- writes for each semantic-view feature duckdb-semantic-views has, and what
-- SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML keeps or refuses on import.
--
-- Runs in a throwaway schema S_LAYER.SV_OSSIE_FIXTURE (role DBT_S_LAYER has no
-- CREATE DATABASE) and drops it at the end. Run with
--   python run_snowflake_fixture.py snowflake-ossie-fixture.sql snowflake-ossie-results.md
-- (duckdb-semantic-views/run_snowflake_fixture.py, through dbt's snowflake target).
-- Any statement may error: an error is an answer too.
--
--   E*: export one view per feature with SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW
--   I*: import Ossie documents and read the result back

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

-- E1: tables, a relationship, facts, dimensions (one DATE), table and derived
-- metrics, synonyms, comments, PRIVATE, LABELS = (FILTER), a member TAG,
-- SAMPLE_VALUES, AI_SQL_GENERATION and a view comment.
CREATE OR REPLACE SEMANTIC VIEW ox_basic
  TABLES (
    o AS ox_orders PRIMARY KEY (order_id) WITH SYNONYMS ('sales orders') COMMENT = 'Orders',
    c AS ox_customers PRIMARY KEY (id)
  )
  RELATIONSHIPS (
    orders_to_customers AS o (customer_id) REFERENCES c
  )
  FACTS (
    o.amount_fact AS amount WITH SYNONYMS ('order value') COMMENT = 'Order amount',
    PRIVATE o.secret_fact AS amount * 2
  )
  DIMENSIONS (
    o.order_date AS order_date COMMENT = 'Order date',
    o.region AS region WITH SYNONYMS ('territory') WITH TAG (S_LAYER.SV_OSSIE_FIXTURE.S_LAYER_KIND = 'category') SAMPLE_VALUES ('North', 'South'),
    o.is_paid LABELS = (FILTER) AS paid,
    c.customer_name AS name
  )
  METRICS (
    o.revenue AS SUM(o.amount_fact) WITH SYNONYMS ('sales') COMMENT = 'Total order value',
    o.order_count AS COUNT(o.order_id),
    avg_order AS o.revenue / o.order_count
  )
  COMMENT = 'Ossie export probe'
  AI_SQL_GENERATION 'Answer in USD';

-- E1
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_BASIC');

-- E1b: the native YAML of the same view, to compare field by field.
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_BASIC');

CREATE OR REPLACE SEMANTIC VIEW ox_semi
  TABLES (b AS ox_balances PRIMARY KEY (acct, snap_date))
  DIMENSIONS (b.snap_date AS snap_date, b.acct AS acct)
  METRICS (b.total_balance NON ADDITIVE BY (b.snap_date DESC NULLS FIRST) AS SUM(balance));

-- E2: semi-additive metric (NON ADDITIVE BY)
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_SEMI');

CREATE OR REPLACE SEMANTIC VIEW ox_using
  TABLES (f AS ox_flights PRIMARY KEY (f_id), a AS ox_airports PRIMARY KEY (code))
  RELATIONSHIPS (
    flight_dep AS f (dep) REFERENCES a,
    flight_arr AS f (arr) REFERENCES a
  )
  DIMENSIONS (a.city AS city)
  METRICS (
    f.flight_count AS COUNT(f_id),
    f.departures USING (flight_dep) AS f.flight_count,
    f.arrivals USING (flight_arr) AS f.flight_count
  );

-- E3: role-playing relationships and USING
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_USING');

CREATE OR REPLACE SEMANTIC VIEW ox_asof
  TABLES (o AS ox_orders PRIMARY KEY (order_id), a AS ox_addresses PRIMARY KEY (cust_id, start_date))
  RELATIONSHIPS (order_address AS o (customer_id, order_date) REFERENCES a (cust_id, ASOF start_date))
  DIMENSIONS (o.oid AS order_id, a.city AS city)
  METRICS (o.total AS SUM(amount));

-- E4: ASOF relationship (Snowflake's docs say it is dropped)
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_ASOF');

CREATE OR REPLACE SEMANTIC VIEW ox_range
  TABLES (
    e AS ox_events PRIMARY KEY (e_id),
    p AS ox_periods PRIMARY KEY (period_id)
      CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE
  )
  RELATIONSHIPS (event_period AS e (e_ts) REFERENCES p (BETWEEN start_ts AND end_ts EXCLUSIVE))
  DIMENSIONS (e.event_id AS e_id, p.period_label AS label)
  METRICS (e.total_v AS SUM(v));

-- E5: range relationship and DISTINCT RANGE constraint
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_RANGE');

CREATE OR REPLACE SEMANTIC VIEW ox_window
  TABLES (o AS ox_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.order_date AS order_date, o.region AS region)
  METRICS (
    o.revenue AS SUM(amount),
    o.running_revenue AS SUM(o.revenue) OVER (PARTITION BY EXCLUDING o.order_date ORDER BY o.order_date)
  );

-- E6: window metric with PARTITION BY EXCLUDING
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_WINDOW');

CREATE OR REPLACE SEMANTIC VIEW ox_lod
  TABLES (o AS ox_orders PRIMARY KEY (order_id), c AS ox_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.customer_id AS id, c.region AS region)
  METRICS (
    o.order_count AS COUNT(order_id),
    o.orders_per_customer AS COUNT(o.order_id) FIXED DIMENSIONS (c.customer_id),
    o.avg_orders AS AVG(COUNT(o.order_id) FIXED DIMENSIONS (c.customer_id))
  );

-- E7: LOD expressions (FIXED DIMENSIONS)
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_LOD');

CREATE OR REPLACE SEMANTIC VIEW ox_query_table
  TABLES (p AS (SELECT * FROM ox_orders WHERE paid) PRIMARY KEY (order_id))
  DIMENSIONS (p.region AS region)
  METRICS (p.paid_revenue AS SUM(amount));

-- E8: query-defined table
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_QUERY_TABLE');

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
  ai_context:
    instructions: Answer in USD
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
  ai_context:
    instructions: Answer in USD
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
  ai_context:
    instructions: Answer in USD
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

DROP SCHEMA S_LAYER.SV_OSSIE_FIXTURE;
