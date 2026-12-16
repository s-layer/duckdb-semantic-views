//! Fact expression DAG inlining into metric aggregates.
//!
//! `use super::*` resolves against `crate::expand`'s re-exports.

use super::*;
use crate::expand::facts::{inline_facts, toposort_facts};
use crate::expand::test_helpers::{minimal_def, TestFixtureExt};
use crate::model::{AccessModifier, Fact, SemanticViewDefinition};

#[test]
fn toposort_facts_empty() {
    let order = toposort_facts(&[]).unwrap();
    assert!(order.is_empty());
}

#[test]
fn toposort_facts_independent() {
    let facts = vec![
        Fact {
            name: "a".to_string(),
            expr: "x + 1".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
        Fact {
            name: "b".to_string(),
            expr: "y + 2".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
    ];
    let order = toposort_facts(&facts).unwrap();
    assert_eq!(order.len(), 2);
    assert!(order.contains(&0));
    assert!(order.contains(&1));
}

#[test]
fn toposort_facts_chain() {
    let facts = vec![
        Fact {
            name: "a".to_string(),
            expr: "price * qty".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
        Fact {
            name: "b".to_string(),
            expr: "a * (1 - discount)".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
    ];
    let order = toposort_facts(&facts).unwrap();
    assert_eq!(order.len(), 2);
    let a_pos = order.iter().position(|&x| x == 0).unwrap();
    let b_pos = order.iter().position(|&x| x == 1).unwrap();
    assert!(a_pos < b_pos, "a (leaf) must come before b (depends on a)");
}

#[test]
fn toposort_facts_three_level_chain() {
    let facts = vec![
        Fact {
            name: "a".to_string(),
            expr: "price".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
        Fact {
            name: "b".to_string(),
            expr: "a * qty".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
        Fact {
            name: "c".to_string(),
            expr: "b * tax".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
    ];
    let order = toposort_facts(&facts).unwrap();
    assert_eq!(order.len(), 3);
    let a_pos = order.iter().position(|&x| x == 0).unwrap();
    let b_pos = order.iter().position(|&x| x == 1).unwrap();
    let c_pos = order.iter().position(|&x| x == 2).unwrap();
    assert!(a_pos < b_pos);
    assert!(b_pos < c_pos);
}

#[test]
fn inline_facts_no_facts() {
    let result = inline_facts("SUM(price)", &[], &[]);
    assert_eq!(result, "SUM(price)");
}

#[test]
fn inline_facts_single_fact() {
    let facts = vec![Fact {
        name: "net_price".to_string(),
        expr: "price * (1 - discount)".to_string(),
        source_table: None,
        output_type: None,
        comment: None,
        synonyms: vec![],
        is_filter: false,
        access: AccessModifier::Public,
        tags: Vec::new(),
        sample_values: Vec::new(),
    }];
    let order = toposort_facts(&facts).unwrap();
    let result = inline_facts("SUM(net_price)", &facts, &order);
    assert_eq!(result, "SUM((price * (1 - discount)))");
}

#[test]
fn inline_facts_multi_level() {
    let facts = vec![
        Fact {
            name: "a".to_string(),
            expr: "price * qty".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
        Fact {
            name: "b".to_string(),
            expr: "a * (1 - discount)".to_string(),
            source_table: None,
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            access: AccessModifier::Public,
            tags: Vec::new(),
            sample_values: Vec::new(),
        },
    ];
    let order = toposort_facts(&facts).unwrap();
    let result = inline_facts("SUM(b)", &facts, &order);
    assert_eq!(result, "SUM(((price * qty) * (1 - discount)))");
}

#[test]
fn inline_facts_preserves_parenthesization() {
    let facts = vec![Fact {
        name: "total".to_string(),
        expr: "a + b".to_string(),
        source_table: None,
        output_type: None,
        comment: None,
        synonyms: vec![],
        is_filter: false,
        access: AccessModifier::Public,
        tags: Vec::new(),
        sample_values: Vec::new(),
    }];
    let order = toposort_facts(&facts).unwrap();
    let result = inline_facts("x * total", &facts, &order);
    assert_eq!(result, "x * (a + b)");
}

#[test]
fn inline_facts_word_boundary_prevents_collision() {
    let facts = vec![Fact {
        name: "net_price".to_string(),
        expr: "p * q".to_string(),
        source_table: None,
        output_type: None,
        comment: None,
        synonyms: vec![],
        is_filter: false,
        access: AccessModifier::Public,
        tags: Vec::new(),
        sample_values: Vec::new(),
    }];
    let order = toposort_facts(&facts).unwrap();
    let result = inline_facts("SUM(net_price_total)", &facts, &order);
    assert_eq!(
        result, "SUM(net_price_total)",
        "Word boundary must prevent matching"
    );
}

#[test]
fn inline_facts_with_qualified_name_in_metric() {
    let facts = vec![Fact {
        name: "net_price".to_string(),
        expr: "li.price * (1 - li.discount)".to_string(),
        source_table: Some("li".to_string()),
        output_type: None,
        comment: None,
        synonyms: vec![],
        is_filter: false,
        access: AccessModifier::Public,
        tags: Vec::new(),
        sample_values: Vec::new(),
    }];
    let order = toposort_facts(&facts).unwrap();
    let result = inline_facts("SUM(li.net_price)", &facts, &order);
    assert_eq!(result, "SUM((li.price * (1 - li.discount)))");
}

#[test]
fn expand_with_facts_inlines_into_metric() {
    let def = minimal_def(
        "line_items",
        "region",
        "region",
        "total_net",
        "SUM(net_price)",
    )
    .with_fact("net_price", "price * (1 - discount)", "line_items");
    let req = QueryRequest {
        where_clause: None,
        facts: vec![],
        dimensions: vec![DimensionName::new("region")],
        metrics: vec![MetricName::new("total_net")],
    };
    let sql = expand("test", &def, &req).unwrap();
    assert!(
        sql.contains("SUM((price * (1 - discount)))"),
        "Fact inlining must resolve net_price in metric expr: {sql}"
    );
}

#[test]
fn expand_without_facts_unchanged() {
    let def = SemanticViewDefinition::default()
        .with_table("orders", "orders", &[])
        .with_metric("total", "SUM(amount)", None);
    let req = QueryRequest {
        where_clause: None,
        facts: vec![],
        dimensions: vec![],
        metrics: vec![MetricName::new("total")],
    };
    let sql = expand("test", &def, &req).unwrap();
    assert!(
        sql.contains("SUM(amount) AS"),
        "Without facts, metric expr unchanged: {sql}"
    );
}

#[test]
fn expand_multi_level_facts() {
    let def = SemanticViewDefinition::default()
        .with_table("line_items", "line_items", &[])
        .with_metric("total_tax", "SUM(tax_amount)", None)
        .with_fact("net_price", "extended_price * (1 - discount)", "line_items")
        .with_fact("tax_amount", "net_price * tax_rate", "line_items");
    let req = QueryRequest {
        where_clause: None,
        facts: vec![],
        dimensions: vec![],
        metrics: vec![MetricName::new("total_tax")],
    };
    let sql = expand("test", &def, &req).unwrap();
    assert!(
        sql.contains("SUM(((extended_price * (1 - discount)) * tax_rate))"),
        "Multi-level fact chain must resolve correctly: {sql}"
    );
}

/// Expressions that use a keyword where the grammar reads one, and the
/// keywords each uses.
const KEYWORD_GRAMMAR: &[(&str, &str)] = &[
    (
        "order",
        "PERCENTILE_DISC(0.9) WITHIN GROUP (ORDER BY amount)",
    ),
    ("by", "PERCENTILE_DISC(0.9) WITHIN GROUP (ORDER BY amount)"),
    (
        "within",
        "PERCENTILE_DISC(0.9) WITHIN GROUP (ORDER BY amount)",
    ),
    ("where", "SUM(amount) FILTER (WHERE status = 'paid')"),
    (
        "case",
        "SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)",
    ),
    (
        "when",
        "SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)",
    ),
    (
        "then",
        "SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)",
    ),
    (
        "else",
        "SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)",
    ),
    (
        "end",
        "SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)",
    ),
    ("asc", "string_agg(status, ',' ORDER BY amount ASC)"),
    ("desc", "string_agg(status, ',' ORDER BY amount DESC)"),
    (
        "nulls",
        "string_agg(status, ',' ORDER BY amount NULLS LAST)",
    ),
    ("last", "string_agg(status, ',' ORDER BY amount NULLS LAST)"),
    (
        "first",
        "string_agg(status, ',' ORDER BY amount NULLS FIRST)",
    ),
    ("is", "COUNT(*) FILTER (WHERE status IS NOT NULL)"),
    ("not", "COUNT(*) FILTER (WHERE status IS NOT NULL)"),
    ("null", "COUNT(*) FILTER (WHERE status IS NOT NULL)"),
    (
        "and",
        "COUNT(*) FILTER (WHERE status = 'paid' AND amount > 1)",
    ),
    (
        "or",
        "COUNT(*) FILTER (WHERE status = 'paid' OR amount > 1)",
    ),
    ("distinct", "COUNT(DISTINCT status)"),
    ("between", "COUNT(*) FILTER (WHERE amount BETWEEN 1 AND 2)"),
];

fn keyword_fact(name: &str, table: &str) -> Fact {
    Fact {
        name: name.to_string(),
        expr: format!("{table}.order_id"),
        source_table: Some(table.to_string()),
        ..Default::default()
    }
}

/// The grammar cases above, and every keyword `DuckDB` refuses as a bare name
/// (in both cases) written bare between two operands.
fn keyword_cases() -> Vec<(String, String)> {
    KEYWORD_GRAMMAR
        .iter()
        .map(|&(kw, expr)| (kw.to_string(), expr.to_string()))
        .chain(
            crate::ident::KEYWORDS_REFUSED_AS_NAMES
                .iter()
                .flat_map(|&kw| [kw.to_string(), kw.to_ascii_uppercase()])
                .map(|written| {
                    (
                        written.to_ascii_lowercase(),
                        format!("SUM(amount) FILTER (WHERE amount > 0 {written} amount > 1)"),
                    )
                }),
        )
        .collect()
}

/// A fact named after a keyword (`order`) is not inlined where the
/// expression's grammar reads the keyword: the `ORDER` of `WITHIN GROUP
/// (ORDER BY amount)` stays `ORDER`. Inlining it there broke the metric at
/// CREATE with a parser error. Each case is collected, so a failure names
/// every keyword still inlined.
#[test]
fn a_keyword_named_fact_is_not_inlined_where_the_grammar_reads_the_keyword() {
    let changed: Vec<String> = keyword_cases()
        .into_iter()
        .filter_map(|(name, expr)| {
            let facts = vec![keyword_fact(&name, "o")];
            let topo = toposort_facts(&facts).unwrap();
            let got = inline_facts(&expr, &facts, &topo);
            (got != expr).then(|| format!("`{name}`: {expr} -> {got}"))
        })
        .collect();
    assert!(
        changed.is_empty(),
        "keywords inlined as facts:\n{}",
        changed.join("\n")
    );
}

/// Nor does a keyword in a metric's expression make the query reach the
/// table of a fact named after it: a metric on `o` with `ORDER BY` does not
/// join `c` for `c`'s fact `order`.
#[test]
fn a_keyword_does_not_reach_the_table_of_a_keyword_named_fact() {
    let reached: Vec<String> = keyword_cases()
        .into_iter()
        .filter_map(|(name, expr)| {
            let facts = vec![keyword_fact(&name, "c")];
            let got = crate::expand::facts::collect_referenced_facts(&expr, &facts);
            (!got.is_empty()).then(|| format!("`{name}`: {expr} reached {got:?}"))
        })
        .collect();
    assert!(
        reached.is_empty(),
        "keywords read as facts:\n{}",
        reached.join("\n")
    );
}

/// The other side: a keyword-named fact written as a name, quoted, is still
/// inlined, and a fact named after a word that is a keyword only in some
/// places is inlined where it stands as a name.
#[test]
fn a_keyword_named_fact_written_as_a_name_is_inlined() {
    for (name, expr, want) in [
        ("order", r#"SUM("order")"#, "SUM((o.order_id))"),
        ("order", r#"SUM(o."order")"#, "SUM((o.order_id))"),
        ("year", "SUM(year)", "SUM((o.order_id))"),
        ("within", "SUM(within)", "SUM((o.order_id))"),
        ("last", "MAX(last)", "MAX((o.order_id))"),
    ] {
        let facts = vec![keyword_fact(name, "o")];
        let topo = toposort_facts(&facts).unwrap();
        assert_eq!(inline_facts(expr, &facts, &topo), want, "{name} in {expr}");
    }
}
