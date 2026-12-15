//! Cross-table dimension references (Phase 8.2, Snowflake fixture 11 X0-X10).
//!
//! In Snowflake's DDL a dimension may be written as another table's dimension:
//! `customer.d_customer_region AS region.d_region_name` exposes the region's
//! name on `customer`, resolved along the relationship path from `customer` to
//! `region`. A reference may sit inside an expression (`LOWER(region.r)`, X7)
//! and may name a dimension that is itself a reference (X3).
//!
//! Snowflake refuses two forms at CREATE, and so does this module:
//!
//! - a reference to a dimension of a table the referencing table does not
//!   reach along foreign keys, such as a child table's (010214, X8): its value
//!   is not one per row of the referencing table;
//! - a reference to a table reached two ways, such as a role-played one
//!   (010227, X9): which role is meant is not said.
//!
//! A reference here is a qualified `<table>.<dimension>` chain whose table is
//! another declared table and whose name is a dimension of that table. Only a
//! dimension's expression is read this way. A qualified chain naming a member
//! of the dimension's own table, or a column, keeps its old meaning.
//!
//! The expansion lowers each reference to a private fact on the referenced
//! table (`expand::dim_refs`), so the fact machinery joins the path, inlines
//! the expression and guards the fan-out and role checks.

use crate::errors::ParseError;
use crate::ident::normalize_ident_part;
use crate::model::SemanticViewDefinition;
use crate::query::expr_items::member_expression_references;

/// One member's references to dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DimRefs {
    /// The referencing member, an index into `def.dimensions`, `def.facts`
    /// or `def.metrics`, by the function that found it.
    pub(crate) dim: usize,
    /// The referenced dimensions, indices into `def.dimensions`, in first
    /// appearance order, each once.
    pub(crate) targets: Vec<usize>,
}

/// Whether `expr` holds an LOD expression (`... FIXED DIMENSIONS (...)`),
/// whose members its hidden table reads (`expand::lod`).
fn has_lod_clause(expr: &str) -> bool {
    !crate::expr_tokens::lod_clauses(expr).is_empty()
}

/// The table each dimension is on, as a key: its `source_table`, or the base
/// table for one declared without a table.
fn dimension_tables(def: &SemanticViewDefinition, base: &str) -> Vec<String> {
    def.dimensions
        .iter()
        .map(|d| {
            d.source_table
                .as_deref()
                .map_or_else(|| base.to_string(), normalize_ident_part)
        })
        .collect()
}

/// Every dimension that references a dimension, with what it references.
/// Empty for a view with none (or with no tables).
pub(crate) fn dimension_references(def: &SemanticViewDefinition) -> Vec<DimRefs> {
    // Phase 8.5: an LOD dimension's members are read by its hidden table
    // (`expand::lod`), not referenced as a dimension's are.
    let exprs = def.dimensions.iter().enumerate().map(|(i, d)| {
        let expr = if super::lod::is_lod_dimension(d) || has_lod_clause(&d.expr) {
            ""
        } else {
            d.expr.as_str()
        };
        (d.source_table.as_deref(), Some(i), expr)
    });
    references_from(def, exprs)
}

/// Every fact that references a dimension, with what it references; `dim` is
/// the fact's index into `def.facts`. A fact reads its own table's dimension
/// (fixture `refs` F1, F2) and, written with its table, a dimension of a
/// table its own reaches (X7; Phase 8.3's window facts, fixture 11 W9).
pub(crate) fn fact_references(def: &SemanticViewDefinition) -> Vec<DimRefs> {
    // Phase 8.5: an LOD expression's members are read by its hidden table.
    // A twin an earlier lowering made (`expand::dim_refs`) reads its
    // dimension's own name as the column, as the dimension did, so it holds
    // no reference: lowering twice is lowering once.
    let exprs = def.facts.iter().map(|f| {
        let expr = if has_lod_clause(&f.expr) || is_dimension_twin(f) {
            ""
        } else {
            f.expr.as_str()
        };
        (f.source_table.as_deref(), None, expr)
    });
    references_from(def, exprs)
}

/// Whether `f` is a private fact twin `expand::dim_refs` made for a
/// dimension (`__sv_dimref_<n>`).
fn is_dimension_twin(f: &crate::model::Fact) -> bool {
    f.access == crate::model::AccessModifier::Private && f.name.starts_with("__sv_dimref_")
}

/// Every metric of a table that references a dimension, with what it
/// references; `dim` is the metric's index into `def.metrics`. A metric reads
/// its own table's dimension (fixture `refs` M1-M4) and, written with its
/// table, a dimension of a table its own reaches (X1, X5). A derived metric
/// reads metrics only, and a window metric's spec names its dimensions.
pub(crate) fn metric_references(def: &SemanticViewDefinition) -> Vec<DimRefs> {
    let exprs = def.metrics.iter().map(|m| {
        let expr = if m.source_table.is_none() || m.is_window() || has_lod_clause(&m.expr) {
            ""
        } else {
            m.expr.as_str()
        };
        (m.source_table.as_deref(), None, expr)
    });
    references_from(def, exprs)
}

/// Whether `def` has a reference only this release reads as Snowflake does,
/// which an older reader would read as a column or refuse: a reference to a
/// dimension of the member's own table that differs from the column of its
/// name, or a plain fact's or a metric's reference to another table's
/// dimension. (A dimension's or a window fact's reference to another table's
/// dimension is Phase 8.2's and 8.3's.)
///
/// A dimension that is just its own column (`o.status AS status`) reads the
/// same as that column, so an older reader gets the same number: a reference
/// to it needs no newer format.
pub(crate) fn has_member_dimension_references(def: &SemanticViewDefinition) -> bool {
    let base = def
        .tables
        .first()
        .map_or_else(String::new, |t| normalize_ident_part(&t.alias));
    let dim_tables = dimension_tables(def, &base);
    let identity: Vec<bool> = def
        .dimensions
        .iter()
        .zip(&dim_tables)
        .map(|(d, table)| is_own_column(&d.expr, &d.name, table))
        .collect();
    // An own-table target that is no plain column of its name, and, when
    // `foreign` counts, another table's.
    let counts = |table: Option<&str>, r: &DimRefs, foreign: bool| {
        let own = table.map_or_else(|| base.clone(), normalize_ident_part);
        r.targets.iter().any(|&j| {
            if dim_tables[j] == own {
                !identity[j]
            } else {
                foreign
            }
        })
    };
    dimension_references(def)
        .iter()
        .any(|r| counts(def.dimensions[r.dim].source_table.as_deref(), r, false))
        || fact_references(def).iter().any(|r| {
            let f = &def.facts[r.dim];
            counts(
                f.source_table.as_deref(),
                r,
                !crate::expr_tokens::has_window_call(&f.expr),
            )
        })
        || metric_references(def)
            .iter()
            .any(|r| counts(def.metrics[r.dim].source_table.as_deref(), r, true))
}

/// Whether `def` has a reference format 4 (0.20.0) reads: a dimension's
/// (Phase 8.2) or a window fact's (Phase 8.3) reference to another table's
/// dimension. An own-table reference is [`has_member_dimension_references`]'.
pub(crate) fn has_foreign_dimension_references(def: &SemanticViewDefinition) -> bool {
    let base = def
        .tables
        .first()
        .map_or_else(String::new, |t| normalize_ident_part(&t.alias));
    let dim_tables = dimension_tables(def, &base);
    let foreign = |table: Option<&str>, r: &DimRefs| {
        let own = table.map_or_else(|| base.clone(), normalize_ident_part);
        r.targets.iter().any(|&j| dim_tables[j] != own)
    };
    dimension_references(def)
        .iter()
        .any(|r| foreign(def.dimensions[r.dim].source_table.as_deref(), r))
        || fact_references(def).iter().any(|r| {
            let f = &def.facts[r.dim];
            crate::expr_tokens::has_window_call(&f.expr) && foreign(f.source_table.as_deref(), r)
        })
}

/// Whether `expr` is the column `name` of table `table` (a key) and nothing
/// else: `status`, `o.status` or `"O"."Status"` for the dimension `status`.
fn is_own_column(expr: &str, name: &str, table: &str) -> bool {
    match crate::ident::parse_qualified_identifier(expr.trim()).as_deref() {
        Ok([column]) => crate::ident::ident_matches(column, name),
        Ok([qualifier, column]) => {
            normalize_ident_part(qualifier) == table && crate::ident::ident_matches(column, name)
        }
        _ => false,
    }
}

/// The references to dimensions in each of `exprs`, a member's table, its
/// index into `def.dimensions` if it is a dimension, and its expression,
/// indexed in the order given:
///
/// - a name of a dimension of the member's own table, bare or written with
///   the table, except a dimension's own name, which is its column (fixture
///   `refs` D1);
/// - a `<table>.<dimension>` chain naming another table's dimension.
///
/// A name inside a subquery is the subquery's own, and a lambda's parameter
/// is the lambda's.
fn references_from<'a>(
    def: &SemanticViewDefinition,
    exprs: impl Iterator<Item = (Option<&'a str>, Option<usize>, &'a str)>,
) -> Vec<DimRefs> {
    let mut out = Vec::new();
    for (i, (table, this, expr)) in exprs.enumerate() {
        let mut targets = Vec::new();
        for (_, _, j) in dimension_spans(def, table, this, expr) {
            if !targets.contains(&j) {
                targets.push(j);
            }
        }
        if !targets.is_empty() {
            out.push(DimRefs { dim: i, targets });
        }
    }
    out
}

/// Where `expr`, the expression of a member of `table` (`None`: the base
/// table), reads a dimension ([`references_from`]'s rules): each reference's
/// byte span and the dimension's index into `def.dimensions`, in source
/// order. `this` is the member's own index when it is a dimension.
pub(crate) fn dimension_spans(
    def: &SemanticViewDefinition,
    table: Option<&str>,
    this: Option<usize>,
    expr: &str,
) -> Vec<(usize, usize, usize)> {
    let Some(base) = def.tables.first().map(|t| normalize_ident_part(&t.alias)) else {
        return Vec::new();
    };
    if expr.is_empty() || def.dimensions.is_empty() {
        return Vec::new();
    }
    let dim_tables = dimension_tables(def, &base);
    let own = table.map_or_else(|| base.clone(), normalize_ident_part);
    let text = crate::util::blank_sql_comments(expr);
    let mut out = Vec::new();
    for chain in member_expression_references(&text) {
        if text[..chain.start].trim_end().ends_with('.') {
            continue;
        }
        let ends = chain.part_ends();
        let (table_key, name_key) = match ends.as_slice() {
            [_] => (own.clone(), chain.key()),
            [first, _] => (
                chain.first_part_key(),
                normalize_ident_part(&chain.raw[first + 1..]),
            ),
            _ => continue,
        };
        let Some(j) = def.dimensions.iter().enumerate().position(|(j, d)| {
            normalize_ident_part(&d.name) == name_key && dim_tables[j] == table_key
        }) else {
            continue;
        };
        if Some(j) != this {
            out.push((chain.start, chain.end, j));
        }
    }
    out
}

/// Depth-first search for a cycle among `edges` from `at`; `state` is 0
/// (unvisited), 1 (on the path) or 2 (done). Returns the cycle, in order.
fn visit(
    at: usize,
    edges: &[Vec<usize>],
    state: &mut [u8],
    path: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    state[at] = 1;
    path.push(at);
    for &to in &edges[at] {
        match state[to] {
            0 => {
                if let Some(cycle) = visit(to, edges, state, path) {
                    return Some(cycle);
                }
            }
            1 => {
                let from = path.iter().position(|&p| p == to).unwrap_or(0);
                return Some(path[from..].to_vec());
            }
            _ => {}
        }
    }
    path.pop();
    state[at] = 2;
    None
}

/// The facts each of `exprs` names: a fact's name bare (other than the
/// member's own, which is its column) or written with its table.
fn fact_targets(def: &SemanticViewDefinition, this: Option<usize>, expr: &str) -> Vec<usize> {
    let keys = crate::expr_tokens::reference_keys(&crate::util::blank_sql_comments(expr));
    def.facts
        .iter()
        .enumerate()
        .filter(|&(j, f)| {
            Some(j) != this
                && (keys.contains(&normalize_ident_part(&f.name))
                    || f.source_table.as_deref().is_some_and(|t| {
                        keys.contains(&normalize_ident_part(&format!("{t}.{}", f.name)))
                    }))
        })
        .map(|(j, _)| j)
        .collect()
}

/// Refuse a cycle of members read through each other's expressions, other
/// than facts reading facts (`validate_facts` refuses those): dimensions and
/// facts that read each other (Snowflake's 010224, "Cyclic reference of
/// expressions is not allowed", fixture `refs` D2).
/// The message [`validate_dimension_references`] refuses `def` with when
/// its dimensions and facts read each other in a cycle, if they do. A view
/// stored before 0.22.0 can hold one (`o.a AS COALESCE(a, b), o.b AS
/// COALESCE(b, a)` read two columns then), and every query of it is refused
/// with this message rather than a cycle among internal facts.
pub(crate) fn member_cycle(def: &SemanticViewDefinition) -> Option<String> {
    refuse_cycles(def, &dimension_references(def), &fact_references(def))
        .err()
        .map(|e| e.message)
}

fn refuse_cycles(
    def: &SemanticViewDefinition,
    dims: &[DimRefs],
    facts: &[DimRefs],
) -> Result<(), ParseError> {
    let nd = def.dimensions.len();
    let mut edges: Vec<Vec<usize>> = vec![Vec::new(); nd + def.facts.len()];
    for r in dims {
        edges[r.dim].extend(&r.targets);
    }
    for r in facts {
        edges[nd + r.dim].extend(&r.targets);
    }
    for (i, d) in def.dimensions.iter().enumerate() {
        edges[i].extend(fact_targets(def, None, &d.expr).into_iter().map(|j| nd + j));
    }
    for (i, f) in def.facts.iter().enumerate() {
        edges[nd + i].extend(
            fact_targets(def, Some(i), &f.expr)
                .into_iter()
                .map(|j| nd + j),
        );
    }
    let mut state = vec![0_u8; edges.len()];
    for at in 0..edges.len() {
        if state[at] != 0 {
            continue;
        }
        let Some(cycle) = visit(at, &edges, &mut state, &mut Vec::new()) else {
            continue;
        };
        if cycle.iter().all(|&n| n >= nd) {
            // Facts alone: `validate_facts` reports those.
            continue;
        }
        let name = |n: usize| {
            let (table, name) = if n < nd {
                let d = &def.dimensions[n];
                (d.source_table.as_deref(), &d.name)
            } else {
                let f = &def.facts[n - nd];
                (f.source_table.as_deref(), &f.name)
            };
            table.map_or_else(|| name.clone(), |t| format!("{t}.{name}"))
        };
        let names: Vec<String> = cycle.iter().map(|&n| name(n)).collect();
        return Err(ParseError::positionless(format!(
            "members read each other in a cycle: {}. A member's expression cannot read itself \
             through other members, as in Snowflake (010224); only a member's own name in its \
             own expression is a column rather than the member.",
            names.join(" -> ")
        )));
    }
    Ok(())
}

/// Refuse a dimension reference Snowflake refuses at CREATE (see the module
/// docs), a bare name of another table's dimension, and a cycle of references.
pub fn validate_dimension_references(def: &SemanticViewDefinition) -> Result<(), ParseError> {
    let refs = dimension_references(def);
    let fact_refs = fact_references(def);
    let metric_refs = metric_references(def);
    refuse_bare_foreign_dimensions(def)?;
    if refs.is_empty() && fact_refs.is_empty() && metric_refs.is_empty() {
        return Ok(());
    }
    let base = def.tables.first().map_or_default(|t| t.alias.clone());
    let referrers = refs
        .iter()
        .map(|r| {
            let d = &def.dimensions[r.dim];
            ("dimension", d.source_table.as_ref(), &d.name, r)
        })
        .chain(fact_refs.iter().map(|r| {
            let f = &def.facts[r.dim];
            ("fact", f.source_table.as_ref(), &f.name, r)
        }))
        .chain(metric_refs.iter().map(|r| {
            let m = &def.metrics[r.dim];
            ("metric", m.source_table.as_ref(), &m.name, r)
        }));
    for (kind, own, name, r) in referrers {
        let own = own.cloned().unwrap_or_else(|| base.clone());
        for &j in &r.targets {
            let target = &def.dimensions[j];
            let table = target.source_table.as_deref().unwrap_or(&base);
            if crate::ident::ident_matches(table, &own) {
                continue;
            }
            match super::window_dims::chain_count(def, &own, table, &[]) {
                1 => {}
                0 => {
                    return Err(ParseError::positionless(format!(
                        "{kind} '{own}.{name}' references dimension '{table}.{target}', but \
                         table '{own}' does not reach table '{table}' along its relationships, so \
                         '{target}' has no single value per row of '{own}'. As in Snowflake, a \
                         {kind} can reference a dimension of a table it references, directly \
                         or through other tables, not of a table that references it.",
                        target = target.name,
                    )));
                }
                _ => {
                    return Err(ParseError::positionless(format!(
                        "{kind} '{own}.{name}' references dimension '{table}.{target}', but \
                         table '{own}' reaches table '{table}' by more than one path (for \
                         example, as two roles), so which one is meant is not said. As in \
                         Snowflake, a dimension reference must reach its table by a single \
                         path; define a {kind} on '{own}' for each role instead.",
                        target = target.name,
                    )));
                }
            }
        }
    }
    refuse_cycles(def, &refs, &fact_refs)
}

/// Refuse a bare name in a member's expression that is a dimension of
/// another table and no column or member of the member's own: Snowflake
/// reads a bare name on the member's own table only (fixture `refs` X2,
/// 000904), and another table's dimension is written with its table. Checked
/// where the view records its tables' columns: `CREATE` calls it once the
/// caller's tables are described (`ddl::read_ffi::check_create_members`).
/// LOD expressions are left out: they read dimensions by their own rules
/// (`graph::lod`).
///
/// # Errors
///
/// The first such name.
pub(crate) fn refuse_bare_foreign_dimensions(
    def: &SemanticViewDefinition,
) -> Result<(), ParseError> {
    if def.table_columns.is_empty() {
        return Ok(());
    }
    let Some(base) = def.tables.first().map(|t| normalize_ident_part(&t.alias)) else {
        return Ok(());
    };
    let columns = |table: &str| -> std::collections::HashSet<String> {
        def.table_columns
            .iter()
            .find(|(a, _)| normalize_ident_part(a) == table)
            .map_or_else(std::collections::HashSet::new, |(_, cols)| {
                cols.iter()
                    .map(|c| normalize_ident_part(&crate::expand::quote_ident(c)))
                    .collect()
            })
    };
    let members = def
        .dimensions
        .iter()
        .filter(|d| !super::lod::is_lod_dimension(d))
        .map(|d| {
            (
                "dimension",
                d.source_table.as_deref(),
                &d.name,
                d.expr.as_str(),
            )
        })
        .chain(
            def.facts
                .iter()
                .map(|f| ("fact", f.source_table.as_deref(), &f.name, f.expr.as_str())),
        )
        .chain(
            def.metrics
                .iter()
                .filter(|m| m.source_table.is_some() && !m.is_window())
                .map(|m| {
                    (
                        "metric",
                        m.source_table.as_deref(),
                        &m.name,
                        m.expr.as_str(),
                    )
                }),
        );
    for (kind, table, name, expr) in members {
        if has_lod_clause(expr) {
            continue;
        }
        let own = table.map_or_else(|| base.clone(), normalize_ident_part);
        let own_columns = columns(&own);
        let own_members = names_on(def, &own, &base);
        let text = crate::util::blank_sql_comments(expr);
        for chain in member_expression_references(&text) {
            if !chain.is_bare()
                || text[..chain.start].trim_end().ends_with('.')
                || text[chain.end..].trim_start().starts_with('.')
                || crate::query::expr_items::is_not_a_column(&text, &chain)
            {
                continue;
            }
            let key = chain.key();
            if own_columns.contains(&key) || own_members.contains(&key) {
                continue;
            }
            let Some(j) = def
                .dimensions
                .iter()
                .position(|d| normalize_ident_part(&d.name) == key)
            else {
                continue;
            };
            let other = def.dimensions[j].source_table.as_deref().unwrap_or(&base);
            return Err(ParseError::positionless(format!(
                "{kind} '{own}.{name}' reads '{raw}', which is no column or member of table \
                 '{own}' but a dimension of table '{other}'. As in Snowflake, a bare name is \
                 read on the member's own table; write another table's dimension with its \
                 table: '{other}.{dim}'.",
                raw = chain.raw,
                dim = def.dimensions[j].name,
            )));
        }
    }
    Ok(())
}

/// The names a bare name in a member of table `table` may read besides a
/// column: the table's members and the view's variables, as keys.
fn names_on(
    def: &SemanticViewDefinition,
    table: &str,
    base: &str,
) -> std::collections::HashSet<String> {
    let on = |t: Option<&str>| t.map_or_else(|| base.to_string(), normalize_ident_part) == table;
    def.dimensions
        .iter()
        .filter(|d| on(d.source_table.as_deref()))
        .map(|d| &d.name)
        .chain(
            def.facts
                .iter()
                .filter(|f| on(f.source_table.as_deref()))
                .map(|f| &f.name),
        )
        .chain(
            def.metrics
                .iter()
                .filter(|m| on(m.source_table.as_deref()))
                .map(|m| &m.name),
        )
        .chain(def.variables.iter().map(|v| &v.name))
        .map(|n| normalize_ident_part(n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cardinality, Dimension, Join, TableRef};

    fn table(alias: &str) -> TableRef {
        TableRef {
            alias: alias.to_string(),
            table: alias.to_string(),
            pk_columns: vec!["id".to_string()],
            ..Default::default()
        }
    }

    fn dim(table: &str, name: &str, expr: &str) -> Dimension {
        Dimension {
            name: name.to_string(),
            expr: expr.to_string(),
            source_table: Some(table.to_string()),
            ..Default::default()
        }
    }

    fn join(name: &str, from: &str, to: &str, card: Cardinality) -> Join {
        Join {
            name: Some(name.to_string()),
            from_alias: from.to_string(),
            table: to.to_string(),
            fk_columns: vec![format!("{to}_id")],
            cardinality: card,
            ..Default::default()
        }
    }

    /// region <- nation <- customer, the docs' chain.
    fn chain(dims: Vec<Dimension>) -> SemanticViewDefinition {
        SemanticViewDefinition {
            tables: vec![table("region"), table("nation"), table("customer")],
            joins: vec![
                join("nr", "nation", "region", Cardinality::ManyToOne),
                join("cn", "customer", "nation", Cardinality::ManyToOne),
            ],
            dimensions: dims,
            ..Default::default()
        }
    }

    #[test]
    fn a_reference_two_hops_up_is_found_and_accepted() {
        let def = chain(vec![
            dim("region", "r_name", "name"),
            dim("customer", "c_region", "LOWER(region.r_name)"),
        ]);
        assert_eq!(
            dimension_references(&def),
            vec![DimRefs {
                dim: 1,
                targets: vec![0]
            }]
        );
        validate_dimension_references(&def).expect("accepted");
    }

    /// TECH-DEBT #116 (Snowflake fixture `refs` D1, R4): an own-table
    /// dimension, bare or written with the table, is a reference; a column,
    /// and a dimension's own name in its own expression, are not.
    #[test]
    fn an_own_table_dimension_is_a_reference_and_a_column_is_not() {
        let def = chain(vec![
            dim("customer", "c_name", "UPPER(c_name)"),
            dim("customer", "c_upper", "UPPER(customer.c_name)"),
            dim("customer", "c_bare", "c_name || '!'"),
            dim("customer", "c_col", "region.not_a_dimension || name"),
        ]);
        assert_eq!(
            dimension_references(&def),
            vec![
                DimRefs {
                    dim: 1,
                    targets: vec![0]
                },
                DimRefs {
                    dim: 2,
                    targets: vec![0]
                }
            ]
        );
    }

    /// A dimension named after a keyword (`order`, `by`, `where`, …) is not
    /// read where the expression's grammar has that keyword: `ORDER BY` in
    /// `WITHIN GROUP (ORDER BY amount)` is no reference to a dimension
    /// `order`. Splicing one there broke every such member at CREATE with a
    /// parser error (dbt-s-layer's fixture has `orders.order`). Each case
    /// is collected, so a failure names every keyword that is still read.
    #[test]
    fn a_keyword_where_the_grammar_reads_one_is_no_dimension_reference() {
        let cases: &[(&str, &str)] = &[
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
        let read: Vec<String> = cases
            .iter()
            .filter_map(|&(name, expr)| {
                let def = chain(vec![dim("customer", name, "id")]);
                let spans = dimension_spans(&def, Some("customer"), None, expr);
                (!spans.is_empty()).then(|| {
                    let words: Vec<&str> = spans.iter().map(|&(s, e, _)| &expr[s..e]).collect();
                    format!("`{name}` read at {words:?} in {expr}")
                })
            })
            .collect();
        assert!(
            read.is_empty(),
            "keywords read as dimensions:\n{}",
            read.join("\n")
        );
    }

    /// Every keyword `DuckDB` refuses as a bare name is a keyword wherever it
    /// is written bare, so a dimension named after one is never read there,
    /// in either case. The whole list, not the handful above.
    #[test]
    fn no_keyword_refused_as_a_name_is_read_as_a_dimension() {
        let read: Vec<String> = crate::ident::KEYWORDS_REFUSED_AS_NAMES
            .iter()
            .flat_map(|&kw| [kw.to_string(), kw.to_ascii_uppercase()])
            .filter_map(|written| {
                let def = chain(vec![dim("customer", &written.to_ascii_lowercase(), "id")]);
                let expr = format!("SUM(amount) FILTER (WHERE amount > 0 {written} amount > 1)");
                (!dimension_spans(&def, Some("customer"), None, &expr).is_empty())
                    .then(|| format!("`{written}` in {expr}"))
            })
            .collect();
        assert!(
            read.is_empty(),
            "keywords read as dimensions:\n{}",
            read.join("\n")
        );
    }

    /// The other side of the keyword rule: a dimension named after a keyword
    /// is still read where it is written as a name, quoted (`"order"`), and
    /// a dimension named after a word that is only a keyword in some places
    /// (`year`, `day`) is read where it stands as a name.
    #[test]
    fn a_keyword_named_dimension_written_as_a_name_is_a_reference() {
        let cases: &[(&str, &str, &str)] = &[
            ("order", r#""order" + 1"#, r#""order""#),
            ("order", r#"customer."order" + 1"#, r#"customer."order""#),
            ("year", "year + 1", "year"),
            ("day", "COALESCE(day, 0)", "day"),
            ("within", "within * 2", "within"),
            ("last", "last || 'x'", "last"),
        ];
        for &(name, expr, written) in cases {
            let def = chain(vec![dim("customer", name, "id")]);
            let spans = dimension_spans(&def, Some("customer"), None, expr);
            let words: Vec<&str> = spans.iter().map(|&(s, e, _)| &expr[s..e]).collect();
            assert_eq!(words, vec![written], "{name} in {expr}");
        }
    }

    #[test]
    fn a_reference_to_a_child_tables_dimension_is_refused() {
        let def = chain(vec![
            dim("customer", "c_name", "name"),
            dim("region", "any_customer", "customer.c_name"),
        ]);
        let e = validate_dimension_references(&def).unwrap_err().message;
        assert!(e.contains("does not reach table 'customer'"), "{e}");
    }

    #[test]
    fn a_reference_to_a_table_reached_two_ways_is_refused() {
        let def = SemanticViewDefinition {
            tables: vec![table("nation"), table("f")],
            joins: vec![
                join("dep", "f", "nation", Cardinality::ManyToOne),
                join("arr", "f", "nation", Cardinality::ManyToOne),
            ],
            dimensions: vec![dim("nation", "n", "name"), dim("f", "w", "nation.n")],
            ..Default::default()
        };
        let e = validate_dimension_references(&def).unwrap_err().message;
        assert!(e.contains("more than one path"), "{e}");
    }

    /// Phase 8.3: a window fact's references are found and checked as a
    /// dimension's; TECH-DEBT #116: so are a plain fact's (fixture `refs` X7).
    #[test]
    fn a_window_facts_reference_is_found_and_checked() {
        let fact = |table: &str, name: &str, expr: &str| crate::model::Fact {
            name: name.to_string(),
            expr: expr.to_string(),
            source_table: Some(table.to_string()),
            ..Default::default()
        };
        let mut def = chain(vec![dim("region", "r_name", "name")]);
        def.facts = vec![
            fact("customer", "plain", "region.r_name"),
            fact(
                "customer",
                "n_in_region",
                "COUNT(*) OVER (PARTITION BY region.r_name)",
            ),
        ];
        assert_eq!(
            fact_references(&def),
            vec![
                DimRefs {
                    dim: 0,
                    targets: vec![0]
                },
                DimRefs {
                    dim: 1,
                    targets: vec![0]
                }
            ]
        );
        validate_dimension_references(&def).expect("accepted");
        def.dimensions.push(dim("customer", "c_name", "name"));
        def.facts = vec![fact(
            "region",
            "rk",
            "RANK() OVER (ORDER BY customer.c_name)",
        )];
        let e = validate_dimension_references(&def).unwrap_err().message;
        assert!(e.starts_with("fact 'region.rk'"), "{e}");
        assert!(e.contains("does not reach table 'customer'"), "{e}");
    }

    #[test]
    fn a_cycle_through_a_one_to_one_relationship_is_refused() {
        let def = SemanticViewDefinition {
            tables: vec![table("a"), table("b")],
            joins: vec![join("ab", "a", "b", Cardinality::OneToOne)],
            dimensions: vec![dim("a", "x", "b.y"), dim("b", "y", "a.x")],
            ..Default::default()
        };
        let e = validate_dimension_references(&def).unwrap_err().message;
        assert!(e.contains("cycle"), "{e}");
    }
}
