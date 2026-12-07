-- Ossie (OSI) fixture, round 3. Round 2 showed Snowflake's importer takes
-- ai_context only as a plain string, on fields as well as the model, and that
-- it drops a metric's custom_extensions. This round asks the rest with
-- string-only ai_context: synonyms through the SNOWFLAKE extension (I5), a
-- vendor_name outside 0.1.1's list (I2b), version 0.3.0.dev0 (I3b), whether
-- Snowflake re-imports its own export (I6), and LOD over a dimension (E7b; an
-- LOD aggregate must read facts or dimensions, not bare columns).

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

-- E7b: LOD over a dimension
CREATE OR REPLACE SEMANTIC VIEW ox_lod
  TABLES (o AS ox_orders PRIMARY KEY (order_id), c AS ox_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (
    o.amount_fact AS amount,
    orders_per_customer AS COUNT(o.oid) FIXED DIMENSIONS (c.customer_id)
  )
  DIMENSIONS (o.oid AS order_id, c.customer_id AS id, c.region AS region)
  METRICS (
    o.order_count AS COUNT(o.oid),
    avg_orders AS AVG(orders_per_customer),
    region_revenue AS SUM(o.amount_fact) FIXED DIMENSIONS (c.region)
  );

-- E7b
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_LOD');

-- I5: synonyms in a SNOWFLAKE extension (field REGION, as Snowflake exports
-- them) plus the metric's SNOWFLAKE synonyms and a string ai_context on the metric
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_OSSIE_FIXTURE', $$
version: 0.1.1
semantic_model:
- name: OSSIE_IMPORT_SFSYN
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
      - vendor_name: SNOWFLAKE
        data: '{"synonyms": ["territory"]}'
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
    ai_context: Revenue in USD
    custom_extensions:
    - vendor_name: SNOWFLAKE
      data: '{"synonyms": ["sales"]}'
    - vendor_name: COMMON
      data: '{"s_layer":{"display":{"decimals":[0,0],"grouping":true,"negative":"minus"},"label":"Revenue","value":{"currency":"USD","kind":"currency"}}}'
  custom_extensions:
  - vendor_name: COMMON
    data: '{"s_layer_probe": true}'
$$);

-- I5a
DESCRIBE SEMANTIC VIEW S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_SFSYN;

-- I5b
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_SFSYN');

-- I5c
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OSSIE_IMPORT_SFSYN');

-- I2b: a model-level vendor_name outside 0.1.1's list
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
  - vendor_name: S_LAYER
    data: '{"s_layer_probe": true}'
$$);

-- I3b: version 0.3.0.dev0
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

-- I6: Snowflake's own export of a view, fed back to its importer
CREATE OR REPLACE SEMANTIC VIEW ox_basic
  TABLES (
    o AS ox_orders PRIMARY KEY (order_id) WITH SYNONYMS ('sales orders') COMMENT = 'Orders',
    c AS ox_customers PRIMARY KEY (id)
  )
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (o.amount_fact AS amount WITH SYNONYMS ('order value'))
  DIMENSIONS (o.region AS region WITH SYNONYMS ('territory'), c.customer_name AS name)
  METRICS (
    o.revenue AS SUM(o.amount_fact) WITH SYNONYMS ('sales'),
    o.order_count AS COUNT(o.order_id),
    avg_order AS o.revenue / o.order_count
  );

-- I6
CREATE OR REPLACE TABLE ox_export AS
  SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_BASIC') AS y;

-- I6 (renamed and imported)
EXECUTE IMMEDIATE 'DECLARE v STRING; BEGIN SELECT REPLACE(y, ''name: OX_BASIC'', ''name: OX_BASIC_REIMPORT'') INTO :v FROM ox_export; CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML(''S_LAYER.SV_OSSIE_FIXTURE'', :v); RETURN ''imported''; END;';

-- I6a
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_OSSIE_FIXTURE.OX_BASIC_REIMPORT');

DROP SCHEMA S_LAYER.SV_OSSIE_FIXTURE;
