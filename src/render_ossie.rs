//! Ossie export: renders a [`SemanticViewDefinition`] as an Apache Ossie
//! (formerly OSI) document, for `READ_OSSIE_YAML_FROM_SEMANTIC_VIEW`.
//!
//! Two versions are written from one mapping. [`build`] turns the definition
//! into the shape Ossie 0.3.0 has: metrics placed on the dataset they belong
//! to, expressions in a `DUCKDB` dialect, and this extension's own state as a
//! JSON object. The writers then emit either
//!
//! - **0.1.1** (the default, and what Snowflake and dbt Core read and write):
//!   one `semantic_model` in a list, every metric at model level with its
//!   table recorded in the extension, expressions under the `ANSI_SQL`
//!   dialect (0.1.1's dialects are a closed list with no `DUCKDB`), and the
//!   extension as a `COMMON` entry whose `data` is a JSON string
//!   `{"duckdb_semantic_views": {...}}`; or
//! - **0.3.0** (experimental: the draft `0.3.0.dev0`, which may still change
//!   before Apache releases it): a flat document, dataset-scoped metrics,
//!   `nonportable_dialects` with dialect `DUCKDB`, `cardinality`, `datatype`,
//!   and a `DUCKDB` `nonportable_extensions` entry whose `data` is
//!   `{"semantic_views": {...}}`. 0.3.0 keys name fields, not columns, so a key
//!   or relationship column that no field reads gets a hidden field of its own.
//!
//! What core Ossie carries: view name and comment, tables (name, source,
//! primary and unique keys, comment, synonyms), dimensions and facts as
//! fields, metrics, relationships and their columns, member comments and
//! synonyms (`ai_context.synonyms`), named filters (`label: filter`), and the
//! view's SQL-generation instructions (the model's `ai_context`).
//!
//! Everything else stays in the extension, under the key the native YAML
//! export uses for it (`tags`, `access`, `non_additive_by`, `window_spec`,
//! `using_relationships`, `asof`, `range_end`, `distinct_ranges`, `variables`,
//! `materializations`, ...), so nothing in the definition is lost. A reader
//! that ignores the extension sees the core only: an ASOF or range
//! relationship then reads as an equality join and a semi-additive metric as
//! a plain aggregate, which can give different numbers (see the how-to).
//!
//! Expressions are written as stored, in `DuckDB` SQL. Ossie's own SQL
//! dialects differ in places (0.3.0's portable `OSSIE_SQL_2026` defines
//! division and rounding its own way), so nothing is written as portable SQL.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::model::{Cardinality, SemanticViewDefinition, TableRef};
use crate::render_yaml::strip_define_time_state;

/// The Ossie version a document is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OssieVersion {
    /// Ossie 0.1.1, the released version.
    V0_1_1,
    /// The Ossie 0.3.0 draft (`0.3.0.dev0`). Experimental.
    V0_3_0,
}

impl OssieVersion {
    /// The version written when the caller names none.
    pub const DEFAULT: Self = Self::V0_1_1;

    /// The version a `version` argument names: `0.1.1`, or `0.3.0` (also
    /// spelled `0.3.0.dev0`, the draft's own version string).
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim() {
            "0.1.1" => Ok(Self::V0_1_1),
            "0.3.0" | "0.3.0.dev0" => Ok(Self::V0_3_0),
            other => Err(format!(
                "unsupported Ossie version '{other}'; supported versions are '0.1.1' \
                 (the default) and '0.3.0' (experimental: the 0.3.0.dev0 draft)"
            )),
        }
    }

    /// The `version` value the document carries.
    #[must_use]
    pub fn document_version(self) -> &'static str {
        match self {
            Self::V0_1_1 => "0.1.1",
            Self::V0_3_0 => "0.3.0.dev0",
        }
    }
}

/// The key this extension's state sits under in a 0.1.1 `COMMON` entry.
pub const OSSIE_011_EXTENSION_KEY: &str = "duckdb_semantic_views";
/// The vendor of this extension's 0.3.0 `nonportable_extensions` entry.
pub const OSSIE_030_VENDOR: &str = "DUCKDB";
/// The key this extension's state sits under in its 0.3.0 entry.
pub const OSSIE_030_EXTENSION_KEY: &str = "semantic_views";
/// The dialect a 0.3.0 expression is written in.
pub const OSSIE_030_DIALECT: &str = "DUCKDB";
/// The dialect a 0.1.1 expression is written in.
pub const OSSIE_011_DIALECT: &str = "ANSI_SQL";

/// Export a semantic view as an Ossie YAML document.
///
/// `name` is the view's name, which the definition does not hold.
pub fn render_ossie_export(
    name: &str,
    def: &SemanticViewDefinition,
    version: OssieVersion,
) -> Result<String, String> {
    let model = build(name, def)?;
    let yaml = match version {
        OssieVersion::V0_1_1 => yaml_serde::to_string(&Doc011 {
            version: version.document_version(),
            semantic_model: [write_011(&model)?],
        }),
        OssieVersion::V0_3_0 => yaml_serde::to_string(&Doc030 {
            version: version.document_version(),
            model: write_030(&model),
        }),
    };
    yaml.map_err(|e| format!("Ossie YAML serialization error: {e}"))
}

// ---------------------------------------------------------------------------
// The mapping, in the shape Ossie 0.3.0 has
// ---------------------------------------------------------------------------

/// A semantic view mapped to Ossie, before a version is chosen.
#[derive(Debug)]
struct Model {
    name: String,
    description: Option<String>,
    /// The view's SQL-generation instructions, the model's `ai_context`.
    instructions: Option<String>,
    datasets: Vec<Dataset>,
    relationships: Vec<Relationship>,
    /// Metrics on no table (derived and LOD metrics).
    metrics: Vec<OMetric>,
    ext: Map<String, Value>,
}

#[derive(Debug)]
struct Dataset {
    name: String,
    source: String,
    primary_key: Vec<String>,
    unique_keys: Vec<Vec<String>>,
    description: Option<String>,
    synonyms: Vec<String>,
    fields: Vec<Field>,
    metrics: Vec<OMetric>,
    ext: Map<String, Value>,
}

#[derive(Debug)]
struct Field {
    name: String,
    expr: String,
    dimension: bool,
    datatype: Option<&'static str>,
    filter: bool,
    description: Option<String>,
    synonyms: Vec<String>,
    ext: Map<String, Value>,
}

#[derive(Debug, Clone)]
struct OMetric {
    name: String,
    expr: String,
    /// The name of the dataset the metric is on; `None` for a view-level
    /// metric.
    source_table: Option<String>,
    datatype: Option<&'static str>,
    description: Option<String>,
    synonyms: Vec<String>,
    ext: Map<String, Value>,
}

#[derive(Debug)]
struct Relationship {
    name: String,
    from: String,
    to: String,
    /// Positions of `from` and `to` in [`Model::datasets`].
    from_index: usize,
    to_index: usize,
    from_columns: Vec<String>,
    to_columns: Vec<String>,
    cardinality: Cardinality,
    ext: Map<String, Value>,
}

/// An identifier as Ossie names it: a single part without the quotes it may
/// be stored with (`"Ship To"` is `Ship To`), as `SHOW` and `DESCRIBE` list
/// it. Text that is not one identifier is kept as stored.
fn bare(raw: &str) -> String {
    match crate::ident::parse_qualified_identifier_with_quoting(raw.trim()) {
        Ok(mut parts) if parts.len() == 1 => parts.remove(0).0,
        _ => raw.to_string(),
    }
}

/// How the import spells an Ossie name in the definition it builds: bare
/// when it is a plain identifier, double-quoted otherwise (`Ship To` is
/// `"Ship To"`). Where a stored identifier is spelled otherwise (`"Amount"`
/// for `Amount`), the export keeps the stored spelling in the extension for
/// the identifiers a generated relationship name is computed from, so that
/// name reads back the same.
#[must_use]
pub fn ossie_spelling(name: &str) -> String {
    let mut chars = name.chars();
    let plain = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && !crate::ident::is_refused_as_name(name);
    if plain {
        name.to_string()
    } else {
        crate::expand::quote_ident(name)
    }
}

/// Whether `stored` reads back from its Ossie name as written.
fn spelled_as_imported(stored: &str) -> bool {
    ossie_spelling(&bare(stored)) == stored
}

/// The serde form of `value` without the keys core Ossie carries (`drop`) and
/// without null values (an absent optional). This is the native YAML export's
/// own shape, so the extension uses the same keys and values as that format.
fn leftover<T: Serialize>(value: &T, drop: &[&str]) -> Result<Map<String, Value>, String> {
    let Value::Object(mut map) =
        serde_json::to_value(value).map_err(|e| format!("Ossie export: {e}"))?
    else {
        return Ok(Map::new());
    };
    for key in drop {
        map.remove(*key);
    }
    map.retain(|_, v| !v.is_null());
    Ok(map)
}

/// The Ossie 0.3.0 `datatype` of a `DuckDB` type, or `Opaque` for a type with
/// no portable form (lists, structs, intervals, UUIDs, ...).
fn datatype(duckdb_type: &str) -> &'static str {
    let upper = duckdb_type.trim().to_ascii_uppercase();
    // A list or array of any element type (`DECIMAL(18,2)[]`, `DATE[3]`).
    if upper.ends_with(']') {
        return "Opaque";
    }
    let words: Vec<&str> = upper.split_whitespace().collect();
    if words.starts_with(&["TIMESTAMP", "WITH", "TIME", "ZONE"]) {
        return "DateTimeTz";
    }
    if words.starts_with(&["TIME", "WITH", "TIME", "ZONE"]) {
        return "Opaque";
    }
    let head = upper
        .split(|c: char| c == '(' || c.is_whitespace())
        .next()
        .unwrap_or_default();
    match head {
        "VARCHAR" | "TEXT" | "STRING" | "CHAR" | "BPCHAR" | "NVARCHAR" => "String",
        "TINYINT" | "SMALLINT" | "INTEGER" | "INT" | "BIGINT" | "HUGEINT" | "UTINYINT"
        | "USMALLINT" | "UINTEGER" | "UBIGINT" | "UHUGEINT" | "INT1" | "INT2" | "INT4" | "INT8"
        | "SHORT" | "LONG" | "SIGNED" => "Integer",
        "DECIMAL" | "NUMERIC" => "Decimal",
        "DOUBLE" | "FLOAT" | "REAL" | "FLOAT4" | "FLOAT8" => "Float",
        "BOOLEAN" | "BOOL" | "LOGICAL" => "Boolean",
        "DATE" => "Date",
        "TIME" => "Time",
        "TIMESTAMP" | "DATETIME" | "TIMESTAMP_S" | "TIMESTAMP_MS" | "TIMESTAMP_US"
        | "TIMESTAMP_NS" => "DateTime",
        "TIMESTAMPTZ" => "DateTimeTz",
        _ => "Opaque",
    }
}

fn is_temporal(datatype: Option<&str>) -> bool {
    matches!(datatype, Some("Date" | "Time" | "DateTime" | "DateTimeTz"))
}

/// Keys of a member that core Ossie carries.
const MEMBER_CORE: &[&str] = &["name", "expr", "source_table", "comment", "synonyms"];
/// ... and of a dimension or fact, whose `is_filter` is `label: filter`.
const FIELD_CORE: &[&str] = &[
    "name",
    "expr",
    "source_table",
    "comment",
    "synonyms",
    "is_filter",
];

/// Map a definition to the version-free Ossie shape.
fn build(name: &str, def: &SemanticViewDefinition) -> Result<Model, String> {
    let mut def = def.clone();
    strip_define_time_state(&mut def);

    if def.tables.is_empty() {
        return Err(format!(
            "semantic view '{name}' has no tables; an Ossie model needs at least one dataset"
        ));
    }
    let tables = Tables::new(name, &def);
    let dataset_of = |member: &str, alias: &str| tables.index_of(member, alias);

    let mut datasets = def
        .tables
        .iter()
        .map(dataset)
        .collect::<Result<Vec<_>, _>>()?;
    let mut view_dimensions = Vec::new();
    let mut view_facts = Vec::new();

    for d in &def.dimensions {
        let lod = crate::graph::lod::is_lod_dimension(d);
        place_field(
            &tables,
            &mut datasets,
            &mut view_dimensions,
            d,
            FieldInput {
                name: &d.name,
                expr: &d.expr,
                source_table: d.source_table.as_deref(),
                lod,
                dimension: true,
                datatype: d.output_type.as_deref().map(datatype),
                filter: d.is_filter,
                description: d.comment.as_ref(),
                synonyms: &d.synonyms,
            },
        )?;
    }
    for f in &def.facts {
        let lod = crate::graph::lod::is_lod_fact(f);
        place_field(
            &tables,
            &mut datasets,
            &mut view_facts,
            f,
            FieldInput {
                name: &f.name,
                expr: &f.expr,
                source_table: f.source_table.as_deref(),
                lod,
                dimension: false,
                datatype: f.output_type.as_deref().map(datatype),
                filter: f.is_filter,
                description: f.comment.as_ref(),
                synonyms: &f.synonyms,
            },
        )?;
    }

    // Each metric's table, then where it lands. A dataset metric must
    // resolve within its dataset (0.3.0), so one that reads another table, or
    // a metric that moved to the model, moves to the model too, naming its
    // dataset ([`metric_datasets`]).
    let declared = def
        .metrics
        .iter()
        .map(|m| {
            m.source_table
                .as_deref()
                .map(|a| dataset_of(&m.name, a))
                .transpose()
        })
        .collect::<Result<Vec<_>, String>>()?;
    let lands = metric_datasets(&tables, &def, &declared);
    let mut view_metrics = Vec::new();
    for ((m, index), at) in def.metrics.iter().zip(declared).zip(lands) {
        let metric = OMetric {
            name: bare(&m.name),
            expr: m.expr.clone(),
            source_table: index.map(|i| datasets[i].name.clone()),
            datatype: m.output_type.as_deref().map(datatype),
            description: m.comment.clone(),
            synonyms: m.synonyms.clone(),
            ext: leftover(m, MEMBER_CORE)?,
        };
        match at {
            Some(i) => datasets[i].metrics.push(metric),
            None => view_metrics.push(metric),
        }
    }

    let relationships = def
        .joins
        .iter()
        .enumerate()
        .map(|(index, j)| relationship(&tables, &def, index, j))
        .collect::<Result<Vec<_>, String>>()?;

    let instructions = def.module_custom_instructions.sql_generation.take();
    let ext = view_extension(&def, view_dimensions, view_facts)?;

    Ok(Model {
        name: name.to_string(),
        description: def.comment.clone(),
        instructions,
        datasets,
        relationships,
        metrics: view_metrics,
        ext,
    })
}

/// The view-level state the model's core does not carry, with the LOD
/// dimensions and facts that have no dataset. `def`'s SQL-generation
/// instructions must already be taken out (they are the model's
/// `ai_context`).
fn view_extension(
    def: &SemanticViewDefinition,
    view_dimensions: Vec<Map<String, Value>>,
    view_facts: Vec<Map<String, Value>>,
) -> Result<Map<String, Value>, String> {
    let mut ext = leftover(
        def,
        &[
            "tables",
            "dimensions",
            "metrics",
            "joins",
            "facts",
            "comment",
        ],
    )?;
    for (key, members) in [("dimensions", view_dimensions), ("facts", view_facts)] {
        if !members.is_empty() {
            ext.insert(
                key.into(),
                Value::Array(members.into_iter().map(Value::Object).collect()),
            );
        }
    }
    Ok(ext)
}

/// Where each metric lands: its table's dataset (`declared`), or `None` for
/// the model. Moves out every metric that reads another dataset, repeating
/// until none moves; a metric only ever moves out, so this ends.
fn metric_datasets(
    tables: &Tables<'_>,
    def: &SemanticViewDefinition,
    declared: &[Option<usize>],
) -> Vec<Option<usize>> {
    let mut lands = declared.to_vec();
    loop {
        let placed = member_datasets(tables, def, &lands);
        let mut moved = false;
        for (m, at) in def.metrics.iter().zip(lands.iter_mut()) {
            if at.is_some_and(|i| reads_other_dataset(&m.expr, i, tables, &placed)) {
                *at = None;
                moved = true;
            }
        }
        if !moved {
            return lands;
        }
    }
}

/// Where each member lives, by name key: `Some(dataset)`, or `None` for a
/// member on no dataset (an LOD member, or a metric at model level). A
/// dimension or fact with no table that is not LOD is the base table's, as
/// [`place_field`] places it; metrics are where `metrics_at` puts them.
fn member_datasets(
    tables: &Tables<'_>,
    def: &SemanticViewDefinition,
    metrics_at: &[Option<usize>],
) -> HashMap<String, Vec<Option<usize>>> {
    let mut placed: HashMap<String, Vec<Option<usize>>> = HashMap::new();
    // `on_base`: a member with no table is the base table's (a non-LOD
    // dimension or fact); otherwise it is on no dataset.
    let mut add = |name: &str, source: Option<&str>, on_base: bool| {
        let at = match source {
            Some(alias) => tables.lookup(alias),
            None => on_base.then_some(0),
        };
        placed
            .entry(crate::ident::normalize_ident_part(name))
            .or_default()
            .push(at);
    };
    for d in &def.dimensions {
        add(
            &d.name,
            d.source_table.as_deref(),
            !crate::graph::lod::is_lod_dimension(d),
        );
    }
    for f in &def.facts {
        add(
            &f.name,
            f.source_table.as_deref(),
            !crate::graph::lod::is_lod_fact(f),
        );
    }
    for (m, at) in def.metrics.iter().zip(metrics_at) {
        placed
            .entry(crate::ident::normalize_ident_part(&m.name))
            .or_default()
            .push(*at);
    }
    placed
}

/// Does `expr`, a metric on dataset `own`, read another dataset: a reference
/// qualified by another table's alias, or a bare reference to a member that
/// lives only elsewhere (another table's, or an LOD member)?
fn reads_other_dataset(
    expr: &str,
    own: usize,
    tables: &Tables<'_>,
    placed: &HashMap<String, Vec<Option<usize>>>,
) -> bool {
    crate::expr_tokens::scan_references(expr).iter().any(|r| {
        if r.is_bare() {
            // A bare name reads the dataset's own member of the name when it
            // has one, though another table has one too
            // (`expand::shared_names`).
            placed
                .get(&r.key())
                .is_some_and(|at| !at.contains(&Some(own)) && at.iter().any(|a| *a != Some(own)))
        } else {
            tables
                .index
                .get(&r.first_part_key())
                .is_some_and(|i| *i != own)
        }
    })
}

/// A dimension or fact, as [`place_field`] needs it.
#[derive(Clone, Copy)]
struct FieldInput<'a> {
    name: &'a str,
    expr: &'a str,
    source_table: Option<&'a str>,
    lod: bool,
    dimension: bool,
    datatype: Option<&'static str>,
    filter: bool,
    description: Option<&'a String>,
    synonyms: &'a [String],
}

/// Add a dimension or fact to the dataset of its table. An LOD member is on
/// no table, and Ossie has no view-level field, so it goes whole into
/// `view_members` (the model extension's `dimensions` / `facts`). A member
/// with no table that is not LOD is read as the base table's, as expansion
/// reads it; its extension's null `source_table` says so.
fn place_field<T: Serialize>(
    tables: &Tables<'_>,
    datasets: &mut [Dataset],
    view_members: &mut Vec<Map<String, Value>>,
    member: &T,
    input: FieldInput<'_>,
) -> Result<(), String> {
    let mut ext = leftover(member, FIELD_CORE)?;
    let index = match input.source_table {
        Some(alias) => tables.index_of(input.name, alias)?,
        None if input.lod => {
            view_members.push(leftover(member, &[])?);
            return Ok(());
        }
        None => {
            ext.insert("source_table".into(), Value::Null);
            0
        }
    };
    datasets[index].fields.push(Field {
        name: bare(input.name),
        expr: input.expr.to_string(),
        dimension: input.dimension,
        datatype: input.datatype,
        filter: input.filter,
        description: input.description.cloned(),
        synonyms: input.synonyms.to_vec(),
        ext,
    });
    Ok(())
}

/// The view's tables by alias, for placing members and relationships.
struct Tables<'a> {
    view: &'a str,
    index: HashMap<String, usize>,
}

impl<'a> Tables<'a> {
    fn new(view: &'a str, def: &SemanticViewDefinition) -> Self {
        Self {
            view,
            index: def
                .tables
                .iter()
                .enumerate()
                .map(|(i, t)| (crate::ident::normalize_ident_part(&t.alias), i))
                .collect(),
        }
    }

    /// The position of the table `alias` names, matched as `DuckDB` matches
    /// identifiers.
    fn lookup(&self, alias: &str) -> Option<usize> {
        self.index
            .get(&crate::ident::normalize_ident_part(alias))
            .copied()
    }

    /// The position of the table `alias` names, or an error naming `member`.
    fn index_of(&self, member: &str, alias: &str) -> Result<usize, String> {
        self.lookup(alias).ok_or_else(|| {
            format!(
                "'{member}' in semantic view '{}' is on table '{alias}', which the view \
                     does not declare",
                self.view
            )
        })
    }
}

fn relationship(
    tables: &Tables<'_>,
    def: &SemanticViewDefinition,
    index: usize,
    j: &crate::model::Join,
) -> Result<Relationship, String> {
    let rel_name = j.name.clone().unwrap_or_else(|| j.generated_name_at(index));
    let from = tables.index_of(&rel_name, &j.from_alias)?;
    let to = tables.index_of(&rel_name, &j.table)?;
    // A relationship written without REFERENCES columns joins on the
    // referenced table's primary key.
    let to_columns = if j.ref_columns.is_empty() {
        def.tables[to].pk_columns.clone()
    } else {
        j.ref_columns.clone()
    };
    let mut ext = leftover(
        j,
        &[
            "table",
            "from_alias",
            "fk_columns",
            "ref_columns",
            "name",
            "cardinality",
        ],
    )?;
    // A relationship stored without a name (a view from before generated
    // names were stored) has the generated one, as SHOW lists it; say so,
    // as for a stored generated name, so it reads back as one.
    if j.name.is_none() {
        ext.insert("generated_name".into(), Value::Bool(true));
    }
    // The generated name is computed from the stored spelling of the
    // foreign-key columns, which Ossie's bare names lose.
    if !j.fk_columns.iter().all(|c| spelled_as_imported(c)) {
        ext.insert(
            "fk_columns".into(),
            Value::Array(j.fk_columns.iter().cloned().map(Value::String).collect()),
        );
    }
    if j.fk_columns.is_empty() || to_columns.is_empty() {
        return Err(format!(
            "relationship '{rel_name}' in semantic view '{}' has no join columns to export",
            tables.view
        ));
    }
    Ok(Relationship {
        name: bare(&rel_name),
        from: def.tables[from].listed_name(),
        to: def.tables[to].listed_name(),
        from_index: from,
        to_index: to,
        from_columns: j.fk_columns.iter().map(|c| bare(c)).collect(),
        to_columns: to_columns.iter().map(|c| bare(c)).collect(),
        cardinality: j.cardinality,
        ext,
    })
}

fn dataset(t: &TableRef) -> Result<Dataset, String> {
    let mut ext = leftover(
        t,
        &[
            "alias",
            "table",
            "definition",
            "pk_columns",
            "unique_constraints",
            "comment",
            "synonyms",
        ],
    )?;
    // Members and relationships name the table by its alias, and a
    // generated relationship name is computed from it: keep a spelling the
    // import would not give it.
    if !spelled_as_imported(&t.alias) {
        ext.insert("alias".into(), Value::String(t.alias.clone()));
    }
    // Ossie's `source` is a table or a query; say which, so the text of a
    // query is not read as a table name.
    let source = match &t.definition {
        Some(query) => {
            ext.insert("query_source".into(), Value::Bool(true));
            query.clone()
        }
        None => t.table.clone(),
    };
    Ok(Dataset {
        name: t.listed_name(),
        source,
        primary_key: t.pk_columns.iter().map(|c| bare(c)).collect(),
        unique_keys: t
            .unique_constraints
            .iter()
            .map(|u| u.iter().map(|c| bare(c)).collect())
            .collect(),
        description: t.comment.clone(),
        synonyms: t.synonyms.clone(),
        fields: Vec::new(),
        metrics: Vec::new(),
        ext,
    })
}

// ---------------------------------------------------------------------------
// Output documents
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct Doc011 {
    version: &'static str,
    semantic_model: [OutModel; 1],
}

#[derive(Serialize)]
struct Doc030 {
    version: &'static str,
    #[serde(flatten)]
    model: OutModel,
}

#[derive(Serialize)]
struct OutModel {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_context: Option<AiContext>,
    datasets: Vec<OutDataset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    relationships: Vec<OutRelationship>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    metrics: Vec<OutMetric>,
    #[serde(flatten)]
    ext: Extensions,
}

#[derive(Serialize)]
#[serde(untagged)]
enum AiContext {
    Text(String),
    Synonyms { synonyms: Vec<String> },
}

fn synonyms_context(synonyms: &[String]) -> Option<AiContext> {
    (!synonyms.is_empty()).then(|| AiContext::Synonyms {
        synonyms: synonyms.to_vec(),
    })
}

#[derive(Serialize, Default)]
struct Extensions {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    custom_extensions: Vec<Ext011>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nonportable_extensions: Vec<Ext030>,
}

#[derive(Serialize)]
struct Ext011 {
    vendor_name: &'static str,
    data: String,
}

#[derive(Serialize)]
struct Ext030 {
    vendor_name: &'static str,
    data: Value,
}

#[derive(Serialize)]
struct OutExpression {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    dialects: Vec<DialectExpression>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nonportable_dialects: Vec<DialectExpression>,
}

#[derive(Serialize)]
struct DialectExpression {
    dialect: &'static str,
    expression: String,
}

#[derive(Serialize)]
struct OutDataset {
    name: String,
    source: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    primary_key: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unique_keys: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_context: Option<AiContext>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<OutField>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    metrics: Vec<OutMetric>,
    #[serde(flatten)]
    ext: Extensions,
}

#[derive(Serialize)]
struct OutDimension {
    #[serde(skip_serializing_if = "Option::is_none")]
    is_time: Option<bool>,
}

#[derive(Serialize)]
struct FieldMetadata {
    hidden: bool,
}

#[derive(Serialize)]
struct OutField {
    name: String,
    expression: OutExpression,
    #[serde(skip_serializing_if = "Option::is_none")]
    dimension: Option<OutDimension>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    datatype: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_context: Option<AiContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extended_metadata: Option<FieldMetadata>,
    #[serde(flatten)]
    ext: Extensions,
}

#[derive(Serialize)]
struct OutRelationship {
    name: String,
    from: String,
    to: String,
    from_columns: Vec<String>,
    to_columns: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cardinality: Option<&'static str>,
    #[serde(flatten)]
    ext: Extensions,
}

#[derive(Serialize)]
struct OutMetric {
    name: String,
    expression: OutExpression,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    datatype: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_context: Option<AiContext>,
    #[serde(flatten)]
    ext: Extensions,
}

fn cardinality_name(c: Cardinality) -> &'static str {
    match c {
        Cardinality::ManyToOne => "ManyToOne",
        Cardinality::OneToOne => "OneToOne",
        Cardinality::ManyToMany => "ManyToMany",
    }
}

// ---------------------------------------------------------------------------
// 0.1.1
// ---------------------------------------------------------------------------

fn ext_011(ext: Map<String, Value>) -> Result<Extensions, String> {
    if ext.is_empty() {
        return Ok(Extensions::default());
    }
    let mut wrapped = Map::new();
    wrapped.insert(OSSIE_011_EXTENSION_KEY.into(), Value::Object(ext));
    let data =
        serde_json::to_string(&Value::Object(wrapped)).map_err(|e| format!("Ossie export: {e}"))?;
    Ok(Extensions {
        custom_extensions: vec![Ext011 {
            vendor_name: "COMMON",
            data,
        }],
        nonportable_extensions: Vec::new(),
    })
}

fn expression_011(expr: &str) -> OutExpression {
    OutExpression {
        dialects: vec![DialectExpression {
            dialect: OSSIE_011_DIALECT,
            expression: expr.to_string(),
        }],
        nonportable_dialects: Vec::new(),
    }
}

fn metric_011(m: &OMetric) -> Result<OutMetric, String> {
    let mut ext = m.ext.clone();
    // 0.1.1 metrics are all at model level: record the table a metric is on.
    if let Some(table) = &m.source_table {
        ext.insert("source_table".into(), Value::String(table.clone()));
    }
    Ok(OutMetric {
        name: m.name.clone(),
        expression: expression_011(&m.expr),
        description: m.description.clone(),
        datatype: None,
        ai_context: synonyms_context(&m.synonyms),
        ext: ext_011(ext)?,
    })
}

fn write_011(model: &Model) -> Result<OutModel, String> {
    let mut metrics = Vec::new();
    let mut datasets = Vec::new();
    for d in &model.datasets {
        for m in &d.metrics {
            metrics.push(metric_011(m)?);
        }
        let fields = d
            .fields
            .iter()
            .map(|f| {
                Ok(OutField {
                    name: f.name.clone(),
                    expression: expression_011(&f.expr),
                    dimension: f.dimension.then(|| OutDimension {
                        is_time: is_temporal(f.datatype).then_some(true),
                    }),
                    label: f.filter.then_some("filter"),
                    description: f.description.clone(),
                    datatype: None,
                    ai_context: synonyms_context(&f.synonyms),
                    extended_metadata: None,
                    ext: ext_011(f.ext.clone())?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        datasets.push(OutDataset {
            name: d.name.clone(),
            source: d.source.clone(),
            primary_key: d.primary_key.clone(),
            unique_keys: d.unique_keys.clone(),
            description: d.description.clone(),
            ai_context: synonyms_context(&d.synonyms),
            fields,
            metrics: Vec::new(),
            ext: ext_011(d.ext.clone())?,
        });
    }
    for m in &model.metrics {
        metrics.push(metric_011(m)?);
    }
    let relationships = model
        .relationships
        .iter()
        .map(|r| {
            let mut ext = r.ext.clone();
            // 0.1.1 has no cardinality; one other than the default goes in
            // the extension.
            if r.cardinality != Cardinality::ManyToOne {
                ext.insert(
                    "cardinality".into(),
                    Value::String(cardinality_name(r.cardinality).into()),
                );
            }
            Ok(OutRelationship {
                name: r.name.clone(),
                from: r.from.clone(),
                to: r.to.clone(),
                from_columns: r.from_columns.clone(),
                to_columns: r.to_columns.clone(),
                cardinality: None,
                ext: ext_011(ext)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(OutModel {
        name: model.name.clone(),
        description: model.description.clone(),
        ai_context: model.instructions.clone().map(AiContext::Text),
        datasets,
        relationships,
        metrics,
        ext: ext_011(model.ext.clone())?,
    })
}

// ---------------------------------------------------------------------------
// 0.3.0 (experimental)
// ---------------------------------------------------------------------------

fn ext_030(ext: Map<String, Value>) -> Extensions {
    if ext.is_empty() {
        return Extensions::default();
    }
    let mut wrapped = Map::new();
    wrapped.insert(OSSIE_030_EXTENSION_KEY.into(), Value::Object(ext));
    Extensions {
        custom_extensions: Vec::new(),
        nonportable_extensions: vec![Ext030 {
            vendor_name: OSSIE_030_VENDOR,
            data: Value::Object(wrapped),
        }],
    }
}

fn expression_030(expr: &str) -> OutExpression {
    OutExpression {
        dialects: Vec::new(),
        nonportable_dialects: vec![DialectExpression {
            dialect: OSSIE_030_DIALECT,
            expression: expr.to_string(),
        }],
    }
}

fn metric_030(m: &OMetric) -> OutMetric {
    OutMetric {
        name: m.name.clone(),
        expression: expression_030(&m.expr),
        description: m.description.clone(),
        datatype: m.datatype,
        ai_context: synonyms_context(&m.synonyms),
        ext: ext_030(m.ext.clone()),
    }
}

/// A model-level metric. One on a table that reads another dataset names
/// its own dataset in the extension, as every 0.1.1 metric does.
fn model_metric_030(m: &OMetric) -> OutMetric {
    let mut out = m.clone();
    if let Some(table) = &m.source_table {
        out.ext
            .insert("source_table".into(), Value::String(table.clone()));
    }
    metric_030(&out)
}

/// Does `expr` read exactly `column`, bare or qualified by the dataset?
fn reads_column(expr: &str, dataset: &str, column: &str) -> bool {
    let Ok(parts) = crate::ident::parse_qualified_identifier_with_quoting(expr.trim()) else {
        return false;
    };
    let key = |s: &str| s.to_ascii_lowercase();
    match parts.as_slice() {
        [(c, _)] => key(c) == key(column),
        [(t, _), (c, _)] => key(t) == key(dataset) && key(c) == key(column),
        _ => false,
    }
}

/// Key columns resolved to field names: 0.3.0 keys and relationships name
/// fields, not source columns.
struct KeyFields {
    /// `column -> field name`, per dataset, by column with ASCII case folded
    /// (`DuckDB`'s identifier rule: `Ä` and `ä` are two columns).
    names: Vec<HashMap<String, String>>,
    /// Hidden fields added for columns no field reads, per dataset.
    added: Vec<Vec<OutField>>,
}

impl KeyFields {
    fn new(model: &Model) -> Self {
        Self {
            names: vec![HashMap::new(); model.datasets.len()],
            added: model.datasets.iter().map(|_| Vec::new()).collect(),
        }
    }

    fn field_for(&mut self, model: &Model, index: usize, column: &str) -> String {
        let key = column.to_ascii_lowercase();
        if let Some(name) = self.names[index].get(&key) {
            return name.clone();
        }
        let d = &model.datasets[index];
        let name =
            if let Some(f) = d.fields.iter().find(|f| {
                f.name.to_ascii_lowercase() == key && reads_column(&f.expr, &d.name, column)
            }) {
                f.name.clone()
            } else {
                // Field and metric names share one namespace in a dataset.
                let taken = |n: &str| {
                    let n = n.to_ascii_lowercase();
                    d.fields.iter().any(|f| f.name.to_ascii_lowercase() == n)
                        || d.metrics.iter().any(|m| m.name.to_ascii_lowercase() == n)
                        || self.added[index]
                            .iter()
                            .any(|f| f.name.to_ascii_lowercase() == n)
                };
                let mut name = column.to_string();
                let mut n = 1;
                while taken(&name) {
                    name = if n == 1 {
                        format!("{column}_key")
                    } else {
                        format!("{column}_key{n}")
                    };
                    n += 1;
                }
                let mut ext = Map::new();
                ext.insert("key_column".into(), Value::Bool(true));
                self.added[index].push(OutField {
                    name: name.clone(),
                    expression: expression_030(&crate::expand::quote_ident_if_needed(column)),
                    dimension: None,
                    label: None,
                    description: None,
                    datatype: None,
                    ai_context: None,
                    extended_metadata: Some(FieldMetadata { hidden: true }),
                    ext: ext_030(ext),
                });
                name
            };
        self.names[index].insert(key, name.clone());
        name
    }
}

/// Distinct names, first occurrence kept (0.3.0 keys name each field once).
fn distinct(names: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .filter(|n| seen.insert(n.to_ascii_lowercase()))
        .collect()
}

fn write_030(model: &Model) -> OutModel {
    let mut keys = KeyFields::new(model);

    let mut primary_keys = Vec::new();
    let mut unique_keys = Vec::new();
    for (i, d) in model.datasets.iter().enumerate() {
        primary_keys.push(distinct(
            d.primary_key
                .iter()
                .map(|c| keys.field_for(model, i, c))
                .collect(),
        ));
        unique_keys.push(
            d.unique_keys
                .iter()
                .map(|u| distinct(u.iter().map(|c| keys.field_for(model, i, c)).collect()))
                .filter(|u| !u.is_empty())
                .collect::<Vec<_>>(),
        );
    }
    let relationships = model
        .relationships
        .iter()
        .map(|r| {
            let (from, to) = (r.from_index, r.to_index);
            let mut ext = r.ext.clone();
            let cardinality = match r.cardinality {
                Cardinality::ManyToOne => None,
                Cardinality::OneToOne => Some("OneToOne"),
                // 0.3.0 has no many-to-many; leaving it out reads as the
                // default many-to-one, so the extension says what it is.
                Cardinality::ManyToMany => {
                    ext.insert("cardinality".into(), Value::String("ManyToMany".into()));
                    None
                }
            };
            OutRelationship {
                name: r.name.clone(),
                from: r.from.clone(),
                to: r.to.clone(),
                from_columns: r
                    .from_columns
                    .iter()
                    .map(|c| keys.field_for(model, from, c))
                    .collect(),
                to_columns: r
                    .to_columns
                    .iter()
                    .map(|c| keys.field_for(model, to, c))
                    .collect(),
                cardinality,
                ext: ext_030(ext),
            }
        })
        .collect();

    let datasets = model
        .datasets
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut fields: Vec<OutField> = d
                .fields
                .iter()
                .map(|f| OutField {
                    name: f.name.clone(),
                    expression: expression_030(&f.expr),
                    // 0.3.0 defaults is_time from a temporal datatype.
                    dimension: f.dimension.then_some(OutDimension { is_time: None }),
                    label: f.filter.then_some("filter"),
                    description: f.description.clone(),
                    datatype: f.datatype,
                    ai_context: synonyms_context(&f.synonyms),
                    extended_metadata: None,
                    ext: ext_030(f.ext.clone()),
                })
                .collect();
            fields.append(&mut keys.added[i]);
            OutDataset {
                name: d.name.clone(),
                source: d.source.clone(),
                primary_key: std::mem::take(&mut primary_keys[i]),
                unique_keys: std::mem::take(&mut unique_keys[i]),
                description: d.description.clone(),
                ai_context: synonyms_context(&d.synonyms),
                fields,
                metrics: d.metrics.iter().map(metric_030).collect(),
                ext: ext_030(d.ext.clone()),
            }
        })
        .collect();

    OutModel {
        name: model.name.clone(),
        description: model.description.clone(),
        ai_context: model.instructions.clone().map(AiContext::Text),
        datasets,
        relationships,
        metrics: model.metrics.iter().map(model_metric_030).collect(),
        ext: ext_030(model.ext.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Dimension, Join, Metric};

    fn orders_view() -> SemanticViewDefinition {
        SemanticViewDefinition {
            tables: vec![
                TableRef {
                    alias: "o".into(),
                    table: "orders".into(),
                    pk_columns: vec!["id".into()],
                    ..Default::default()
                },
                TableRef {
                    alias: "c".into(),
                    table: "customers".into(),
                    pk_columns: vec!["id".into()],
                    ..Default::default()
                },
            ],
            dimensions: vec![Dimension {
                name: "region".into(),
                expr: "o.region".into(),
                source_table: Some("o".into()),
                output_type: Some("DATE".into()),
                ..Default::default()
            }],
            metrics: vec![Metric {
                name: "revenue".into(),
                expr: "SUM(o.amount)".into(),
                source_table: Some("o".into()),
                ..Default::default()
            }],
            joins: vec![Join {
                table: "c".into(),
                from_alias: "o".into(),
                fk_columns: vec!["customer_id".into()],
                ref_columns: vec!["id".into()],
                name: Some("orders_to_customers".into()),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn version_spellings() {
        assert_eq!(OssieVersion::parse("0.1.1"), Ok(OssieVersion::V0_1_1));
        assert_eq!(OssieVersion::parse(" 0.3.0 "), Ok(OssieVersion::V0_3_0));
        assert_eq!(OssieVersion::parse("0.3.0.dev0"), Ok(OssieVersion::V0_3_0));
        for bad in ["", "0.2.0", "0.1", "latest", "0.3.0.dev1"] {
            let err = OssieVersion::parse(bad).unwrap_err();
            assert!(err.contains("unsupported Ossie version"), "{bad}: {err}");
        }
        assert_eq!(OssieVersion::DEFAULT, OssieVersion::V0_1_1);
    }

    #[test]
    fn datatypes() {
        for (t, want) in [
            ("VARCHAR", "String"),
            ("varchar(10)", "String"),
            ("BIGINT", "Integer"),
            ("HUGEINT", "Integer"),
            ("DECIMAL(10,2)", "Decimal"),
            ("DOUBLE", "Float"),
            ("BOOLEAN", "Boolean"),
            ("DATE", "Date"),
            ("TIME", "Time"),
            ("TIME WITH TIME ZONE", "Opaque"),
            ("TIMESTAMP", "DateTime"),
            ("TIMESTAMP_NS", "DateTime"),
            ("TIMESTAMPTZ", "DateTimeTz"),
            ("timestamp with time zone", "DateTimeTz"),
            ("INTEGER[]", "Opaque"),
            ("INTEGER[3]", "Opaque"),
            ("DECIMAL(18,2)[]", "Opaque"),
            ("VARCHAR(10)[]", "Opaque"),
            ("TIMESTAMP WITH TIME ZONE[]", "Opaque"),
            ("DATE[] ", "Opaque"),
            ("STRUCT(a INTEGER)", "Opaque"),
            ("INTERVAL", "Opaque"),
            ("UUID", "Opaque"),
        ] {
            assert_eq!(datatype(t), want, "{t}");
        }
    }

    /// The whole 0.1.1 document for a two-table view, pinned: the layout a
    /// reader sees, which the property tests check only key by key.
    #[test]
    fn golden_0_1_1() {
        let yaml = render_ossie_export("sales", &orders_view(), OssieVersion::V0_1_1).unwrap();
        assert_eq!(
            yaml,
            "version: 0.1.1
semantic_model:
- name: sales
  datasets:
  - name: o
    source: orders
    primary_key:
    - id
    fields:
    - name: region
      expression:
        dialects:
        - dialect: ANSI_SQL
          expression: o.region
      dimension:
        is_time: true
      custom_extensions:
      - vendor_name: COMMON
        data: '{\"duckdb_semantic_views\":{\"output_type\":\"DATE\"}}'
  - name: c
    source: customers
    primary_key:
    - id
  relationships:
  - name: orders_to_customers
    from: o
    to: c
    from_columns:
    - customer_id
    to_columns:
    - id
  metrics:
  - name: revenue
    expression:
      dialects:
      - dialect: ANSI_SQL
        expression: SUM(o.amount)
    custom_extensions:
    - vendor_name: COMMON
      data: '{\"duckdb_semantic_views\":{\"source_table\":\"o\"}}'
"
        );
    }

    /// The same view in the 0.3.0 draft: dataset metrics, `DUCKDB`, a
    /// datatype, and hidden fields for the key columns no field reads.
    #[test]
    fn golden_0_3_0() {
        let yaml = render_ossie_export("sales", &orders_view(), OssieVersion::V0_3_0).unwrap();
        assert_eq!(
            yaml,
            "version: 0.3.0.dev0
name: sales
datasets:
- name: o
  source: orders
  primary_key:
  - id
  fields:
  - name: region
    expression:
      nonportable_dialects:
      - dialect: DUCKDB
        expression: o.region
    dimension: {}
    datatype: Date
    nonportable_extensions:
    - vendor_name: DUCKDB
      data:
        semantic_views:
          output_type: DATE
  - name: id
    expression:
      nonportable_dialects:
      - dialect: DUCKDB
        expression: id
    extended_metadata:
      hidden: true
    nonportable_extensions:
    - vendor_name: DUCKDB
      data:
        semantic_views:
          key_column: true
  - name: customer_id
    expression:
      nonportable_dialects:
      - dialect: DUCKDB
        expression: customer_id
    extended_metadata:
      hidden: true
    nonportable_extensions:
    - vendor_name: DUCKDB
      data:
        semantic_views:
          key_column: true
  metrics:
  - name: revenue
    expression:
      nonportable_dialects:
      - dialect: DUCKDB
        expression: SUM(o.amount)
- name: c
  source: customers
  primary_key:
  - id
  fields:
  - name: id
    expression:
      nonportable_dialects:
      - dialect: DUCKDB
        expression: id
    extended_metadata:
      hidden: true
    nonportable_extensions:
    - vendor_name: DUCKDB
      data:
        semantic_views:
          key_column: true
relationships:
- name: orders_to_customers
  from: o
  to: c
  from_columns:
  - customer_id
  to_columns:
  - id
"
        );
    }

    /// A field named like a key column that reads it is the key; one that
    /// computes something else keeps its name and the key gets `<col>_key`.
    #[test]
    fn key_field_reuse_and_rename() {
        let mut def = orders_view();
        def.dimensions.push(Dimension {
            name: "ID".into(),
            expr: "\"O\".\"Id\"".into(),
            source_table: Some("O".into()),
            ..Default::default()
        });
        def.dimensions.push(Dimension {
            name: "id".into(),
            expr: "upper(c.id)".into(),
            source_table: Some("c".into()),
            ..Default::default()
        });
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_3_0).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let o = &doc["datasets"][0];
        assert_eq!(o["primary_key"], serde_json::json!(["ID"]));
        let c = &doc["datasets"][1];
        assert_eq!(c["primary_key"], serde_json::json!(["id_key"]));
        assert_eq!(
            doc["relationships"][0]["to_columns"],
            serde_json::json!(["id_key"])
        );
        let names: Vec<&str> = c["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["id", "id_key"]);
    }

    #[test]
    fn refuses_what_it_cannot_place() {
        let err = render_ossie_export(
            "empty",
            &SemanticViewDefinition::default(),
            OssieVersion::V0_1_1,
        )
        .unwrap_err();
        assert!(err.contains("has no tables"), "{err}");

        let mut def = orders_view();
        def.metrics[0].source_table = Some("x".into());
        let err = render_ossie_export("v", &def, OssieVersion::V0_1_1).unwrap_err();
        assert_eq!(
            err,
            "'revenue' in semantic view 'v' is on table 'x', which the view does not declare"
        );

        let mut def = orders_view();
        def.joins[0].ref_columns.clear();
        def.tables[1].pk_columns.clear();
        let err = render_ossie_export("v", &def, OssieVersion::V0_3_0).unwrap_err();
        assert!(err.contains("has no join columns"), "{err}");
    }

    /// The extension of a 0.1.1 node (its COMMON entry's data), parsed.
    fn ext_011(node: &Value) -> Value {
        node["custom_extensions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["vendor_name"] == "COMMON"))
            .and_then(|e| e["data"].as_str())
            .map_or(Value::Null, |d| {
                serde_json::from_str::<Value>(d).unwrap()[OSSIE_011_EXTENSION_KEY].clone()
            })
    }

    /// A generated relationship name is computed from the stored spelling of
    /// its tables and foreign-key columns; where the import would spell one
    /// otherwise, the extension keeps it. Plain or needed spellings add
    /// nothing.
    #[test]
    fn keeps_spellings_a_generated_name_depends_on() {
        let mut def = orders_view();
        let yaml = render_ossie_export("v", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let m = &doc["semantic_model"][0];
        assert_eq!(ext_011(&m["datasets"][0]), Value::Null);
        assert_eq!(ext_011(&m["relationships"][0]), Value::Null);

        def.tables[0].alias = "\"O\"".into();
        def.joins[0].from_alias = "\"O\"".into();
        def.joins[0].fk_columns = vec!["\"Customer_ID\"".into()];
        def.tables[1].alias = "\"Ship To\"".into();
        def.joins[0].table = "\"Ship To\"".into();
        let yaml = render_ossie_export("v", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let m = &doc["semantic_model"][0];
        assert_eq!(m["datasets"][0]["name"], "O");
        assert_eq!(
            ext_011(&m["datasets"][0]),
            serde_json::json!({"alias": "\"O\""})
        );
        // `"Ship To"` needs its quotes: the import gives them back.
        assert_eq!(ext_011(&m["datasets"][1]), Value::Null);
        let rel = &m["relationships"][0];
        assert_eq!(rel["from_columns"], serde_json::json!(["Customer_ID"]));
        assert_eq!(
            ext_011(rel),
            serde_json::json!({"fk_columns": ["\"Customer_ID\""]})
        );
    }

    /// A relationship stored with no name (from before generated names were
    /// stored) exports its generated name, marked as one.
    #[test]
    fn unnamed_relationship_is_marked_generated() {
        let mut def = orders_view();
        def.joins[0].name = None;
        let yaml = render_ossie_export("v", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let rel = &doc["semantic_model"][0]["relationships"][0];
        assert_eq!(rel["name"], def.joins[0].generated_name_at(0).as_str());
        assert_eq!(ext_011(rel), serde_json::json!({"generated_name": true}));
    }

    /// REFERENCES without columns joins on the target's primary key.
    #[test]
    fn relationship_defaults_to_primary_key() {
        let mut def = orders_view();
        def.joins[0].ref_columns.clear();
        def.tables[1].pk_columns = vec!["cust_no".into()];
        let yaml = render_ossie_export("v", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        assert_eq!(
            doc["semantic_model"][0]["relationships"][0]["to_columns"],
            serde_json::json!(["cust_no"])
        );
    }

    /// The define-time state CREATE fills is not exported.
    #[test]
    fn strips_define_time_state() {
        let mut def = orders_view();
        def.created_on = Some("2026-12-07".into());
        def.database_name = Some("memory".into());
        def.schema_name = Some("main".into());
        def.resolution_schema_name = Some("main".into());
        def.temp_tables = vec!["t".into()];
        def.table_columns.insert("o".into(), vec!["id".into()]);
        for version in [OssieVersion::V0_1_1, OssieVersion::V0_3_0] {
            assert_eq!(
                render_ossie_export("sales", &def, version).unwrap(),
                render_ossie_export("sales", &orders_view(), version).unwrap()
            );
        }
    }
    #[test]
    fn list_of_dates_is_not_time() {
        let mut def = orders_view();
        def.dimensions[0].output_type = Some("TIMESTAMP WITH TIME ZONE[]".into());
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let field = &doc["semantic_model"][0]["datasets"][0]["fields"][0];
        assert_eq!(field["dimension"], serde_json::json!({}), "{yaml}");
    }

    /// 0.1.1 metrics all sit at model level, so `source_table` is what ties
    /// one to its dataset: it names the dataset, not the alias as written.
    #[test]
    fn source_table_names_the_dataset() {
        let mut def = orders_view();
        def.tables[1].alias = "\"Ship To\"".into();
        def.joins[0].table = "\"Ship To\"".into();
        def.metrics[0].source_table = Some("O".into());
        def.metrics.push(Metric {
            name: "shipments".into(),
            expr: "COUNT(\"Ship To\".id)".into(),
            source_table: Some("\"SHIP TO\"".into()),
            ..Default::default()
        });
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_1_1).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let model = &doc["semantic_model"][0];
        assert_eq!(model["datasets"][1]["name"], "Ship To");
        let sources: Vec<Value> = model["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let data = m["custom_extensions"][0]["data"].as_str().unwrap();
                let data: Value = serde_json::from_str(data).unwrap();
                data[OSSIE_011_EXTENSION_KEY]["source_table"].clone()
            })
            .collect();
        assert_eq!(
            sources,
            [serde_json::json!("o"), serde_json::json!("Ship To")]
        );
    }

    /// A 0.3.0 dataset metric must resolve within its dataset; one that reads
    /// another table goes to the model, its extension naming its dataset.
    #[test]
    fn metric_reading_another_table_is_model_level() {
        let mut def = orders_view();
        def.facts.push(crate::model::Fact {
            name: "rate".into(),
            expr: "c.rate".into(),
            source_table: Some("c".into()),
            ..Default::default()
        });
        for (name, expr) in [
            ("own", "SUM(o.amount) + COUNT(amount)"),
            ("qualified", "SUM(o.amount * \"C\".discount)"),
            ("bare_member", "SUM(o.amount * rate)"),
            ("literal", "SUM(o.amount) || 'c.x'"),
            ("over_view_metric", "AVG(per_order) OVER ()"),
        ] {
            def.metrics.push(Metric {
                name: name.into(),
                expr: expr.into(),
                source_table: Some("o".into()),
                ..Default::default()
            });
        }
        def.metrics.push(Metric {
            name: "per_order".into(),
            expr: "revenue / own".into(),
            ..Default::default()
        });
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_3_0).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let names = |v: &Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .map(|m| m["name"].as_str().unwrap().to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        assert_eq!(
            names(&doc["datasets"][0]["metrics"]),
            ["revenue", "own", "literal"]
        );
        assert_eq!(
            names(&doc["metrics"]),
            ["qualified", "bare_member", "over_view_metric", "per_order"]
        );
        for m in &doc["metrics"].as_array().unwrap()[..3] {
            assert_eq!(
                m["nonportable_extensions"][0]["data"][OSSIE_030_EXTENSION_KEY]["source_table"],
                "o"
            );
        }
    }

    /// Keys match identifiers as `DuckDB` does, folding ASCII case only: `Ä`
    /// and `ä` are two columns.
    #[test]
    fn key_columns_fold_ascii_only() {
        let mut def = orders_view();
        def.tables[0].pk_columns = vec!["\"Ä\"".into(), "ä".into()];
        def.dimensions[0] = Dimension {
            name: "Ä".into(),
            expr: "o.\"Ä\"".into(),
            source_table: Some("o".into()),
            ..Default::default()
        };
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_3_0).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let o = &doc["datasets"][0];
        assert_eq!(o["primary_key"], serde_json::json!(["Ä", "ä"]), "{yaml}");
        let added = &o["fields"][1];
        assert_eq!(added["name"], "ä");
        let expr = added["expression"]["nonportable_dialects"][0]["expression"]
            .as_str()
            .unwrap();
        assert!(reads_column(expr, "o", "ä"), "{expr}");
        assert!(!reads_column(expr, "o", "Ä"), "{expr}");
    }
    /// Placement is transitive: a metric reading a sibling that moved to the
    /// model reads another dataset too, however long the chain.
    #[test]
    fn metric_reading_a_moved_metric_is_model_level() {
        let mut def = orders_view();
        for (name, expr) in [
            ("z", "y + 1"),
            ("x", "SUM(o.amount * c.rate)"),
            ("y", "x * 2"),
            ("w", "revenue * 2"),
        ] {
            def.metrics.push(Metric {
                name: name.into(),
                expr: expr.into(),
                source_table: Some("o".into()),
                ..Default::default()
            });
        }
        let yaml = render_ossie_export("sales", &def, OssieVersion::V0_3_0).unwrap();
        let doc: Value = yaml_serde::from_str(&yaml).unwrap();
        let names = |v: &Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .map(|m| m["name"].as_str().unwrap().to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        assert_eq!(names(&doc["datasets"][0]["metrics"]), ["revenue", "w"]);
        assert_eq!(names(&doc["metrics"]), ["z", "x", "y"]);
    }
}
