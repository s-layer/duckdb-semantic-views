//! Members of different tables that share a name (Snowflake parity, fixture
//! `names` in `_notes/names/`).
//!
//! Tables `c` (customers) and `o` (orders) each hold a dimension `region`, a
//! fact `amount`, and metrics `cnt` and `total`. Each table's members read
//! their own table's member when they name it bare, and a query names one
//! with its table. Every case runs the expansion against an in-memory
//! `DuckDB` and checks the numbers, which differ by table, so a member read
//! from the wrong table shows.

use super::*;
use crate::expand::test_helpers::TestFixtureExt;
use crate::model::{Cardinality, Join, SemanticViewDefinition};

fn def() -> SemanticViewDefinition {
    SemanticViewDefinition {
        joins: vec![Join {
            table: "c".to_string(),
            from_alias: "o".to_string(),
            fk_columns: vec!["c_id".to_string()],
            ref_columns: vec!["c_id".to_string()],
            name: Some("o_to_c".to_string()),
            cardinality: Cardinality::ManyToOne,
            asof: None,
            range_end: None,
            generated_name: false,
        }],
        table_columns: [
            ("c", &["c_id", "region", "credit"][..]),
            ("o", &["o_id", "c_id", "region", "amount"][..]),
        ]
        .into_iter()
        .map(|(t, cols)| {
            (
                t.to_string(),
                cols.iter().map(ToString::to_string).collect(),
            )
        })
        .collect(),
        ..Default::default()
    }
    .with_table("c", "sn_c", &["c_id"])
    .with_table("o", "sn_o", &["o_id"])
    // Each reads its own table's column of its own name.
    .with_dimension("region", "region", Some("c"))
    .with_dimension("region", "region", Some("o"))
    .with_fact("amount", "credit", "c")
    .with_fact("amount", "amount", "o")
    .with_metric("cnt", "COUNT(*)", Some("c"))
    .with_metric("cnt", "COUNT(*)", Some("o"))
    // Bare `amount`: each table's own fact.
    .with_metric("total", "SUM(amount)", Some("c"))
    .with_metric("total", "SUM(amount)", Some("o"))
    // An order's customer's region: `c`'s dimension, named with its table.
    .with_dimension("cust_region", "c.region", Some("o"))
    .with_metric("per_customer", "o.total / c.cnt", None)
}

/// Customers 1 (EU, credit 1000), 2 (US, 2000), 3 (EU, 4000); orders 10 and
/// 11 of customer 1 shipping to US and EU, 12 of customer 2 to US.
fn db() -> duckdb::Connection {
    let conn = duckdb::Connection::open_in_memory().expect("in-memory DuckDB");
    conn.execute_batch(
        "CREATE TABLE sn_c (c_id INT, region VARCHAR, credit INT); \
         CREATE TABLE sn_o (o_id INT, c_id INT, region VARCHAR, amount INT); \
         INSERT INTO sn_c VALUES (1, 'EU', 1000), (2, 'US', 2000), (3, 'EU', 4000); \
         INSERT INTO sn_o VALUES (10, 1, 'US', 100), (11, 1, 'EU', 50), (12, 2, 'US', 70);",
    )
    .expect("load the fixture");
    conn
}

fn request(dims: &[&str], mets: &[&str], where_clause: Option<&str>) -> QueryRequest {
    QueryRequest {
        where_clause: where_clause.map(str::to_string),
        facts: vec![],
        dimensions: dims.iter().map(|d| DimensionName::new(*d)).collect(),
        metrics: mets.iter().map(|m| MetricName::new(*m)).collect(),
    }
}

/// Expand and run; `Ok(rows)` as sorted `a|b|…` strings, or `Err(message)`.
fn outcome(
    dims: &[&str],
    mets: &[&str],
    where_clause: Option<&str>,
) -> Result<Vec<String>, String> {
    outcome_of(&def(), dims, mets, where_clause)
}

fn outcome_of(
    def: &SemanticViewDefinition,
    dims: &[&str],
    mets: &[&str],
    where_clause: Option<&str>,
) -> Result<Vec<String>, String> {
    let req = request(dims, mets, where_clause);
    let sql = expand("sn", def, &req).map_err(|e| e.to_string())?;
    let cols = output_column_names("sn", def, &req).map_err(|e| e.to_string())?;
    run(&sql, &cols)
}

/// As `semantic_view()` reads a request's items: an item may be an
/// expression over members (TECH-DEBT #76), lowered with the view.
fn items_outcome(
    def: &SemanticViewDefinition,
    dims: &[&str],
    mets: &[&str],
) -> Result<Vec<String>, String> {
    use crate::query::expr_items::lower_expression_items;
    use crate::query::items::{lower_shared_items, RequestItems};
    let texts = |xs: &[&str]| xs.iter().map(ToString::to_string).collect::<Vec<_>>();
    let items =
        RequestItems::parse(&texts(dims), &texts(mets), &[], &[]).map_err(|e| format!("{e:?}"))?;
    let shared = SharedNames::of(def).expect("the fixture shares names");
    let stored = lower_shared_names(def)
        .map_err(|e| e.to_string())?
        .into_owned();
    let items = lower_shared_items(&shared, &stored, items).map_err(|e| e.to_string())?;
    let lowered = lower_expression_items("sn", &stored, items, &Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let def = lowered.def.clone().unwrap_or(stored);
    let req = QueryRequest {
        where_clause: None,
        facts: vec![],
        dimensions: lowered
            .items
            .dimensions
            .iter()
            .map(|it| DimensionName::new(it.member.clone()))
            .collect(),
        metrics: lowered
            .items
            .metrics
            .iter()
            .map(|it| MetricName::new(it.member.clone()))
            .collect(),
    };
    let sql = expand("sn", &def, &req).map_err(|e| e.to_string())?;
    let sql = lowered.with_ctes(&sql);
    let cols = output_column_names("sn", &def, &req).map_err(|e| e.to_string())?;
    run(&sql, &cols)
}

/// Run `sql` against [`db`]; its rows as sorted `a|b|…` strings.
fn run(sql: &str, cols: &[String]) -> Result<Vec<String>, String> {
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

/// The ambiguity `result` fails with.
fn ambiguous<T: std::fmt::Debug>(result: Result<T, NameError>) -> AmbiguousName {
    match result {
        Err(NameError::Ambiguous(a)) => a,
        other => panic!("expected an ambiguous name, got {other:?}"),
    }
}

fn rows(rows: &[&str]) -> Result<Vec<String>, String> {
    Ok(rows.iter().map(ToString::to_string).collect())
}

fn assert_ambiguous(result: Result<Vec<String>, String>, name: &str) {
    match result {
        Err(e) => assert!(
            e.contains(&format!("ambiguous name '{name}'"))
                && e.contains(&format!("c.{name} or o.{name}")),
            "expected '{name}' to be ambiguous, got: {e}"
        ),
        Ok(rows) => panic!("expected '{name}' to be ambiguous, got rows {rows:?}"),
    }
}

// --- A query names a shared member with its table (fixture Q2, Q3). --------

#[test]
fn each_tables_dimension_groups_by_its_own_column() {
    assert_eq!(
        outcome(&["o.region"], &["o.cnt"], None),
        rows(&["EU|1", "US|2"])
    );
    assert_eq!(
        outcome(&["c.region"], &["c.cnt"], None),
        rows(&["EU|2", "US|1"])
    );
}

#[test]
fn both_tables_dimensions_in_one_query() {
    assert_eq!(
        outcome(&["o.region", "c.region"], &["o.cnt"], None),
        rows(&["EU|EU|1", "US|EU|1", "US|US|1"])
    );
}

#[test]
fn both_tables_metrics_in_one_query() {
    // c.total sums the credit of each customer once: EU 1000 + 4000.
    assert_eq!(
        outcome(&["c.region"], &["o.total", "c.total"], None),
        rows(&["EU|150|5000", "US|70|2000"])
    );
}

#[test]
fn quoted_and_upper_case_spellings_name_the_same_member() {
    assert_eq!(
        outcome(&["\"O\".\"REGION\""], &["O.Cnt"], None),
        rows(&["EU|1", "US|2"])
    );
}

// --- A bare shared name is ambiguous in a query (fixture Q1, Q5-Q9). -------

#[test]
fn a_bare_shared_dimension_is_ambiguous() {
    assert_ambiguous(outcome(&["region"], &["o.cnt"], None), "region");
}

#[test]
fn a_bare_shared_metric_is_ambiguous() {
    assert_ambiguous(outcome(&["o.region"], &["cnt"], None), "cnt");
}

#[test]
fn a_bare_shared_name_in_the_predicate_is_ambiguous() {
    assert_ambiguous(
        outcome(&["o.region"], &["o.cnt"], Some("region = 'EU'")),
        "region",
    );
}

#[test]
fn a_qualified_shared_name_in_the_predicate_filters_on_that_table() {
    // Orders of EU customers: 10 (US) and 11 (EU).
    assert_eq!(
        outcome(&["o.region"], &["o.cnt"], Some("c.region = 'EU'")),
        rows(&["EU|1", "US|1"])
    );
    // Orders shipping to the EU: 11, of customer 1 (EU).
    assert_eq!(
        outcome(&["c.region"], &["o.cnt"], Some("o.region = 'EU'")),
        rows(&["EU|1"])
    );
}

#[test]
fn a_name_on_a_table_that_does_not_hold_it_is_unknown() {
    let def = def().with_table("x", "sn_x", &["x_id"]);
    let err = expand("sn", &def, &request(&["x.region"], &["o.cnt"], None)).unwrap_err();
    assert!(
        err.to_string().contains("unknown dimension 'x.region'"),
        "{err}"
    );
}

// --- Each table's expressions read its own member (fixture R4). ------------

#[test]
fn a_dimension_reads_another_tables_dimension_named_with_its_table() {
    assert_eq!(
        outcome(&["o.cust_region"], &["o.cnt"], None),
        rows(&["EU|2", "US|1"])
    );
}

#[test]
fn a_derived_metric_reads_qualified_shared_metrics() {
    // EU: (100 + 50) / 2 customers; US: 70 / 1.
    assert_eq!(
        outcome(&["c.region"], &["per_customer"], None),
        rows(&["EU|75.0", "US|70.0"])
    );
}

// A table's own dimension of a shared name is that dimension in the table's
// own expressions, bare or named with the table, and a member may read
// another table's dimension named with its table (TECH-DEBT #116, Snowflake
// fixture `refs`). Each dimension here is redefined to differ from its column,
// so each answer shows which one was read. Each case has a view of its own: a
// window member is lowered for every query, so one would hide the others.

/// `def()` with `table`'s `region` dimension written as `expr`.
fn with_region(mut def: SemanticViewDefinition, table: &str, expr: &str) -> SemanticViewDefinition {
    let d = def
        .dimensions
        .iter_mut()
        .find(|d| d.name == "region" && d.source_table.as_deref() == Some(table))
        .expect("the fixture's region");
    d.expr = expr.to_string();
    def
}

#[test]
fn a_window_dimension_reads_its_tables_own_dimension() {
    let def = with_region(def(), "o", "'r-' || region").with_dimension(
        "ship_max",
        "MAX(o.region) OVER ()",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.ship_max"], &["o.cnt"], None),
        rows(&["r-US|3"])
    );
}

#[test]
fn a_dimension_reads_its_tables_own_dimension_bare() {
    let def = with_region(def(), "o", "'r-' || region").with_dimension(
        "region_lc",
        "lower(region)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.region_lc"], &["o.cnt"], None),
        rows(&["r-eu|1", "r-us|2"])
    );
}

#[test]
fn a_dimension_reads_its_tables_own_dimension_qualified() {
    let def = with_region(def(), "o", "'r-' || region").with_dimension(
        "region_uc",
        "upper(o.region)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.region_uc"], &["o.cnt"], None),
        rows(&["R-EU|1", "R-US|2"])
    );
}

#[test]
fn a_dimension_of_a_shared_name_reads_its_own_column() {
    // `o.region AS 'r-' || region`: its own name in its own expression is
    // `o`'s column, not `c`'s dimension nor itself.
    let def = with_region(def(), "o", "'r-' || region");
    assert_eq!(
        outcome_of(&def, &["o.region"], &["o.cnt"], None),
        rows(&["r-EU|1", "r-US|2"])
    );
}

#[test]
fn a_metric_reads_its_tables_own_dimension() {
    let def = with_region(def(), "o", "'r-' || region").with_metric(
        "ship_region",
        "MAX(region)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &[], &["o.ship_region"], None),
        rows(&["r-US"])
    );
}

#[test]
fn a_metric_reads_another_tables_dimension_of_a_shared_name() {
    // Orders 10, 11 of customer 1 (EU), 12 of customer 2 (US): `c`'s
    // dimension, not `o`'s (US, EU, US).
    let def = with_region(def(), "c", "'c-' || region").with_metric(
        "cust_regions",
        "STRING_AGG(c.region, ',' ORDER BY c.region)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &[], &["o.cust_regions"], None),
        rows(&["c-EU,c-EU,c-US"])
    );
}

// --- Expression items (TECH-DEBT #76). ---------------------------------------

#[test]
fn an_expression_item_reads_a_shared_fact_of_the_table_it_names() {
    // Orders' amounts 100, 50, 70; customers' credit 1000, 2000 (customer 3
    // has no order).
    assert_eq!(
        items_outcome(&def(), &["o.amount * 2 AS a2"], &["o.cnt"]),
        rows(&["100|1", "140|1", "200|1"])
    );
    assert_eq!(
        items_outcome(&def(), &["c.amount + 1 AS c1"], &["c.cnt"]),
        rows(&["1001|1", "2001|1", "4001|1"])
    );
}

/// Not only a shared name: a fact declared with a quoted name is stored
/// quoted, and an expression item named it quoted twice over.
#[test]
fn an_expression_item_reads_a_fact_declared_with_a_quoted_name() {
    let def = def().with_fact("\"Big Amount\"", "amount * 10", "o");
    assert_eq!(
        items_outcome(&def, &["o.\"Big Amount\" + 1 AS b"], &["o.cnt"]),
        rows(&["1001|1", "501|1", "701|1"])
    );
}

#[test]
fn an_expression_item_over_shared_metrics_reads_each_tables_metric() {
    // Orders' total 220 plus customers' count 3.
    assert_eq!(
        items_outcome(&def(), &[], &["o.total + c.cnt AS x"]),
        rows(&["223"])
    );
}

/// As for a fact: a metric declared with a quoted name is stored quoted.
#[test]
fn an_expression_item_over_a_metric_declared_with_a_quoted_name() {
    let def = def().with_metric("\"Order Count\"", "COUNT(*)", Some("o"));
    assert_eq!(
        items_outcome(&def, &[], &["o.\"Order Count\" * 10 AS n"]),
        rows(&["30"])
    );
}

#[test]
fn a_shared_fact_listed_in_dimensions_groups_by_its_tables_value() {
    assert_eq!(
        items_outcome(&def(), &["o.amount"], &["o.cnt"]),
        rows(&["100|1", "50|1", "70|1"])
    );
}

// --- The lowering itself. ---------------------------------------------------

#[test]
fn a_view_without_shared_names_is_not_copied() {
    let def = orders_view_without_shared_names();
    assert!(matches!(
        lower_shared_names(&def).unwrap(),
        std::borrow::Cow::Borrowed(_)
    ));
    assert!(SharedNames::of(&def).is_none());
}

fn orders_view_without_shared_names() -> SemanticViewDefinition {
    super::test_helpers::orders_view()
}

#[test]
fn shared_members_take_internal_names_and_references_follow() {
    let declared = def();
    let lowered = lower_shared_names(&declared).unwrap();
    let dim = |table: &str, name: &str| {
        lowered
            .dimensions
            .iter()
            .find(|d| d.source_table.as_deref() == Some(table) && d.name == name)
            .unwrap_or_else(|| panic!("no dimension {name} on {table}: {:?}", lowered.dimensions))
            .clone()
    };
    // A member's own name in its expression is its column.
    assert_eq!(dim("o", "\"o.region\"").expr, "region");
    assert_eq!(dim("o", "cust_region").expr, "c.\"c.region\"");
    let metric = |name: &str| {
        lowered
            .metrics
            .iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("no metric {name}"))
            .expr
            .clone()
    };
    assert_eq!(metric("\"o.total\""), "SUM(\"o.amount\")");
    assert_eq!(metric("\"c.total\""), "SUM(\"c.amount\")");
    assert_eq!(metric("per_customer"), "o.\"o.total\" / c.\"c.cnt\"");
    // Lowered once, nothing is shared any more.
    assert!(SharedNames::of(&lowered).is_none());
}

#[test]
fn a_derived_metric_naming_a_shared_name_bare_is_refused() {
    let def = def().with_metric("bad", "total / 2", None);
    let err = ambiguous(lower_shared_names(&def));
    assert_eq!(err.context.as_deref(), Some("derived metric 'bad'"));
    assert_eq!(err.tables, vec!["c".to_string(), "o".to_string()]);
    assert_eq!(err.choices(), "c.total or o.total");
}

/// `def()` with `o`'s `region` moved to a third table `s`, which orders
/// reference: `region` is then on `c` and `s`, not on `o`.
fn def_without_an_order_region() -> SemanticViewDefinition {
    let mut def = def().with_table("s", "sn_s", &["s_id"]);
    def.dimensions
        .iter_mut()
        .find(|d| d.name == "region" && d.source_table.as_deref() == Some("o"))
        .expect("the fixture's region")
        .source_table = Some("s".to_string());
    def.joins.push(Join {
        table: "s".to_string(),
        from_alias: "o".to_string(),
        fk_columns: vec!["s_id".to_string()],
        ref_columns: vec!["s_id".to_string()],
        name: Some("o_to_s".to_string()),
        cardinality: Cardinality::ManyToOne,
        asof: None,
        range_end: None,
        generated_name: false,
    });
    def
}

/// A name list names members, so a bare shared name that the metric's table
/// holds no member of is ambiguous, as a query's would be.
#[test]
fn non_additive_by_a_shared_name_the_table_lacks_is_ambiguous() {
    let mut def = def_without_an_order_region().with_metric("bal", "SUM(amount)", Some("o"));
    def.metrics.last_mut().unwrap().non_additive_by = vec![crate::model::NonAdditiveDim {
        dimension: "region".to_string(),
        ..Default::default()
    }];
    let err = ambiguous(lower_shared_names(&def));
    assert_eq!(err.context.as_deref(), Some("metric 'bal'"));
    assert_eq!(err.choices(), "c.region or s.region");
}

#[test]
fn a_window_partition_by_a_shared_name_the_table_lacks_is_ambiguous() {
    let mut def = def_without_an_order_region().with_metric("run", "SUM(o.total)", Some("o"));
    def.metrics.last_mut().unwrap().window_spec = Some(crate::model::WindowSpec {
        window_function: "SUM".to_string(),
        inner_metric: "o.total".to_string(),
        extra_args: vec![],
        excluding_dims: vec!["region".to_string()],
        partition_dims: vec![],
        order_by: vec![],
        frame_clause: None,
    });
    let err = ambiguous(lower_shared_names(&def));
    assert_eq!(err.context.as_deref(), Some("metric 'run'"));
    assert_eq!(err.choices(), "c.region or s.region");
}

#[test]
fn a_materialization_naming_a_shared_name_bare_is_refused() {
    let bare = def().with_materialization("m", "agg", &["region"], &["o.cnt"]);
    let err = ambiguous(lower_shared_names(&bare));
    assert_eq!(err.context.as_deref(), Some("materialization 'm'"));
    // Named with its table, an entry becomes the internal name, and the
    // table's column is the declared name.
    let def = def().with_materialization("m", "agg", &["o.region"], &["o.cnt"]);
    let lowered = lower_shared_names(&def).unwrap();
    let mat = &lowered.materializations[0];
    assert_eq!(mat.dimensions, vec!["\"o.region\""]);
    assert_eq!(mat.metrics, vec!["\"o.cnt\""]);
    assert_eq!(
        mat.columns,
        vec![
            ("\"o.region\"".to_string(), "region".to_string()),
            ("\"o.cnt\"".to_string(), "cnt".to_string())
        ]
    );
}

/// A materialization of shared members, named with their tables, serves the
/// query that names the same members.
#[test]
fn a_materialization_of_shared_members_serves_their_query() {
    let def = def().with_materialization("m", "sn_agg", &["o.region"], &["o.cnt"]);
    let sql = expand("sn", &def, &request(&["o.region"], &["o.cnt"], None)).unwrap();
    assert!(sql.contains("sn_agg"), "{sql}");
    // The table's columns are the declared names.
    let conn = db();
    conn.execute_batch("CREATE TABLE sn_agg AS SELECT 'EU' AS region, 901 AS cnt")
        .unwrap();
    let cols = output_column_names("sn", &def, &request(&["o.region"], &["o.cnt"], None)).unwrap();
    let probe = format!(
        "SELECT {} FROM ({sql}) q",
        cols.iter()
            .map(|c| format!("q.{}", quote_ident(c)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let row: (String, i32) = conn
        .query_row(&probe, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap_or_else(|e| panic!("{e}\n{probe}"));
    assert_eq!(row, ("EU".to_string(), 901));
    // The other table's members of those names are another query.
    let sql = expand("sn", &def, &request(&["c.region"], &["c.cnt"], None)).unwrap();
    assert!(!sql.contains("sn_agg"), "{sql}");
}

/// Not only shared names: a materialization may name a member with its
/// table, as a query may.
#[test]
fn a_materialization_naming_members_with_their_tables_serves_their_query() {
    let def = orders_view_without_shared_names();
    let dim = def.dimensions[0].clone();
    let met = def.metrics[0].clone();
    let table = dim
        .source_table
        .clone()
        .unwrap_or_else(|| def.tables[0].alias.clone());
    let mtable = met
        .source_table
        .clone()
        .unwrap_or_else(|| def.tables[0].alias.clone());
    let qd = format!("{table}.{}", dim.name);
    let qm = format!("{mtable}.{}", met.name);
    let def = def.with_materialization("m", "agg_t", &[qd.as_str()], &[qm.as_str()]);
    let sql = expand("sn", &def, &request(&[&dim.name], &[&met.name], None)).unwrap();
    assert!(sql.contains("agg_t"), "{sql}");
}

#[test]
fn a_member_declared_without_a_table_belongs_to_the_first() {
    // `c` is the first table: a table-less `segment` shares its name with
    // `o.segment`, and its bare reference in `c`'s own metric is its own.
    let def = def()
        .with_dimension("segment", "region", None)
        .with_dimension("segment", "region", Some("o"));
    let shared = SharedNames::of(&def).unwrap();
    assert_eq!(
        shared.written("\"c.segment\"").as_deref(),
        Some("c.segment")
    );
    assert_eq!(shared.display("o.segment"), Some("segment"));
    assert!(shared.display("segment").is_none());
}

#[test]
fn query_text_lowering_keeps_subqueries_and_wildcards() {
    let shared = SharedNames::of(&def()).unwrap();
    assert_eq!(shared.lower_query_text("o.*").unwrap(), "o.*");
    assert_eq!(
        shared
            .lower_query_text("o.region IN (SELECT region FROM t)")
            .unwrap(),
        "o.\"o.region\" IN (SELECT region FROM t)"
    );
    // A struct field of a member keeps its path.
    assert_eq!(
        shared.lower_query_text("o.region.field").unwrap(),
        "o.\"o.region\".field"
    );
}

/// A lambda's parameter is its own name in a query item or `WHERE` too, as in
/// a member expression (`member_expression_references`): not a bare shared
/// name, so not ambiguous.
#[test]
fn query_text_lowering_leaves_a_lambda_parameter_of_a_shared_name() {
    let shared = SharedNames::of(&def()).unwrap();
    let text = "list_transform([o.region], lambda region: region || '!')[1] = 'EU!'";
    assert_eq!(
        shared.lower_query_text(text).unwrap(),
        "list_transform([o.\"o.region\"], lambda region: region || '!')[1] = 'EU!'"
    );
}

/// A table may hold a member declared under the quoted name an internal name
/// would take (`"o.region"`, `dotted_member_names.test`): the internal name
/// steps aside, and each reference still reads its own member.
#[test]
fn an_internal_name_never_takes_a_declared_name() {
    let def = def().with_dimension("\"o.region\"", "'declared'", Some("o"));
    let lowered = lower_shared_names(&def).unwrap();
    let names: Vec<&str> = lowered
        .dimensions
        .iter()
        .filter(|d| d.source_table.as_deref() == Some("o"))
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, vec!["\"o.region~2\"", "cust_region", "\"o.region\""]);
    let shared = SharedNames::of(&def).unwrap();
    assert_eq!(shared.display("o.region~2"), Some("region"));
    assert!(shared.display("o.region").is_none());
    let req = request(&["o.\"o.region\"", "o.region"], &["o.cnt"], None);
    let sql = expand("sn", &def, &req).unwrap();
    let conn = db();
    let rows: Vec<String> = conn
        .prepare(&format!(
            "SELECT concat_ws('|', q.\"o.region\", q.\"o.region~2\", q.\"o.cnt\") FROM ({sql}) q ORDER BY 1"
        ))
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, vec!["declared|EU|1", "declared|US|2"]);
}

/// Ossie scopes names to their dataset too, so a view whose tables share
/// names exports and reads back as itself, in both versions.
#[test]
fn shared_names_round_trip_through_ossie() {
    use crate::render_ossie::{render_ossie_export, OssieVersion};
    let def = def();
    let members = |d: &SemanticViewDefinition| {
        let mut out: Vec<String> = d
            .dimensions
            .iter()
            .map(|x| format!("dim {:?}.{} = {}", x.source_table, x.name, x.expr))
            .chain(
                d.facts
                    .iter()
                    .map(|x| format!("fact {:?}.{} = {}", x.source_table, x.name, x.expr)),
            )
            .chain(
                d.metrics
                    .iter()
                    .map(|x| format!("metric {:?}.{} = {}", x.source_table, x.name, x.expr)),
            )
            .collect();
        out.sort();
        out
    };
    for version in [OssieVersion::V0_1_1, OssieVersion::V0_3_0] {
        let yaml = render_ossie_export("sn", &def, version).unwrap();
        let back = crate::import_ossie::definition_from_ossie("sn", &yaml)
            .unwrap_or_else(|e| panic!("{e}\n{yaml}"));
        assert_eq!(members(&back), members(&def), "{yaml}");
    }
}

/// A comment is no name: a shared name in one is neither ambiguous nor
/// rewritten, and an apostrophe in one opens no string.
#[test]
fn query_text_lowering_skips_comments() {
    let shared = SharedNames::of(&def()).unwrap();
    assert_eq!(
        shared
            .lower_query_text("o.region = 'EU' /* not the customer region */")
            .unwrap(),
        "o.\"o.region\" = 'EU' /* not the customer region */"
    );
    assert_eq!(
        shared.lower_query_text("o.cnt -- per region").unwrap(),
        "o.\"o.cnt\" -- per region"
    );
}

#[test]
fn an_apostrophe_in_a_comment_hides_no_name() {
    let shared = SharedNames::of(&def()).unwrap();
    let err = ambiguous(shared.lower_query_text("o.region = 'x' -- customer's\nOR region = 'y'"));
    assert_eq!(err.name, "region");
}

#[test]
fn a_comment_in_a_derived_metric_names_nothing() {
    let def = def().with_metric("per_cnt", "o.total / c.cnt -- per cnt", None);
    let lowered = lower_shared_names(&def).unwrap();
    let m = lowered
        .metrics
        .iter()
        .find(|m| m.name == "per_cnt")
        .unwrap();
    assert_eq!(m.expr, "o.\"o.total\" / c.\"c.cnt\" -- per cnt");
}

/// The choices an ambiguity offers can be written back as they read.
#[test]
fn the_choices_quote_a_name_that_needs_it() {
    let err = AmbiguousName {
        name: "Order Date".to_string(),
        tables: vec!["c".to_string(), "o".to_string()],
        context: None,
    };
    assert_eq!(err.choices(), "c.\"Order Date\" or o.\"Order Date\"");
}

/// Each table's `total` reads its own `amount`, so each stays on its dataset
/// in the 0.3.0 export, rather than moving to the model as if it read the
/// other table's.
#[test]
fn shared_table_metrics_stay_on_their_datasets_in_the_ossie_export() {
    use crate::render_ossie::{render_ossie_export, OssieVersion};
    let yaml = render_ossie_export("sn", &def(), OssieVersion::V0_3_0).unwrap();
    let doc: serde_json::Value = yaml_serde::from_str(&yaml).unwrap();
    let names = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .map(|m| m["name"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    for ds in doc["datasets"].as_array().unwrap() {
        assert_eq!(names(&ds["metrics"]), ["cnt", "total"], "{yaml}");
    }
    assert_eq!(names(&doc["metrics"]), ["per_customer"], "{yaml}");
}

// --- An internal name is no name a statement can write (PR #400 review). ---

fn assert_names_no_member(result: Result<Vec<String>, String>, written: &str, member: &str) {
    match result {
        Err(e) => assert!(
            e.contains(&format!("'{written}', which names no member"))
                && e.contains(&format!("name the member with its table: {member}")),
            "expected '{written}' to name no member, got: {e}"
        ),
        Ok(rows) => panic!("expected '{written}' to name no member, got rows {rows:?}"),
    }
}

#[test]
fn an_internal_name_as_one_identifier_is_no_dimension() {
    assert_names_no_member(
        outcome(&["\"o.region\""], &["o.cnt"], None),
        "\"o.region\"",
        "o.region",
    );
}

#[test]
fn an_internal_name_as_one_identifier_is_no_metric() {
    assert_names_no_member(
        outcome(&["o.region"], &["\"O.CNT\""], None),
        "\"O.CNT\"",
        "o.cnt",
    );
}

#[test]
fn an_internal_name_as_one_identifier_is_no_member_in_the_predicate() {
    assert_names_no_member(
        outcome(&["o.region"], &["o.cnt"], Some("\"c.region\" = 'EU'")),
        "\"c.region\"",
        "c.region",
    );
}

#[test]
fn an_internal_name_as_one_identifier_is_no_expression_item() {
    assert_names_no_member(
        items_outcome(&def(), &["\"o.region\""], &["o.cnt"]),
        "\"o.region\"",
        "o.region",
    );
}

#[test]
fn a_member_expression_naming_an_internal_name_is_refused() {
    let def = def().with_dimension("odd", "upper(\"o.region\")", Some("o"));
    let err = lower_shared_names(&def).unwrap_err().to_string();
    assert!(
        err.contains("dimension 'odd' names '\"o.region\"', which names no member"),
        "{err}"
    );
}

#[test]
fn an_internal_name_avoids_a_column_of_that_spelling() {
    let mut def = def();
    for (table, cols) in &mut def.table_columns {
        if table == "c" {
            cols.push("o.region".to_string());
        }
    }
    let shared = SharedNames::of(&def).expect("the fixture shares names");
    let internal: Vec<&str> = shared
        .renames()
        .filter(|((t, n), _)| t == "o" && n == "region")
        .map(|(_, i)| i)
        .collect();
    assert_eq!(internal, ["\"o.region~2\""]);
}

#[test]
fn an_error_names_shared_members_with_their_tables() {
    let shared = SharedNames::of(&def()).expect("the fixture shares names");
    let stored = lower_shared_names(&def()).unwrap().into_owned();
    let err = expand("sn", &stored, &request(&["regoin"], &["o.cnt"], None)).unwrap_err();
    assert_eq!(
        shared.relabel(&err.to_string()),
        "semantic view 'sn': unknown dimension 'regoin'. \
         Available: [c.region, o.region, cust_region]"
    );
    // A lowered qualified reference (`o."o.region"`) reads as written too.
    assert_eq!(
        shared.relabel("reads o.\"o.region\" and \"c.cnt\""),
        "reads o.region and c.cnt"
    );
}

// --- Release review of 0.22.0 (F1-F3). ------------------------------------

/// A materialization's table holds one column per declared name, so an
/// entry listing two members of one name (`o.region`, `c.region`) cannot be
/// served: `CREATE` refuses it, naming both.
#[test]
fn a_materialization_naming_two_members_of_one_name_is_refused() {
    let mut both =
        def().with_materialization("both", "sn_agg", &["o.region", "c.region"], &["o.cnt"]);
    let err = crate::graph::check_for_create(&mut both).unwrap_err();
    assert_eq!(
        err.message,
        "materialization 'both' names o.region and c.region, which its table would hold \
         in one column 'region'; list them in separate materializations"
    );
    // Metrics too.
    let mut metrics = def().with_materialization("m", "sn_agg", &["o.region"], &["o.cnt", "c.cnt"]);
    let err = crate::graph::check_for_create(&mut metrics).unwrap_err();
    assert!(
        err.message
            .starts_with("materialization 'm' names o.cnt and c.cnt"),
        "{}",
        err.message
    );
    // One member of each name is served as before.
    let mut one = def().with_materialization("m", "sn_agg", &["o.region"], &["c.cnt"]);
    crate::graph::check_for_create(&mut one).unwrap();
    // A dimension and a metric of one name clash too: one column `tier`.
    let mut kinds = def()
        .with_dimension("tier", "region", Some("o"))
        .with_metric("tier", "COUNT(*)", Some("c"))
        .with_materialization("k", "sn_agg", &["o.tier"], &["c.tier"]);
    let err = crate::graph::check_for_create(&mut kinds).unwrap_err();
    assert!(
        err.message
            .starts_with("materialization 'k' names o.tier and c.tier"),
        "{}",
        err.message
    );
}

/// A window metric whose inner metric is a shared metric written with its
/// table (`SUM(o.total) OVER (...)`, as Snowflake's `GET_DDL` writes it).
fn with_window(
    def: SemanticViewDefinition,
    inner: &str,
    excluding: &[&str],
    partition: &[&str],
) -> SemanticViewDefinition {
    let clause = if excluding.is_empty() {
        format!("PARTITION BY {}", partition.join(", "))
    } else {
        format!("PARTITION BY EXCLUDING {}", excluding.join(", "))
    };
    let mut def = def.with_metric("run", &format!("SUM({inner}) OVER ({clause})"), Some("o"));
    def.metrics.last_mut().unwrap().window_spec = Some(crate::model::WindowSpec {
        window_function: "SUM".to_string(),
        inner_metric: inner.to_string(),
        extra_args: vec![],
        excluding_dims: excluding.iter().map(ToString::to_string).collect(),
        partition_dims: partition.iter().map(ToString::to_string).collect(),
        order_by: vec![],
        frame_clause: None,
    });
    def
}

#[test]
fn a_window_over_a_shared_metric_named_with_its_table_excluding_a_dimension() {
    // o.total by ship region: US 170, EU 50; excluding the region, 220.
    let def = with_window(def(), "o.total", &["o.region"], &[]);
    assert_eq!(
        outcome_of(&def, &["o.region"], &["o.run"], None),
        rows(&["EU|220", "US|220"])
    );
}

#[test]
fn a_window_over_a_shared_metric_named_with_its_table_by_another_tables_dimension() {
    // Orders by (ship region, customer region): (US, EU) 100, (EU, EU) 50,
    // (US, US) 70; summed by customer region: EU 150, US 70.
    let def = with_window(def(), "o.total", &[], &["c.region"]);
    assert_eq!(
        outcome_of(&def, &["o.region", "c.region"], &["o.run"], None),
        rows(&["EU|EU|150", "US|EU|150", "US|US|70"])
    );
}

#[test]
fn a_window_over_another_tables_shared_metric_named_with_its_table() {
    // c.total is customers' credit: by customer region EU 5000, US 2000;
    // partitioned by the customer region, each row keeps its own.
    let def = with_window(def(), "c.total", &[], &["c.region"]);
    assert_eq!(
        outcome_of(&def, &["c.region"], &["o.run"], None),
        rows(&["EU|5000", "US|2000"])
    );
}

/// A name inside a subquery of a member's expression is the subquery's own
/// column, not a member: the order's region is in the outer text only.
#[test]
fn a_shared_name_inside_an_in_subquery_is_the_subquerys_column() {
    // Customers with credit 2000 live in US: orders 10 and 12 ship there.
    let def = def().with_dimension(
        "vip",
        "region IN (SELECT region FROM sn_c WHERE credit = 2000)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.vip"], &["o.cnt"], None),
        rows(&["false|1", "true|2"])
    );
}

#[test]
fn a_shared_name_inside_a_scalar_subquery_is_the_subquerys_column() {
    let def = def().with_dimension("top", "(SELECT max(region) FROM sn_c)", Some("o"));
    assert_eq!(
        outcome_of(&def, &["o.top"], &["o.cnt"], None),
        rows(&["US|3"])
    );
}

#[test]
fn a_lambda_parameter_of_a_shared_name_is_the_lambdas_own() {
    let def = def().with_dimension(
        "bang",
        "list_transform(['a'], lambda region: region || '!')[1]",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.bang"], &["o.cnt"], None),
        rows(&["a!|3"])
    );
}

// --- A shared member named after a keyword (`order`). ---------------------
//
// A text that is only a name (a request item, a name list) names a member
// even when the name is a keyword: the keyword rule of member expressions
// (`member_expression_references`) applies inside an expression only.

/// [`def`] with a dimension `order` on both tables.
fn def_with_a_keyword_shared_name() -> SemanticViewDefinition {
    def()
        .with_dimension("order", "o_id", Some("o"))
        .with_dimension("order", "c_id", Some("c"))
}

/// As [`assert_ambiguous`], for `order`, which the message quotes as the
/// keyword it is: `c."order" or o."order"`.
fn assert_order_ambiguous(result: Result<Vec<String>, String>) {
    match result {
        Err(e) => assert!(
            e.contains("'order', which is a member of more than one table")
                && e.contains(r#"c."order" or o."order""#),
            "expected 'order' to be ambiguous, got: {e}"
        ),
        Ok(rows) => panic!("expected 'order' to be ambiguous, got rows {rows:?}"),
    }
}

#[test]
fn a_bare_keyword_named_shared_dimension_is_ambiguous() {
    assert_order_ambiguous(outcome_of(
        &def_with_a_keyword_shared_name(),
        &["order"],
        &["o.cnt"],
        None,
    ));
}

#[test]
fn a_bare_keyword_named_shared_dimension_item_is_ambiguous() {
    assert_order_ambiguous(items_outcome(
        &def_with_a_keyword_shared_name(),
        &["order"],
        &["o.cnt"],
    ));
}

#[test]
fn a_keyword_named_shared_dimension_named_with_its_table_answers() {
    assert_eq!(
        outcome_of(
            &def_with_a_keyword_shared_name(),
            &["o.order"],
            &["o.cnt"],
            None
        ),
        rows(&["10|1", "11|1", "12|1"])
    );
}

#[test]
fn non_additive_by_a_keyword_named_shared_dimension_is_lowered() {
    let mut def = def_with_a_keyword_shared_name().with_metric("bal", "SUM(amount)", Some("o"));
    def.metrics.last_mut().unwrap().non_additive_by = vec![crate::model::NonAdditiveDim {
        dimension: "order".to_string(),
        ..Default::default()
    }];
    let lowered = lower_shared_names(&def).unwrap();
    let bal = lowered.metrics.iter().find(|m| m.name == "bal").unwrap();
    assert_eq!(bal.non_additive_by[0].dimension, "\"o.order\"");
}

#[test]
fn a_materialization_naming_a_keyword_shared_name_bare_is_refused() {
    let def =
        def_with_a_keyword_shared_name().with_materialization("m", "agg", &["order"], &["o.cnt"]);
    let err = ambiguous(lower_shared_names(&def));
    assert_eq!(err.context.as_deref(), Some("materialization 'm'"));
}

/// Inside an expression the keyword is still a keyword: a metric with
/// `WITHIN GROUP (ORDER BY ...)` beside the shared `order` reads no member.
#[test]
fn a_keyword_in_an_expression_beside_a_keyword_shared_name_is_left_alone() {
    let def = def_with_a_keyword_shared_name().with_metric(
        "p50",
        "PERCENTILE_DISC(0.5) WITHIN GROUP (ORDER BY amount)",
        Some("o"),
    );
    assert_eq!(
        outcome_of(&def, &["o.region"], &["o.p50"], None),
        rows(&["EU|50", "US|70"])
    );
}
