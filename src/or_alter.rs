//! `CREATE OR ALTER SEMANTIC VIEW` (Phase 6.6): the definition a statement
//! gives, with what it can't state carried over from the view it alters.
//!
//! As in Snowflake, `CREATE OR ALTER` creates the view when it is missing and
//! otherwise makes it match the statement: a clause or property the statement
//! leaves out is unset. What the statement cannot state is kept:
//!
//! - **Tags.** The statement can't set any (Snowflake: "Any existing tags are
//!   preserved"), so the view's tags, and the tags of each table, dimension,
//!   fact and metric the statement keeps by name, carry over.
//! - **Materializations**, when the statement has no `MATERIALIZATIONS`
//!   clause (Snowflake's CREATE OR ALTER grammar has none; there a
//!   materialization is its own object). One is kept when the statement
//!   leaves the query it answers unchanged: the expansion of its dimensions
//!   and metrics is the same SQL under the new definition as under the old.
//!   Snowflake suspends one whose objects changed; with no refresh to resume
//!   it, this extension drops it. Its table must also resolve as it did: the
//!   statement's session must resolve names in the same database and schema,
//!   and a table that was a temporary table stays one (`temp_tables`).
//! - **`created_on`**: the view is altered, not created again.
//!
//! The outer `INSERT OR REPLACE` the statement lowers to
//! (`parse::native_sql`) reads the new definition through the
//! `__sv_or_alter(new_def, view_name, schema)` scalar, which finds the view
//! being altered in the caller's transaction and calls [`merge`].

use crate::ident::normalize_ident_part;
use crate::model::{SemanticViewDefinition, Tag};

/// Why `def` can't be a `CREATE OR ALTER`'s definition, if it can't: it sets a
/// tag on the view or on one of its objects. Snowflake's statement takes no
/// tags and keeps the existing ones.
#[must_use]
pub fn tag_error(def: &SemanticViewDefinition) -> Option<String> {
    let owner = if def.tags.is_empty() {
        def.tables
            .iter()
            .find(|t| !t.tags.is_empty())
            .map(|t| format!("table '{}'", t.alias))
            .or_else(|| {
                def.dimensions
                    .iter()
                    .find(|d| !d.tags.is_empty())
                    .map(|d| format!("dimension '{}'", d.name))
            })
            .or_else(|| {
                def.facts
                    .iter()
                    .find(|f| !f.tags.is_empty())
                    .map(|f| format!("fact '{}'", f.name))
            })
            .or_else(|| {
                def.metrics
                    .iter()
                    .find(|m| !m.tags.is_empty())
                    .map(|m| format!("metric '{}'", m.name))
            })?
    } else {
        "the view".to_string()
    };
    Some(format!(
        "CREATE OR ALTER SEMANTIC VIEW can't set tags, as in Snowflake, and {owner} has one: an \
         altered view keeps its existing tags. Set the view's own with ALTER SEMANTIC VIEW ... SET \
         TAG, or use CREATE OR REPLACE to give every tag anew"
    ))
}

/// `new`, the definition a `CREATE OR ALTER` gives, with what it can't state
/// taken from `old`, the view it alters (see the module docs). `None` creates
/// the view: `new` as it is.
#[must_use]
pub fn merge(
    view_name: &str,
    mut new: SemanticViewDefinition,
    old: Option<&SemanticViewDefinition>,
) -> SemanticViewDefinition {
    let Some(old) = old else {
        return new;
    };
    new.created_on.clone_from(&old.created_on);
    new.tags.clone_from(&old.tags);
    let table_keys = |d: &SemanticViewDefinition| -> Vec<String> {
        d.tables
            .iter()
            .map(|t| normalize_ident_part(&t.alias))
            .collect()
    };
    let new_tables = table_keys(&new);
    keep_tags(
        &mut new.tables,
        &new_tables,
        &old.tables,
        &table_keys(old),
        |t| &mut t.tags,
    );
    // A member of a name two tables hold, in either view, is its table's
    // member of that name (`expand::shared_names`); any other member is
    // matched by its name alone, so moving it to another table keeps its tags.
    let mut shared = shared_member_names(&new);
    shared.extend(shared_member_names(old));
    let (new_dims, new_facts, new_metrics) = member_keys(&new, &shared);
    let (old_dims, old_facts, old_metrics) = member_keys(old, &shared);
    keep_tags(
        &mut new.dimensions,
        &new_dims,
        &old.dimensions,
        &old_dims,
        |d| &mut d.tags,
    );
    keep_tags(&mut new.facts, &new_facts, &old.facts, &old_facts, |f| {
        &mut f.tags
    });
    keep_tags(
        &mut new.metrics,
        &new_metrics,
        &old.metrics,
        &old_metrics,
        |m| &mut m.tags,
    );
    if new.materializations.is_empty() && resolves_alike(old, &new) {
        new.materializations = old
            .materializations
            .iter()
            .filter(|mat| answers_the_same(view_name, old, &new, mat))
            .cloned()
            .collect();
        // The statement's `temp_tables` lists only the tables it names, so a
        // kept materialization's temporary table is carried over with it.
        for mat in &new.materializations {
            if let Some(name) = crate::expand::temp_table_name(&mat.table, old) {
                if !new
                    .temp_tables
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(&name))
                {
                    new.temp_tables.push(name);
                }
            }
        }
    }
    new
}

/// Whether a table name written without a database or schema resolves in the
/// same place under `old` and `new` (`expand::body_qualifier`, from the
/// session each was written in). When it does not, a materialization's table
/// is another table, whatever the expansions say.
fn resolves_alike(old: &SemanticViewDefinition, new: &SemanticViewDefinition) -> bool {
    let same = |a: Option<&str>, b: Option<&str>| match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    };
    let (old_db, old_schema) = crate::expand::body_qualifier(old);
    let (new_db, new_schema) = crate::expand::body_qualifier(new);
    same(old_db, new_db) && same(old_schema, new_schema)
}

/// The names, as `DuckDB` matches them, that members of more than one table
/// hold in `def` (tables as `expand::members_with_tables` gives them).
fn shared_member_names(def: &SemanticViewDefinition) -> std::collections::HashSet<String> {
    let mut tables: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    let mut shared = std::collections::HashSet::new();
    for (name, table, _) in crate::expand::members_with_tables(def) {
        let name = normalize_ident_part(name);
        let table = table.map(normalize_ident_part);
        match tables.get(&name) {
            Some(seen) if *seen != table => {
                shared.insert(name);
            }
            Some(_) => {}
            None => {
                tables.insert(name, table);
            }
        }
    }
    shared
}

/// Each dimension's, fact's and metric's key, as `DuckDB` matches names: its
/// name, and for a name in `shared` also its table (as
/// `expand::members_with_tables` gives it, the first table for a dimension or
/// fact declared without one).
fn member_keys(
    def: &SemanticViewDefinition,
    shared: &std::collections::HashSet<String>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut keys: Vec<String> = crate::expand::members_with_tables(def)
        .into_iter()
        .map(|(name, table, _)| {
            let name = normalize_ident_part(name);
            let table = if shared.contains(&name) {
                table.map_or_else(String::new, normalize_ident_part)
            } else {
                String::new()
            };
            format!("{table}\u{0}{name}")
        })
        .collect();
    let metrics = keys.split_off(def.dimensions.len() + def.facts.len());
    let facts = keys.split_off(def.dimensions.len());
    (keys, facts, metrics)
}

/// Give each object of `new` the tags of the object of `old` with its key
/// (`new_keys` and `old_keys`, in the objects' order).
fn keep_tags<T>(
    new: &mut [T],
    new_keys: &[String],
    old: &[T],
    old_keys: &[String],
    tags: impl Fn(&mut T) -> &mut Vec<Tag>,
) where
    T: Clone,
{
    for (n, key) in new.iter_mut().zip(new_keys) {
        if let Some(o) = old
            .iter()
            .zip(old_keys)
            .find_map(|(o, k)| (k == key).then_some(o))
        {
            let mut o = o.clone();
            *tags(n) = std::mem::take(tags(&mut o));
        }
    }
}

/// Whether `mat` answers the same query under `new` as under `old`: the
/// expansion of its dimensions and metrics, with no materialization to route
/// to and each variable as its default (`variables::Values::Probe`), is the
/// same SQL in both. A materialization naming a member `new` dropped does not
/// expand under `new`, so it is not kept. Routing takes only that exact
/// request with no `where_clause` (`expand::materialization`), so no other
/// query reads the table.
///
/// Both are expanded under `new`'s column lists (TECH-DEBT #83): a view
/// stored before 0.19.0 has none, so its bare columns would expand as written
/// and differ from the statement's qualified ones though they read the same
/// column. Where a bare name would read another column under the new lists,
/// CREATE refuses the statement before this runs.
fn answers_the_same(
    view_name: &str,
    old: &SemanticViewDefinition,
    new: &SemanticViewDefinition,
    mat: &crate::model::Materialization,
) -> bool {
    use crate::expand::{expand, DimensionName, MetricName, QueryRequest};
    let req = QueryRequest {
        dimensions: mat
            .dimensions
            .iter()
            .map(|d| DimensionName::new(d.as_str()))
            .collect(),
        metrics: mat
            .metrics
            .iter()
            .map(|m| MetricName::new(m.as_str()))
            .collect(),
        facts: vec![],
        where_clause: None,
    };
    let expansion = |def: &SemanticViewDefinition| {
        let unrouted = SemanticViewDefinition {
            materializations: Vec::new(),
            table_columns: new.table_columns.clone(),
            ..def.clone()
        };
        let bound =
            crate::variables::bind(view_name, unrouted, crate::variables::Values::Probe).ok()?;
        expand(view_name, &bound.def, &req).ok()
    };
    matches!((expansion(old), expansion(new)), (Some(a), Some(b)) if a == b)
}

/// The stored keys [`merge`] can change: those of the objects that carry tags,
/// the materializations, the temporary tables they read and `created_on`.
#[cfg(feature = "extension")]
const MERGED_KEYS: &[&str] = &[
    "created_on",
    "tags",
    "temp_tables",
    "tables",
    "dimensions",
    "facts",
    "metrics",
    "materializations",
];

/// The `__sv_or_alter(new_def, view_name, schema)` scalar: `new_def` merged
/// with the definition of `schema`.`view_name` as the caller's transaction
/// sees it, or `new_def` unchanged when there is none.
///
/// # Safety
///
/// Each pointer must point to the matching number of readable UTF-8 bytes;
/// the out-pointers and `error_buf` are as [`crate::ddl::read_ffi::run_dispatcher`]
/// takes them.
#[allow(clippy::too_many_arguments)]
#[cfg(feature = "extension")]
#[no_mangle]
pub unsafe extern "C" fn sv_or_alter_exec_rust(
    def_ptr: *const u8,
    def_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    schema_ptr: *const u8,
    schema_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    crate::ddl::read_ffi::run_dispatcher(
        out_ptr,
        out_len,
        error_buf,
        error_buf_len,
        "sv_or_alter_exec_rust",
        || {
            use crate::ddl::read_ffi::read_str_arg;
            let json = unsafe { read_str_arg(def_ptr, def_len, "definition") }?;
            let name = unsafe { read_str_arg(name_ptr, name_len, "view name") }?;
            let schema = unsafe { read_str_arg(schema_ptr, schema_len, "schema") }?;
            let new = SemanticViewDefinition::from_json(&name, &json)?;
            if let Some(e) = tag_error(&new) {
                return Err(e);
            }
            let defs = crate::ddl::read_ffi::caller_definitions(Some(&name))?;
            let old = defs
                .rows
                .iter()
                .find(|(row_schema, row_name, _)| {
                    row_name.as_deref() == Some(name.as_str())
                        && row_schema
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(&schema))
                })
                .and_then(|(_, _, d)| d.as_deref())
                .map(|d| SemanticViewDefinition::from_json(&name, d))
                .transpose()?;
            let merged = merge(&name, new, old.as_ref());
            // Only the keys `merge` sets are replaced: the stored JSON carries
            // keys the struct does not (`schema_version`).
            let internal = |e: serde_json::Error| format!("internal error: {e}");
            let mut out: serde_json::Value = serde_json::from_str(&json).map_err(internal)?;
            let merged = serde_json::to_value(&merged).map_err(internal)?;
            if let (Some(out), Some(merged)) = (out.as_object_mut(), merged.as_object()) {
                for key in MERGED_KEYS {
                    match merged.get(*key) {
                        Some(v) => out.insert((*key).to_string(), v.clone()),
                        None => out.remove(*key),
                    };
                }
            }
            serde_json::to_string(&out)
                .map(String::into_bytes)
                .map_err(internal)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{merge, tag_error};
    use crate::model::{SemanticViewDefinition, Tag, TagName};
    use crate::parse::{plan_create, RewriteAction};

    /// The definition `CREATE SEMANTIC VIEW v <body>` plans.
    fn def(body: &str) -> SemanticViewDefinition {
        match plan_create(&format!("CREATE SEMANTIC VIEW v {body}")).unwrap() {
            Some(RewriteAction::Create { def, .. }) => *def,
            other => panic!("not a CREATE: {other:?}"),
        }
    }

    fn tag(name: &str, value: &str) -> Tag {
        Tag {
            name: TagName {
                database: None,
                schema: None,
                tag: name.to_string(),
            },
            value: value.to_string(),
        }
    }

    const BODY: &str = "TABLES (o AS orders PRIMARY KEY (id)) \
        FACTS (o.amt AS o.amount) \
        DIMENSIONS (o.region AS o.region, o.status AS o.status) \
        METRICS (o.revenue AS SUM(o.amt), o.n AS COUNT(*))";

    const MAT: &str = "MATERIALIZATIONS (by_region AS (TABLE agg, DIMENSIONS (region), \
        METRICS (revenue)))";

    fn mats(d: &SemanticViewDefinition) -> Vec<&str> {
        d.materializations.iter().map(|m| m.name.as_str()).collect()
    }

    #[test]
    fn a_missing_view_is_created_as_the_statement_gives_it() {
        let new = def(BODY);
        assert_eq!(merge("v", new.clone(), None), new);
    }

    #[test]
    fn created_on_and_the_view_tags_carry_over_and_the_comment_is_the_statements() {
        let mut old = def(&format!("{BODY} COMMENT = 'old'"));
        old.created_on = Some("2026-01-01T00:00:00Z".to_string());
        old.tags = vec![tag("owner", "x")];
        let mut new = def(BODY);
        new.created_on = Some("2026-10-29T00:00:00Z".to_string());
        let got = merge("v", new, Some(&old));
        assert_eq!(got.created_on.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(got.tags, vec![tag("owner", "x")]);
        assert_eq!(got.comment, None);
    }

    /// A member keeps its tags by name, matched as `DuckDB` matches names; a
    /// renamed one is dropped and added, so its tags go.
    #[test]
    fn member_tags_follow_the_name() {
        let mut old = def(BODY);
        old.tables[0].tags = vec![tag("t", "1")];
        old.dimensions[0].tags = vec![tag("d", "1")];
        old.dimensions[1].tags = vec![tag("d", "2")];
        old.facts[0].tags = vec![tag("f", "1")];
        old.metrics[0].tags = vec![tag("m", "1")];
        let new = def("TABLES (o AS orders PRIMARY KEY (id)) \
            FACTS (o.amt AS o.amount * 2) \
            DIMENSIONS (o.\"REGION\" AS upper(o.region), o.state AS o.status) \
            METRICS (o.revenue AS SUM(o.amt), o.n AS COUNT(*))");
        let got = merge("v", new, Some(&old));
        assert_eq!(got.tables[0].tags, vec![tag("t", "1")]);
        assert_eq!(got.dimensions[0].tags, vec![tag("d", "1")]);
        assert_eq!(got.dimensions[1].tags, vec![]);
        assert_eq!(got.facts[0].tags, vec![tag("f", "1")]);
        assert_eq!(got.metrics[0].tags, vec![tag("m", "1")]);
        assert_eq!(got.metrics[1].tags, vec![]);
    }

    /// Two tables' members of one name each keep their own tags.
    #[test]
    fn member_tags_follow_the_table_and_the_name() {
        let body = "TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id)) \
            RELATIONSHIPS (oc AS o(cust_id) REFERENCES c) \
            DIMENSIONS (o.region AS o.region, c.region AS c.region)";
        let mut old = def(body);
        old.dimensions[0].tags = vec![tag("pii", "no")];
        old.dimensions[1].tags = vec![tag("pii", "yes")];
        let got = merge("v", def(body), Some(&old));
        assert_eq!(got.dimensions[0].tags, vec![tag("pii", "no")]);
        assert_eq!(got.dimensions[1].tags, vec![tag("pii", "yes")]);
    }

    /// A name on one table, in the old view and the new, keeps its tags by
    /// name alone, as before shared names: moving it to another table keeps
    /// them, and so does reordering TABLES under a member declared without one
    /// (the next test).
    #[test]
    fn an_unshared_member_keeps_its_tags_when_its_table_changes() {
        let tables = "TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id)) \
            RELATIONSHIPS (oc AS o(cust_id) REFERENCES c)";
        let mut old = def(&format!("{tables} DIMENSIONS (o.region AS o.region)"));
        old.dimensions[0].tags = vec![tag("owner", "ops")];
        let got = merge(
            "v",
            def(&format!("{tables} DIMENSIONS (c.region AS c.region)")),
            Some(&old),
        );
        assert_eq!(got.dimensions[0].tags, vec![tag("owner", "ops")]);
    }

    #[test]
    fn an_unshared_member_without_a_table_keeps_its_tags_when_tables_reorder() {
        let tables = "TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id)) \
            RELATIONSHIPS (oc AS o(cust_id) REFERENCES c)";
        let mut old = def(&format!("{tables} DIMENSIONS (o.region AS o.region)"));
        old.dimensions[0].tags = vec![tag("owner", "ops")];
        let mut new = def(&format!("{tables} DIMENSIONS (o.region AS o.region)"));
        new.dimensions[0].source_table = None;
        new.tables.reverse();
        let got = merge("v", new, Some(&old));
        assert_eq!(got.dimensions[0].tags, vec![tag("owner", "ops")]);
    }

    /// When the new view shares a name the old one held once, the old
    /// member's tags stay with its own table's member only.
    #[test]
    fn a_name_that_becomes_shared_keeps_its_tags_on_its_own_table() {
        let tables = "TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id)) \
            RELATIONSHIPS (oc AS o(cust_id) REFERENCES c)";
        let mut old = def(&format!("{tables} DIMENSIONS (o.region AS o.region)"));
        old.dimensions[0].tags = vec![tag("owner", "ops")];
        let got = merge(
            "v",
            def(&format!(
                "{tables} DIMENSIONS (c.region AS c.region, o.region AS o.region)"
            )),
            Some(&old),
        );
        assert_eq!(got.dimensions[0].tags, vec![]);
        assert_eq!(got.dimensions[1].tags, vec![tag("owner", "ops")]);
    }

    #[test]
    fn a_materialization_is_kept_while_its_query_is_unchanged() {
        let old = def(&format!("{BODY} {MAT}"));
        // `status` and `n` change; `by_region` reads neither.
        let new = def("TABLES (o AS orders PRIMARY KEY (id)) \
            FACTS (o.amt AS o.amount) \
            DIMENSIONS (o.region AS o.region, o.status AS lower(o.status)) \
            METRICS (o.revenue AS SUM(o.amt), o.n AS COUNT(o.id)) COMMENT = 'new'");
        assert_eq!(mats(&merge("v", new, Some(&old))), ["by_region"]);
    }

    #[test]
    fn a_materialization_over_a_changed_or_removed_member_is_dropped() {
        let old = def(&format!("{BODY} {MAT}"));
        for (what, body) in [
            ("the metric", BODY.replace("SUM(o.amt)", "MAX(o.amt)")),
            (
                "the fact the metric reads",
                BODY.replace("AS o.amount", "AS o.amount + 1"),
            ),
            (
                "the dimension",
                BODY.replace("AS o.region,", "AS upper(o.region),"),
            ),
            (
                "a removed dimension",
                BODY.replace("o.region AS o.region, ", ""),
            ),
            (
                "a removed metric",
                BODY.replace("o.revenue AS SUM(o.amt), ", ""),
            ),
            ("the table", BODY.replace("AS orders", "AS orders_v2")),
        ] {
            let got = merge("v", def(&body), Some(&old));
            assert!(
                got.materializations.is_empty(),
                "{what} changed: {:?}",
                mats(&got)
            );
        }
    }

    /// A view stored before 0.19.0 records no column lists, so its bare
    /// columns expand as written while the statement's expand qualified
    /// (TECH-DEBT #83). Both are compared under the statement's lists, so
    /// re-creating it unchanged keeps its materializations.
    #[test]
    fn a_materialization_is_kept_when_the_column_lists_are_first_recorded() {
        const BARE: &str = "TABLES (o AS orders PRIMARY KEY (id)) \
            DIMENSIONS (o.region AS region) \
            METRICS (o.revenue AS SUM(amount))";
        let old = def(&format!("{BARE} {MAT}"));
        let mut new = def(BARE);
        new.table_columns = [(
            "o".to_string(),
            ["id", "region", "amount"].map(str::to_string).to_vec(),
        )]
        .into_iter()
        .collect();
        assert_eq!(mats(&merge("v", new.clone(), Some(&old))), ["by_region"]);
        // A changed member still drops it.
        let mut changed = def(&BARE.replace("SUM(amount)", "MAX(amount)"));
        changed.table_columns = new.table_columns;
        assert!(merge("v", changed, Some(&old)).materializations.is_empty());
    }

    /// A table name without a schema resolves in the session's schema, so a
    /// statement run from another one would route to another table.
    #[test]
    fn a_materialization_is_dropped_when_names_resolve_elsewhere() {
        let mut old = def(&format!("{BODY} {MAT}"));
        old.database_name = Some("db".to_string());
        old.resolution_schema_name = Some("main".to_string());
        let mut new = def(BODY);
        new.database_name = Some("db".to_string());
        new.resolution_schema_name = Some("main".to_string());
        assert_eq!(mats(&merge("v", new.clone(), Some(&old))), ["by_region"]);
        new.resolution_schema_name = Some("s2".to_string());
        assert!(merge("v", new.clone(), Some(&old))
            .materializations
            .is_empty());
        new.resolution_schema_name = Some("main".to_string());
        new.database_name = Some("other".to_string());
        assert!(merge("v", new, Some(&old)).materializations.is_empty());
    }

    /// The statement's own `temp_tables` names only its tables.
    #[test]
    fn a_kept_materializations_temporary_table_stays_temporary() {
        let mut old = def(&format!("{BODY} {MAT}"));
        // Matched as `DuckDB` matches names; the materialization's spelling is kept.
        old.temp_tables = vec!["orders".to_string(), "AGG".to_string()];
        let mut new = def(BODY);
        new.temp_tables = vec!["orders".to_string()];
        let got = merge("v", new.clone(), Some(&old));
        assert_eq!(got.temp_tables, ["orders", "agg"]);
        // Dropped with its materialization.
        let got = merge(
            "v",
            def(&BODY.replace("SUM(o.amt)", "MAX(o.amt)")),
            Some(&old),
        );
        assert!(got.temp_tables.is_empty(), "{:?}", got.temp_tables);
    }

    #[test]
    fn a_materializations_clause_replaces_the_old_ones() {
        let old = def(&format!("{BODY} {MAT}"));
        let new = def(&format!(
            "{BODY} MATERIALIZATIONS (by_status AS (TABLE agg2, DIMENSIONS (status), \
             METRICS (n)))"
        ));
        assert_eq!(mats(&merge("v", new, Some(&old))), ["by_status"]);
    }

    /// A member reading a variable answers with the variable's default, so a
    /// changed default changes the query.
    #[test]
    fn a_materialization_over_a_variable_follows_its_default() {
        let body = |default: &str| {
            format!(
                "TABLES (o AS orders PRIMARY KEY (id)) VARIABLES (k INTEGER DEFAULT {default}) \
                 DIMENSIONS (o.region AS o.region) METRICS (o.revenue AS SUM(o.amount * k)) {MAT}"
            )
        };
        let old = def(&body("1"));
        let kept = def(&body("1").replace(MAT, ""));
        let changed = def(&body("2").replace(MAT, ""));
        assert_eq!(mats(&merge("v", kept, Some(&old))), ["by_region"]);
        assert!(merge("v", changed, Some(&old)).materializations.is_empty());
    }

    #[test]
    fn a_tag_anywhere_is_refused_and_named() {
        assert_eq!(tag_error(&def(BODY)), None);
        let mut d = def(BODY);
        d.metrics[1].tags = vec![tag("m", "1")];
        assert!(tag_error(&d).unwrap().contains("metric 'n' has one"));
        d.facts[0].tags = vec![tag("f", "1")];
        assert!(tag_error(&d).unwrap().contains("fact 'amt' has one"));
        d.dimensions[1].tags = vec![tag("d", "1")];
        assert!(tag_error(&d)
            .unwrap()
            .contains("dimension 'status' has one"));
        d.tables[0].tags = vec![tag("t", "1")];
        assert!(tag_error(&d).unwrap().contains("table 'o' has one"));
        d.tags = vec![tag("v", "1")];
        let e = tag_error(&d).unwrap();
        assert!(e.contains("the view has one"), "{e}");
        assert!(
            e.starts_with("CREATE OR ALTER SEMANTIC VIEW can't set tags"),
            "{e}"
        );
    }
}
