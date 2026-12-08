//! `SHOW SEMANTIC DIMENSIONS ... FOR METRIC` dispatcher (ST-2).
//!
//! A two-argument TF `(view_name, metric_name)` returning Snowflake's columns
//! `(table_name, name, data_type, required, synonyms, comment, labels)`: six
//! VARCHAR and the BOOL `required`, which goes last on the wire and fourth in
//! the output. It doesn't fit the shared `EntityRow` (extra metric arg, fan-trap
//! reachability filter, BOOL column), so it keeps its own body — but routes the
//! scaffold through [`crate::ddl::read_ffi::run_dispatcher`] like every other
//! read-side function.

#![cfg(feature = "extension")]

use std::collections::HashSet;

use crate::catalog::CatalogReader;
use crate::ddl::describe::format_json_array;
use crate::ddl::read_ffi::{read_str_arg, run_dispatcher, serialize_varchar_bool_rows};
use crate::graph::RelationshipGraph;
use crate::model::SemanticViewDefinition;
use crate::util::suggest_closest;

/// # Safety
///
/// Both name pointers must point to valid UTF-8
/// bytes of the matching length. The caller releases the returned buffer via
/// `sv_free_buffer`.
#[no_mangle]
pub unsafe extern "C" fn sv_show_semantic_dimensions_for_metric_bind_rust(
    view_name_ptr: *const u8,
    view_name_len: usize,
    metric_name_ptr: *const u8,
    metric_name_len: usize,
    sp_ptr: *const u8,
    sp_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    run_dispatcher(
        out_ptr,
        out_len,
        error_buf,
        error_buf_len,
        "sv_show_semantic_dimensions_for_metric_bind_rust",
        || unsafe {
            show_dims_for_metric(
                view_name_ptr,
                view_name_len,
                metric_name_ptr,
                metric_name_len,
                sp_ptr,
                sp_len,
            )
        },
    )
}

/// Body for [`sv_show_semantic_dimensions_for_metric_bind_rust`]: resolve the
/// view + metric, then emit each dimension with a `required` flag, filtered to
/// those a query of the metric grouped by it alone answers.
///
/// # Safety
///
/// `view_name_ptr` / `metric_name_ptr` must each be null or point to the
/// matching number of readable bytes.
// Linear resolve-and-filter path (decode names, look up view, find metric,
// walk reachable dimensions, serialize); kept together so each not-found case
// returns its own tailored diagnostic.
#[allow(clippy::too_many_lines)]
unsafe fn show_dims_for_metric(
    view_name_ptr: *const u8,
    view_name_len: usize,
    metric_name_ptr: *const u8,
    metric_name_len: usize,
    sp_ptr: *const u8,
    sp_len: usize,
) -> Result<Vec<u8>, String> {
    let view_name = read_str_arg(view_name_ptr, view_name_len, "view name")?;
    let metric_name = read_str_arg(metric_name_ptr, metric_name_len, "metric name")?;
    // FF-4: normalize the view name so quoted-identifier inputs resolve the
    // same way they do through `semantic_view()`.
    let view = crate::ident::parse_view_ref(&view_name)
        .map_err(|e| format!("Invalid view name '{view_name}': {e}"))?;
    let view_name = view.name.clone();
    let search_path = unsafe { crate::ddl::read_ffi::read_search_path(sp_ptr, sp_len) }?;

    let reader = CatalogReader::for_caller()?;
    let Some(json) = reader.lookup(&view, &search_path)? else {
        let available = reader.list_names().unwrap_or_default();
        let not_found = crate::catalog::view_not_found_msg(&view.to_string());
        return Err(match suggest_closest(&view_name, &available) {
            Some(suggestion) => format!("{not_found}. Did you mean '{suggestion}'?"),
            None => not_found,
        });
    };
    let def = SemanticViewDefinition::from_json(&view_name, &json)?;
    // Members of two tables that share a name are read under their
    // table-scoped internal names (`expand::shared_names`), and the metric is
    // named with its table; each row shows the declared name.
    let shared = crate::expand::SharedNames::of(&def);
    let ambiguous = |detail: crate::expand::NameError| {
        crate::expand::ExpandError::MemberName {
            view_name: view_name.clone(),
            detail,
        }
        .to_string()
    };
    let (def, metric_name) = match &shared {
        Some(names) => (
            crate::expand::lower_shared_names(&def)
                .map_err(ambiguous)?
                .into_owned(),
            names.stored_name(&metric_name).map_err(ambiguous)?,
        ),
        None => (def, metric_name),
    };
    let declared = |name: &str| -> String {
        shared
            .as_ref()
            .and_then(|s| s.declared(name))
            .map_or_else(|| name.to_string(), str::to_string)
    };

    // `ident_matches`, not a bare case fold. The parser embeds the RAW metric
    // name (FF-4) and a metric declared `t."total amount"` is STORED with its
    // quotes, so the same-spelling case did match under the old fold — what it
    // could not do is match ACROSS spellings: a metric declared `plain_total`
    // referenced as `FOR METRIC "plain_total"` compared `plain_total` against
    // `"plain_total"` and reported the metric as not found. This is the #28
    // name-field-matcher class — fold case AND strip quotes.
    let Some(met) = def
        .metrics
        .iter()
        .find(|m| crate::ident::ident_matches(&m.name, &metric_name))
    else {
        let available: Vec<String> = def.metrics.iter().map(|m| declared(&m.name)).collect();
        return Err(match suggest_closest(&metric_name, &available) {
            Some(suggestion) => format!(
                "metric '{metric_name}' not found in semantic view '{view_name}'. \
                 Did you mean '{suggestion}'?"
            ),
            None => format!("metric '{metric_name}' not found in semantic view '{view_name}'"),
        });
    };

    // A window metric's PARTITION BY [EXCLUDING] / ORDER BY references,
    // resolved (bare, dotted or quoted) to their declared dimensions by the
    // same resolver the query-time `WindowMetricRequiredDimension` check uses,
    // keyed by the canonical identifier. A raw `to_ascii_lowercase()` of the
    // reference used to miss `ORDER BY s.placed` and `ORDER BY "PLACED"` (the
    // #28 name-matcher class), reporting `required = false` for a dimension
    // the query then demanded.
    let required_dim_names: HashSet<String> = crate::expand::window_required_dimensions(&def, met)
        .iter()
        .map(|n| crate::ident::normalize_ident_part(n))
        .collect();

    let alias_map = def.alias_to_table_map();
    // TECH-DEBT #51: probe the dimensions' types in the caller's context.
    let types = crate::ddl::read_ffi::member_types_for_bind(
        &view_name,
        &def,
        crate::query::member_types::Wanted::DIMENSIONS,
    )?;
    if !def.joins.is_empty() {
        // Built only to surface a malformed graph as an error, as before.
        RelationshipGraph::from_definition(&def).map_err(|e| format!("graph error: {e}"))?;
    }
    // Phase 8.4: a many-to-many relationship is walked as the query walks it,
    // through its table of keys, which fans out from the key to the far side.
    let bridged = crate::expand::lower_many_to_many(&def);
    // Phase 8.5: an LOD metric is walked as the query reads it, over the
    // hidden tables of its LOD expressions.
    let lowered = crate::expand::lower_lod(&bridged);
    let met = lowered
        .metrics
        .iter()
        .find(|m| m.name == met.name)
        .unwrap_or(met);
    let mut rows: Vec<(Vec<String>, bool)> = crate::expand::dimensions_for_metric(&lowered, met)
        .into_iter()
        // Phase 8.5b: an INCLUDE or EXCLUDE expression is computed at the
        // query's dimensions, so it is grouped only by those its rows reach.
        .filter(|d| crate::expand::lod_grain_allows(&bridged, &met.name, &d.name))
        .map(|d| {
            let table_name = d
                .source_table
                .as_ref()
                .and_then(|a| alias_map.get(a).cloned())
                .unwrap_or_default();
            (
                vec![
                    table_name,
                    declared(&d.name),
                    types.dimension(d.source_table.as_deref(), &d.name, d.output_type.as_ref()),
                    format_json_array(&d.synonyms),
                    d.comment.clone().unwrap_or_default(),
                    format_json_array(&if d.is_filter {
                        vec!["FILTER".to_string()]
                    } else {
                        Vec::new()
                    }),
                ],
                required_dim_names.contains(&crate::ident::normalize_ident_part(&d.name)),
            )
        })
        .collect();
    // By name, then table, as Snowflake lists two tables' members of one name.
    rows.sort_by(|a, b| (&a.0[1], &a.0[0]).cmp(&(&b.0[1], &b.0[0])));
    serialize_varchar_bool_rows(&rows)
}
