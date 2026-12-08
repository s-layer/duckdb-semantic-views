//! Member-expression reference scoping (TECH-DEBT #52, PAR-3).
//!
//! Snowflake's [validation
//! rules](https://docs.snowflake.com/en/user-guide/views-semantic/validation-rules)
//! scope a member expression to its own logical table: "expressions can refer
//! to base table columns or other expressions on the same logical table", and
//! "cannot refer to base table columns from other tables". To reach another
//! table you declare a relationship, define a *fact* on the source table, and
//! refer to that fact — the form PAR-6 made work end to end.
//!
//! The rule was already the same here. What differed was **when** it was
//! enforced: Snowflake rejects at `CREATE`, while this extension accepted the
//! DDL and let the reference surface at query time as a `DuckDB` binder error
//! naming an unknown alias — an error about the generated SQL rather than about
//! the semantic-layer rule that was broken. This module closes that gap.

use std::collections::HashSet;

use crate::errors::ParseError;
use crate::expr_tokens::scan_references;
use crate::ident::normalize_ident_part;
use crate::model::SemanticViewDefinition;

/// Reject a member expression that names a raw column of another logical table.
///
/// For every fact, dimension, and metric expression, each **qualified**
/// reference chain (`x.y`, `x.y.z`) must have a qualifier that is either:
///
/// - the member's own `source_table` (or, for a member that declares none, the
///   base table — it sits at the root grain);
/// - not a declared table alias at all, in which case the chain is something
///   this layer does not model (a struct path root, a bound parameter, a name
///   that simply does not exist) and `DuckDB` is the right place for it to fail;
/// - the qualifier of a declared **fact** or **metric** of that name — the
///   legal cross-table forms, which must keep working: `c.cust_discount`
///   naming a fact on `c` (PAR-6), and a derived metric composing
///   `t1.metric_a + t2.metric_b`.
///
/// Anything else is a raw foreign column, and is rejected here with a message
/// naming the rule rather than the alias.
///
/// Deliberately conservative in one direction: a qualifier that matches no
/// declared table is left alone. Rejecting those would turn every expression
/// this layer cannot fully parse into a `CREATE` failure, and the whole point
/// of the check is to catch the case where the *semantic* model says the
/// reference is out of scope — which requires knowing the qualifier names a
/// table in the model.
pub fn validate_member_references(def: &SemanticViewDefinition) -> Result<(), ParseError> {
    if def.tables.is_empty() {
        return Ok(());
    }

    // Membership sets: every reference chain in every member expression is
    // tested against both, so they are hashed rather than scanned.
    let base_alias = def.tables.first().map(|t| normalize_ident_part(&t.alias));
    let table_aliases: HashSet<String> = def
        .tables
        .iter()
        .map(|t| normalize_ident_part(&t.alias))
        .collect();

    let (member_keys, dimension_keys) = qualified_member_keys(def);

    // (kind, name, source_table, the texts to check) for every member that
    // carries one. A window metric is emitted from its `WindowSpec` alone
    // (`expand::window`), so its texts are the inner metric, the function's
    // extra arguments and the frame. Its `PARTITION BY`, `PARTITION BY
    // EXCLUDING` and `ORDER BY` name dimensions, not columns: a parent's
    // `r.region` is Snowflake's form (fixture 10c, V1), and
    // `validate_window_dimensions` decides which tables they may be on. Only
    // those are left out; a raw column in an argument is still checked.
    let members = def
        .facts
        .iter()
        .map(|f| {
            (
                "fact",
                &f.name,
                f.source_table.as_ref(),
                vec![f.expr.clone()],
                false,
            )
        })
        .chain(def.dimensions.iter().map(|d| {
            (
                "dimension",
                &d.name,
                d.source_table.as_ref(),
                vec![d.expr.clone()],
                false,
            )
        }))
        .chain(def.metrics.iter().map(|m| {
            let texts = match &m.window_spec {
                Some(ws) => std::iter::once(ws.inner_metric.clone())
                    .chain(ws.extra_args.iter().cloned())
                    .chain(ws.frame_clause.iter().cloned())
                    .collect(),
                None => vec![m.expr.clone()],
            };
            (
                "metric",
                &m.name,
                m.source_table.as_ref(),
                texts,
                m.is_window(),
            )
        }));

    for (kind, name, source_table, texts, windowed_metric) in members {
        let own = source_table
            .map(|s| normalize_ident_part(s))
            .or_else(|| base_alias.clone());
        for chain in texts.iter().flat_map(|t| scan_references(t)) {
            if chain.is_bare() {
                continue; // A bare name is a column of the member's own table or a member reference.
            }
            let qualifier = chain.first_part_key();
            if own.as_deref() == Some(qualifier.as_str()) {
                continue; // A column of the member's own table.
            }
            if !table_aliases.contains(&qualifier) {
                continue; // Not a table in this model -- not ours to judge.
            }
            if member_keys.contains(&chain.key()) {
                continue; // A declared fact or metric, own-qualified: the legal cross-table form.
            }
            if dimension_keys.contains(&chain.key()) && source_table.is_some() && !windowed_metric {
                // Phase 8.2: a dimension may reference a related table's
                // dimension (`graph::dim_refs` checks which ones). Phase 8.3:
                // so may a fact holding a window function, which is computed
                // before the query, as Snowflake allows (fixture 11 W9).
                // TECH-DEBT #116: and so may any fact or metric of a table
                // (Snowflake fixture `refs` X1, X5, X7), though not a window
                // metric's arguments, which run over the aggregated rows.
                continue;
            }
            return Err(ParseError::positionless(format!(
                "semantic view: {kind} '{name}' references '{raw}', a column of \
                 table '{qualifier}', but a {kind} expression may only reference \
                 columns of its own table{own_note}. To use a value from another \
                 table, define a FACT on that table and reference the fact by \
                 name (e.g. '{qualifier}.<fact_name>').",
                raw = chain.raw.trim(),
                own_note = own
                    .as_deref()
                    .map_or_else(String::new, |o| format!(" ('{o}')")),
            )));
        }
    }

    Ok(())
}

/// The keys a qualified chain may name in a member expression: every
/// declared fact and metric under its own-qualified spelling
/// (`c.cust_discount`), and, separately, every dimension's.
fn qualified_member_keys(def: &SemanticViewDefinition) -> (HashSet<String>, HashSet<String>) {
    // A bare reference needs no entry — bare chains are not checked at all.
    let mut member_keys: HashSet<String> = HashSet::new();
    for fact in &def.facts {
        if let Some(ref src) = fact.source_table {
            member_keys.insert(normalize_ident_part(&format!("{src}.{}", fact.name)));
        }
    }
    for met in &def.metrics {
        if let Some(ref src) = met.source_table {
            member_keys.insert(normalize_ident_part(&format!("{src}.{}", met.name)));
        }
    }

    // Phase 8.2: the keys a dimension's expression may also name, another
    // table's dimension (`region.d_region_name`).
    let dimension_keys: HashSet<String> = def
        .dimensions
        .iter()
        .filter_map(|d| {
            d.source_table
                .as_ref()
                .map(|src| normalize_ident_part(&format!("{src}.{}", d.name)))
        })
        .collect();
    (member_keys, dimension_keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccessModifier, Cardinality, Dimension, Fact, Join, Metric, TableRef};

    fn table(alias: &str) -> TableRef {
        TableRef {
            alias: alias.to_string(),
            table: alias.to_string(),
            definition: None,
            pk_columns: vec!["id".to_string()],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        }
    }

    fn fact(name: &str, expr: &str, src: Option<&str>) -> Fact {
        Fact {
            name: name.to_string(),
            expr: expr.to_string(),
            source_table: src.map(str::to_string),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        }
    }

    fn dim(name: &str, expr: &str, src: Option<&str>) -> Dimension {
        Dimension {
            name: name.to_string(),
            expr: expr.to_string(),
            source_table: src.map(str::to_string),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        }
    }

    fn metric(name: &str, expr: &str, src: Option<&str>) -> Metric {
        Metric {
            name: name.to_string(),
            expr: expr.to_string(),
            source_table: src.map(str::to_string),
            output_type: None,
            using_relationships: vec![],
            comment: None,
            synonyms: vec![],
            access: AccessModifier::Public,
            non_additive_by: vec![],
            window_spec: None,
            tags: Vec::new(),
        }
    }

    fn base_def() -> SemanticViewDefinition {
        SemanticViewDefinition {
            tables: vec![table("o"), table("c")],
            joins: vec![Join {
                from_alias: "o".to_string(),
                table: "c".to_string(),
                fk_columns: vec!["customer_id".to_string()],
                ref_columns: vec!["id".to_string()],
                name: Some("o_to_c".to_string()),
                cardinality: Cardinality::ManyToOne,
                asof: None,
                range_end: None,
                generated_name: false,
            }],
            ..SemanticViewDefinition::default()
        }
    }

    /// PAR-3 / #52: the case the whole check exists for.
    #[test]
    fn rejects_a_raw_column_of_another_table() {
        let mut def = base_def();
        def.metrics = vec![metric("margin", "SUM(o.amount - c.discount)", Some("o"))];
        let err = validate_member_references(&def).unwrap_err().message;
        assert!(
            err.contains("c.discount") && err.contains("its own table"),
            "must name the offending reference and the rule: {err}"
        );
        assert!(
            err.contains("define a FACT"),
            "must point at the supported cross-table form: {err}"
        );
    }

    /// The legal cross-table form PAR-6 implemented must not be caught by it.
    #[test]
    fn accepts_a_cross_table_fact_reference() {
        let mut def = base_def();
        def.facts = vec![fact("cust_discount", "c.discount", Some("c"))];
        def.metrics = vec![metric(
            "margin",
            "SUM(o.amount - c.cust_discount)",
            Some("o"),
        )];
        assert!(validate_member_references(&def).is_ok());
    }

    /// A derived metric composing metrics that live on other tables is legal in
    /// both systems, and is computed per grain.
    #[test]
    fn accepts_a_derived_metric_over_metrics_on_other_tables() {
        let mut def = base_def();
        def.metrics = vec![
            metric("order_total", "SUM(o.amount)", Some("o")),
            metric("cust_total", "SUM(c.balance)", Some("c")),
            metric("ratio", "o.order_total / c.cust_total", None),
        ];
        assert!(validate_member_references(&def).is_ok());
    }

    /// TECH-DEBT #54's form: a dimension referencing a fact on its own table.
    #[test]
    fn accepts_a_same_table_fact_reference_in_a_dimension() {
        let mut def = base_def();
        def.facts = vec![fact("net_line", "o.amount - o.discount", Some("o"))];
        def.dimensions = vec![dim(
            "band",
            "CASE WHEN o.net_line > 0 THEN 1 END",
            Some("o"),
        )];
        assert!(validate_member_references(&def).is_ok());
    }

    /// A member with no `source_table` sits at the root grain, so the base
    /// table is its own table.
    #[test]
    fn accepts_a_base_table_column_in_a_source_less_member() {
        let mut def = base_def();
        def.metrics = vec![metric("cnt", "COUNT(o.id)", None)];
        assert!(validate_member_references(&def).is_ok());
    }

    /// A qualifier that names no declared table is not this layer's business:
    /// a struct path, a bound parameter, or simply a typo that `DuckDB` will
    /// report. Rejecting these would make the check fire on expressions the
    /// semantic model has no opinion about.
    #[test]
    fn ignores_a_qualifier_that_is_not_a_declared_table() {
        let mut def = base_def();
        def.dimensions = vec![dim("city", "o.address.city", Some("o"))];
        def.metrics = vec![metric("weird", "SUM(unknown_thing.col)", Some("o"))];
        assert!(validate_member_references(&def).is_ok());
    }

    /// Function calls are not references (`scan_references` excludes call
    /// heads), so a schema-qualified UDF must not be read as a foreign column.
    #[test]
    fn ignores_a_qualified_function_call() {
        let mut def = base_def();
        def.metrics = vec![metric("m", "SUM(c.udf(o.amount))", Some("o"))];
        assert!(
            validate_member_references(&def).is_ok(),
            "a call head is not a column reference"
        );
    }

    /// String literals are skipped by the tokenizer, so a foreign-looking name
    /// inside quotes is text, not a reference.
    #[test]
    fn ignores_a_foreign_name_inside_a_string_literal() {
        let mut def = base_def();
        def.dimensions = vec![dim("label", "'c.discount is not a ref'", Some("o"))];
        assert!(validate_member_references(&def).is_ok());
    }

    /// Phase 8.3 (fixture 11 W9): a fact holding a window function may read a
    /// related table's dimension, as a dimension may; TECH-DEBT #116
    /// (fixture `refs` X7): so may a plain fact. A column of that table that
    /// is no dimension is still refused.
    #[test]
    fn a_fact_may_read_another_tables_dimension() {
        let mut def = base_def();
        def.dimensions = vec![dim("region", "c.region", Some("c"))];
        def.facts = vec![fact(
            "rev_by_region",
            "SUM(o.amount) OVER (PARTITION BY c.region)",
            Some("o"),
        )];
        assert!(validate_member_references(&def).is_ok());
        def.facts = vec![fact("plain", "o.amount || c.region", Some("o"))];
        assert!(validate_member_references(&def).is_ok());
        def.facts = vec![fact("raw", "o.amount * c.rate", Some("o"))];
        assert!(validate_member_references(&def).is_err());
    }

    /// The check covers dimensions and facts, not only metrics.
    #[test]
    fn rejects_a_raw_foreign_column_in_a_dimension_and_in_a_fact() {
        let mut def = base_def();
        def.dimensions = vec![dim("d", "c.region", Some("o"))];
        assert!(validate_member_references(&def).is_err(), "dimension");

        let mut def2 = base_def();
        def2.facts = vec![fact("f", "o.amount * c.rate", Some("o"))];
        assert!(validate_member_references(&def2).is_err(), "fact");
    }

    /// Phase 8.2 let a dimension name another table's dimension; TECH-DEBT
    /// #116 (fixture `refs` X1, X7): so may a fact or a metric. A column of
    /// that table that is no dimension is refused in each (X4).
    #[test]
    fn a_dimension_fact_or_metric_may_name_another_tables_dimension() {
        let with = |f: fn(&mut SemanticViewDefinition)| {
            let mut def = base_def();
            def.dimensions = vec![dim("region_dim", "c.region", Some("c"))];
            f(&mut def);
            validate_member_references(&def)
        };
        assert!(
            with(|d| d.dimensions.push(dim("d", "c.region_dim", Some("o")))).is_ok(),
            "dimension"
        );
        assert!(
            with(|d| d.facts = vec![fact("f", "c.region_dim", Some("o"))]).is_ok(),
            "fact"
        );
        assert!(
            with(|d| d.metrics = vec![metric("m", "COUNT(c.region_dim)", Some("o"))]).is_ok(),
            "metric"
        );
        assert!(
            with(|d| d.dimensions.push(dim("d", "c.name", Some("o")))).is_err(),
            "dimension over a column"
        );
        assert!(
            with(|d| d.facts = vec![fact("f", "c.name", Some("o"))]).is_err(),
            "fact over a column"
        );
        assert!(
            with(|d| d.metrics = vec![metric("m", "COUNT(c.name)", Some("o"))]).is_err(),
            "metric over a column"
        );
    }

    /// Case and quoting follow `DuckDB`'s rule (CLAUDE.md): the qualifier matches
    /// its table however it is spelled, so a quoted or mixed-case reference is
    /// judged the same as a bare one.
    #[test]
    fn matches_the_qualifier_case_insensitively_and_through_quotes() {
        let mut def = base_def();
        def.metrics = vec![metric("m", "SUM(\"C\".discount)", Some("o"))];
        assert!(
            validate_member_references(&def).is_err(),
            "a quoted foreign qualifier is still foreign"
        );

        let mut def2 = base_def();
        def2.metrics = vec![metric("m", "SUM(\"O\".amount)", Some("o"))];
        assert!(
            validate_member_references(&def2).is_ok(),
            "a quoted own-table qualifier is still the member's own table"
        );
    }

    /// A window metric with the parent's dimension `c.region` in its window
    /// clause and the same raw column `c.region` in its function arguments.
    fn window_def(extra_args: &[&str]) -> SemanticViewDefinition {
        let mut def = base_def();
        def.dimensions = vec![dim("region", "c.region", Some("c"))];
        let args = std::iter::once("revenue".to_string())
            .chain(extra_args.iter().map(|a| (*a).to_string()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut w = metric(
            "prev",
            &format!("LAG({args}) OVER (ORDER BY c.region)"),
            Some("o"),
        );
        w.window_spec = Some(crate::model::WindowSpec {
            window_function: "LAG".to_string(),
            inner_metric: "revenue".to_string(),
            extra_args: extra_args.iter().map(|a| (*a).to_string()).collect(),
            excluding_dims: vec![],
            partition_dims: vec![],
            order_by: vec![crate::model::WindowOrderBy {
                expr: "c.region".to_string(),
                order: crate::model::SortOrder::Asc,
                nulls: crate::model::NullsOrder::Last,
            }],
            frame_clause: None,
        });
        def.metrics = vec![metric("revenue", "SUM(o.amount)", Some("o")), w];
        def
    }

    /// Phase 7 PR 6b: a window clause names dimensions, so a parent's
    /// `c.region` there is not a raw column (Snowflake fixture 10c, V1).
    #[test]
    fn accepts_another_tables_dimension_in_a_window_clause() {
        assert!(validate_member_references(&window_def(&["1"])).is_ok());
    }

    /// The window clause's names exempt only the window clause: the same raw
    /// column in the function's arguments is still refused, since the window
    /// runs over the aggregated rows, where that table is not in scope.
    #[test]
    fn rejects_another_tables_column_in_a_window_argument() {
        let err = validate_member_references(&window_def(&["1", "c.region"]))
            .expect_err("raw column in a window argument");
        assert!(err.message.contains("'c.region'"), "{}", err.message);
    }
}
