//! Property tests for the Ossie export (`READ_OSSIE_YAML_FROM_SEMANTIC_VIEW`,
//! `src/render_ossie.rs`).
//!
//! For random well-formed definitions, in both versions the export writes:
//!
//! 1. **validates** against Apache Ossie's own JSON Schema for that version
//!    (`tests/data/ossie/`), parsed back from the YAML text the function
//!    returns, so quoting and scalar typing are checked too;
//! 2. **loses nothing**: every table, dimension, fact, metric and
//!    relationship appears once where it belongs, and each of its non-empty
//!    serde keys is either carried by the core Ossie slot this test names for
//!    it (the oracle below is a hand-written table of those slots, not the
//!    exporter's own key lists) or sits unchanged, under the native YAML key,
//!    in the extension entry. An extension key the definition does not have
//!    fails too.
//!
//! The generator varies what the mapping branches on: quoted, mixed-case and
//! unicode names (stored with their quotes), members on each table referenced
//! in another case, members with no table (base-table and LOD ones), inline
//! query tables, primary and unique keys, key columns no field reads and key
//! columns whose name a member already takes (0.3.0's hidden key fields),
//! relationships of each cardinality, ASOF and range relationships, generated
//! relationship names, output types of each Ossie datatype, and the
//! view-level metadata.

use proptest::prelude::*;
use semantic_views::ident::parse_qualified_identifier_with_quoting;
use semantic_views::model::{
    AccessModifier, Cardinality, CustomInstructions, Dimension, DistinctRange, Fact, Join,
    Materialization, MaxStaleness, Metric, NonAdditiveDim, NullsOrder, SemanticViewDefinition,
    SortOrder, TableRef, Tag, TagName, Variable, VerifiedQuery, WindowOrderBy, WindowSpec,
};
use semantic_views::render_ossie::{render_ossie_export, OssieVersion};
use serde_json::{Map, Value};

// ---------------------------------------------------------------------------
// Schemas
// ---------------------------------------------------------------------------

fn schema(file: &str) -> jsonschema::Validator {
    let path = format!("{}/tests/data/ossie/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let value: Value = serde_json::from_str(&text).expect("schema JSON");
    jsonschema::validator_for(&value).expect("schema compiles")
}

fn validators() -> &'static (jsonschema::Validator, jsonschema::Validator) {
    static V: std::sync::OnceLock<(jsonschema::Validator, jsonschema::Validator)> =
        std::sync::OnceLock::new();
    V.get_or_init(|| {
        (
            schema("ossie-0.1.1.schema.json"),
            schema("ossie-0.3.0.dev0.schema.json"),
        )
    })
}

/// Export, parse the YAML back and validate it; the parsed document.
fn export(def: &SemanticViewDefinition, version: OssieVersion) -> Result<Value, TestCaseError> {
    let yaml = render_ossie_export("view_ö", def, version)
        .map_err(|e| TestCaseError::fail(format!("export failed: {e}")))?;
    let doc: Value = yaml_serde::from_str(&yaml)
        .map_err(|e| TestCaseError::fail(format!("YAML does not parse: {e}\n{yaml}")))?;
    let (v011, v030) = validators();
    let validator = match version {
        OssieVersion::V0_1_1 => v011,
        OssieVersion::V0_3_0 => v030,
    };
    let errors: Vec<String> = validator
        .iter_errors(&doc)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    prop_assert!(
        errors.is_empty(),
        "{version:?} export fails the official schema:\n{}\n{yaml}",
        errors.join("\n")
    );
    Ok(doc)
}

// ---------------------------------------------------------------------------
// The oracle: where core Ossie carries each key
// ---------------------------------------------------------------------------

/// Keys of a member core Ossie carries: `name` (the Ossie name), `expr` (the
/// expression), `source_table` (where the member is placed), `comment`
/// (`description`), `synonyms` (`ai_context.synonyms`), and for fields
/// `is_filter` (`label: filter`).
const FIELD_CORE: &[&str] = &[
    "name",
    "expr",
    "source_table",
    "comment",
    "synonyms",
    "is_filter",
];
const METRIC_CORE: &[&str] = &["name", "expr", "source_table", "comment", "synonyms"];
/// `alias` (dataset name), `table`/`definition` (`source`), keys, `comment`,
/// `synonyms`.
const TABLE_CORE: &[&str] = &[
    "alias",
    "table",
    "definition",
    "pk_columns",
    "unique_constraints",
    "comment",
    "synonyms",
];
/// `name`, `from_alias` (`from`), `table` (`to`), the columns, and the
/// cardinality (0.3.0 core for one-to-one; checked separately).
const JOIN_CORE: &[&str] = &[
    "name",
    "from_alias",
    "table",
    "fk_columns",
    "ref_columns",
    "cardinality",
];
/// The view's members and comment; its instructions go to `ai_context`.
const VIEW_CORE: &[&str] = &[
    "tables",
    "dimensions",
    "metrics",
    "joins",
    "facts",
    "comment",
];

fn serde_map<T: serde::Serialize>(v: &T) -> Map<String, Value> {
    match serde_json::to_value(v).expect("serialize") {
        Value::Object(m) => m,
        other => panic!("not an object: {other}"),
    }
}

/// `v`'s serde keys other than `core`, null values dropped.
fn expected_ext<T: serde::Serialize>(v: &T, core: &[&str]) -> Map<String, Value> {
    let mut m = serde_map(v);
    m.retain(|k, v| !core.contains(&k.as_str()) && !v.is_null());
    m
}

fn bare(raw: &str) -> String {
    match parse_qualified_identifier_with_quoting(raw.trim()) {
        Ok(parts) if parts.len() == 1 => parts[0].0.clone(),
        _ => raw.to_string(),
    }
}

/// The match key of a name: unquoted, ASCII case folded (`DuckDB` folds
/// ASCII only, so `Ä` and `ä` differ).
fn key(raw: &str) -> String {
    bare(raw).to_ascii_lowercase()
}

/// The extension object of an Ossie node: 0.1.1's `COMMON` entry, data a JSON
/// string under `duckdb_semantic_views`; 0.3.0's `DUCKDB` entry, data an
/// object under `semantic_views`. Empty when the node has none. More than one
/// entry of ours on a node fails.
fn ext_of(node: &Value, version: OssieVersion) -> Result<Map<String, Value>, TestCaseError> {
    let (list, vendor, inner) = match version {
        OssieVersion::V0_1_1 => ("custom_extensions", "COMMON", "duckdb_semantic_views"),
        OssieVersion::V0_3_0 => ("nonportable_extensions", "DUCKDB", "semantic_views"),
    };
    let Some(entries) = node.get(list).and_then(Value::as_array) else {
        return Ok(Map::new());
    };
    prop_assert_eq!(entries.len(), 1, "one extension entry per node: {}", node);
    let entry = &entries[0];
    prop_assert_eq!(entry["vendor_name"].as_str(), Some(vendor));
    let data = match version {
        OssieVersion::V0_1_1 => {
            let text = entry["data"].as_str().expect("0.1.1 data is a string");
            serde_json::from_str::<Value>(text).expect("data is JSON")
        }
        OssieVersion::V0_3_0 => entry["data"].clone(),
    };
    let obj = data.as_object().expect("data object");
    prop_assert_eq!(obj.len(), 1, "data holds only our key: {}", data);
    let ours = obj[inner]
        .as_object()
        .expect("our key holds an object")
        .clone();
    prop_assert!(!ours.is_empty(), "an empty extension is left out: {}", node);
    Ok(ours)
}

fn expression_of(node: &Value, version: OssieVersion) -> Option<String> {
    let (list, dialect) = match version {
        OssieVersion::V0_1_1 => ("dialects", "ANSI_SQL"),
        OssieVersion::V0_3_0 => ("nonportable_dialects", "DUCKDB"),
    };
    let entries = node["expression"][list].as_array()?;
    if entries.len() != 1 || entries[0]["dialect"].as_str() != Some(dialect) {
        return None;
    }
    entries[0]["expression"].as_str().map(str::to_string)
}

fn synonyms_of(node: &Value) -> Vec<String> {
    node.get("ai_context")
        .and_then(|c| c.get("synonyms"))
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

fn named<'a>(list: &'a Value, name: &str) -> Vec<&'a Value> {
    list.as_array()
        .map(|a| {
            a.iter()
                .filter(|n| n["name"].as_str() == Some(name))
                .collect()
        })
        .unwrap_or_default()
}

fn is_lod(expr: &str) -> bool {
    expr.contains("FIXED DIMENSIONS")
}

/// The name references in a generated expression, each as its unquoted
/// parts: dot-joined runs of bare or `"quoted"` parts, skipping `'...'`
/// literals and function-call heads. Written separately from the
/// extension's scanner, for the generator's small expression language.
fn references(expr: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = expr.chars().collect();
    let is_part = |c: char| c.is_alphanumeric() || c == '_' || !c.is_ascii();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' && chars.get(i + 1) == Some(&'\'') {
                    i += 2;
                } else if chars[i] == '\'' {
                    break;
                } else {
                    i += 1;
                }
            }
            i += 1;
        } else if c == '"' || is_part(c) {
            let mut parts = Vec::new();
            loop {
                let mut part = String::new();
                if chars.get(i) == Some(&'"') {
                    i += 1;
                    while i < chars.len() {
                        if chars[i] == '"' && chars.get(i + 1) == Some(&'"') {
                            part.push('"');
                            i += 2;
                        } else if chars[i] == '"' {
                            i += 1;
                            break;
                        } else {
                            part.push(chars[i]);
                            i += 1;
                        }
                    }
                } else {
                    while i < chars.len() && is_part(chars[i]) {
                        part.push(chars[i]);
                        i += 1;
                    }
                }
                parts.push(part);
                let next = chars.get(i + 1).copied();
                if chars.get(i) == Some(&'.') && next.is_some_and(|n| n == '"' || is_part(n)) {
                    i += 1;
                } else {
                    break;
                }
            }
            let mut j = i;
            while chars.get(j).is_some_and(|c| c.is_whitespace()) {
                j += 1;
            }
            if chars.get(j) != Some(&'(') {
                out.push(parts);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Does a field expression read `column` (bare, or qualified by `dataset`)?
fn reads_column(expr: &str, dataset: &str, column: &str) -> bool {
    match parse_qualified_identifier_with_quoting(expr.trim()) {
        Ok(p) if p.len() == 1 => p[0].0.eq_ignore_ascii_case(column),
        Ok(p) if p.len() == 2 => {
            p[0].0.eq_ignore_ascii_case(dataset) && p[1].0.eq_ignore_ascii_case(column)
        }
        _ => false,
    }
}

/// The columns a 0.3.0 key list names, through the dataset's fields.
fn key_columns(dataset: &Value, names: &Value) -> Result<Vec<String>, TestCaseError> {
    let ds_name = dataset["name"].as_str().unwrap();
    let mut out = Vec::new();
    for n in names.as_array().cloned().unwrap_or_default() {
        let n = n.as_str().unwrap();
        let fields = named(&dataset["fields"], n);
        prop_assert_eq!(fields.len(), 1, "key {} names one field of {}", n, ds_name);
        let expr = expression_of(fields[0], OssieVersion::V0_3_0).unwrap();
        out.push(expr);
    }
    Ok(out)
}

fn check_columns_030(
    dataset: &Value,
    names: &Value,
    columns: &[String],
) -> Result<(), TestCaseError> {
    let ds_name = dataset["name"].as_str().unwrap();
    let exprs = key_columns(dataset, names)?;
    let mut want: Vec<String> = Vec::new();
    for c in columns {
        if !want.iter().any(|w| key(w) == key(c)) {
            want.push(c.clone());
        }
    }
    prop_assert_eq!(exprs.len(), want.len(), "{} keys {:?}", ds_name, names);
    for (expr, col) in exprs.iter().zip(&want) {
        prop_assert!(
            reads_column(expr, ds_name, &bare(col)),
            "key field `{}` does not read column {} in {}",
            expr,
            col,
            ds_name
        );
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn check_lossless(
    def: &SemanticViewDefinition,
    version: OssieVersion,
) -> Result<(), TestCaseError> {
    let doc = export(def, version)?;
    let model = match version {
        OssieVersion::V0_1_1 => {
            prop_assert_eq!(doc["version"].as_str(), Some("0.1.1"));
            let models = doc["semantic_model"].as_array().unwrap();
            prop_assert_eq!(models.len(), 1);
            models[0].clone()
        }
        OssieVersion::V0_3_0 => {
            prop_assert_eq!(doc["version"].as_str(), Some("0.3.0.dev0"));
            doc.clone()
        }
    };
    prop_assert_eq!(model["name"].as_str(), Some("view_ö"));
    prop_assert_eq!(model["description"].as_str(), def.comment.as_deref());
    prop_assert_eq!(
        model["ai_context"].as_str(),
        def.module_custom_instructions.sql_generation.as_deref()
    );

    // Tables.
    let datasets = model["datasets"].as_array().unwrap();
    prop_assert_eq!(datasets.len(), def.tables.len());
    for (t, d) in def.tables.iter().zip(datasets) {
        prop_assert_eq!(d["name"].as_str().unwrap(), t.listed_name());
        let source = t.definition.clone().unwrap_or_else(|| t.table.clone());
        prop_assert_eq!(d["source"].as_str().unwrap(), source.as_str());
        prop_assert_eq!(d["description"].as_str(), t.comment.as_deref());
        prop_assert_eq!(synonyms_of(d), t.synonyms.clone());
        let mut want = expected_ext(t, TABLE_CORE);
        if t.definition.is_some() {
            want.insert("query_source".into(), Value::Bool(true));
        }
        prop_assert_eq!(ext_of(d, version)?, want, "table {} extension", t.alias);
        match version {
            OssieVersion::V0_1_1 => {
                let pk: Vec<String> = t.pk_columns.iter().map(|c| bare(c)).collect();
                let got: Vec<String> = d["primary_key"]
                    .as_array()
                    .map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect())
                    .unwrap_or_default();
                prop_assert_eq!(got, pk);
                let uk: Vec<Vec<String>> = t
                    .unique_constraints
                    .iter()
                    .map(|u| u.iter().map(|c| bare(c)).collect())
                    .collect();
                let got: Vec<Vec<String>> = serde_json::from_value(
                    d.get("unique_keys")
                        .cloned()
                        .unwrap_or(Value::Array(vec![])),
                )
                .unwrap();
                prop_assert_eq!(got, uk);
            }
            OssieVersion::V0_3_0 => {
                check_columns_030(d, &d["primary_key"], &t.pk_columns)?;
                let uks = d.get("unique_keys").and_then(Value::as_array).cloned();
                let uks = uks.unwrap_or_default();
                prop_assert_eq!(uks.len(), t.unique_constraints.len());
                for (names, cols) in uks.iter().zip(&t.unique_constraints) {
                    check_columns_030(d, names, cols)?;
                }
            }
        }
    }
    let dataset_for = |alias: Option<&String>| -> &Value {
        let Some(alias) = alias else {
            return &datasets[0];
        };
        let i = def
            .tables
            .iter()
            .position(|t| key(&t.alias) == key(alias))
            .expect("generated members name declared tables");
        &datasets[i]
    };

    // Dimensions and facts.
    let mut view_dims = Vec::new();
    let mut view_facts = Vec::new();
    let mut field_count = vec![0usize; datasets.len()];
    let mut check_field = |name: &str,
                           expr: &str,
                           source: Option<&String>,
                           comment: Option<&String>,
                           synonyms: &[String],
                           filter: bool,
                           is_dim: bool,
                           mut want: Map<String, Value>|
     -> Result<(), TestCaseError> {
        let d = dataset_for(source);
        let i = datasets.iter().position(|x| std::ptr::eq(x, d)).unwrap();
        field_count[i] += 1;
        let found = named(&d["fields"], &bare(name));
        prop_assert_eq!(found.len(), 1, "member {} once in {}", name, d["name"]);
        let f = found[0];
        prop_assert_eq!(expression_of(f, version), Some(expr.to_string()));
        prop_assert_eq!(
            f.get("dimension").is_some(),
            is_dim,
            "{} dimension marker",
            name
        );
        prop_assert_eq!(f["label"].as_str(), filter.then_some("filter"));
        prop_assert_eq!(f["description"].as_str(), comment.map(String::as_str));
        prop_assert_eq!(synonyms_of(f), synonyms.to_vec());
        if source.is_none() {
            want.insert("source_table".into(), Value::Null);
        }
        prop_assert_eq!(ext_of(f, version)?, want, "{} extension", name);
        Ok(())
    };
    for d in &def.dimensions {
        if d.source_table.is_none() && is_lod(&d.expr) {
            view_dims.push(Value::Object(expected_ext(d, &[])));
            continue;
        }
        check_field(
            &d.name,
            &d.expr,
            d.source_table.as_ref(),
            d.comment.as_ref(),
            &d.synonyms,
            d.is_filter,
            true,
            expected_ext(d, FIELD_CORE),
        )?;
    }
    for f in &def.facts {
        if f.source_table.is_none() && is_lod(&f.expr) {
            view_facts.push(Value::Object(expected_ext(f, &[])));
            continue;
        }
        check_field(
            &f.name,
            &f.expr,
            f.source_table.as_ref(),
            f.comment.as_ref(),
            &f.synonyms,
            f.is_filter,
            false,
            expected_ext(f, FIELD_CORE),
        )?;
    }
    // No other fields, except 0.3.0's hidden key fields.
    for (i, d) in datasets.iter().enumerate() {
        let fields = d["fields"].as_array().cloned().unwrap_or_default();
        let members = fields
            .iter()
            .filter(|f| {
                ext_of(f, version)
                    .map(|e| e.get("key_column").is_none())
                    .unwrap_or(true)
            })
            .count();
        prop_assert_eq!(members, field_count[i], "fields of {}", d["name"]);
        for f in &fields {
            if let Ok(e) = ext_of(f, version) {
                if e.get("key_column").is_some() {
                    prop_assert_eq!(version, OssieVersion::V0_3_0);
                    prop_assert_eq!(e.len(), 1);
                    prop_assert_eq!(&f["extended_metadata"]["hidden"], &Value::Bool(true));
                }
            }
        }
    }

    // Metrics.
    let model_metrics = model
        .get("metrics")
        .cloned()
        .unwrap_or(Value::Array(vec![]));
    let mut model_metric_count = 0;
    let mut dataset_metric_count = vec![0usize; datasets.len()];
    // Which table each member is on: `None` for an LOD member or a view
    // metric, the base table for any other member with no table.
    let table_of = |alias: &str| def.tables.iter().position(|t| key(&t.alias) == key(alias));
    let mut lives: Vec<(String, Option<usize>)> = Vec::new();
    for (name, source, expr) in def
        .dimensions
        .iter()
        .map(|d| (&d.name, &d.source_table, &d.expr))
        .chain(
            def.facts
                .iter()
                .map(|f| (&f.name, &f.source_table, &f.expr)),
        )
    {
        let at = match source {
            Some(alias) => table_of(alias),
            None if is_lod(expr) => None,
            None => Some(0),
        };
        lives.push((key(name), at));
    }
    let fields = lives.len();
    for m in &def.metrics {
        lives.push((key(&m.name), m.source_table.as_deref().and_then(table_of)));
    }
    // 0.3.0: a dataset metric resolves within its dataset, so one reading
    // another table (by alias, or through a member placed elsewhere, such as
    // a metric that moved) is a model metric. Moves until none does.
    let reads_other = |lives: &[(String, Option<usize>)], expr: &str, own: usize| {
        references(expr).iter().any(|parts| {
            let first = parts[0].to_ascii_lowercase();
            if parts.len() == 1 {
                lives.iter().any(|(n, at)| *n == first && *at != Some(own))
            } else {
                def.tables
                    .iter()
                    .position(|t| key(&t.alias) == first)
                    .is_some_and(|i| i != own)
            }
        })
    };
    loop {
        let moves: Vec<usize> = def
            .metrics
            .iter()
            .enumerate()
            .filter(|(k, m)| {
                lives[fields + k]
                    .1
                    .is_some_and(|own| reads_other(&lives, &m.expr, own))
            })
            .map(|(k, _)| k)
            .collect();
        if moves.is_empty() {
            break;
        }
        for k in moves {
            lives[fields + k].1 = None;
        }
    }
    for (k, m) in def.metrics.iter().enumerate() {
        let mut want = expected_ext(m, METRIC_CORE);
        let own = m
            .source_table
            .as_deref()
            .map(|a| table_of(a).expect("generated metrics name declared tables"));
        let node = match (version, own) {
            (OssieVersion::V0_3_0, Some(i)) if lives[fields + k].1.is_some() => {
                let d = &datasets[i];
                dataset_metric_count[i] += 1;
                let found = named(&d["metrics"], &bare(&m.name));
                prop_assert_eq!(found.len(), 1, "metric {} once in {}", m.name, d["name"]);
                found[0].clone()
            }
            (_, own) => {
                // A model metric on a table names its dataset.
                if let Some(i) = own {
                    let dataset = bare(&def.tables[i].alias);
                    want.insert("source_table".into(), Value::String(dataset));
                }
                model_metric_count += 1;
                let found = named(&model_metrics, &bare(&m.name));
                prop_assert_eq!(found.len(), 1, "metric {} once at model level", m.name);
                found[0].clone()
            }
        };
        prop_assert_eq!(expression_of(&node, version), Some(m.expr.clone()));
        prop_assert_eq!(node["description"].as_str(), m.comment.as_deref());
        prop_assert_eq!(synonyms_of(&node), m.synonyms.clone());
        prop_assert_eq!(ext_of(&node, version)?, want, "metric {} extension", m.name);
    }
    prop_assert_eq!(
        model_metrics.as_array().map_or(0, Vec::len),
        model_metric_count
    );
    for (i, d) in datasets.iter().enumerate() {
        prop_assert_eq!(
            d.get("metrics")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            dataset_metric_count[i]
        );
    }

    // Relationships.
    let rels = model
        .get("relationships")
        .cloned()
        .unwrap_or(Value::Array(vec![]));
    prop_assert_eq!(rels.as_array().map_or(0, Vec::len), def.joins.len());
    for j in &def.joins {
        let name = j.name.clone().expect("generated joins are named");
        let found = named(&rels, &bare(&name));
        prop_assert_eq!(found.len(), 1, "relationship {} once", name);
        let r = found[0];
        let from = dataset_for(Some(&j.from_alias));
        let to = dataset_for(Some(&j.table));
        prop_assert_eq!(&r["from"], &from["name"]);
        prop_assert_eq!(&r["to"], &to["name"]);
        let to_cols = if j.ref_columns.is_empty() {
            let t = def
                .tables
                .iter()
                .find(|t| key(&t.alias) == key(&j.table))
                .unwrap();
            t.pk_columns.clone()
        } else {
            j.ref_columns.clone()
        };
        let mut want = expected_ext(j, JOIN_CORE);
        match version {
            OssieVersion::V0_1_1 => {
                let fk: Vec<String> = j.fk_columns.iter().map(|c| bare(c)).collect();
                let rc: Vec<String> = to_cols.iter().map(|c| bare(c)).collect();
                prop_assert_eq!(
                    serde_json::from_value::<Vec<String>>(r["from_columns"].clone()).unwrap(),
                    fk
                );
                prop_assert_eq!(
                    serde_json::from_value::<Vec<String>>(r["to_columns"].clone()).unwrap(),
                    rc
                );
                prop_assert!(r.get("cardinality").is_none());
                match j.cardinality {
                    Cardinality::ManyToOne => {}
                    Cardinality::OneToOne => {
                        want.insert("cardinality".into(), "OneToOne".into());
                    }
                    Cardinality::ManyToMany => {
                        want.insert("cardinality".into(), "ManyToMany".into());
                    }
                }
            }
            OssieVersion::V0_3_0 => {
                let froms = key_columns(from, &r["from_columns"])?;
                let tos = key_columns(to, &r["to_columns"])?;
                prop_assert_eq!(froms.len(), j.fk_columns.len());
                prop_assert_eq!(tos.len(), to_cols.len());
                for (e, c) in froms.iter().zip(&j.fk_columns) {
                    prop_assert!(reads_column(e, from["name"].as_str().unwrap(), &bare(c)));
                }
                for (e, c) in tos.iter().zip(&to_cols) {
                    prop_assert!(reads_column(e, to["name"].as_str().unwrap(), &bare(c)));
                }
                let card = r["cardinality"].as_str();
                match j.cardinality {
                    Cardinality::ManyToOne => prop_assert_eq!(card, None),
                    Cardinality::OneToOne => prop_assert_eq!(card, Some("OneToOne")),
                    Cardinality::ManyToMany => {
                        prop_assert_eq!(card, None);
                        want.insert("cardinality".into(), "ManyToMany".into());
                    }
                }
            }
        }
        prop_assert_eq!(ext_of(r, version)?, want, "relationship {} extension", name);
    }

    // View level.
    let mut view = def.clone();
    view.module_custom_instructions.sql_generation = None;
    let mut want = expected_ext(&view, VIEW_CORE);
    if !view_dims.is_empty() {
        want.insert("dimensions".into(), Value::Array(view_dims));
    }
    if !view_facts.is_empty() {
        want.insert("facts".into(), Value::Array(view_facts));
    }
    prop_assert_eq!(ext_of(&model, version)?, want, "view extension");
    Ok(())
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

/// Aliases stored as written: plain, quoted with a space, mixed case,
/// unicode, a quoted keyword. Distinct case-insensitively.
const ALIASES: &[&str] = &["o", "\"Ship To\"", "Cust", "région", "\"select\""];
/// Column spellings, as written in keys and relationships.
/// `"Ä"` and `ä` are two columns: `DuckDB` folds ASCII case only.
const COLUMNS: &[&str] = &["id", "\"Order ID\"", "Region", "ts", "k2", "\"Ä\"", "ä"];

fn arb_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z][a-z ]{0,12}",
        prop::sample::select(vec![
            "null".to_string(),
            "yes".to_string(),
            "1.5".to_string(),
            "a: b".to_string(),
            "x #y".to_string(),
            "line\nbreak".to_string(),
            "has \"quote\"".to_string(),
            "☕ é".to_string(),
        ]),
    ]
}

fn arb_tags() -> impl Strategy<Value = Vec<Tag>> {
    proptest::collection::vec(
        (
            proptest::option::of("[a-z]{1,6}"),
            "[a-z_]{1,8}",
            arb_text(),
        )
            .prop_map(|(schema, tag, value)| Tag {
                name: TagName {
                    database: None,
                    schema,
                    tag,
                },
                value,
            }),
        0..=2,
    )
}

fn arb_output_type() -> impl Strategy<Value = Option<String>> {
    proptest::option::of(
        prop::sample::select(vec![
            "DATE",
            "TIMESTAMP",
            "TIMESTAMP WITH TIME ZONE",
            "TIME",
            "VARCHAR",
            "DECIMAL(10,2)",
            "BIGINT",
            "DOUBLE",
            "BOOLEAN",
            "INTEGER[]",
            "INTERVAL",
        ])
        .prop_map(str::to_string),
    )
}

fn arb_columns(min: usize) -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(prop::sample::select(COLUMNS), min..=2)
        .prop_map(|v| v.into_iter().map(str::to_string).collect())
}

/// A member's placement: the index of a declared table (written in another
/// case when it is plain), or none.
#[derive(Debug, Clone, Copy)]
enum Place {
    Table(usize, bool),
    BaseTable,
    Lod,
}

fn arb_place(tables: usize) -> impl Strategy<Value = Place> {
    prop_oneof![
        6 => (0..tables, any::<bool>()).prop_map(|(i, upper)| Place::Table(i, upper)),
        1 => Just(Place::BaseTable),
        1 => Just(Place::Lod),
    ]
}

fn alias_ref(alias: &str, upper: bool) -> String {
    if upper && !alias.starts_with('"') {
        alias.to_uppercase()
    } else {
        alias.to_string()
    }
}

/// Member name number `i` in one of several spellings; the index keeps every
/// member's name distinct.
fn member_name(style: u8, prefix: &str, i: usize) -> String {
    match style % 4 {
        0 => format!("{prefix}{i}"),
        1 => format!("\"{prefix} {i}\""),
        2 => format!("{}{i}", prefix.to_uppercase()),
        _ => format!("{prefix}_é{i}"),
    }
}

#[derive(Debug, Clone)]
struct MemberSeed {
    place: Place,
    style: u8,
    comment: Option<String>,
    synonyms: Vec<String>,
    filter: bool,
    tags: Vec<Tag>,
    output_type: Option<String>,
    private: bool,
    sample: Vec<String>,
}

fn arb_member(tables: usize) -> impl Strategy<Value = MemberSeed> {
    (
        arb_place(tables),
        any::<u8>(),
        proptest::option::of(arb_text()),
        proptest::collection::vec(arb_text(), 0..=2),
        any::<bool>(),
        arb_tags(),
        arb_output_type(),
        any::<bool>(),
        proptest::collection::vec(arb_text(), 0..=2),
    )
        .prop_map(
            |(place, style, comment, synonyms, filter, tags, output_type, private, sample)| {
                MemberSeed {
                    place,
                    style,
                    comment,
                    synonyms,
                    filter,
                    tags,
                    output_type,
                    private,
                    sample,
                }
            },
        )
}

#[derive(Debug, Clone)]
struct JoinSeed {
    from: usize,
    to: usize,
    fk: Vec<String>,
    refs: Vec<String>,
    cardinality: Cardinality,
    named: bool,
    asof: bool,
    range: bool,
}

fn arb_join(tables: usize) -> impl Strategy<Value = JoinSeed> {
    (
        0..tables,
        0..tables,
        arb_columns(1),
        any::<bool>(),
        prop_oneof![
            Just(Cardinality::ManyToOne),
            Just(Cardinality::OneToOne),
            Just(Cardinality::ManyToMany)
        ],
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(from, to, fk, explicit_refs, cardinality, named, asof, range)| {
                // Same length on both sides; an empty list joins on the
                // target's primary key, which the definition builder ensures.
                let refs = if explicit_refs {
                    fk.iter().rev().cloned().collect()
                } else {
                    Vec::new()
                };
                JoinSeed {
                    from,
                    to,
                    fk,
                    refs,
                    cardinality,
                    named,
                    asof,
                    range,
                }
            },
        )
}

#[derive(Debug, Clone)]
struct TableSeed {
    query: bool,
    pk: Vec<String>,
    unique: Vec<Vec<String>>,
    comment: Option<String>,
    synonyms: Vec<String>,
    tags: Vec<Tag>,
    range: bool,
    /// A dimension named like a key column: reading it, or not.
    key_named_dim: Option<bool>,
}

fn arb_table() -> impl Strategy<Value = TableSeed> {
    (
        any::<bool>(),
        arb_columns(0),
        proptest::collection::vec(arb_columns(1), 0..=2),
        proptest::option::of(arb_text()),
        proptest::collection::vec(arb_text(), 0..=2),
        arb_tags(),
        any::<bool>(),
        proptest::option::of(any::<bool>()),
    )
        .prop_map(
            |(query, pk, unique, comment, synonyms, tags, range, key_named_dim)| TableSeed {
                query,
                pk,
                unique,
                comment,
                synonyms,
                tags,
                range,
                key_named_dim,
            },
        )
}

#[allow(clippy::too_many_lines)]
fn arb_def() -> impl Strategy<Value = SemanticViewDefinition> {
    (1usize..=3)
        .prop_flat_map(|n| {
            (
                proptest::collection::vec(arb_table(), n),
                proptest::collection::vec(arb_member(n), 1..=4),
                proptest::collection::vec(arb_member(n), 0..=3),
                proptest::collection::vec(arb_member(n), 1..=4),
                proptest::collection::vec(arb_join(n), 0..=3),
                (
                    proptest::option::of(arb_text()),
                    arb_tags(),
                    proptest::option::of(arb_text()),
                    proptest::option::of(arb_text()),
                    any::<bool>(),
                    any::<bool>(),
                ),
            )
        })
        .prop_map(|(tables, dims, facts, metrics, joins, view)| {
            let (comment, tags, sql_generation, question_categorization, staleness, extras) = view;
            let mut def = SemanticViewDefinition::default();
            for (i, t) in tables.iter().enumerate() {
                let alias = ALIASES[i].to_string();
                let mut pk = t.pk.clone();
                // A relationship may join on the target's primary key.
                if pk.is_empty() && joins.iter().any(|j| j.to == i && j.refs.is_empty()) {
                    pk = vec!["id".to_string()];
                }
                def.tables.push(TableRef {
                    table: if t.query {
                        String::new()
                    } else {
                        format!("db.main.\"tbl {i}\"")
                    },
                    definition: t
                        .query
                        .then(|| format!("SELECT * FROM src{i}\nWHERE id > 0")),
                    alias,
                    pk_columns: pk,
                    unique_constraints: t.unique.clone(),
                    comment: t.comment.clone(),
                    synonyms: t.synonyms.clone(),
                    tags: t.tags.clone(),
                    distinct_ranges: if t.range {
                        vec![DistinctRange {
                            name: format!("r{i}"),
                            start: "ts".into(),
                            end: "\"End TS\"".into(),
                        }]
                    } else {
                        Vec::new()
                    },
                });
            }
            let place = |p: Place| -> (Option<String>, bool) {
                match p {
                    Place::Table(i, upper) => (Some(alias_ref(ALIASES[i], upper)), false),
                    Place::BaseTable => (None, false),
                    Place::Lod => (None, true),
                }
            };
            for (i, m) in dims.iter().enumerate() {
                let (source_table, lod) = place(m.place);
                let expr = if lod {
                    format!("COUNT(o.id) FIXED DIMENSIONS ({})", ALIASES[0])
                } else {
                    format!("upper({}.c{i})", source_table.as_deref().unwrap_or("o"))
                };
                def.dimensions.push(Dimension {
                    name: member_name(m.style, "dim", i),
                    expr,
                    source_table,
                    output_type: m.output_type.clone(),
                    comment: m.comment.clone(),
                    synonyms: m.synonyms.clone(),
                    tags: m.tags.clone(),
                    is_filter: m.filter,
                    sample_values: m.sample.clone(),
                    is_enum: m.private && !m.sample.is_empty(),
                    cortex_search_service: None,
                });
            }
            // Dimensions named like a key column, one reading it and one not
            // (0.3.0 reuses the first and adds `<column>_key` for the second).
            for (i, t) in tables.iter().enumerate() {
                if let Some(reads) = t.key_named_dim {
                    if i == 0 || !def.dimensions.iter().any(|d| key(&d.name) == "id") {
                        def.dimensions.push(Dimension {
                            name: "id".into(),
                            expr: if reads {
                                format!("{}.id", ALIASES[i])
                            } else {
                                "upper(id)".into()
                            },
                            source_table: Some(ALIASES[i].to_string()),
                            ..Default::default()
                        });
                    }
                }
            }
            for (i, m) in facts.iter().enumerate() {
                let (source_table, lod) = place(m.place);
                def.facts.push(Fact {
                    name: member_name(m.style, "fact", i),
                    expr: if lod {
                        format!("SUM(o.amount) FIXED DIMENSIONS ({})", ALIASES[0])
                    } else {
                        format!("{}.amount * 2", source_table.as_deref().unwrap_or("o"))
                    },
                    source_table,
                    output_type: m.output_type.clone(),
                    comment: m.comment.clone(),
                    synonyms: m.synonyms.clone(),
                    tags: m.tags.clone(),
                    is_filter: m.filter,
                    access: if m.private {
                        AccessModifier::Private
                    } else {
                        AccessModifier::Public
                    },
                    sample_values: m.sample.clone(),
                });
            }
            let first_dim = def.dimensions[0].name.clone();
            for (i, m) in metrics.iter().enumerate() {
                let (source_table, _) = place(m.place);
                let name = member_name(m.style, "met", i);
                let window = i > 0 && m.filter;
                def.metrics.push(Metric {
                    expr: if window {
                        format!("AVG(met0) OVER (PARTITION BY EXCLUDING {first_dim})")
                    } else if source_table.is_some() && i % 3 == 2 {
                        // Reads the previous metric, which may itself have
                        // moved to the model (a chain of moves).
                        format!("met{} * 2", i - 1)
                    } else if let Some(source) = source_table.as_deref().filter(|_| i % 2 == 1) {
                        // Reads its own table only.
                        format!("SUM({source}.amount)")
                    } else if source_table.is_some() {
                        // Reads `o`: another table's, unless the metric is on `o`.
                        "SUM(o.amount)".into()
                    } else {
                        "met0 / NULLIF(COUNT(*), 0)".into()
                    },
                    name,
                    source_table,
                    output_type: m.output_type.clone(),
                    using_relationships: if m.private {
                        vec!["rel0".into()]
                    } else {
                        Vec::new()
                    },
                    comment: m.comment.clone(),
                    synonyms: m.synonyms.clone(),
                    tags: m.tags.clone(),
                    access: if m.private {
                        AccessModifier::Private
                    } else {
                        AccessModifier::Public
                    },
                    non_additive_by: if m.sample.is_empty() {
                        Vec::new()
                    } else {
                        vec![NonAdditiveDim {
                            dimension: first_dim.clone(),
                            order: SortOrder::Desc,
                            nulls: NullsOrder::First,
                        }]
                    },
                    window_spec: window.then(|| WindowSpec {
                        window_function: "AVG".into(),
                        inner_metric: "met0".into(),
                        extra_args: Vec::new(),
                        excluding_dims: vec![first_dim.clone()],
                        partition_dims: Vec::new(),
                        order_by: vec![WindowOrderBy {
                            expr: first_dim.clone(),
                            order: SortOrder::Asc,
                            nulls: NullsOrder::Last,
                        }],
                        frame_clause: None,
                    }),
                });
            }
            for (i, j) in joins.iter().enumerate() {
                let single = j.fk.len() == 1;
                let mut join = Join {
                    table: ALIASES[j.to].to_string(),
                    from_alias: alias_ref(ALIASES[j.from], i % 2 == 1),
                    fk_columns: j.fk.clone(),
                    ref_columns: j.refs.clone(),
                    name: j.named.then(|| format!("rel{i}")),
                    cardinality: j.cardinality,
                    asof: (j.asof && !j.refs.is_empty()).then_some(j.fk.len() - 1),
                    range_end: (j.range && !j.asof && single && !j.refs.is_empty())
                        .then(|| "\"End TS\"".to_string()),
                    generated_name: false,
                };
                if join.name.is_none() {
                    join.generated_name = true;
                    join.name = Some(join.generated_name_at(i));
                }
                def.joins.push(join);
            }
            def.comment = comment;
            def.tags = tags;
            def.module_custom_instructions = CustomInstructions {
                sql_generation,
                question_categorization,
            };
            if staleness {
                def.max_staleness = Some(MaxStaleness::Interval("2 hours".into()));
            }
            if extras {
                def.variables = vec![Variable {
                    name: "min_amount".into(),
                    data_type: Some("DECIMAL(10,2)".into()),
                    default: Some("0".into()),
                    comment: Some("floor".into()),
                }];
                def.materializations = vec![Materialization {
                    name: "daily".into(),
                    table: "agg.daily".into(),
                    dimensions: vec![first_dim.clone()],
                    metrics: vec!["met0".into()],
                }];
                def.verified_queries = vec![VerifiedQuery {
                    name: "q1".into(),
                    question: "How much?".into(),
                    verified_at: Some(1_765_000_000),
                    verified_by: Some("someone".into()),
                    use_as_onboarding_question: true,
                    sql: "SELECT 1".into(),
                }];
            }
            // Internal state CREATE fills: the export leaves it out.
            def.created_on = Some("2026-12-07T00:00:00Z".into());
            def.database_name = Some("memory".into());
            def.schema_name = Some("main".into());
            def.temp_tables = vec!["x".into()];
            def.table_columns
                .insert("o".into(), vec!["id".into(), "amount".into()]);
            def
        })
}

/// The view as the export should see it: without the state CREATE fills.
fn without_internals(def: &SemanticViewDefinition) -> SemanticViewDefinition {
    let mut d = def.clone();
    d.created_on = None;
    d.database_name = None;
    d.schema_name = None;
    d.resolution_schema_name = None;
    d.temp_tables.clear();
    d.table_columns.clear();
    d
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn ossie_011_export_is_valid_and_lossless(def in arb_def()) {
        // The oracle compares against the definition without internals; the
        // export must strip them itself (it is given `def` as stored).
        let yaml = render_ossie_export("view_ö", &def, OssieVersion::V0_1_1).unwrap();
        prop_assert!(!yaml.contains("created_on") && !yaml.contains("table_columns"));
        check_lossless(&without_internals(&def), OssieVersion::V0_1_1)?;
        prop_assert_eq!(
            render_ossie_export("view_ö", &without_internals(&def), OssieVersion::V0_1_1)
                .unwrap(),
            yaml
        );
    }

    #[test]
    fn ossie_030_export_is_valid_and_lossless(def in arb_def()) {
        let yaml = render_ossie_export("view_ö", &def, OssieVersion::V0_3_0).unwrap();
        prop_assert!(!yaml.contains("created_on") && !yaml.contains("table_columns"));
        check_lossless(&without_internals(&def), OssieVersion::V0_3_0)?;
        prop_assert_eq!(
            render_ossie_export("view_ö", &without_internals(&def), OssieVersion::V0_3_0)
                .unwrap(),
            yaml
        );
    }
}
