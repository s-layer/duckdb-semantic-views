//! Names inside member expressions (TECH-DEBT #116, Snowflake fixture `refs`
//! in `_notes/names/`).
//!
//! In a dimension, fact or metric, a name that is a dimension or fact of the
//! member's own table reads that member, bare or written with the table; a
//! member's own name in its own expression is its column. A member may read
//! another table's dimension written with that table, when its own table
//! reaches that one many-to-one. Every dimension here differs from the column
//! it is named after (`'X'`, `'T'`, `UPPER(...)`), so each answer shows which
//! one was read. Each case is its own test, so each reports on its own.

use super::*;
use crate::model::SemanticViewDefinition;
use crate::parse::{plan_create, RewriteAction};

/// The definition `CREATE SEMANTIC VIEW rf <body>` stores, with the column
/// lists CREATE records, after CREATE's checks in CREATE's order: the
/// definition's own checks, which see no columns, then those
/// `ddl::read_ffi::check_create_members` runs once it has described the
/// tables. `Err` with CREATE's message.
fn view(body: &str) -> Result<SemanticViewDefinition, String> {
    let mut def = planned(body);
    crate::graph::check_for_create(&mut def).map_err(|e| e.message)?;
    with_columns(&mut def);
    super::bare_columns::check_bare_columns("rf", &def)?;
    crate::graph::refuse_bare_foreign_dimensions(&def).map_err(|e| e.message)?;
    Ok(def)
}

/// The definition `CREATE SEMANTIC VIEW rf <body>` plans, unchecked.
fn planned(body: &str) -> SemanticViewDefinition {
    match plan_create(&format!("CREATE SEMANTIC VIEW rf {body}")) {
        Ok(Some(RewriteAction::Create { def, .. })) => *def,
        other => panic!("not a CREATE: {other:?}"),
    }
}

/// `def` with the fixture tables' columns, as CREATE records them.
fn with_columns(def: &mut SemanticViewDefinition) {
    for (alias, cols) in [
        (
            "o",
            &[
                "order_id",
                "customer_id",
                "amount",
                "region",
                "status",
                "created_at",
            ][..],
        ),
        ("c", &["id", "region", "tier", "name"][..]),
    ] {
        if def.tables.iter().any(|t| t.alias == alias) {
            def.table_columns.insert(
                alias.to_string(),
                cols.iter().map(ToString::to_string).collect(),
            );
        }
    }
}

fn view_ok(body: &str) -> SemanticViewDefinition {
    view(body).unwrap_or_else(|e| panic!("CREATE refused: {e}"))
}

const O: &str = "TABLES (o AS rf_orders PRIMARY KEY (order_id))";
const OC: &str =
    "TABLES (o AS rf_orders PRIMARY KEY (order_id), c AS rf_customers PRIMARY KEY (id)) \
                  RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)";

/// The fixture's data.
fn db() -> duckdb::Connection {
    let conn = duckdb::Connection::open_in_memory().expect("in-memory DuckDB");
    conn.execute_batch(
        "CREATE TABLE rf_customers (id INT, region VARCHAR, tier VARCHAR, name VARCHAR); \
         CREATE TABLE rf_orders (order_id INT, customer_id INT, amount DECIMAL(10,2), \
             region VARCHAR, status VARCHAR, created_at DATE); \
         INSERT INTO rf_customers VALUES (1, 'north', 'gold', 'Acme'), \
             (2, 'south', 'silver', 'Globex'), (3, 'north', 'gold', 'Initech'); \
         INSERT INTO rf_orders VALUES (10, 1, 100, 'east', 'paid', '2024-01-05'), \
             (11, 2, 50, 'east', 'open', '2024-02-01'), (12, 3, 30, 'west', 'paid', '2024-02-03');",
    )
    .expect("load the fixture");
    conn
}

/// Expand and run; the rows as sorted `a|b|…` strings, or the error.
fn outcome(
    def: &SemanticViewDefinition,
    dims: &[&str],
    mets: &[&str],
) -> Result<Vec<String>, String> {
    let req = QueryRequest {
        where_clause: None,
        facts: vec![],
        dimensions: dims.iter().map(|d| DimensionName::new(*d)).collect(),
        metrics: mets.iter().map(|m| MetricName::new(*m)).collect(),
    };
    let sql = expand("rf", def, &req).map_err(|e| e.to_string())?;
    let cols = output_column_names("rf", def, &req).map_err(|e| e.to_string())?;
    let cols: Vec<String> = cols
        .iter()
        .map(|c| format!("COALESCE(CAST(q.{} AS VARCHAR), 'NULL')", quote_ident(c)))
        .collect();
    let probe = format!(
        "SELECT concat_ws('|', {}) AS r FROM ({sql}) q ORDER BY r",
        cols.join(", ")
    );
    let conn = db();
    let mut stmt = conn.prepare(&probe).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .map(Result::unwrap)
        .collect();
    Ok(rows)
}

fn rows(rows: &[&str]) -> Result<Vec<String>, String> {
    Ok(rows.iter().map(ToString::to_string).collect())
}

fn assert_refused(body: &str, needle: &str) {
    match view(body) {
        Err(e) => assert!(e.contains(needle), "expected '{needle}' in: {e}"),
        Ok(_) => panic!("expected CREATE to refuse: {body}"),
    }
}

// --- Metrics (fixture M1-M4) ------------------------------------------------

#[test]
fn a_metric_reads_its_tables_dimension_named_bare() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS 'X') \
         METRICS (o.max_region AS MAX(region), o.regions AS COUNT(DISTINCT region))"
    ));
    assert_eq!(
        outcome(&def, &[], &["o.max_region", "o.regions"]),
        rows(&["X|1"])
    );
}

#[test]
fn a_metric_reads_its_tables_dimension_named_with_the_table() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS 'X') \
         METRICS (o.max_region AS MAX(o.region), o.regions AS COUNT(DISTINCT o.region))"
    ));
    assert_eq!(
        outcome(&def, &[], &["o.max_region", "o.regions"]),
        rows(&["X|1"])
    );
}

#[test]
fn a_metric_reads_a_dimension_that_is_no_column() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.ship_region AS 'X') \
         METRICS (o.max_ship AS MAX(ship_region), o.ships AS COUNT(DISTINCT o.ship_region))"
    ));
    assert_eq!(
        outcome(&def, &[], &["o.max_ship", "o.ships"]),
        rows(&["X|1"])
    );
}

#[test]
fn a_metric_grouped_by_the_dimension_it_reads() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS 'X') \
         METRICS (o.max_region AS MAX(region), o.regions AS COUNT(DISTINCT region))"
    ));
    assert_eq!(
        outcome(&def, &["o.region"], &["o.max_region", "o.regions"]),
        rows(&["X|X|1"])
    );
}

// --- Facts (fixture F1, F2) -------------------------------------------------

#[test]
fn a_fact_reads_its_tables_dimension_named_bare() {
    let def = view_ok(&format!(
        "{O} FACTS (o.region_len AS LENGTH(region)) DIMENSIONS (o.region AS 'XY') \
         METRICS (o.total_len AS SUM(region_len))"
    ));
    assert_eq!(outcome(&def, &[], &["o.total_len"]), rows(&["6"]));
}

#[test]
fn a_fact_reads_its_tables_dimension_named_with_the_table() {
    let def = view_ok(&format!(
        "{O} FACTS (o.region_len AS LENGTH(o.region)) DIMENSIONS (o.region AS 'XY') \
         METRICS (o.total_len AS SUM(region_len))"
    ));
    assert_eq!(outcome(&def, &[], &["o.total_len"]), rows(&["6"]));
}

// --- Dimensions (fixture D1-D4, round 1 R4) -----------------------------------

#[test]
fn a_dimension_reads_another_dimension_of_its_table_named_with_the_table() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS UPPER(o.region), o.label AS o.region || '!') \
         METRICS (o.n AS COUNT(*))"
    ));
    assert_eq!(
        outcome(&def, &["o.region", "o.label"], &["o.n"]),
        rows(&["EAST|EAST!|2", "WEST|WEST!|1"])
    );
}

#[test]
fn a_dimension_reads_another_dimension_of_its_table_named_bare() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS UPPER(region), o.label AS 'R-' || region) \
         METRICS (o.n AS COUNT(*))"
    ));
    assert_eq!(
        outcome(&def, &["o.label"], &["o.n"]),
        rows(&["R-EAST|2", "R-WEST|1"])
    );
}

#[test]
fn dimensions_that_read_each_other_are_refused() {
    assert_refused(
        &format!(
            "{O} DIMENSIONS (o.region AS status, o.status AS region) METRICS (o.n AS COUNT(*))"
        ),
        "cycle",
    );
}

#[test]
fn a_chain_of_dimensions_reads_each_dimension() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS UPPER(region), o.code AS LEFT(region, 1), \
         o.label AS code || '-' || status) METRICS (o.n AS COUNT(*))"
    ));
    assert_eq!(
        outcome(&def, &["o.label"], &["o.n"]),
        rows(&["E-open|1", "E-paid|1", "W-paid|1"])
    );
}

#[test]
fn a_dimension_reads_its_tables_fact() {
    let def = view_ok(&format!(
        "{O} FACTS (o.amount AS amount * 10) DIMENSIONS (o.big AS amount > 400) \
         METRICS (o.n AS COUNT(*))"
    ));
    assert_eq!(
        outcome(&def, &["o.big"], &["o.n"]),
        rows(&["false|1", "true|2"])
    );
}

// --- Another table's dimension (fixture X1-X7) ---------------------------------

#[test]
fn a_metric_reads_another_tables_dimension() {
    let def = view_ok(&format!(
        "{OC} DIMENSIONS (c.tier AS 'T') \
         METRICS (o.tiers AS COUNT(DISTINCT c.tier), o.max_tier AS MAX(c.tier))"
    ));
    assert_eq!(
        outcome(&def, &[], &["o.tiers", "o.max_tier"]),
        rows(&["1|T"])
    );
}

#[test]
fn a_metric_reading_another_tables_dimension_grouped_by_it() {
    let def = view_ok(&format!(
        "{OC} DIMENSIONS (c.tier AS 'T') \
         METRICS (o.tiers AS COUNT(DISTINCT c.tier), o.max_tier AS MAX(c.tier))"
    ));
    assert_eq!(
        outcome(&def, &["c.tier"], &["o.tiers", "o.max_tier"]),
        rows(&["T|1|T"])
    );
}

#[test]
fn a_bare_name_is_not_another_tables_dimension() {
    assert_refused(
        &format!(
            "{OC} DIMENSIONS (c.tier_label AS 'T') METRICS (o.tiers AS COUNT(DISTINCT tier_label))"
        ),
        "metric 'o.tiers' reads 'tier_label', which is no column or member of table 'o' but a \
         dimension of table 'c'",
    );
}

/// A name two tables hold as a dimension is each table's own, whichever is
/// declared last: `o.tier` here, though `orders` has no `tier` column and
/// `customers` has.
#[test]
fn an_own_dimension_is_read_whichever_table_declares_the_name_last() {
    for dims in [
        "o.tier AS UPPER(status), c.tier AS tier",
        "c.tier AS tier, o.tier AS UPPER(status)",
    ] {
        let def = view_ok(&format!(
            "{OC} DIMENSIONS ({dims}) METRICS (o.tiers AS COUNT(DISTINCT tier))"
        ));
        assert_eq!(outcome(&def, &[], &["o.tiers"]), rows(&["2"]), "{dims}");
    }
}

/// A view stored before 0.22.0 may hold dimensions that read each other's
/// columns, which CREATE now refuses as a cycle: every query of it says so,
/// naming the members.
#[test]
fn a_stored_view_whose_dimensions_read_each_other_is_refused_by_name() {
    let mut def = planned(&format!(
        "{O} DIMENSIONS (o.region AS COALESCE(region, status), \
         o.status AS COALESCE(status, region)) METRICS (o.n AS COUNT(*))"
    ));
    with_columns(&mut def);
    for dims in [&["o.region"][..], &[]] {
        let err = outcome(&def, dims, &["o.n"]).unwrap_err();
        assert!(
            err.contains("members read each other in a cycle")
                && err.contains("region")
                && err.contains("re-create the view"),
            "{err}"
        );
    }
}

/// Lowering the references twice is lowering them once: a twin reads its
/// dimension's own name as the column, as the dimension does.
#[test]
fn lowering_dimension_references_twice_changes_nothing() {
    let def = view_ok(&format!(
        "{OC} DIMENSIONS (o.region AS UPPER(region), o.label AS region || '!', c.tier AS 'T') \
         METRICS (o.tiers AS COUNT(DISTINCT c.tier))"
    ));
    let once = super::dim_refs::lower_dimension_references(&def).into_owned();
    let twice = super::dim_refs::lower_dimension_references(&once).into_owned();
    let exprs = |d: &SemanticViewDefinition| {
        d.dimensions
            .iter()
            .map(|m| m.expr.clone())
            .chain(d.facts.iter().map(|f| f.expr.clone()))
            .chain(d.metrics.iter().map(|m| m.expr.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(exprs(&twice), exprs(&once));
    assert_eq!(twice.facts.len(), once.facts.len());
}

#[test]
fn a_metric_on_the_one_side_cannot_read_a_dimension_of_the_many_side() {
    assert_refused(
        &format!(
            "{OC} DIMENSIONS (o.region AS UPPER(region)) \
             METRICS (c.order_regions AS COUNT(DISTINCT o.region))"
        ),
        "does not reach table 'o'",
    );
}

#[test]
fn a_metric_cannot_read_another_tables_column() {
    assert_refused(
        &format!("{OC} DIMENSIONS (c.tier AS 'T') METRICS (o.names AS COUNT(DISTINCT c.name))"),
        "c.name",
    );
}

#[test]
fn a_metric_mixes_its_column_with_another_tables_dimension() {
    let def = view_ok(&format!(
        "{OC} DIMENSIONS (c.bonus AS 1) METRICS (o.total AS SUM(o.amount + c.bonus))"
    ));
    assert_eq!(outcome(&def, &[], &["o.total"]), rows(&["183.00"]));
}

#[test]
fn a_dimension_reads_another_tables_dimension() {
    let def = view_ok(&format!(
        "{OC} DIMENSIONS (c.tier AS 'T', o.cust_tier AS c.tier) METRICS (o.n AS COUNT(*))"
    ));
    assert_eq!(outcome(&def, &["o.cust_tier"], &["o.n"]), rows(&["T|3"]));
}

#[test]
fn a_fact_reads_another_tables_dimension() {
    let def = view_ok(&format!(
        "{OC} FACTS (o.tier_len AS LENGTH(c.tier)) DIMENSIONS (c.tier AS 'T') \
         METRICS (o.total_len AS SUM(tier_len))"
    ));
    assert_eq!(outcome(&def, &[], &["o.total_len"]), rows(&["3"]));
}

// --- Name lists (fixture W2, W3) ------------------------------------------------

#[test]
fn non_additive_by_names_a_dimension() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.created_at AS DATE '2024-01-01') \
         METRICS (o.latest NON ADDITIVE BY (created_at DESC NULLS LAST) AS SUM(amount))"
    ));
    assert_eq!(outcome(&def, &[], &["o.latest"]), rows(&["180.00"]));
}

#[test]
fn partition_by_excluding_names_a_dimension() {
    let def = view_ok(&format!(
        "{O} DIMENSIONS (o.region AS 'X', o.created_at AS created_at) \
         METRICS (o.total AS SUM(amount), \
         o.running AS SUM(o.total) OVER (PARTITION BY EXCLUDING created_at ORDER BY created_at))"
    ));
    assert_eq!(
        outcome(&def, &["o.region", "o.created_at"], &["o.running"]),
        rows(&[
            "X|2024-01-05|100.00",
            "X|2024-02-01|150.00",
            "X|2024-02-03|180.00"
        ])
    );
}
