#!/usr/bin/env python3
# /// script
# dependencies = ["duckdb==2.0.1"]
# requires-python = ">=3.10"
# ///
"""
uv run examples/ossie_and_shared_member_names.py

Demonstrates what v0.22.0 adds:
  - member names shared by two tables, as in Snowflake: orders and customers
    each have a `region` (where an order ships, where a customer lives) and a
    `cnt`; a query names each with its table and gets `region` and `region_2`,
    and a bare `region` is refused as ambiguous
  - member expressions read dimensions by name, as in Snowflake: a dimension
    named after a column it reshapes (`UPPER(region)`) is what the table's
    other members read, and a metric reads another table's dimension
    (`COUNT(DISTINCT c.tier)`, `c.tier` being the customers' dimension)
  - Apache Ossie export and import: READ_OSSIE_YAML_FROM_SEMANTIC_VIEW writes
    the view as an Ossie document, and CREATE SEMANTIC VIEW ... FROM OSSIE
    YAML reads it back as the same view

Every number printed is also asserted, so the script fails if a result drifts.
"""

import duckdb

con = duckdb.connect(config={"allow_unsigned_extensions": "true"})
con.execute("LOAD 'build/debug/semantic_views.duckdb_extension'")


def show(label, sql):
    """Print a query's column names and rows, and return the rows."""
    result = con.execute(sql)
    names = [d[0] for d in result.description]
    data = result.fetchall()
    print(f"\n  {label}")
    print("    " + " | ".join(names))
    for row in data:
        print("    " + " | ".join(str(v) for v in row))
    return data


con.execute("""
CREATE TABLE customers (c_id INTEGER, region VARCHAR, tier VARCHAR);
INSERT INTO customers VALUES (1, 'eu', 'gold'), (2, 'us', 'silver'), (3, 'eu', 'silver');
CREATE TABLE orders (o_id INTEGER, c_id INTEGER, region VARCHAR, amount INTEGER);
INSERT INTO orders VALUES
  (10, 1, 'us', 100), (11, 1, 'eu', 50), (12, 2, 'us', 70), (13, 3, 'eu', 30);
""")

# ============================================================
# 1. One member name on two tables
# ============================================================

print("=== 1. Member names shared by two tables ===")
con.execute("""
CREATE SEMANTIC VIEW sales AS
  TABLES (
    o AS orders PRIMARY KEY (o_id),
    c AS customers PRIMARY KEY (c_id)
  )
  RELATIONSHIPS (order_customer AS o (c_id) REFERENCES c)
  DIMENSIONS (
    o.region AS UPPER(region) COMMENT = 'Where the order ships',
    c.region AS UPPER(region) COMMENT = 'Where the customer lives',
    c.tier AS tier,
    o.label AS region || ' order'
  )
  METRICS (
    o.cnt AS COUNT(*),
    c.cnt AS COUNT(*),
    o.revenue AS SUM(amount),
    o.tiers AS COUNT(DISTINCT c.tier)
  )
""")

rows = show(
    "Orders by ship region and customer region (columns region, region_2):",
    """SELECT * FROM semantic_view('sales',
           dimensions := ['o.region', 'c.region'], metrics := ['o.cnt', 'o.revenue'])
       ORDER BY ALL""",
)
assert rows == [("EU", "EU", 2, 80), ("US", "EU", 1, 100), ("US", "US", 1, 70)], rows

rows = show(
    "Customers by where they live:",
    "SELECT * FROM semantic_view('sales', dimensions := ['c.region'], metrics := ['c.cnt'])"
    " ORDER BY ALL",
)
assert rows == [("EU", 2), ("US", 1)], rows

try:
    con.execute(
        "SELECT * FROM semantic_view('sales', dimensions := ['region'], metrics := ['o.cnt'])"
    )
    raise AssertionError("a bare shared name should be ambiguous")
except duckdb.Error as e:
    print(f"\n  A bare 'region' is refused:\n    {str(e).splitlines()[0]}")
    assert "ambiguous" in str(e), e

# ============================================================
# 2. Member expressions read dimensions by name
# ============================================================

print("\n=== 2. Members read dimensions by name ===")
# `o.label` reads `region`: o's own dimension (UPPER(region)), not the column.
rows = show(
    "An order's label reads its region dimension:",
    "SELECT * FROM semantic_view('sales', dimensions := ['o.label'], metrics := ['o.cnt'])"
    " ORDER BY ALL",
)
assert rows == [("EU order", 2), ("US order", 2)], rows

# `o.tiers` counts the tiers of the orders' customers.
rows = show(
    "Customer tiers among each ship region's orders:",
    "SELECT * FROM semantic_view('sales', dimensions := ['o.region'], metrics := ['o.tiers'])"
    " ORDER BY ALL",
)
assert rows == [("EU", 2), ("US", 2)], rows

# ============================================================
# 3. Apache Ossie export and import
# ============================================================

print("\n=== 3. Apache Ossie export and import ===")
doc = con.execute("SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales')").fetchone()[0]
print("\n  The first lines of the Ossie 0.1.1 document:")
for line in doc.splitlines()[:8]:
    print(f"    {line}")
assert doc.startswith("version: 0.1.1"), doc[:40]

con.execute("CREATE SEMANTIC VIEW sales_copy FROM OSSIE YAML $$" + doc + "$$")
rows = show(
    "The imported copy answers as the original:",
    """SELECT * FROM semantic_view('sales_copy',
           dimensions := ['o.region', 'c.region'], metrics := ['o.cnt', 'o.revenue'])
       ORDER BY ALL""",
)
assert rows == [("EU", "EU", 2, 80), ("US", "EU", 1, 100), ("US", "US", 1, 70)], rows


# Ossie groups members by table, so the copy may list them in another order;
# every member comes back as declared.
def members(view):
    ddl = con.execute(f"SELECT GET_DDL('SEMANTIC_VIEW', '{view}')").fetchone()[0]
    return sorted(line.strip().rstrip(",") for line in ddl.splitlines()[1:])


assert members("sales") == members("sales_copy")
print("\n  GET_DDL of the copy lists the same members as the original.")

print("\nAll checks passed.")
