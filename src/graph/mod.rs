//! Relationship graph validation and topological sort for semantic view definitions.

mod cardinality;
mod derived_metrics;
mod dim_refs;
mod facts;
pub(crate) mod lod;
mod member_exprs;
mod member_refs;
mod names;
mod relationship;
mod same_table_metrics;
mod toposort;
mod using;
mod window_dims;

#[cfg(test)]
mod test_helpers;

// Public API (matches prior graph.rs surface exactly)
pub(crate) use cardinality::infer_cardinality;
pub(crate) use derived_metrics::aggregate_name;
pub use derived_metrics::{contains_aggregate_function, validate_derived_metrics};
pub use dim_refs::validate_dimension_references;
pub(crate) use dim_refs::{
    dimension_references, dimension_spans, fact_references, has_foreign_dimension_references,
    has_member_dimension_references, member_cycle, metric_references,
};
// Read by `ddl::read_ffi` (extension builds) and the unit tests only.
#[cfg(any(test, feature = "extension"))]
pub(crate) use dim_refs::refuse_bare_foreign_dimensions;
pub use facts::{find_fact_references, validate_facts};
pub use lod::validate_lod;
pub use member_exprs::validate_member_expressions;
pub use member_refs::validate_member_references;
pub use names::{validate_member_names, validate_name_uniqueness};
pub(crate) use relationship::{find_relationship, RelNameMatch};
pub use relationship::{validate_graph, RelationshipGraph};
pub use same_table_metrics::{has_same_table_metric_refs, validate_same_table_metric_refs};
pub(crate) use same_table_metrics::{inline_same_table_metrics, same_table_metric_ref_spans};
pub use using::validate_using_relationships;
pub use window_dims::validate_window_dimensions;
pub(crate) use window_dims::{all_chain_paths, chain_paths};

/// The checks `CREATE SEMANTIC VIEW` runs on a definition before storing it,
/// short of binding its members against the database (every CREATE form:
/// the DDL body, `FROM YAML`, `FROM OSSIE YAML`). Infers each relationship's
/// cardinality (filling REFERENCES columns from the target's key), refuses a
/// relationship whose target declares no key, then runs the graph checks.
///
/// # Errors
///
/// The first check that refuses the definition, with its message.
pub fn check_for_create(
    def: &mut crate::model::SemanticViewDefinition,
) -> Result<(), crate::errors::ParseError> {
    // 1. Re-run cardinality inference. Phase 65: no longer preceded by
    //    `resolve_pk_from_catalog` (D-05). Tables without explicit PRIMARY
    //    KEY in the TABLES clause that are FK-referenced by another table
    //    surface as the D-06 hard error in step 2.
    infer_cardinality(&def.tables, &mut def.joins)?;

    // 2. Catch joins that reference a target without a PRIMARY KEY (or
    //    UNIQUE constraint) declared in the TABLES clause.
    //    Phase 65 (D-06): hard-error path. v0.9.0's resolve_pk_from_catalog
    //    auto-fallback to duckdb_constraints() is gone; the error is
    //    actionable and tells the user exactly what to add.
    //
    //    Two sub-cases:
    //      (a) `REFERENCES target` (no col list) — `infer_cardinality` left
    //          `ref_columns` empty because target has no `pk_columns`.
    //      (b) `REFERENCES target(cols)` for an ASOF or range relationship
    //          whose target has no `pk_columns` and no UNIQUE constraint.
    //          Any other relationship naming columns that are no key is
    //          many-to-many (Phase 8.4) and skipped below.
    for join in &def.joins {
        // Phase 8.4: a many-to-many relationship names the referenced
        // columns, which need not be a key.
        if join.fk_columns.is_empty() || join.cardinality == crate::model::Cardinality::ManyToMany {
            continue;
        }
        let to_alias_lower = join.table.to_ascii_lowercase();
        let fk_source = join.from_alias.as_str();
        let target = def
            .tables
            .iter()
            .find(|t| t.alias.to_ascii_lowercase() == to_alias_lower);
        let Some(t) = target else {
            // Target alias unresolved — let graph validation surface that
            // with its dedicated message (more specific than D-06).
            continue;
        };

        let target_has_pk = !t.pk_columns.is_empty();
        let target_has_any_unique = !t.unique_constraints.is_empty();
        if target_has_pk || target_has_any_unique {
            // Target has some declared key — either ref_columns matches
            // (handled in step 3 below by graph::validate_graph), or it
            // doesn't (CARD-03 surfaces a column-mismatch error, which is
            // the right shape for that failure mode).
            continue;
        }

        // Phase 7.2: a range relationship's target needs a key as well as
        // its DISTINCT RANGE constraint, as every relationship target does;
        // say so rather than name a foreign key it has not got (PR #338).
        if join.range_end.is_some() {
            return Err(crate::errors::ParseError::positionless(format!(
                "Table '{target}' has no PRIMARY KEY declared but is referenced by range \
                 relationship '{rel}'. A range relationship's target needs a PRIMARY KEY \
                 (cols) or UNIQUE (cols) in the TABLES clause, as well as its DISTINCT \
                 RANGE constraint.",
                target = t.alias,
                rel = join.name.as_deref().unwrap_or("?"),
            )));
        }

        // Target has NEITHER pk_columns NOR any unique_constraints
        // declared in the TABLES clause. This is unambiguously the D-06
        // case regardless of whether ref_columns is empty (implicit
        // REFERENCES) or set (explicit REFERENCES with cols).
        return Err(crate::errors::ParseError::positionless(format!(
            "Table '{target}' has no PRIMARY KEY declared but is \
             referenced by FK in '{fk_source}'. Add PRIMARY KEY \
             (cols) or UNIQUE (cols) to the TABLES clause for \
             {target}. (v0.10.0: physical-catalog PK auto-inference \
             removed -- see CHANGELOG.)",
            target = t.alias,
            fk_source = fk_source,
        )));
    }

    // 3. Graph validations. Name rules run first (SG-13): a table's
    //    dimensions, metrics, and facts share one namespace, so collisions --
    //    within a kind or across kinds, case-insensitive -- are rejected at
    //    define time. Once shared names are lowered, every name is unique in
    //    the view, which `validate_name_uniqueness` confirms.
    // Phase 8.4: the checks see each many-to-many relationship as the query
    // reads it, through its table of keys (`expand::lower_many_to_many`), so a
    // check that walks the relationships finds no step across one: a dimension
    // reference or a window member across it is refused, as in Snowflake.
    // The relationships as declared are checked too, after name uniqueness,
    // so a self-reference or a cycle through a many-to-many relationship is
    // refused as any other is.
    // Member names are scoped to their table, as in Snowflake: two tables
    // may each hold a member of one name. Checked as declared; then the
    // checks below see each shared name as the query reads it, under a
    // table-scoped internal name (`expand::lower_shared_names`), so a
    // derived metric that names one bare is refused here.
    validate_member_names(def)?;
    let declared_many_to_many = crate::expand::has_many_to_many(def);
    let shared = crate::expand::lower_shared_names(def)
        .map_err(|e| crate::errors::ParseError::positionless(e.to_string()))?;
    let names = crate::expand::SharedNames::of(def);
    // A materialization's table has one column per name, so it cannot hold
    // two members of one name (`o.region`, `c.region`).
    if let Some(clash) = names
        .as_ref()
        .and_then(|n| n.materialization_column_clash(&shared))
    {
        return Err(crate::errors::ParseError::positionless(clash));
    }
    // An error about the lowered view names a shared member as a statement
    // does (`o.region`), not by its internal name.
    check_lowered(&shared, declared_many_to_many).map_err(|mut e| {
        if let Some(names) = &names {
            e.message = names.relabel(&e.message);
        }
        e
    })
}

/// The checks of [`check_for_create`] that see the view with its shared
/// names lowered (`def`).
fn check_lowered(
    def: &crate::model::SemanticViewDefinition,
    declared_many_to_many: bool,
) -> Result<(), crate::errors::ParseError> {
    let bridged = crate::expand::lower_many_to_many(def);
    // Phase 8.5: an LOD expression is checked as written, then the checks
    // below see it as the query reads it, through a hidden table of its own
    // (`expand::lower_lod`).
    validate_lod(&bridged)?;
    let lowered = crate::expand::lower_lod(&bridged);
    let checked = &*lowered;
    validate_name_uniqueness(checked)?;
    if declared_many_to_many {
        validate_graph(def)?;
    }
    validate_graph(checked)?;
    validate_facts(checked)?;
    validate_derived_metrics(checked)?;
    validate_using_relationships(checked)?;
    // Phase 7 PR 5: a window clause names only dimensions of related tables
    // (Snowflake's 010211, fixture 3 N0).
    validate_window_dimensions(checked)?;
    // Phase 6.3: a metric over a same-table metric names a plain one, acyclically.
    validate_same_table_metric_refs(checked)?;
    // TECH-DEBT #52 (PAR-3): last of the graph checks, because it needs the
    // fact and metric name sets the earlier ones validated -- a member
    // expression may legitimately reference those across tables, and only a
    // RAW column of another table is out of scope.
    validate_member_references(checked)?;
    // Phase 8.2: a dimension references only a dimension of a table it
    // reaches by one path (Snowflake's 010214, 010227).
    validate_dimension_references(checked)?;
    // Phase 8.3: a window fact or dimension reads only tables its own table
    // reaches by one path, so its window runs over one row per row of it.
    crate::expand::validate_window_members(checked)?;
    // TECH-DEBT #95: no aggregate in a dimension, no parameter in any member.
    validate_member_expressions(checked)?;

    Ok(())
}
