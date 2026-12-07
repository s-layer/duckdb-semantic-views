//! CREATE-time enrichment shared by the CREATE forms.
//!
//! Pre-v0.8.0 this module also hosted `DefineFromJsonVTab` — a table function
//! that the legacy `parse_function` fallback rewrote DDL into. v0.8.0's full
//! unification deleted that path; CREATE now lowers to a native INSERT against
//! `semantic_layer._definitions` directly. Only the enrichment helper remains —
//! called by `crate::parse::native_sql` (the inline body) and
//! `crate::ddl::alter_helpers_ffi` (`FROM YAML FILE`).
//!
//! # Phase 65 (v0.10.0) — read-elimination architecture
//!
//! - **D-05**: removed `resolve_pk_from_catalog`. Auto-fallback to
//!   `duckdb_constraints()` for tables without explicit PRIMARY KEY in the
//!   TABLES clause is gone. Snowflake-aligned: PKs in semantic views are
//!   LOGICAL user assertions, not physical-catalog imports.
//! - **D-06**: when a FK references a table without a PRIMARY KEY (or
//!   UNIQUE) declared in the TABLES clause, step 2 below emits an
//!   actionable hard error pointing the user at the missing declaration.
//! - **D-16 / D-17 / metadata-via-SQL**: removed all `conn`-consuming
//!   work. CREATE-time `now()` / `current_database()` / `current_schema()`
//!   capture moves to the caller's connection via `json_merge_patch`
//!   embedded in the rewritten INSERT (see `parse::emit_native_create_sql`).
//!   CREATE-time `LIMIT 0` column type inference and per-fact
//!   `typeof(expr)` inference also go — they get deferred to read-side
//!   bind callbacks under Plan 05's C++ Catalog API migration. The
//!   function signature is now `(name, def) -> Result<String, String>` —
//!   no `conn` argument, no `infer_types` flag.

/// Run all CREATE-time validation + cardinality inference and return the
/// serialized JSON string ready for storage in `_definitions`.
///
/// Steps performed in order:
/// 1. Re-run cardinality inference (catches FK→PK mismatches once PKs are
///    declared explicitly in the TABLES clause).
/// 2. Catch joins whose FK target has no `pk_columns` (and no
///    `unique_constraints`) declared in the TABLES clause — D-06 hard
///    error path.
/// 3. Run graph / facts / derived-metric / using-relationship validations.
/// 4. Serialize the validated definition to JSON.
///
/// Metadata (`created_on`, `database_name`, `schema_name`) is NOT
/// populated here — the rewritten INSERT in `emit_native_create_sql`
/// wraps the serialized JSON in a `json_merge_patch(..., json_object(
/// 'created_on', strftime(now(), '%Y-%m-%dT%H:%M:%SZ'), 'database_name',
/// current_database(), 'schema_name', current_schema()))` so `DuckDB`
/// resolves the values on the caller's connection at INSERT-time. This
/// makes CREATE SEMANTIC VIEW participate in the caller's transaction
/// without the extension needing a long-lived catalog connection
/// (D-21 + read-elimination architecture).
///
/// Column type inference (`column_type_names`, `column_types_inferred`,
/// dim/metric `output_type`, fact `output_type`) is deferred to
/// read-side bind callbacks per D-16 / D-17 — they stay empty / None
/// in the persisted JSON.
///
/// Called for the inline body (`parse::native_sql`) and for `FROM YAML FILE`
/// (`ddl::alter_helpers_ffi`, from the helper table function's bind).
pub fn enrich_definition_for_create(
    _name: &str,
    mut def: crate::model::SemanticViewDefinition,
) -> Result<String, crate::errors::ParseError> {
    // 1-3. Cardinality inference, the key checks and the graph checks.
    crate::graph::check_for_create(&mut def)?;

    // 4. Serialize. Metadata (created_on, database_name, schema_name) is
    //    populated by SQL inside the rewritten INSERT — not here. Column
    //    type inference is deferred to read-side bind (Plan 05).
    //    `temp_tables` goes out holding every name written without a schema;
    //    the INSERT keeps only those that are temporary tables in the
    //    creating session (`native_sql::temp_tables_expr`).
    //    `schema_version` (AR-4) is the lowest storage format that reads the
    //    view, so a view using nothing newer stays readable by an older
    //    release. It is added to the JSON here, not carried on the struct, so
    //    it stays out of YAML export.
    def.temp_tables = crate::expand::temp_table_candidates(&def);
    // `table_columns` is recorded by the CREATE's member check from the tables
    // themselves (TECH-DEBT #83); a YAML body that carries the key is not
    // what they hold.
    def.table_columns.clear();
    let internal = |e: serde_json::Error| crate::errors::ParseError::positionless(e.to_string());
    let mut json = serde_json::to_value(&def).map_err(internal)?;
    if let Some(object) = json.as_object_mut() {
        object.insert(
            "schema_version".to_string(),
            def.required_schema_version().into(),
        );
    }
    serde_json::to_string(&json).map_err(internal)
}

/// The view a `CREATE SEMANTIC VIEW <name> FROM YAML $$<yaml>$$` names and the
/// definition it would store, checked as that statement checks it short of
/// binding the members: the name, the YAML, and [`enrich_definition_for_create`].
/// `verify_semantic_view_yaml` (Snowflake's `verify_only`) runs this and then
/// the member check, and writes nothing.
pub fn yaml_create_definition(
    name: &str,
    yaml: &str,
) -> Result<(crate::ident::ViewRef, String), String> {
    let view = crate::ident::parse_view_ref(name).map_err(|e| format!("Invalid view name: {e}"))?;
    let def = crate::model::SemanticViewDefinition::from_yaml_with_size_cap(&view.name, yaml)?;
    let json = enrich_definition_for_create(&view.name, def).map_err(|e| e.message)?;
    Ok((view, json))
}
