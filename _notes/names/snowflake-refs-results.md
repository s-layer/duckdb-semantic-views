# Snowflake references inside member expressions: fixture results (2026-12-08)

Fixture: snowflake-refs-fixture.sql, in this folder, run with run_snowflake_fixture.py through a dbt Snowflake target: 45 statements, 9 errors (all answers). Each dimension differs from the column it is named after, so each answer shows which one was read.

| Case | What | Snowflake | Reads |
|---|---|---|---|
| M1 | metric on o: MAX(region), COUNT(DISTINCT region); o.region AS 'X' | X, 1 | own dimension |
| M2 | the same, written o.region | X, 1 | own dimension |
| M3 | metric reads o.ship_region (no such column), bare and qualified | X, 1 | own dimension |
| M4 | M1 grouped by o.region | X, X, 1 | own dimension |
| F1 | fact LENGTH(region); o.region AS 'XY' | SUM = 6 | own dimension |
| F2 | the same, written o.region | SUM = 6 | own dimension |
| D1 | o.region AS UPPER(o.region), o.label AS o.region \|\| '!' | EAST / EAST! | own name in own expression = column; other dimension = dimension |
| D2 | o.region AS status, o.status AS region | 010224 Cyclic reference of expressions is not allowed. Cycle detected: [O.REGION,O.STATUS] | each reads the other dimension |
| D3 | o.region AS UPPER(region), o.code AS LEFT(region, 1), o.label AS code \|\| '-' \|\| status | E-open, E-paid, W-paid | chain of dimensions; status = column (no member) |
| D4 | fact o.amount AS amount * 10; o.big AS amount > 400 | true 2, false 1 | own fact (control) |
| X1 | metric on o: COUNT(DISTINCT c.tier), MAX(c.tier); c.tier AS 'T' (o many -> c one) | 1, T (also grouped by c.tier) | other table's dimension |
| X2 | the same with tier bare | 000904 invalid identifier 'TIER' | bare name of another table's member is not resolved |
| X3 | metric on c (one side) reads o.region (many side) | 010219 Invalid metric definition for 'C.ORDER_REGIONS': A metric must double aggregate over another row-level expression that is defined at a higher level of granularity. | refused |
| X4 | metric on o reads c.name, a column of c that is no member | 000904 invalid identifier 'C.NAME' | another table's column is refused |
| X5 | SUM(o.amount + c.bonus), c.bonus AS 1 | 183 | per-row mix with another table's dimension |
| X6 | o.cust_tier AS c.tier (control, Phase 8.2) | T | other table's dimension |
| X7 | fact on o: LENGTH(c.tier) | SUM = 3 | other table's dimension |
| W1 | window metric OVER (PARTITION BY region ORDER BY created_at), o.region AS 'X' | query without o.region: 010277 Required dimensions [O.REGION] must also be requested in the semantic view query. | PARTITION BY name = own dimension |
| W3 | PARTITION BY EXCLUDING created_at (control) | X 100 / 150 / 180 | dimension |
| W2 | NON ADDITIVE BY (created_at DESC); o.created_at AS DATE '2024-01-01' | 180 | own dimension |
| Z1 | SHOW SEMANTIC METRICS for M1 | MAX_REGION VARCHAR(1), REGIONS NUMBER(18,0) | typed from the dimension |
| Z2 | GET_DDL of X1 | metrics written as declared: COUNT(DISTINCT c.tier) | |

## Rules

1. In any member expression (dimension, fact, metric), a name that is a dimension or fact of the member's own table, bare or written `<own table>.<name>`, reads that member, not the column of that name.
2. The one exception: a dimension's or fact's own name in its own expression is the column (D1). Any other cycle is refused at CREATE (010224, naming the members in the cycle).
3. A metric, fact or dimension may read another table's dimension written `<table>.<name>` (X1, X5, X6, X7), when that table is reached many-to-one. A metric on the one side reading a many-side dimension is refused (010219).
4. A bare name is never another table's member (X2: 000904). A qualified name of another table that is no member is refused (X4: 000904), even when the table has that column.
5. A window metric's PARTITION BY / ORDER BY names and NON ADDITIVE BY names are members of the metric's table (W1, W2).
