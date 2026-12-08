-- Member-name scoping fixture: can two logical tables of one semantic view hold
-- members with the same name, and how does Snowflake resolve, show and export them?
-- duckdb-semantic-views refuses this at CREATE (one name list per view); the
-- querying docs say Snowflake allows it (nation.name + region.name) and wants the
-- name qualified when it is ambiguous. These cases pin the exact rules.
--
-- Runs in a throwaway schema S_LAYER.SV_NAMES_FIXTURE (role DBT_S_LAYER has no
-- CREATE DATABASE) and drops it at the end. Run with
--   python run_snowflake_fixture.py snowflake-names-fixture.sql snowflake-names-results.md
-- (the runner from /mnt/project-files/ossie/, through dbt's snowflake target).
-- Any statement may error: an error is an answer too.
--
--   C*: CREATE rules
--   Q*: queries (SEMANTIC_VIEW clause)
--   S*: standard SQL over the view
--   M*: metadata (SHOW / DESCRIBE / GET_DDL / YAML / Ossie export)
--   R*: references to a shared name inside member expressions
--   O*: Ossie import with dataset-scoped names

CREATE OR REPLACE SCHEMA S_LAYER.SV_NAMES_FIXTURE;
USE SCHEMA S_LAYER.SV_NAMES_FIXTURE;

CREATE TABLE nm_customers (id INT, name VARCHAR, region VARCHAR, created_at DATE);
CREATE TABLE nm_orders (order_id INT, customer_id INT, seller_id INT, amount NUMBER(10,2), region VARCHAR, created_at DATE, status VARCHAR);
CREATE TABLE nm_items (item_id INT, order_id INT, qty INT, price NUMBER(10,2), created_at DATE);
INSERT INTO nm_customers VALUES (1, 'Acme', 'North', '2023-01-01'), (2, 'Globex', 'South', '2023-06-01'), (3, 'Initech', 'North', '2023-09-01');
INSERT INTO nm_orders VALUES (10, 1, 2, 100, 'East', '2024-01-05', 'paid'), (11, 2, 1, 50, 'West', '2024-02-01', 'open'), (12, 1, 3, 30, 'West', '2024-02-03', 'paid');
INSERT INTO nm_items VALUES (100, 10, 2, 25, '2024-01-05'), (101, 10, 1, 50, '2024-01-06'), (102, 11, 5, 10, '2024-02-01'), (103, 12, 3, 10, '2024-02-04');

-- C1: the same dimension name on two tables (region on o and c) and on three (created_at)
CREATE OR REPLACE SEMANTIC VIEW nm_basic
  TABLES (
    o AS nm_orders PRIMARY KEY (order_id),
    c AS nm_customers PRIMARY KEY (id),
    i AS nm_items PRIMARY KEY (item_id)
  )
  RELATIONSHIPS (
    orders_to_customers AS o (customer_id) REFERENCES c,
    items_to_orders AS i (order_id) REFERENCES o
  )
  FACTS (
    i.line_total AS qty * price
  )
  DIMENSIONS (
    o.region AS region,
    c.region AS region,
    o.created_at AS created_at,
    c.created_at AS created_at,
    i.created_at AS created_at,
    o.status AS status,
    c.customer_name AS name
  )
  METRICS (
    o.total_amount AS SUM(amount),
    c.customer_count AS COUNT(id),
    i.item_revenue AS SUM(line_total)
  );

-- C2: the same name for a dimension on one table and a metric on another
CREATE OR REPLACE SEMANTIC VIEW nm_cross_kind
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.amount AS region)
  METRICS (o.amount AS SUM(amount));

-- C3: the same name for a fact on one table and a dimension on another
CREATE OR REPLACE SEMANTIC VIEW nm_fact_dim
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (o.region AS region)
  DIMENSIONS (c.region AS region)
  METRICS (o.total_amount AS SUM(amount));

-- C4: the same name twice on ONE table, as a dimension and a fact (expected refusal)
CREATE OR REPLACE SEMANTIC VIEW nm_same_table_kinds
  TABLES (o AS nm_orders PRIMARY KEY (order_id))
  FACTS (o.region AS region)
  DIMENSIONS (o.region AS region)
  METRICS (o.total_amount AS SUM(amount));

-- C5: the same name twice on ONE table, both dimensions (expected refusal)
CREATE OR REPLACE SEMANTIC VIEW nm_same_table_dims
  TABLES (o AS nm_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS region, o.region AS status)
  METRICS (o.total_amount AS SUM(amount));

-- C6: the same metric name on two tables
CREATE OR REPLACE SEMANTIC VIEW nm_metrics
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.region AS region)
  METRICS (o.cnt AS COUNT(order_id), c.cnt AS COUNT(id));

-- C7: a derived (view-level) metric named like a table metric
CREATE OR REPLACE SEMANTIC VIEW nm_derived_clash
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.region AS region)
  METRICS (o.cnt AS COUNT(order_id), c.customers AS COUNT(id), cnt AS o.cnt / c.customers);

-- C8: a derived metric reading two same-named table metrics, qualified
CREATE OR REPLACE SEMANTIC VIEW nm_derived_qualified
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.region AS region)
  METRICS (o.cnt AS COUNT(order_id), c.cnt AS COUNT(id), orders_per_customer AS o.cnt / c.cnt);

-- C9: a derived metric reading a same-named table metric bare (ambiguous?)
CREATE OR REPLACE SEMANTIC VIEW nm_derived_bare
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.region AS region)
  METRICS (o.cnt AS COUNT(order_id), c.cnt AS COUNT(id), doubled AS cnt * 2);

-- C10: role-played tables with the same dimension name (buyer.name, seller.name)
CREATE OR REPLACE SEMANTIC VIEW nm_roles
  TABLES (
    o AS nm_orders PRIMARY KEY (order_id),
    buyer AS nm_customers PRIMARY KEY (id),
    seller AS nm_customers PRIMARY KEY (id)
  )
  RELATIONSHIPS (
    order_buyer AS o (customer_id) REFERENCES buyer,
    order_seller AS o (seller_id) REFERENCES seller
  )
  DIMENSIONS (buyer.name AS name, seller.name AS name, buyer.region AS region, seller.region AS region)
  METRICS (o.total_amount AS SUM(amount));

-- C11: names that differ only by case on two tables (unquoted, so both fold to REGION)
CREATE OR REPLACE SEMANTIC VIEW nm_case
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (o.region AS region, c.Region AS region)
  METRICS (o.total_amount AS SUM(amount));

-- Q1: bare shared dimension name (expected: ambiguous)
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS region METRICS total_amount);

-- Q2: qualified o.region
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS o.region METRICS total_amount) ORDER BY 1;

-- Q3: qualified c.region (other numbers)
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS c.region METRICS total_amount) ORDER BY 1;

-- Q4: both regions in one query: what are the output column names?
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS o.region, c.region METRICS total_amount) ORDER BY 1, 2;

-- Q5: both regions with aliases
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS o.region AS order_region, c.region AS customer_region METRICS total_amount) ORDER BY 1, 2;

-- Q6: bare shared name where only one of its tables can serve the metric
-- (customer_count is on c; o.created_at and i.created_at are below it)
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS created_at METRICS customer_count) ORDER BY 1;

-- Q6b: same, with the dimension that can serve it qualified
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS c.created_at METRICS customer_count) ORDER BY 1;

-- Q7: bare shared name in WHERE
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS status METRICS total_amount WHERE region = 'North') ORDER BY 1;

-- Q8: qualified shared name in WHERE
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS status METRICS total_amount WHERE c.region = 'North') ORDER BY 1;

-- Q9: dimensions only, bare shared name
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS region) ORDER BY 1;

-- Q10: dimensions only, qualified
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS i.created_at) ORDER BY 1;

-- Q11: a fact query on the shared name
SELECT * FROM SEMANTIC_VIEW(nm_basic FACTS i.line_total DIMENSIONS i.created_at) ORDER BY 1, 2;

-- Q12: the same metric name on two tables, bare (expected: ambiguous)
SELECT * FROM SEMANTIC_VIEW(nm_metrics DIMENSIONS region METRICS cnt);

-- Q13: both same-named metrics, qualified: output column names?
SELECT * FROM SEMANTIC_VIEW(nm_metrics DIMENSIONS region METRICS o.cnt, c.cnt) ORDER BY 1;

-- Q14: derived metric reading the qualified pair
SELECT * FROM SEMANTIC_VIEW(nm_derived_qualified DIMENSIONS region METRICS orders_per_customer) ORDER BY 1;

-- Q15: dimension on one table, metric of the same name on another
SELECT * FROM SEMANTIC_VIEW(nm_cross_kind DIMENSIONS amount METRICS amount);

-- Q15b: the same, qualified
SELECT * FROM SEMANTIC_VIEW(nm_cross_kind DIMENSIONS c.amount METRICS o.amount) ORDER BY 1;

-- Q16: role-played tables, bare name (expected: ambiguous)
SELECT * FROM SEMANTIC_VIEW(nm_roles DIMENSIONS name METRICS total_amount);

-- Q17: role-played tables, both qualified
SELECT * FROM SEMANTIC_VIEW(nm_roles DIMENSIONS buyer.name, seller.name METRICS total_amount) ORDER BY 1, 2;

-- Q18: a metric qualified with the wrong table
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS o.status METRICS c.total_amount);

-- Q19: the same dimension twice, once bare-unambiguous and once qualified (status is only on o)
SELECT * FROM SEMANTIC_VIEW(nm_basic DIMENSIONS status, o.status METRICS total_amount);

-- S1: standard SQL, bare shared name
SELECT region, AGG(total_amount) FROM nm_basic GROUP BY region;

-- S2: standard SQL, qualified
SELECT o.region, AGG(total_amount) FROM nm_basic GROUP BY o.region ORDER BY 1;

-- S3: standard SQL, both qualified, aliased
SELECT o.region AS order_region, c.region AS customer_region, AGG(total_amount) AS amt FROM nm_basic GROUP BY o.region, c.region ORDER BY 1, 2;

-- S4: standard SQL, both qualified, no aliases: column names?
SELECT o.region, c.region, AGG(total_amount) FROM nm_basic GROUP BY o.region, c.region ORDER BY 1, 2;

-- S5: standard SQL, same-named metrics qualified
SELECT region, AGG(o.cnt), AGG(c.cnt) FROM nm_metrics GROUP BY region ORDER BY 1;

-- M1
SHOW SEMANTIC DIMENSIONS IN nm_basic;

-- M2
SHOW SEMANTIC METRICS IN nm_metrics;

-- M3
DESCRIBE SEMANTIC VIEW nm_basic;

-- M4: SHOW COLUMNS (docs: ambiguous names show as entity.name)
SHOW COLUMNS IN VIEW nm_basic;

-- M5
SHOW SEMANTIC DIMENSIONS IN nm_basic FOR METRIC total_amount;

-- M5b
SHOW SEMANTIC DIMENSIONS IN nm_basic FOR METRIC customer_count;

-- M6
SELECT GET_DDL('SEMANTIC_VIEW', 'S_LAYER.SV_NAMES_FIXTURE.NM_BASIC');

-- M7
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_NAMES_FIXTURE.NM_BASIC');

-- M8
SELECT SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_NAMES_FIXTURE.NM_BASIC');

-- M9
SHOW SEMANTIC FACTS IN nm_fact_dim;

-- R1: a metric reading a shared dimension name bare inside its own table's expression
-- (does `region` mean o's column, o.region, or is it ambiguous?)
CREATE OR REPLACE SEMANTIC VIEW nm_ref_bare
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (o.region AS region, c.region AS region)
  METRICS (o.regions AS COUNT(DISTINCT region));

-- R1q
SELECT * FROM SEMANTIC_VIEW(nm_ref_bare METRICS regions);

-- R2: a metric reading the other table's same-named dimension, qualified
CREATE OR REPLACE SEMANTIC VIEW nm_ref_other
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (o.region AS region, c.region AS region)
  METRICS (o.customer_regions AS COUNT(DISTINCT c.region));

-- R2q
SELECT * FROM SEMANTIC_VIEW(nm_ref_other METRICS customer_regions);

-- R3: a fact reading two same-named dimensions on other tables, qualified
CREATE OR REPLACE SEMANTIC VIEW nm_ref_fact
  TABLES (o AS nm_orders PRIMARY KEY (order_id), i AS nm_items PRIMARY KEY (item_id))
  RELATIONSHIPS (items_to_orders AS i (order_id) REFERENCES o)
  FACTS (i.days_after_order AS DATEDIFF(day, o.created_at, i.created_at))
  DIMENSIONS (o.created_at AS created_at, i.created_at AS created_at)
  METRICS (i.avg_days AS AVG(days_after_order));

-- R3q
SELECT * FROM SEMANTIC_VIEW(nm_ref_fact METRICS avg_days);

-- R4: a dimension named like another table's dimension, referenced bare from a third member
CREATE OR REPLACE SEMANTIC VIEW nm_ref_dim
  TABLES (o AS nm_orders PRIMARY KEY (order_id), c AS nm_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (o.region AS region, c.region AS UPPER(region), c.region_label AS 'R-' || region)
  METRICS (o.total_amount AS SUM(amount));

-- R4q
SELECT * FROM SEMANTIC_VIEW(nm_ref_dim DIMENSIONS c.region, c.region_label METRICS total_amount) ORDER BY 1;

-- O1: Ossie import, ordered_at-style names in two datasets
CALL SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML('S_LAYER.SV_NAMES_FIXTURE', $$
version: 0.1.1
semantic_model:
- name: NM_OSSIE
  datasets:
  - name: orders
    source: S_LAYER.SV_NAMES_FIXTURE.NM_ORDERS
    primary_key:
    - order_id
    fields:
    - name: order_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: order_id
    - name: customer_id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: customer_id
    - name: created_at
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: created_at
      dimension:
        is_time: true
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
      dimension:
        is_time: false
  - name: customers
    source: S_LAYER.SV_NAMES_FIXTURE.NM_CUSTOMERS
    primary_key:
    - id
    fields:
    - name: id
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: id
    - name: created_at
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: created_at
      dimension:
        is_time: true
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: region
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
  - name: total_amount
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(orders.amount)
$$);

-- O1a
SELECT SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW('S_LAYER.SV_NAMES_FIXTURE.NM_OSSIE');

-- O1b
SELECT * FROM SEMANTIC_VIEW(S_LAYER.SV_NAMES_FIXTURE.NM_OSSIE DIMENSIONS customers.region METRICS total_amount) ORDER BY 1;

DROP SCHEMA S_LAYER.SV_NAMES_FIXTURE;
