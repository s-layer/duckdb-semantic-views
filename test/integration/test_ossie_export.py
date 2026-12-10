#!/usr/bin/env python3
# /// script
# dependencies = ["duckdb==2.0.1", "jsonschema==4.25.1", "pyyaml==6.0.3"]
# requires-python = ">=3.10"
# ///
"""
`READ_OSSIE_YAML_FROM_SEMANTIC_VIEW(name [, version])` on views CREATE built.

`tests/ossie_export_proptest.rs` checks the export against generated
definitions. This file checks it on definitions as CREATE actually stores them
(LOD facts with no table, generated relationship names, inferred cardinality,
inline query tables, the ASOF position and range end CREATE records), which a
generator can drift away from:

  1. every view below exports in both versions, and each document parses as
     YAML and validates against Apache Ossie's own JSON Schema for its version
     (tests/data/ossie/);
  2. what has no core Ossie form (ASOF, range, many-to-many, semi-additive,
     USING, window and LOD members, tags, private members) is in the
     extension entry, with the values the native YAML export holds;
  3. the default is 0.1.1, '0.3.0' and '0.3.0.dev0' give the draft, other
     versions are refused, and a NULL argument gives NULL.

Exit codes:
    0 = all tests passed
    1 = at least one test failed
"""

import json
import sys
import traceback
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_ducklake_helpers import get_ext_dir, get_extension_path

import jsonschema
import yaml

EXT_DIR = get_ext_dir()
EXT_PATH = get_extension_path()
SCHEMAS = Path(__file__).resolve().parents[2] / "tests" / "data" / "ossie"

failures = []


def check(label, got, expected):
    if got == expected:
        print(f"  PASS  {label}")
    else:
        print(f"  FAIL  {label}: got {got!r}, expected {expected!r}")
        failures.append(label)


def connect():
    import duckdb

    conn = duckdb.connect(
        ":memory:",
        config={"allow_unsigned_extensions": "true", "extension_directory": EXT_DIR},
    )
    conn.execute(f"FORCE INSTALL '{EXT_PATH}'")
    conn.execute("LOAD semantic_views")
    return conn


TABLES = """
CREATE TABLE ox_customers (id INT, name VARCHAR, region VARCHAR);
CREATE TABLE ox_orders (order_id INT, customer_id INT, amount DECIMAL(10,2),
  region VARCHAR, order_date DATE, paid BOOLEAN, promo_code VARCHAR);
CREATE TABLE ox_addresses (cust_id INT, start_date DATE, city VARCHAR);
CREATE TABLE ox_events (e_id INT, e_ts TIMESTAMP, v INT);
CREATE TABLE ox_periods (period_id INT, start_ts TIMESTAMP, end_ts TIMESTAMP, label VARCHAR);
CREATE TABLE ox_balances (acct INT, snap_date DATE, balance DECIMAL(10,2));
CREATE TABLE ox_airports (code VARCHAR, city VARCHAR);
CREATE TABLE ox_flights (f_id INT, dep VARCHAR, arr VARCHAR);
CREATE TABLE ox_promotions (promo_code VARCHAR, channel VARCHAR);
"""

VIEWS = {
    "ox_basic": """
CREATE SEMANTIC VIEW ox_basic
  TABLES (
    o AS ox_orders PRIMARY KEY (order_id) WITH SYNONYMS ('sales orders') COMMENT = 'Orders',
    c AS ox_customers PRIMARY KEY (id)
  )
  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
  FACTS (
    o.amount_fact AS amount WITH SYNONYMS ('order value') COMMENT = 'Order amount',
    PRIVATE o.secret_fact AS amount * 2
  )
  DIMENSIONS (
    o.order_date AS order_date COMMENT = 'Order date',
    o.region AS region WITH SYNONYMS ('territory') WITH TAG (S_LAYER_KIND = 'category')
      SAMPLE_VALUES ('North', 'South'),
    o.is_paid AS paid LABELS = (FILTER),
    c.customer_name AS name
  )
  METRICS (
    o.revenue AS SUM(o.amount_fact) WITH SYNONYMS ('sales') COMMENT = 'Total order value',
    o.order_count AS COUNT(o.order_id),
    avg_order AS o.revenue / o.order_count
  )
  COMMENT = 'Ossie export probe'
  AI_SQL_GENERATION 'Answer in USD'
""",
    "ox_semi": """
CREATE SEMANTIC VIEW ox_semi
  TABLES (b AS ox_balances PRIMARY KEY (acct, snap_date))
  DIMENSIONS (b.snap_date AS snap_date, b.acct AS acct)
  METRICS (b.total_balance NON ADDITIVE BY (b.snap_date DESC NULLS FIRST) AS SUM(balance))
""",
    "ox_using": """
CREATE SEMANTIC VIEW ox_using
  TABLES (f AS ox_flights PRIMARY KEY (f_id), a AS ox_airports PRIMARY KEY (code))
  RELATIONSHIPS (flight_dep AS f (dep) REFERENCES a, flight_arr AS f (arr) REFERENCES a)
  DIMENSIONS (a.city AS city)
  METRICS (
    f.flight_count AS COUNT(f_id),
    f.departures USING (flight_dep) AS f.flight_count,
    f.arrivals USING (flight_arr) AS f.flight_count
  )
""",
    "ox_asof": """
CREATE SEMANTIC VIEW ox_asof
  TABLES (
    o AS ox_orders PRIMARY KEY (order_id),
    a AS ox_addresses PRIMARY KEY (cust_id, start_date)
  )
  RELATIONSHIPS (
    order_address AS o (customer_id, order_date) REFERENCES a (cust_id, ASOF start_date)
  )
  DIMENSIONS (o.oid AS order_id, a.city AS city)
  METRICS (o.total AS SUM(amount))
""",
    "ox_range": """
CREATE SEMANTIC VIEW ox_range
  TABLES (
    e AS ox_events PRIMARY KEY (e_id),
    p AS ox_periods PRIMARY KEY (period_id)
      CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE
  )
  RELATIONSHIPS (event_period AS e (e_ts) REFERENCES p (BETWEEN start_ts AND end_ts EXCLUSIVE))
  DIMENSIONS (e.event_id AS e_id, p.period_label AS label)
  METRICS (e.total_v AS SUM(v))
""",
    "ox_window": """
CREATE SEMANTIC VIEW ox_window
  TABLES (o AS ox_orders PRIMARY KEY (order_id))
  DIMENSIONS (o.order_date AS order_date, o.region AS region)
  METRICS (
    o.revenue AS SUM(amount),
    o.running_revenue AS SUM(revenue)
      OVER (PARTITION BY EXCLUDING o.order_date ORDER BY o.order_date)
  )
""",
    "ox_lod": """
CREATE SEMANTIC VIEW ox_lod
  TABLES (c AS ox_customers PRIMARY KEY (id), o AS ox_orders PRIMARY KEY (order_id))
  RELATIONSHIPS (o (customer_id) REFERENCES c)
  FACTS (
    o.amt AS amount,
    orders_per_customer AS COUNT(o.oid) FIXED DIMENSIONS (c.cid)
  )
  DIMENSIONS (c.region AS region, c.cid AS id, o.oid AS order_id)
  METRICS (o.order_count AS COUNT(o.order_id), avg_orders AS AVG(orders_per_customer))
""",
    "ox_m2m": """
CREATE SEMANTIC VIEW ox_m2m
  TABLES (o AS ox_orders PRIMARY KEY (order_id), pr AS ox_promotions)
  RELATIONSHIPS (orders_to_promotions AS o (promo_code) REFERENCES pr (promo_code))
  DIMENSIONS (pr.channel AS channel)
  METRICS (o.total_amount AS SUM(amount))
""",
    "ox_query_table": """
CREATE SEMANTIC VIEW ox_query_table
  TABLES ("Paid Orders" AS (SELECT * FROM ox_orders WHERE paid) PRIMARY KEY (order_id))
  DIMENSIONS ("Paid Orders"."Sales Region" AS region)
  METRICS ("Paid Orders".paid_revenue AS SUM(amount))
""",
}


def load_schema(name):
    schema = json.loads((SCHEMAS / name).read_text())
    return jsonschema.Draft202012Validator(schema)


VALIDATORS = {
    "0.1.1": load_schema("ossie-0.1.1.schema.json"),
    "0.3.0": load_schema("ossie-0.3.0.dev0.schema.json"),
}


def export(conn, view, version=None):
    if version is None:
        text = conn.execute("SELECT read_ossie_yaml_from_semantic_view(?)", [view]).fetchone()[0]
    else:
        text = conn.execute(
            "SELECT read_ossie_yaml_from_semantic_view(?, ?)", [view, version]
        ).fetchone()[0]
    return yaml.safe_load(text)


def model_of(doc):
    return doc["semantic_model"][0] if "semantic_model" in doc else doc


def ext(node, version):
    """Our extension object on a node ({} when it has none)."""
    if version == "0.1.1":
        entries = node.get("custom_extensions", [])
        assert all(e["vendor_name"] == "COMMON" for e in entries), entries
        return json.loads(entries[0]["data"])["duckdb_semantic_views"] if entries else {}
    entries = node.get("nonportable_extensions", [])
    assert all(e["vendor_name"] == "DUCKDB" for e in entries), entries
    return entries[0]["data"]["semantic_views"] if entries else {}


def find(nodes, name):
    matches = [n for n in nodes or [] if n["name"] == name]
    assert len(matches) == 1, (name, nodes)
    return matches[0]


def all_metrics(model):
    out = list(model.get("metrics", []))
    for d in model["datasets"]:
        out.extend(d.get("metrics", []))
    return out


def main():
    conn = connect()
    for stmt in TABLES.strip().split(";"):
        if stmt.strip():
            conn.execute(stmt)
    for ddl in VIEWS.values():
        conn.execute(ddl)

    print("1. Every view validates in both versions:")
    docs = {}
    for view in VIEWS:
        for version in ("0.1.1", "0.3.0"):
            doc = export(conn, view, version)
            errors = [
                f"{'/'.join(map(str, e.absolute_path))}: {e.message}"
                for e in VALIDATORS[version].iter_errors(doc)
            ]
            check(f"{view} {version} schema", errors, [])
            docs[view, version] = model_of(doc)

    print("2. What core Ossie lacks is in the extension:")
    for version in ("0.1.1", "0.3.0"):
        m = docs["ox_basic", version]
        check(f"basic {version} instructions", m.get("ai_context"), "Answer in USD")
        o = find(m["datasets"], "o")
        check(
            f"basic {version} table synonyms", o.get("ai_context"), {"synonyms": ["sales orders"]}
        )
        region = find(o["fields"], "region")
        check(
            f"basic {version} member tag",
            ext(region, version).get("tags"),
            [{"name": {"tag": "S_LAYER_KIND"}, "value": "category"}],
        )
        check(
            f"basic {version} sample values",
            ext(region, version).get("sample_values"),
            ["North", "South"],
        )
        check(f"basic {version} filter label", find(o["fields"], "is_paid").get("label"), "filter")
        check(
            f"basic {version} private fact",
            ext(find(o["fields"], "secret_fact"), version).get("access"),
            "Private",
        )
        check(
            f"basic {version} fact has no dimension",
            "dimension" in find(o["fields"], "amount_fact"),
            False,
        )
        avg = find(m.get("metrics"), "avg_order")
        check(
            f"basic {version} derived metric at model level",
            "source_table" in ext(avg, version),
            False,
        )
        revenue = find(all_metrics(m), "revenue")
        check(
            f"basic {version} metric synonyms", revenue.get("ai_context"), {"synonyms": ["sales"]}
        )
        check(
            f"basic {version} metric table",
            ext(revenue, version).get("source_table"),
            "o" if version == "0.1.1" else None,
        )

        semi = find(all_metrics(docs["ox_semi", version]), "total_balance")
        check(
            f"semi {version} non_additive_by",
            ext(semi, version).get("non_additive_by"),
            [{"dimension": "b.snap_date", "order": "Desc", "nulls": "First"}],
        )

        dep = find(all_metrics(docs["ox_using", version]), "departures")
        check(f"using {version}", ext(dep, version).get("using_relationships"), ["flight_dep"])

        rel = find(docs["ox_asof", version]["relationships"], "order_address")
        check(f"asof {version} position", ext(rel, version).get("asof"), 1)
        check(f"asof {version} both pairs listed", len(rel["from_columns"]), 2)

        rng = docs["ox_range", version]
        rel = find(rng["relationships"], "event_period")
        check(f"range {version} end", ext(rel, version).get("range_end"), "end_ts")
        check(
            f"range {version} distinct range",
            ext(find(rng["datasets"], "p"), version).get("distinct_ranges"),
            [{"name": "period_range", "start": "start_ts", "end": "end_ts"}],
        )

        run = find(all_metrics(docs["ox_window", version]), "running_revenue")
        spec = ext(run, version).get("window_spec") or {}
        check(
            f"window {version} spec",
            (spec.get("window_function"), spec.get("excluding_dims")),
            ("SUM", ["o.order_date"]),
        )

        lod = docs["ox_lod", version]
        facts = ext(lod, version).get("facts", [])
        check(
            f"lod {version} fact in model extension",
            [f["name"] for f in facts],
            ["orders_per_customer"],
        )
        rels = lod["relationships"]
        check(
            f"lod {version} generated relationship name",
            (
                len(rels),
                rels[0]["name"].startswith("SYS_RELATIONSHIP_"),
                ext(rels[0], version).get("generated_name"),
            ),
            (1, True, True),
        )

        rel = find(docs["ox_m2m", version]["relationships"], "orders_to_promotions")
        check(f"m2m {version} cardinality", ext(rel, version).get("cardinality"), "ManyToMany")
        check(f"m2m {version} no core cardinality", rel.get("cardinality"), None)

        qt = find(docs["ox_query_table", version]["datasets"], "Paid Orders")
        check(f"query table {version} source", qt["source"], "SELECT * FROM ox_orders WHERE paid")
        check(f"query table {version} flagged", ext(qt, version).get("query_source"), True)

    print("3. Versions and NULLs:")
    default = conn.execute("SELECT read_ossie_yaml_from_semantic_view('ox_basic')").fetchone()[0]
    explicit = conn.execute(
        "SELECT read_ossie_yaml_from_semantic_view('ox_basic', '0.1.1')"
    ).fetchone()[0]
    check("default is 0.1.1", default, explicit)
    check("0.1.1 version", yaml.safe_load(default)["version"], "0.1.1")
    dev = conn.execute(
        "SELECT read_ossie_yaml_from_semantic_view('ox_basic', '0.3.0.dev0')"
    ).fetchone()[0]
    draft = conn.execute(
        "SELECT read_ossie_yaml_from_semantic_view('ox_basic', '0.3.0')"
    ).fetchone()[0]
    check("0.3.0.dev0 spelling", dev, draft)
    check("0.3.0 version", yaml.safe_load(dev)["version"], "0.3.0.dev0")
    for bad in ("0.2.0", "", "latest"):
        try:
            conn.execute(
                "SELECT read_ossie_yaml_from_semantic_view('ox_basic', ?)", [bad]
            ).fetchone()
            check(f"version {bad!r} refused", "no error", "error")
        except Exception as e:  # noqa: BLE001 - any refusal, message checked
            check(f"version {bad!r} refused", "unsupported Ossie version" in str(e), True)
    check(
        "NULL version",
        conn.execute("SELECT read_ossie_yaml_from_semantic_view('ox_basic', NULL)").fetchone()[0],
        None,
    )
    check(
        "NULL name",
        conn.execute("SELECT read_ossie_yaml_from_semantic_view(NULL)").fetchone()[0],
        None,
    )


if __name__ == "__main__":
    try:
        main()
    except Exception:  # noqa: BLE001 - report and fail
        traceback.print_exc()
        failures.append("exception")
    if failures:
        print(f"\n{len(failures)} check(s) failed: {failures}")
        sys.exit(1)
    print("\nAll checks passed.")
