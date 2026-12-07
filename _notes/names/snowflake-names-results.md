# Snowflake member-name scoping: fixture results (2026-12-07)

Fixture: snowflake-names-fixture.sql (dsv branch claude/project-thread-ndsg1p, _notes/names/). Ran on Paul's Mac through dbt's snowflake target, 67 statements, 19 errors (all answers). Full raw output stays on the Mac at /tmp/names-fixture/.

## CREATE
| Case | What | Snowflake |
|---|---|---|
| C1 | region on o and c, created_at on o, c, i | OK |
| C2 | dimension c.amount + metric o.amount | OK |
| C3 | fact o.region + dimension c.region | OK |
| C4 | fact o.region + dimension o.region (one table) | 010202 Duplicate expression name 'O.REGION'. |
| C5 | two dimensions o.region (one table) | 010202 Duplicate expression name 'O.REGION'. |
| C6 | metric o.cnt + metric c.cnt | OK |
| C7 | derived metric cnt + table metric o.cnt | 010272 Duplicate name CNT. |
| C8 | derived metric reading o.cnt / c.cnt (qualified) | OK |
| C9 | derived metric reading `cnt` bare when o.cnt and c.cnt exist | 000904 invalid identifier 'CNT' |
| C10 | role-played buyer.name + seller.name, buyer.region + seller.region | OK |
| C11 | o.region + c.Region (case only) | OK |

## Queries
- Any bare name that matches members on more than one table errors, whatever the kinds and whatever the metric could use: 010242 "Ambiguous semantic expression 'REGION' in query. Specify the entity name along with the semantic expression name to disambiguate." Seen in DIMENSIONS (Q1), dims-only (Q9), WHERE (Q7), METRICS (Q12), dim vs metric of the same name (Q15), when only one candidate could serve the metric (Q6: created_at with customer_count), role-played tables (Q16), standard SQL (S1).
- Qualified names work everywhere (Q2, Q3, Q6b, Q8, Q10, Q13, Q15b, Q17, S2-S5).
- Output columns use the bare name; a repeat gets a suffix: REGION, REGION_2 (Q4, S4); CNT, CNT_2 (Q13); AMOUNT, AMOUNT_2 (Q15b dim then metric); NAME, NAME_2 (Q17). Aliases override (Q5, S3). Standard SQL aggregate columns keep their text: AGG(O.CNT), AGG(C.CNT) (S5).
- `status, o.status` (same member twice): 010235 Duplicate DIMENSION 'O.STATUS' requested (Q19).
- Metric qualified with the wrong table: 000904 invalid identifier 'C.TOTAL_AMOUNT' (Q18).
- FACTS + DIMENSIONS together: 010935 not supported (Q11, unrelated to names).

## Metadata
- SHOW SEMANTIC DIMENSIONS / METRICS / FACTS: one row per member with table_name; sorted by name, then table (M1, M2, M9). SHOW ... FOR METRIC same shape (M5, M5b; both list all 7 dimensions).
- DESCRIBE: grouped by table (C, I, O), members by name inside each (M3).
- GET_DDL: table by table in TABLES order; each member written TABLE.NAME (M6).
- READ_YAML: members nested under their table (M7). READ_OSSIE: field names per dataset, so CREATED_AT and REGION appear in several datasets (M8).
- SHOW COLUMNS IN VIEW needs a fully qualified name (M4, not retried).

## References inside member expressions
- R4: c.region AS UPPER(region), c.region_label AS 'R-' || region -> R-NORTH: a bare name in a table's expression resolves to that table's own dimension (not the column, not o.region).
- R2, R3: qualified references to another table's same-named member work (COUNT(DISTINCT c.region); DATEDIFF(day, o.created_at, i.created_at)).
- R1 (bare `region` in o's metric) was created and returned 2, but both tables have 2 regions, so it does not show which one it read.

## Ossie import
- O1 failed for another reason: 010271 "Unsupported expression in the definition of derived metric TOTAL_AMOUNT" (the 0.1.1 loader reads model metrics as derived metrics, and SUM(orders.amount) is not over a declared field). The name question is unanswered; Snowflake's own export (M8) does carry shared names.
