-- Member-reference fixture (round 2 of the member-name work): inside a member's
-- expression, when is a name the table's column and when is it a member?
-- Round 1 (snowflake-names-fixture.sql, R4) showed that a bare name in one of a
-- table's dimension expressions reads that table's dimension. These cases pin the
-- rest: metrics and facts, own-table qualified names, self-references, cycles,
-- and references to another table's dimension from a metric.
--
-- Every dimension here is defined so that it differs from the column it is
-- named after ('X', 'T', UPPER(...)), so each answer shows which one was read.
--
-- Runs in a throwaway schema S_LAYER.SV_REFS_FIXTURE and drops it at the end.
-- Run with
--   python run_snowflake_fixture.py snowflake-refs-fixture.sql snowflake-refs-results.md
-- Any statement may error: an error is an answer too.
--
--   M*: metric expressions
--   F*: fact expressions
--   D*: dimension expressions
--   X*: cross-table references
--   W*: window and semi-additive name lists

CREATE OR REPLACE SCHEMA S_LAYER.SV_REFS_FIXTURE;
USE SCHEMA S_LAYER.SV_REFS_FIXTURE;

CREATE TABLE rf_customers (id INT, region VARCHAR, tier VARCHAR, name VARCHAR);
CREATE TABLE rf_orders (order_id INT, customer_id INT, amount NUMBER(10,2), region VARCHAR, status VARCHAR, created_at DATE);
INSERT INTO rf_customers VALUES (1, 'north', 'gold', 'Acme'), (2, 'south', 'silver', 'Globex'), (3, 'north', 'gold', 'Initech');
INSERT INTO rf_orders VALUES (10, 1, 100, 'east', 'paid', '2024-01-05'), (11, 2, 50, 'east', 'open', '2024-02-01'), (12, 3, 30, 'west', 'paid', '2024-02-03');

-- M1: a metric reads its own table's dimension name bare.
-- Dimension: MAX = 'X', COUNT DISTINCT = 1. Column: 'west', 2.
CREATE OR REPLACE SEMANTIC VIEW rf_m1
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS 'X')
  METRICS (o.max_region AS MAX(region), o.regions AS COUNT(DISTINCT region));

-- M1q
SELECT * FROM SEMANTIC_VIEW(rf_m1 METRICS max_region, regions);

-- M2: the same, qualified with its own table.
CREATE OR REPLACE SEMANTIC VIEW rf_m2
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS 'X')
  METRICS (o.max_region AS MAX(o.region), o.regions AS COUNT(DISTINCT o.region));

-- M2q
SELECT * FROM SEMANTIC_VIEW(rf_m2 METRICS max_region, regions);

-- M3: a metric reads a dimension whose name is no column of the table.
-- Dimension: 'X' / 1. Error: a metric can't read a dimension.
CREATE OR REPLACE SEMANTIC VIEW rf_m3
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.ship_region AS 'X')
  METRICS (o.max_ship AS MAX(ship_region), o.ships AS COUNT(DISTINCT o.ship_region));

-- M3q
SELECT * FROM SEMANTIC_VIEW(rf_m3 METRICS max_ship, ships);

-- M4: the metric query grouped by the same dimension: is the answer per group?
-- Dimension: one row X with 'X' / 1. Column inside: X | west | 2.
-- M4q
SELECT * FROM SEMANTIC_VIEW(rf_m1 DIMENSIONS o.region METRICS max_region, regions);

-- F1: a fact reads its own table's dimension name bare.
-- Dimension: LENGTH('XY') = 2 per row, SUM = 6. Column: LENGTH('east') etc. = 4, SUM = 12.
CREATE OR REPLACE SEMANTIC VIEW rf_f1
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  FACTS (o.region_len AS LENGTH(region))
  DIMENSIONS (o.region AS 'XY')
  METRICS (o.total_len AS SUM(region_len));

-- F1q
SELECT * FROM SEMANTIC_VIEW(rf_f1 METRICS total_len);

-- F2: the same, qualified with its own table.
CREATE OR REPLACE SEMANTIC VIEW rf_f2
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  FACTS (o.region_len AS LENGTH(o.region))
  DIMENSIONS (o.region AS 'XY')
  METRICS (o.total_len AS SUM(region_len));

-- F2q
SELECT * FROM SEMANTIC_VIEW(rf_f2 METRICS total_len);

-- D1: a dimension reads its own name, qualified: must be the column (else a cycle).
-- Column: EAST / WEST.
CREATE OR REPLACE SEMANTIC VIEW rf_d1
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS UPPER(o.region), o.label AS o.region || '!')
  METRICS (o.n AS COUNT(*));

-- D1q: label from the dimension = EAST! / WEST!; from the column = east! / west!.
SELECT * FROM SEMANTIC_VIEW(rf_d1 DIMENSIONS o.region, o.label METRICS n) ORDER BY 1;

-- D2: two dimensions that each name the other (a cycle through members, or columns?).
-- Columns: region dim = status column (paid/open), status dim = region column (east/west).
CREATE OR REPLACE SEMANTIC VIEW rf_d2
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS status, o.status AS region)
  METRICS (o.n AS COUNT(*));

-- D2q
SELECT * FROM SEMANTIC_VIEW(rf_d2 DIMENSIONS o.region, o.status METRICS n) ORDER BY 1, 2;

-- D3: a dimension reads another of its table's dimensions that reads itself
-- (a chain: label -> region -> column region).
CREATE OR REPLACE SEMANTIC VIEW rf_d3
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS UPPER(region), o.code AS LEFT(region, 1), o.label AS code || '-' || status)
  METRICS (o.n AS COUNT(*));

-- D3q: from members: E-paid, E-open, W-paid. From columns: e-paid ...
SELECT * FROM SEMANTIC_VIEW(rf_d3 DIMENSIONS o.label METRICS n) ORDER BY 1;

-- D4: a dimension reads a fact of its own table bare (control: facts are members).
CREATE OR REPLACE SEMANTIC VIEW rf_d4
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  FACTS (o.amount AS amount * 10)
  DIMENSIONS (o.big AS amount > 400)
  METRICS (o.n AS COUNT(*));

-- D4q: from the fact: true for 1000 and 500, false for 300. From the column: all false.
SELECT * FROM SEMANTIC_VIEW(rf_d4 DIMENSIONS o.big METRICS n) ORDER BY 1;

-- X1: a metric on o reads c's dimension, qualified (o many -> c one).
-- Dimension: 'T' -> 1. Column tier: 2.
CREATE OR REPLACE SEMANTIC VIEW rf_x1
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.tier AS 'T')
  METRICS (o.tiers AS COUNT(DISTINCT c.tier), o.max_tier AS MAX(c.tier));

-- X1q
SELECT * FROM SEMANTIC_VIEW(rf_x1 METRICS tiers, max_tier);

-- X1g: grouped by the dimension the metric reads.
SELECT * FROM SEMANTIC_VIEW(rf_x1 DIMENSIONS c.tier METRICS tiers, max_tier);

-- X2: the same, but the name is bare (tier is no column or member of o).
CREATE OR REPLACE SEMANTIC VIEW rf_x2
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.tier AS 'T')
  METRICS (o.tiers AS COUNT(DISTINCT tier));

-- X2q
SELECT * FROM SEMANTIC_VIEW(rf_x2 METRICS tiers);

-- X3: a metric on c (one side) reads o's dimension (many side).
-- o.region dimension is UPPER(region): EAST, WEST -> 2 distinct.
CREATE OR REPLACE SEMANTIC VIEW rf_x3
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (o.region AS UPPER(region))
  METRICS (c.order_regions AS COUNT(DISTINCT o.region));

-- X3q
SELECT * FROM SEMANTIC_VIEW(rf_x3 METRICS order_regions);

-- X4: a metric on o reads c's column that is no member of c.
CREATE OR REPLACE SEMANTIC VIEW rf_x4
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.tier AS 'T')
  METRICS (o.names AS COUNT(DISTINCT c.name));

-- X4q
SELECT * FROM SEMANTIC_VIEW(rf_x4 METRICS names);

-- X5: a metric on o reads c's dimension inside SUM with o's column (a per-row mix).
-- Dimension: c.bonus = 1 per customer -> SUM(amount + 1) = 183. Column? no column bonus.
CREATE OR REPLACE SEMANTIC VIEW rf_x5
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.bonus AS 1)
  METRICS (o.total AS SUM(o.amount + c.bonus));

-- X5q
SELECT * FROM SEMANTIC_VIEW(rf_x5 METRICS total);

-- X6: a dimension on o reads c's dimension, qualified (control: Phase 8 cross-table refs).
-- Dimension: 'T'. Column: gold / silver.
CREATE OR REPLACE SEMANTIC VIEW rf_x6
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  DIMENSIONS (c.tier AS 'T', o.cust_tier AS c.tier)
  METRICS (o.n AS COUNT(*));

-- X6q
SELECT * FROM SEMANTIC_VIEW(rf_x6 DIMENSIONS o.cust_tier METRICS n);

-- X7: a fact on o reads c's dimension, qualified.
-- Dimension: LENGTH('T') = 1 per order, SUM = 3. Column: gold/silver/gold = 4+6+4 = 14.
CREATE OR REPLACE SEMANTIC VIEW rf_x7
  TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id))
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (o.tier_len AS LENGTH(c.tier))
  DIMENSIONS (c.tier AS 'T')
  METRICS (o.total_len AS SUM(tier_len));

-- X7q
SELECT * FROM SEMANTIC_VIEW(rf_x7 METRICS total_len);

-- W1: a window metric partitioned by its own table's dimension, named bare.
-- Dimension 'X' (one partition): running 100, 150, 180. Column (east/west): 100, 150, 30.
CREATE OR REPLACE SEMANTIC VIEW rf_w1
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS 'X', o.created_at AS created_at)
  METRICS (
    o.total AS SUM(amount),
    o.running AS SUM(o.total) OVER (PARTITION BY region ORDER BY created_at)
  );

-- W1q
SELECT * FROM SEMANTIC_VIEW(rf_w1 DIMENSIONS o.created_at METRICS running) ORDER BY 1;

-- W1x: the same with PARTITION BY EXCLUDING (a name list) for comparison.
CREATE OR REPLACE SEMANTIC VIEW rf_w1x
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.region AS 'X', o.created_at AS created_at)
  METRICS (
    o.total AS SUM(amount),
    o.running AS SUM(o.total) OVER (PARTITION BY EXCLUDING created_at ORDER BY created_at)
  );

-- W1xq
SELECT * FROM SEMANTIC_VIEW(rf_w1x DIMENSIONS o.region, o.created_at METRICS running) ORDER BY 1, 2;

-- W2: a semi-additive metric non-additive by its own table's dimension, bare.
-- day dimension is a constant date, so every row is "latest": SUM = 180.
-- If it read the column created_at instead, only 2024-02-03 -> 30.
CREATE OR REPLACE SEMANTIC VIEW rf_w2
  TABLES (o AS rf_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.created_at AS DATE '2024-01-01')
  METRICS (o.latest NON ADDITIVE BY (created_at DESC NULLS LAST) AS SUM(amount));

-- W2q
SELECT * FROM SEMANTIC_VIEW(rf_w2 METRICS latest);

-- Metadata: what SHOW reports for a metric reading a dimension.
-- Z1
SHOW SEMANTIC METRICS IN rf_m1;

-- Z2
SELECT GET_DDL('SEMANTIC_VIEW', 'RF_X1');

DROP SCHEMA S_LAYER.SV_REFS_FIXTURE;
