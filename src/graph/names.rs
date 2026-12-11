//! Define-time name-uniqueness validation (SG-13).
//!
//! Dimensions, metrics, and facts are resolved from one request namespace at
//! query time: `semantic_view(...)` looks names up case-insensitively
//! (`DuckDB`'s identifier rule — quoting does not affect matching) and the first
//! declaration wins, so any collision — within a kind or across kinds —
//! silently shadows (duplicate metrics) or emits duplicate output columns
//! (dimension/metric sharing a name). Reject collisions when the definition is
//! created or altered.
//!
//! The uniqueness key MUST be the same key resolution uses
//! ([`crate::ident::normalize_ident_part`]): quotes are stripped and the name
//! folds to lowercase whether written quoted or not. Keying on a plain
//! `to_ascii_lowercase` instead would diverge from resolution — a quoted
//! `"region"` retains its quote characters and would pass as distinct from an
//! unquoted `region` here yet both resolve to key `region`, silently shadowing
//! (the SG-13 class this module prevents). Names differing only in case or
//! quoting — `region`, `REGION`, `"Region"` — all share key `region` and
//! collide.
//!
//! This is define-time-only validation: read paths (`SHOW`, `DESCRIBE`,
//! expansion) intentionally keep first-match behavior so legacy catalog rows
//! that predate this check still load and query.

use std::collections::HashMap;

use crate::errors::ParseError;
use crate::model::SemanticViewDefinition;

/// Validate that dimension, metric, and fact names are unique across the
/// shared namespace, under the same identifier rule resolution uses
/// (case-insensitive, quoted or not — see the module docs and
/// [`crate::ident::normalize_ident_part`]).
///
/// Returns `Err` naming the colliding item and the kinds involved.
pub fn validate_name_uniqueness(def: &SemanticViewDefinition) -> Result<(), ParseError> {
    let mut seen: HashMap<String, (&str, &str)> = HashMap::new();
    let items = def
        .dimensions
        .iter()
        .map(|d| ("dimension", d.name.as_str()))
        .chain(def.metrics.iter().map(|m| ("metric", m.name.as_str())))
        .chain(def.facts.iter().map(|f| ("fact", f.name.as_str())));
    for (kind, name) in items {
        let key = crate::ident::normalize_ident_part(name);
        if let Some((first_kind, first_name)) = seen.get(key.as_str()) {
            return Err(ParseError::positionless(format!(
                "duplicate name '{name}': {kind} '{name}' collides with {first_kind} \
                 '{first_name}' -- dimension, metric, and fact names share one namespace \
                 and are case-insensitive (quoting does not make a name distinct)"
            )));
        }
        seen.insert(key, (kind, name));
    }
    Ok(())
}

/// Validate member names as Snowflake scopes them (fixture `names`): a
/// table's dimension, metric and fact names are unique on that table, under
/// the identifier rule resolution uses, while two tables may each hold a
/// member of one name (Snowflake's 010202 for the former). A view-level
/// (derived) metric's name is the view's alone: no table's member may have it
/// (Snowflake's 010272 for a table metric; a dimension or fact is refused too,
/// as before).
///
/// Run on the definition as declared, before
/// [`crate::expand::lower_shared_names`] gives shared names their internal
/// names; [`validate_name_uniqueness`] then holds on the lowered definition.
pub fn validate_member_names(def: &SemanticViewDefinition) -> Result<(), ParseError> {
    let members = crate::expand::members_with_tables(def);
    let mut seen: HashMap<(Option<String>, String), (crate::expand::MemberKind, &str)> =
        HashMap::new();
    for &(name, table, kind) in &members {
        let key = (
            table.map(crate::ident::normalize_ident_part),
            crate::ident::normalize_ident_part(name),
        );
        if let Some((first_kind, first_name)) = seen.get(&key) {
            let on = table.map_or_else(String::new, |t| format!(" on table '{t}'"));
            return Err(ParseError::positionless(format!(
                "duplicate name '{name}': {kind} '{name}' collides with {first_kind} \
                 '{first_name}'{on} -- a table's dimension, metric, and fact names share one \
                 namespace and are case-insensitive (quoting does not make a name distinct)"
            )));
        }
        seen.insert(key, (kind, name));
    }
    for &(name, table, kind) in &members {
        if table.is_some() {
            continue;
        }
        let key = crate::ident::normalize_ident_part(name);
        let clash = members.iter().find(|(other, other_table, _)| {
            other_table.is_some() && crate::ident::normalize_ident_part(other) == key
        });
        if let Some((other, Some(other_table), other_kind)) = clash {
            let what = if kind == crate::expand::MemberKind::Metric {
                "derived metric".to_string()
            } else {
                format!("{kind} declared without a table")
            };
            return Err(ParseError::positionless(format!(
                "duplicate name '{name}': {what} '{name}' collides with {other_kind} \
                 '{other_table}.{other}' -- a name declared without a table may not also \
                 be a table's member name (case-insensitive; quoting does not make a name \
                 distinct)"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_name_uniqueness;
    use crate::model::{Dimension, Fact, Metric, SemanticViewDefinition};

    fn def_with(dims: &[&str], metrics: &[&str], facts: &[&str]) -> SemanticViewDefinition {
        SemanticViewDefinition {
            dimensions: dims
                .iter()
                .map(|n| Dimension {
                    name: (*n).to_string(),
                    expr: (*n).to_string(),
                    ..Default::default()
                })
                .collect(),
            metrics: metrics
                .iter()
                .map(|n| Metric {
                    name: (*n).to_string(),
                    expr: format!("sum({n})"),
                    source_table: Some("o".to_string()),
                    ..Default::default()
                })
                .collect(),
            facts: facts
                .iter()
                .map(|n| Fact {
                    name: (*n).to_string(),
                    expr: (*n).to_string(),
                    source_table: Some("o".to_string()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn distinct_names_accepted() {
        let def = def_with(&["region", "status"], &["revenue"], &["net_price"]);
        assert!(validate_name_uniqueness(&def).is_ok());
    }

    #[test]
    fn duplicate_metric_names_rejected_case_insensitively() {
        let def = def_with(&[], &["Revenue", "revenue"], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("duplicate name 'revenue'")
                && err.contains("metric 'revenue' collides with metric 'Revenue'"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn dimension_metric_collision_rejected() {
        let def = def_with(&["region"], &["REGION"], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("metric 'REGION' collides with dimension 'region'"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn fact_dimension_collision_rejected() {
        let def = def_with(&["amount"], &[], &["amount"]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("fact 'amount' collides with dimension 'amount'"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn duplicate_dimension_names_rejected() {
        let def = def_with(&["region", "Region"], &[], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("dimension 'Region' collides with dimension 'region'"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn metric_fact_collision_rejected() {
        let def = def_with(&[], &["net_price"], &["Net_Price"]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("fact 'Net_Price' collides with metric 'net_price'"),
            "unexpected error: {err}"
        );
    }

    /// Regression (code-review on #84): the uniqueness key must be the same
    /// key resolution uses. A quoted `"region"` and an unquoted `REGION` both
    /// resolve to key `region`, so they MUST be rejected as duplicates —
    /// otherwise an unquoted reference silently shadows whichever was declared
    /// first (SG-13). Previously they keyed on `to_ascii_lowercase`, which saw
    /// `"region"` and `region` as distinct and accepted the pair.
    #[test]
    fn quoted_and_unquoted_folding_to_same_key_collide() {
        let def = def_with(&["\"region\"", "REGION"], &[], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("duplicate name 'REGION'") && err.contains("dimension '\"region\"'"),
            "unexpected error: {err}"
        );
    }

    /// Two quoted names differing only in case collide under DuckDB's
    /// case-insensitive rule (revised 2026-07-12): `"Region"` and `"REGION"`
    /// both fold to key `region`, so they are duplicates. (Under the earlier
    /// Snowflake-style rule they were distinct; DuckDB ignores case even for
    /// quoted identifiers.)
    #[test]
    fn quoted_names_differing_in_case_collide() {
        let def = def_with(&["\"Region\"", "\"REGION\""], &[], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("duplicate name"),
            "quoted mixed-case names share key `region`: {err}"
        );
    }

    /// An unquoted name and a quoted name with the same spelling (any case)
    /// collide — quoting is irrelevant to the key (`region` ≡ `"region"` ≡
    /// `"Region"`, all key `region`).
    #[test]
    fn unquoted_and_quoted_same_name_collide() {
        let def = def_with(&["region", "\"Region\""], &[], &[]);
        let err = validate_name_uniqueness(&def).unwrap_err().message;
        assert!(
            err.contains("duplicate name"),
            "unquoted `region` and quoted `\"Region\"` share key `region`: {err}"
        );
    }

    // --- Per-table names (Snowflake fixture `names`). -----------------------

    use super::validate_member_names;
    use crate::model::TableRef;

    fn two_tables() -> SemanticViewDefinition {
        SemanticViewDefinition {
            tables: ["c", "o"]
                .iter()
                .map(|a| TableRef {
                    alias: (*a).to_string(),
                    table: (*a).to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn dim(name: &str, table: Option<&str>) -> Dimension {
        Dimension {
            name: name.to_string(),
            expr: name.to_string(),
            source_table: table.map(str::to_string),
            ..Default::default()
        }
    }

    fn metric(name: &str, table: Option<&str>) -> Metric {
        Metric {
            name: name.to_string(),
            expr: "COUNT(*)".to_string(),
            source_table: table.map(str::to_string),
            ..Default::default()
        }
    }

    /// Fixture C1-C3: one name on two tables, of any kinds, in any case.
    #[test]
    fn one_name_on_two_tables_is_accepted() {
        let mut def = two_tables();
        def.dimensions = vec![dim("region", Some("c")), dim("REGION", Some("o"))];
        def.metrics = vec![metric("region_count", Some("c")), metric("cnt", Some("o"))];
        def.facts = vec![Fact {
            name: "cnt".to_string(),
            expr: "1".to_string(),
            source_table: Some("c".to_string()),
            ..Default::default()
        }];
        validate_member_names(&def).unwrap();
    }

    /// Fixture C4 (Snowflake's 010202): one table holds one name once,
    /// across kinds.
    #[test]
    fn one_name_twice_on_a_table_is_refused() {
        let mut def = two_tables();
        def.dimensions = vec![dim("region", Some("o"))];
        def.metrics = vec![metric("\"Region\"", Some("o"))];
        let err = validate_member_names(&def).unwrap_err().message;
        assert!(
            err.contains(
                "duplicate name '\"Region\"': metric '\"Region\"' collides with dimension \
                 'region' on table 'o'"
            ),
            "unexpected error: {err}"
        );
    }

    /// A member declared without a table is on the first table, so it
    /// collides with that table's member of its name and not another's.
    #[test]
    fn a_member_without_a_table_is_on_the_first_table() {
        let mut def = two_tables();
        def.dimensions = vec![dim("region", None), dim("region", Some("o"))];
        validate_member_names(&def).unwrap();
        def.dimensions = vec![dim("region", None), dim("region", Some("c"))];
        let err = validate_member_names(&def).unwrap_err().message;
        assert!(err.contains("on table 'c'"), "unexpected error: {err}");
    }

    /// Fixture C7 (Snowflake's 010272): a derived metric's name is no
    /// table's member name, whichever table holds it.
    #[test]
    fn a_derived_metric_named_like_a_table_member_is_refused() {
        let mut def = two_tables();
        def.metrics = vec![metric("cnt", Some("o")), metric("CNT", None)];
        let err = validate_member_names(&def).unwrap_err().message;
        assert!(
            err.contains("derived metric 'CNT' collides with metric 'o.cnt'"),
            "unexpected error: {err}"
        );
        def.metrics = vec![metric("cnt", None)];
        def.dimensions = vec![dim("cnt", Some("c"))];
        let err = validate_member_names(&def).unwrap_err().message;
        assert!(
            err.contains("derived metric 'cnt' collides with dimension 'c.cnt'"),
            "unexpected error: {err}"
        );
    }
}
