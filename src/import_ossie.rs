//! Ossie import: reads an Apache Ossie (formerly OSI) document into a
//! [`SemanticViewDefinition`], for `CREATE SEMANTIC VIEW ... FROM OSSIE YAML`.
//!
//! The inverse of [`crate::render_ossie`]. Our own export reads back to the
//! view it came from: the core Ossie fields give the tables, members and
//! relationships, and this extension's entry on each object (0.1.1's `COMMON`
//! entry under `duckdb_semantic_views`, 0.3.0's `DUCKDB` entry under
//! `semantic_views`) gives back everything else, under the keys the native
//! YAML format uses.
//!
//! Documents other tools write read as far as they can be expressed:
//!
//! - an expression is taken from the first dialect `DuckDB` can read, in the
//!   order `DUCKDB` (0.3.0), `ANSI_SQL`, 0.3.0's portable `sql`, `SNOWFLAKE`,
//!   `DATABRICKS`, and used as written;
//! - a field with `dimension` is a dimension, any other field a fact;
//! - a model-level metric that aggregates the columns of exactly one dataset
//!   (`SUM(orders.amount)`, as dbt Core writes them) is that table's metric;
//! - Snowflake's own export keeps some of a view in its `SNOWFLAKE`
//!   extension entries, which are read too: table metrics, synonyms, tags,
//!   sample values, `PRIVATE`, `DISTINCT RANGE` constraints and the
//!   SQL-generation instructions.
//!
//! What has no place in a semantic view is left out: a field's `is_time`,
//! `label`s other than `filter`, member-level `ai_context` instructions and
//! examples, and other vendors' extensions. What the view cannot hold is an
//! error, from here or from `CREATE`'s own checks: two members with one name,
//! a relationship with no columns, an expression in no readable dialect.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::model::SemanticViewDefinition;
use crate::render_ossie::{
    OssieVersion, OSSIE_011_EXTENSION_KEY, OSSIE_030_EXTENSION_KEY, OSSIE_030_VENDOR,
};

/// Read an Ossie document (YAML, or JSON, which is YAML) as the definition of
/// the semantic view `name`.
pub fn definition_from_ossie(name: &str, text: &str) -> Result<SemanticViewDefinition, String> {
    if text.len() > SemanticViewDefinition::YAML_SIZE_CAP {
        return Err(format!(
            "Ossie document for semantic view '{name}' exceeds size limit ({} bytes > {} byte \
             cap)",
            text.len(),
            SemanticViewDefinition::YAML_SIZE_CAP,
        ));
    }
    let fail = |e: String| format!("invalid Ossie document for semantic view '{name}': {e}");
    let doc: Value = yaml_serde::from_str(text).map_err(|e| fail(format!("{e}")))?;
    let mut def = import(name, &doc).map_err(fail)?;
    def.normalize_loaded();
    crate::model::validate_ddl_representable(&def).map_err(fail)?;
    Ok(def)
}

fn import(view: &str, doc: &Value) -> Result<SemanticViewDefinition, String> {
    let Some(doc) = doc.as_object() else {
        return Err("the document is not a mapping".into());
    };
    let version = match doc.get("version") {
        Some(Value::String(v)) if v == "0.1.1" => OssieVersion::V0_1_1,
        Some(Value::String(v)) if v == "0.3.0.dev0" => OssieVersion::V0_3_0,
        Some(v) => {
            return Err(format!(
                "unsupported Ossie version {}; supported versions are '0.1.1' and \
                 '0.3.0.dev0' (experimental)",
                shown(v)
            ))
        }
        None => return Err("it has no 'version'".into()),
    };
    let model = match version {
        OssieVersion::V0_1_1 => pick_model(view, doc)?,
        OssieVersion::V0_3_0 => doc,
    };
    Reader { version }.model(model)
}

/// A value as an error message shows it.
fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{s}'"),
        other => other.to_string(),
    }
}

/// The 0.1.1 document's one model, or the one named like the view.
fn pick_model<'a>(
    view: &str,
    doc: &'a Map<String, Value>,
) -> Result<&'a Map<String, Value>, String> {
    let models = list(doc, "semantic_model", "the document")?;
    let models: Vec<&Map<String, Value>> = models
        .iter()
        .map(|m| {
            m.as_object()
                .ok_or("a semantic_model entry is not a mapping")
        })
        .collect::<Result<_, _>>()?;
    match models.as_slice() {
        [] => Err("its semantic_model list is empty".into()),
        [one] => Ok(one),
        many => {
            let named: Vec<_> = many
                .iter()
                .filter(|m| {
                    m.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.eq_ignore_ascii_case(view.trim_matches('"')))
                })
                .collect();
            match named.as_slice() {
                [one] => Ok(one),
                _ => Err(format!(
                    "it holds {} semantic models and none is named '{view}' alone; \
                     import a document with one model, or name the view after one of: {}",
                    many.len(),
                    many.iter()
                        .map(|m| m.get("name").map_or("?".into(), shown))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Small readers
// ---------------------------------------------------------------------------

type Node = Map<String, Value>;

/// The list under `key` (absent is empty).
fn list<'a>(node: &'a Node, key: &str, owner: &str) -> Result<&'a [Value], String> {
    match node.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => Err(format!("{owner}'s '{key}' is not a list")),
    }
}

/// The mappings in the list under `key`.
fn nodes<'a>(node: &'a Node, key: &str, owner: &str) -> Result<Vec<&'a Node>, String> {
    list(node, key, owner)?
        .iter()
        .map(|v| {
            v.as_object()
                .ok_or_else(|| format!("an entry of {owner}'s '{key}' is not a mapping"))
        })
        .collect()
}

/// The text under `key`, if any.
fn text<'a>(node: &'a Node, key: &str, owner: &str) -> Result<Option<&'a str>, String> {
    match node.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{owner}'s '{key}' is not text")),
    }
}

/// The name of a named object, which every Ossie object has.
fn name_of<'a>(node: &'a Node, what: &str) -> Result<&'a str, String> {
    match text(node, "name", what)? {
        Some(n) if !n.trim().is_empty() => Ok(n),
        _ => Err(format!("{what} has no name")),
    }
}

/// The texts in the list under `key`.
fn texts(node: &Node, key: &str, owner: &str) -> Result<Vec<String>, String> {
    list(node, key, owner)?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("an entry of {owner}'s '{key}' is not text"))
        })
        .collect()
}

/// An Ossie name as a definition writes it (see
/// [`crate::render_ossie::ossie_spelling`]).
fn slot(name: &str) -> String {
    crate::render_ossie::ossie_spelling(name)
}

/// The match key of an Ossie (unquoted) name: `DuckDB` folds ASCII case.
fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// `ai_context.synonyms` (an `ai_context` that is plain text has none).
fn ai_synonyms(node: &Node, owner: &str) -> Result<Vec<String>, String> {
    match node.get("ai_context") {
        Some(Value::Object(ctx)) => texts(ctx, "synonyms", owner),
        _ => Ok(Vec::new()),
    }
}

/// `a` then the entries of `b` it lacks.
fn union(mut a: Vec<String>, b: Vec<String>) -> Vec<String> {
    for s in b {
        if !a.contains(&s) {
            a.push(s);
        }
    }
    a
}

fn set_text(map: &mut Node, k: &str, v: Option<&str>) {
    if let Some(v) = v {
        map.insert(k.into(), Value::String(v.to_string()));
    }
}

fn set_list(map: &mut Node, k: &str, v: Vec<String>) {
    if !v.is_empty() {
        map.insert(
            k.into(),
            Value::Array(v.into_iter().map(Value::String).collect()),
        );
    }
}

// ---------------------------------------------------------------------------
// The reader
// ---------------------------------------------------------------------------

struct Reader {
    version: OssieVersion,
}

/// A dataset's place in the view: its alias, and its fields by name key (for
/// 0.3.0 keys, which name fields).
struct Table<'a> {
    alias: String,
    name: &'a str,
    fields: HashMap<String, &'a Node>,
}

/// The views' datasets by name key.
struct Tables<'a> {
    list: Vec<Table<'a>>,
    index: HashMap<String, usize>,
}

impl Tables<'_> {
    fn find(&self, dataset: &str, by: &str) -> Result<usize, String> {
        self.index
            .get(&key(dataset))
            .copied()
            .ok_or_else(|| format!("{by} names dataset '{dataset}', which the model does not have"))
    }
}

/// An extension entry's `data`: a JSON string read as JSON, or a mapping as
/// it is.
fn json_data(entry: &Node) -> Option<Value> {
    match entry.get("data") {
        Some(Value::String(s)) => serde_json::from_str(s).ok(),
        Some(v @ Value::Object(_)) => Some(v.clone()),
        _ => None,
    }
}

impl Reader {
    /// This extension's entry on `node`, if it has one.
    fn ours(&self, node: &Node, owner: &str) -> Result<Node, String> {
        let mut found = Vec::new();
        match self.version {
            OssieVersion::V0_1_1 => {
                for e in nodes(node, "custom_extensions", owner)? {
                    if e.get("vendor_name").and_then(Value::as_str) != Some("COMMON") {
                        continue;
                    }
                    // We write a JSON string, which a YAML tool may rewrite
                    // as a mapping; another tool's data need not be JSON.
                    let Some(Value::Object(mut data)) = json_data(e) else {
                        continue;
                    };
                    if let Some(v) = data.remove(OSSIE_011_EXTENSION_KEY) {
                        found.push(v);
                    }
                }
            }
            OssieVersion::V0_3_0 => {
                for e in nodes(node, "nonportable_extensions", owner)? {
                    if e.get("vendor_name").and_then(Value::as_str) != Some(OSSIE_030_VENDOR) {
                        continue;
                    }
                    if let Some(v) = e
                        .get("data")
                        .and_then(Value::as_object)
                        .and_then(|d| d.get(OSSIE_030_EXTENSION_KEY))
                    {
                        found.push(v.clone());
                    }
                }
            }
        }
        match found.len() {
            0 => Ok(Node::new()),
            1 => match found.pop() {
                Some(Value::Object(m)) => Ok(m),
                _ => Err(format!("{owner}'s DuckDB extension entry is not a mapping")),
            },
            _ => Err(format!("{owner} has more than one DuckDB extension entry")),
        }
    }

    /// Snowflake's `SNOWFLAKE` extension entry on `node`, if it has one.
    fn snowflake(&self, node: &Node, owner: &str) -> Result<Node, String> {
        let key = match self.version {
            OssieVersion::V0_1_1 => "custom_extensions",
            OssieVersion::V0_3_0 => "nonportable_extensions",
        };
        let mut out = Node::new();
        for e in nodes(node, key, owner)? {
            if e.get("vendor_name").and_then(Value::as_str) != Some("SNOWFLAKE") {
                continue;
            }
            if let Some(Value::Object(m)) = json_data(e) {
                out.extend(m);
            }
        }
        Ok(out)
    }

    /// The expression of `node`, from the first dialect `DuckDB` can read.
    fn expression(&self, node: &Node, owner: &str) -> Result<String, String> {
        let Some(Value::Object(expr)) = node.get("expression") else {
            return Err(format!("{owner} has no expression"));
        };
        let mut by_dialect: Vec<(String, String)> = Vec::new();
        for list_key in ["dialects", "nonportable_dialects"] {
            for d in nodes(expr, list_key, owner)? {
                if let (Some(dialect), Some(text)) = (
                    d.get("dialect").and_then(Value::as_str),
                    d.get("expression").and_then(Value::as_str),
                ) {
                    by_dialect.push((dialect.to_ascii_uppercase(), text.to_string()));
                }
            }
        }
        let portable = match self.version {
            OssieVersion::V0_3_0 => text(expr, "sql", owner)?,
            OssieVersion::V0_1_1 => None,
        };
        let pick = |dialect: &str| {
            by_dialect
                .iter()
                .find(|(d, _)| d == dialect)
                .map(|(_, t)| t.clone())
        };
        pick("DUCKDB")
            .or_else(|| pick("ANSI_SQL"))
            .or_else(|| portable.map(str::to_string))
            .or_else(|| pick("SNOWFLAKE"))
            .or_else(|| pick("DATABRICKS"))
            .ok_or_else(|| {
                let had: Vec<&str> = by_dialect.iter().map(|(d, _)| d.as_str()).collect();
                format!(
                    "{owner} has no expression in a dialect DuckDB reads (DUCKDB, ANSI_SQL, \
                     Ossie SQL, SNOWFLAKE or DATABRICKS); it has: {}",
                    if had.is_empty() {
                        "none".into()
                    } else {
                        had.join(", ")
                    }
                )
            })
    }

    /// Key column names: 0.1.1 lists columns, 0.3.0 fields, each read
    /// through the field's expression (which must be one column).
    fn key_columns(
        &self,
        t: &Table<'_>,
        names: &[String],
        owner: &str,
    ) -> Result<Vec<String>, String> {
        names
            .iter()
            .map(|n| match self.version {
                OssieVersion::V0_1_1 => Ok(slot(n)),
                OssieVersion::V0_3_0 => {
                    let f = t.fields.get(&key(n)).ok_or_else(|| {
                        format!(
                            "{owner} names field '{n}', which dataset '{}' does not have",
                            t.name
                        )
                    })?;
                    let expr = self.expression(f, &format!("field '{n}'"))?;
                    column_of(&expr, t.name).ok_or_else(|| {
                        format!(
                            "{owner} names field '{n}' of dataset '{}', whose expression \
                             '{expr}' is not one column",
                            t.name
                        )
                    })
                }
            })
            .collect()
    }

    fn model(&self, m: &Node) -> Result<SemanticViewDefinition, String> {
        let mut view = self.ours(m, "the model")?;
        let snow = self.snowflake(m, "the model")?;

        let datasets = nodes(m, "datasets", "the model")?;
        if datasets.is_empty() {
            return Err("the model has no datasets".into());
        }
        let mut tables = Tables {
            list: Vec::new(),
            index: HashMap::new(),
        };
        for d in &datasets {
            let name = name_of(d, "a dataset")?;
            let owner = format!("dataset '{name}'");
            let mut fields = HashMap::new();
            for f in nodes(d, "fields", &owner)? {
                fields.insert(key(name_of(f, &format!("a field of {owner}"))?), f);
            }
            if tables.index.insert(key(name), tables.list.len()).is_some() {
                return Err(format!("the model has two datasets named '{name}'"));
            }
            // Our export keeps an alias spelled other than `slot` gives it.
            let alias = match self.ours(d, &owner)?.get("alias") {
                Some(Value::String(a)) => a.clone(),
                None => slot(name),
                Some(_) => return Err(format!("{owner}'s alias is not text")),
            };
            tables.list.push(Table {
                alias,
                name,
                fields,
            });
        }

        let mut out_tables = Vec::new();
        let mut dims = Vec::new();
        let mut facts = Vec::new();
        let mut metrics = Vec::new();
        for (d, t) in datasets.iter().zip(&tables.list) {
            out_tables.push(Value::Object(self.table(d, t)?));
            self.fields(d, t, &mut dims, &mut facts)?;
            self.dataset_metrics(d, t, &mut metrics)?;
        }
        // An LOD dimension or fact is on no dataset: the model's extension
        // holds it whole.
        for (k, out) in [("dimensions", &mut dims), ("facts", &mut facts)] {
            if let Some(Value::Array(lod)) = view.remove(k) {
                out.extend(lod);
            }
        }
        // Metric names: a qualified reference to one is no column.
        let model_metrics = nodes(m, "metrics", "the model")?;
        let mut metric_names = metric_keys(&metrics);
        for met in &model_metrics {
            metric_names.push(crate::ident::normalize_ident_part(&slot(name_of(
                met, "a metric",
            )?)));
        }
        for met in model_metrics {
            metrics.push(Value::Object(self.model_metric(
                met,
                &tables,
                &metric_names,
            )?));
        }
        let joins = nodes(m, "relationships", "the model")?
            .into_iter()
            .map(|r| self.relationship(r, &tables).map(Value::Object))
            .collect::<Result<Vec<_>, String>>()?;

        if let Some(desc) = text(m, "description", "the model")?.filter(|c| !c.is_empty()) {
            view.insert("comment".into(), Value::String(desc.to_string()));
        }
        let mut instructions = match view.remove("module_custom_instructions") {
            Some(Value::Object(i)) => i,
            _ => Node::new(),
        };
        let generation = match m.get("ai_context") {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Object(ctx)) => text(ctx, "instructions", "the model")?.map(str::to_string),
            _ => None,
        };
        if let Some(g) = generation {
            instructions.insert("sql_generation".into(), Value::String(g));
        }
        if let Some(Value::Object(sf)) = snow.get("module_custom_instructions") {
            for (k, v) in sf {
                instructions.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if !instructions.is_empty() {
            view.insert(
                "module_custom_instructions".into(),
                Value::Object(instructions),
            );
        }
        view.insert("tables".into(), Value::Array(out_tables));
        view.insert("dimensions".into(), Value::Array(dims));
        view.insert("facts".into(), Value::Array(facts));
        view.insert("metrics".into(), Value::Array(metrics));
        view.insert("joins".into(), Value::Array(joins));
        serde_json::from_value(Value::Object(view))
            .map_err(|e| format!("its DuckDB extension data does not fit a semantic view: {e}"))
    }

    fn table(&self, d: &Node, t: &Table<'_>) -> Result<Node, String> {
        let owner = format!("dataset '{}'", t.name);
        let mut out = self.ours(d, &owner)?;
        let snow = self.snowflake(d, &owner)?;
        let source = text(d, "source", &owner)?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("{owner} has no source"))?;
        // Ours says whether `source` is a query; another tool's source is
        // one when it reads as a query.
        let query = match out.remove("query_source") {
            Some(Value::Bool(b)) => b,
            _ => is_query(source),
        };
        out.insert("alias".into(), Value::String(t.alias.clone()));
        if query {
            out.insert("table".into(), Value::String(String::new()));
            out.insert("definition".into(), Value::String(source.to_string()));
        } else {
            out.insert("table".into(), Value::String(source.to_string()));
        }
        let pk = self.key_columns(
            t,
            &texts(d, "primary_key", &owner)?,
            &format!("{owner}'s primary key"),
        )?;
        out.insert(
            "pk_columns".into(),
            Value::Array(distinct(pk).into_iter().map(Value::String).collect()),
        );
        let mut uniques = Vec::new();
        for u in list(d, "unique_keys", &owner)? {
            let cols: Vec<String> = u
                .as_array()
                .ok_or_else(|| format!("a unique key of {owner} is not a list"))?
                .iter()
                .map(|c| {
                    c.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| format!("a unique key of {owner} holds a non-text entry"))
                })
                .collect::<Result<_, _>>()?;
            let cols = distinct(self.key_columns(t, &cols, &format!("a unique key of {owner}"))?);
            uniques.push(Value::Array(cols.into_iter().map(Value::String).collect()));
        }
        out.insert("unique_constraints".into(), Value::Array(uniques));
        set_text(
            &mut out,
            "comment",
            text(d, "description", &owner)?.filter(|c| !c.is_empty()),
        );
        set_list(
            &mut out,
            "synonyms",
            union(ai_synonyms(d, &owner)?, snow_texts(&snow, "synonyms")),
        );
        if !out.contains_key("tags") {
            if let Some(tags) = snow.get("tags") {
                out.insert("tags".into(), tags.clone());
            }
        }
        if !out.contains_key("distinct_ranges") {
            let ranges = snowflake_ranges(&snow);
            if !ranges.is_empty() {
                out.insert("distinct_ranges".into(), Value::Array(ranges));
            }
        }
        Ok(out)
    }

    fn fields(
        &self,
        d: &Node,
        t: &Table<'_>,
        dims: &mut Vec<Value>,
        facts: &mut Vec<Value>,
    ) -> Result<(), String> {
        for f in nodes(d, "fields", &format!("dataset '{}'", t.name))? {
            let name = name_of(f, "a field")?;
            let owner = format!("field '{name}' of dataset '{}'", t.name);
            let mut out = self.ours(f, &owner)?;
            // A column of a 0.3.0 key that no member reads: not a member.
            if out.remove("key_column") == Some(Value::Bool(true)) {
                continue;
            }
            let snow = self.snowflake(f, &owner)?;
            let dimension = f.get("dimension").is_some_and(|v| !v.is_null());
            self.member(f, t, &owner, &snow, &mut out)?;
            if f.get("label").and_then(Value::as_str) == Some("filter") {
                out.insert("is_filter".into(), Value::Bool(true));
            }
            if !out.contains_key("sample_values") {
                if let Some(v) = snow.get("sample_values") {
                    out.insert("sample_values".into(), v.clone());
                }
            }
            if dimension {
                dims.push(Value::Object(out));
            } else {
                if private(&snow) {
                    out.insert("access".into(), Value::String("Private".into()));
                }
                facts.push(Value::Object(out));
            }
        }
        Ok(())
    }

    /// The core every member has: name, expression, table, comment,
    /// synonyms; and Snowflake's tags. `out` holds the member's extension.
    fn member(
        &self,
        node: &Node,
        t: &Table<'_>,
        owner: &str,
        snow: &Node,
        out: &mut Node,
    ) -> Result<(), String> {
        let name = name_of(node, owner)?;
        out.insert("name".into(), Value::String(slot(name)));
        out.insert("expr".into(), Value::String(self.expression(node, owner)?));
        // Ours says when a member is on no table (`source_table: null`).
        if !out.contains_key("source_table") {
            out.insert("source_table".into(), Value::String(t.alias.clone()));
        }
        set_text(
            out,
            "comment",
            text(node, "description", owner)?.filter(|c| !c.is_empty()),
        );
        set_list(
            out,
            "synonyms",
            union(ai_synonyms(node, owner)?, snow_texts(snow, "synonyms")),
        );
        if !out.contains_key("tags") {
            if let Some(tags) = snow.get("tags") {
                out.insert("tags".into(), tags.clone());
            }
        }
        Ok(())
    }

    /// 0.3.0 dataset metrics, and Snowflake's table metrics (which its export
    /// keeps in the dataset's `SNOWFLAKE` entry).
    fn dataset_metrics(
        &self,
        d: &Node,
        t: &Table<'_>,
        metrics: &mut Vec<Value>,
    ) -> Result<(), String> {
        let owner = format!("dataset '{}'", t.name);
        for met in nodes(d, "metrics", &owner)? {
            let name = name_of(met, "a metric")?;
            let mowner = format!("metric '{name}' of {owner}");
            let mut out = self.ours(met, &mowner)?;
            let snow = self.snowflake(met, &mowner)?;
            self.member(met, t, &mowner, &snow, &mut out)?;
            if private(&snow) {
                out.insert("access".into(), Value::String("Private".into()));
            }
            metrics.push(Value::Object(out));
        }
        let snow = self.snowflake(d, &owner)?;
        if let Some(Value::Array(sf)) = snow.get("metrics") {
            for met in sf {
                let Some(met) = met.as_object() else {
                    return Err(format!("a Snowflake metric of {owner} is not a mapping"));
                };
                let name = name_of(met, &format!("a Snowflake metric of {owner}"))?;
                let mowner = format!("metric '{name}' of {owner}");
                let expr =
                    text(met, "expr", &mowner)?.ok_or_else(|| format!("{mowner} has no expr"))?;
                let mut out = Node::new();
                out.insert("name".into(), Value::String(slot(name)));
                out.insert("expr".into(), Value::String(expr.to_string()));
                out.insert("source_table".into(), Value::String(t.alias.clone()));
                set_text(
                    &mut out,
                    "comment",
                    text(met, "description", &mowner)?.filter(|c| !c.is_empty()),
                );
                set_list(&mut out, "synonyms", snow_texts(met, "synonyms"));
                if let Some(tags) = met.get("tags") {
                    out.insert("tags".into(), tags.clone());
                }
                if private(met) {
                    out.insert("access".into(), Value::String("Private".into()));
                }
                metrics.push(Value::Object(out));
            }
        }
        Ok(())
    }

    /// A model-level metric: on the table its extension names, on no table
    /// (derived, window and LOD metrics), or, for another tool's metric that
    /// aggregates the columns of one dataset, on that dataset's table.
    fn model_metric(
        &self,
        met: &Node,
        tables: &Tables<'_>,
        metrics: &[String],
    ) -> Result<Node, String> {
        let name = name_of(met, "a metric")?;
        let owner = format!("metric '{name}'");
        let mut out = self.ours(met, &owner)?;
        let snow = self.snowflake(met, &owner)?;
        let expr = self.expression(met, &owner)?;
        let on = match out.remove("source_table") {
            Some(Value::String(dataset)) => Some(tables.find(&dataset, &owner)?),
            Some(Value::Null) | None => {
                // Its own name is no reference to itself: `cost: SUM(o.cost)`.
                let own = crate::ident::normalize_ident_part(&slot(name));
                let others: Vec<String> = metrics.iter().filter(|m| **m != own).cloned().collect();
                aggregated_table(&expr, tables, &others)
            }
            Some(_) => return Err(format!("{owner}'s source_table is not text")),
        };
        out.insert("name".into(), Value::String(slot(name)));
        out.insert("expr".into(), Value::String(expr));
        if let Some(i) = on {
            out.insert(
                "source_table".into(),
                Value::String(tables.list[i].alias.clone()),
            );
        }
        set_text(
            &mut out,
            "comment",
            text(met, "description", &owner)?.filter(|c| !c.is_empty()),
        );
        set_list(
            &mut out,
            "synonyms",
            union(ai_synonyms(met, &owner)?, snow_texts(&snow, "synonyms")),
        );
        if private(&snow) {
            out.insert("access".into(), Value::String("Private".into()));
        }
        Ok(out)
    }

    fn relationship(&self, r: &Node, tables: &Tables<'_>) -> Result<Node, String> {
        let name = name_of(r, "a relationship")?;
        let owner = format!("relationship '{name}'");
        let mut out = self.ours(r, &owner)?;
        let side = |k: &str| -> Result<usize, String> {
            let ds = text(r, k, &owner)?.ok_or_else(|| format!("{owner} has no '{k}'"))?;
            tables.find(ds, &owner)
        };
        let (mut from, mut to) = (side("from")?, side("to")?);
        let mut from_cols = self.key_columns(
            &tables.list[from],
            &texts(r, "from_columns", &owner)?,
            &owner,
        )?;
        let mut to_cols =
            self.key_columns(&tables.list[to], &texts(r, "to_columns", &owner)?, &owner)?;
        // 0.3.0's one-to-many is a many-to-one read the other way.
        match r.get("cardinality").and_then(Value::as_str) {
            Some("OneToMany") => {
                std::mem::swap(&mut from, &mut to);
                std::mem::swap(&mut from_cols, &mut to_cols);
            }
            Some("OneToOne") if !out.contains_key("cardinality") => {
                out.insert("cardinality".into(), Value::String("OneToOne".into()));
            }
            _ => {}
        }
        // Our export keeps foreign-key columns spelled other than `slot`
        // gives them (a generated name is computed from that spelling).
        match out.remove("fk_columns") {
            None => {}
            Some(Value::Array(cols)) if cols.len() == from_cols.len() => {
                from_cols = cols
                    .iter()
                    .map(|c| c.as_str().map(str::to_string))
                    .collect::<Option<_>>()
                    .ok_or_else(|| format!("{owner}'s fk_columns holds a non-text entry"))?;
            }
            Some(_) => {
                return Err(format!(
                    "{owner}'s fk_columns do not match its from_columns"
                ))
            }
        }
        if from_cols.is_empty() || to_cols.is_empty() {
            return Err(format!(
                "{owner} has no join columns; DuckDB joins on columns (a Snowflake range \
                 relationship exports with none)"
            ));
        }
        if from_cols.len() != to_cols.len() {
            return Err(format!(
                "{owner} has {} from_columns and {} to_columns",
                from_cols.len(),
                to_cols.len()
            ));
        }
        // A generated name reads back as an unnamed relationship, which gets
        // it again.
        if out.remove("generated_name") != Some(Value::Bool(true)) {
            out.insert("name".into(), Value::String(slot(name)));
        }
        out.insert(
            "from_alias".into(),
            Value::String(tables.list[from].alias.clone()),
        );
        out.insert("table".into(), Value::String(tables.list[to].alias.clone()));
        out.insert(
            "fk_columns".into(),
            Value::Array(from_cols.into_iter().map(Value::String).collect()),
        );
        out.insert(
            "ref_columns".into(),
            Value::Array(to_cols.into_iter().map(Value::String).collect()),
        );
        Ok(out)
    }
}

/// The texts under `key` of a Snowflake entry (absent or malformed: none).
fn snow_texts(snow: &Node, key: &str) -> Vec<String> {
    snow.get(key)
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
}

/// Snowflake's `PRIVATE`: `access_modifier: private_access`.
fn private(snow: &Node) -> bool {
    snow.get("access_modifier").and_then(Value::as_str) == Some("private_access")
}

/// Snowflake's `DISTINCT RANGE` constraints, as the native form writes them.
fn snowflake_ranges(snow: &Node) -> Vec<Value> {
    let Some(Value::Array(cs)) = snow.get("constraints") else {
        return Vec::new();
    };
    cs.iter()
        .filter_map(|c| {
            let c = c.as_object()?;
            let range = c.get("distinct_range")?.as_object()?;
            let mut out = Node::new();
            out.insert("name".into(), Value::String(slot(c.get("name")?.as_str()?)));
            out.insert(
                "start".into(),
                Value::String(slot(range.get("start_column")?.as_str()?)),
            );
            out.insert(
                "end".into(),
                Value::String(slot(range.get("end_column")?.as_str()?)),
            );
            Some(Value::Object(out))
        })
        .collect()
}

/// Whether a dataset `source` from another tool is a query, not a table.
fn is_query(source: &str) -> bool {
    let s = source.trim_start();
    s.starts_with('(')
        || ["select", "with", "from", "values"].iter().any(|kw| {
            s.get(..kw.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(kw))
                && s[kw.len()..].starts_with(|c: char| c.is_whitespace() || c == '(')
        })
}

/// The column an expression reads, when it is one: `col` or `dataset.col`.
fn column_of(expr: &str, dataset: &str) -> Option<String> {
    let parts = crate::ident::parse_qualified_identifier_with_quoting(expr.trim()).ok()?;
    // The parser takes any unquoted text between dots as a name part;
    // `customer_id + 1` is no column.
    let word = |(p, quoted): &(String, bool)| {
        *quoted
            || (p.starts_with(|c: char| c.is_alphabetic() || c == '_')
                && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
    };
    if !parts.iter().all(word) {
        return None;
    }
    match parts.as_slice() {
        [(c, _)] => Some(slot(c)),
        [(t, _), (c, _)] if t.eq_ignore_ascii_case(dataset) => Some(slot(c)),
        _ => None,
    }
}

/// Distinct entries, first kept, compared as identifiers.
fn distinct(names: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .filter(|n| seen.insert(crate::ident::normalize_ident_part(n)))
        .collect()
}

/// The name keys of the metrics read so far.
fn metric_keys(metrics: &[Value]) -> Vec<String> {
    metrics
        .iter()
        .filter_map(|m| m.get("name").and_then(Value::as_str))
        .map(crate::ident::normalize_ident_part)
        .collect()
}

/// The one dataset whose columns (or facts and dimensions) an aggregate
/// model metric reads, if there is exactly one: `SUM(orders.amount)` is
/// `orders`'s. An LOD metric is on no table.
///
/// A qualified name may also be a metric (`o.revenue`), which is read from no
/// table. Names are not resolved here, so a reference counts as a metric only
/// when that settles the table: if every qualified reference names one
/// dataset, that is the table, even where a name is also a metric's
/// (`cost: SUM(orders.cost)`). Otherwise the references that name a metric
/// are set aside, and the rest must name one.
fn aggregated_table(expr: &str, tables: &Tables<'_>, metrics: &[String]) -> Option<usize> {
    if crate::graph::contains_aggregate_function(expr).is_none()
        || !crate::expr_tokens::lod_clauses(expr).is_empty()
    {
        return None;
    }
    let mut every = std::collections::BTreeSet::new();
    let mut columns = std::collections::BTreeSet::new();
    for r in crate::expr_tokens::scan_references(expr) {
        let ends = r.part_ends();
        if ends.len() != 2 {
            continue;
        }
        let qualifier = crate::ident::parse_qualified_identifier_with_quoting(&r.raw[..ends[0]])
            .ok()
            .and_then(|p| p.into_iter().next())
            .map(|(q, _)| q);
        let Some(i) = qualifier.and_then(|q| tables.index.get(&key(&q)).copied()) else {
            continue;
        };
        every.insert(i);
        let member = crate::ident::normalize_ident_part(&r.raw[ends[0] + 1..]);
        if !metrics.contains(&member) {
            columns.insert(i);
        }
    }
    let one = |s: std::collections::BTreeSet<usize>| {
        if s.len() == 1 {
            s.into_iter().next()
        } else {
            None
        }
    };
    one(every).or_else(|| one(columns))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccessModifier, Cardinality};

    fn import_ok(text: &str) -> SemanticViewDefinition {
        definition_from_ossie("v", text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    /// What CREATE says of the document: the import's error, or the first
    /// of CREATE's own checks that refuses it.
    fn create_err(text: &str) -> String {
        match definition_from_ossie("v", text) {
            Err(e) => e,
            Ok(mut def) => match crate::graph::check_for_create(&mut def) {
                Ok(()) => panic!("CREATE accepts it: {def:?}"),
                Err(e) => e.message,
            },
        }
    }

    fn import_err(text: &str) -> String {
        match definition_from_ossie("v", text) {
            Ok(def) => panic!("imported, expected an error: {def:?}"),
            Err(e) => e,
        }
    }

    /// A 0.1.1 document with one model: `datasets`, `relationships` and
    /// `metrics` as YAML flow text.
    fn doc_011(datasets: &str, relationships: &str, metrics: &str) -> String {
        format!(
            "version: '0.1.1'\nsemantic_model:\n  - name: v\n    datasets: {datasets}\n    \
             relationships: {relationships}\n    metrics: {metrics}\n"
        )
    }

    fn ansi(expr: &str) -> String {
        format!("{{dialects: [{{dialect: ANSI_SQL, expression: '{expr}'}}]}}")
    }

    /// `orders` (`o`-less names, as other tools write them) and `customers`.
    fn two_datasets() -> String {
        format!(
            "[{{name: orders, source: db.main.orders, primary_key: [id], fields: [\
             {{name: status, expression: {}, dimension: {{}}}}, \
             {{name: amount, expression: {}}}]}}, \
             {{name: customers, source: db.main.customers, primary_key: [id], fields: [\
             {{name: country, expression: {}, dimension: {{is_time: false}}}}]}}]",
            ansi("status"),
            ansi("amount"),
            ansi("country"),
        )
    }

    const REL: &str =
        "[{name: orders_to_customers, from: orders, to: customers, from_columns: [customer_id], \
         to_columns: [id]}]";

    // --- Snowflake's export -------------------------------------------------

    #[test]
    fn snowflake_export_reads_with_its_extension_keys() {
        let def = import_ok(include_str!(
            "../tests/data/ossie/snowflake-export-ox_basic.yaml"
        ));
        assert_eq!(def.comment.as_deref(), Some("Ossie export probe"));
        assert_eq!(
            def.module_custom_instructions.sql_generation.as_deref(),
            Some("Answer in USD")
        );
        let aliases: Vec<&str> = def.tables.iter().map(|t| t.alias.as_str()).collect();
        assert_eq!(aliases, ["C", "O"]);
        let o = &def.tables[1];
        assert_eq!(o.table, "S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS");
        assert_eq!(o.pk_columns, ["ORDER_ID"]);
        assert_eq!(o.comment.as_deref(), Some("Orders"));
        assert_eq!(o.synonyms, ["sales orders"]);

        let dim = |n: &str| def.dimensions.iter().find(|d| d.name == n).unwrap();
        assert_eq!(dim("CUSTOMER_NAME").source_table.as_deref(), Some("C"));
        assert_eq!(dim("CUSTOMER_NAME").expr, "name");
        assert!(dim("IS_PAID").is_filter);
        assert!(!dim("REGION").is_filter);
        assert_eq!(dim("ORDER_DATE").comment.as_deref(), Some("Order date"));
        let region = dim("REGION");
        assert_eq!(region.synonyms, ["territory"]);
        assert_eq!(region.sample_values, ["North", "South"]);
        assert_eq!(region.tags.len(), 1);
        assert_eq!(
            region.tags[0].name.parts(),
            ["S_LAYER", "SV_OSSIE_FIXTURE", "S_LAYER_KIND"]
        );
        assert_eq!(region.tags[0].value, "category");

        let fact = |n: &str| def.facts.iter().find(|f| f.name == n).unwrap();
        assert_eq!(fact("AMOUNT_FACT").synonyms, ["order value"]);
        assert_eq!(fact("AMOUNT_FACT").comment.as_deref(), Some("Order amount"));
        assert_eq!(fact("AMOUNT_FACT").access, AccessModifier::Public);
        assert_eq!(fact("SECRET_FACT").access, AccessModifier::Private);
        assert_eq!(fact("SECRET_FACT").expr, "amount * 2");

        // Table metrics come from the dataset's SNOWFLAKE entry; the view's
        // own metric is derived (on no table), its empty description none.
        let metric = |n: &str| def.metrics.iter().find(|m| m.name == n).unwrap();
        assert_eq!(metric("ORDER_COUNT").source_table.as_deref(), Some("O"));
        assert_eq!(metric("ORDER_COUNT").expr, "COUNT(o.order_id)");
        let revenue = metric("REVENUE");
        assert_eq!(revenue.source_table.as_deref(), Some("O"));
        assert_eq!(revenue.synonyms, ["sales"]);
        assert_eq!(revenue.comment.as_deref(), Some("Total order value"));
        let avg = metric("AVG_ORDER");
        assert_eq!(avg.source_table, None);
        assert_eq!(avg.comment, None);
        assert_eq!(avg.expr, "o.revenue / o.order_count");

        assert_eq!(def.joins.len(), 1);
        let j = &def.joins[0];
        assert_eq!(j.name.as_deref(), Some("ORDERS_TO_CUSTOMERS"));
        assert!(!j.generated_name);
        assert_eq!((j.from_alias.as_str(), j.table.as_str()), ("O", "C"));
        assert_eq!(
            (j.fk_columns.as_slice(), j.ref_columns.as_slice()),
            (&["CUSTOMER_ID".to_string()][..], &["ID".to_string()][..])
        );
    }

    #[test]
    fn snowflake_range_relationship_with_no_columns_is_refused() {
        let text = doc_011(
            &two_datasets(),
            "[{name: r, from: orders, to: customers, from_columns: [], to_columns: []}]",
            "[]",
        );
        let e = import_err(&text);
        assert!(e.contains("relationship 'r' has no join columns"), "{e}");
    }

    #[test]
    fn snowflake_distinct_range_constraint_reads() {
        let text = doc_011(
            &format!(
                "[{{name: p, source: db.main.periods, primary_key: [period_id], fields: [\
                 {{name: label, expression: {}, dimension: {{}}}}], custom_extensions: [\
                 {{vendor_name: SNOWFLAKE, data: '{{\"constraints\":[{{\"name\":\"P_RANGE\",\
                 \"distinct_range\":{{\"start_column\":\"START_TS\",\"end_column\":\"END_TS\"}}}}]}}'}}]}}]",
                ansi("label")
            ),
            "[]",
            "[]",
        );
        let def = import_ok(&text);
        let r = &def.tables[0].distinct_ranges;
        assert_eq!(r.len(), 1);
        assert_eq!(
            (r[0].name.as_str(), r[0].start.as_str(), r[0].end.as_str()),
            ("P_RANGE", "START_TS", "END_TS")
        );
    }

    // --- dbt Core's document ------------------------------------------------

    /// dbt scopes field names to their dataset (`ordered_at` and `order` in
    /// both order_items and orders), as Snowflake scopes member names to
    /// their table, so each dataset's field is its table's member.
    ///
    /// Two metrics are left out, as each imports as a derived metric holding
    /// an aggregate, which CREATE refuses
    /// (`dbt_document_metric_over_unqualified_columns_is_refused`):
    /// `paid_revenue`, which dbt writes over unqualified columns
    /// (`SUM(CASE WHEN status = 'paid' THEN amount ELSE 0 END)`) that no
    /// dataset claims, and `revenue_per_item`, which aggregates two datasets.
    #[test]
    fn dbt_document_with_dataset_scoped_names_is_accepted() {
        let mut doc: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/data/ossie/dbt-core-1.12-osi_document.json"
        ))
        .unwrap();
        let model = &mut doc["semantic_model"][0];
        model["metrics"]
            .as_array_mut()
            .unwrap()
            .retain(|m| m["name"] != "paid_revenue" && m["name"] != "revenue_per_item");
        let mut def = import_ok(&doc.to_string());
        crate::graph::check_for_create(&mut def).unwrap_or_else(|e| panic!("{}", e.message));
        let tables_of = |name: &str| {
            let mut tables: Vec<_> = def
                .dimensions
                .iter()
                .filter(|d| d.name == name)
                .map(|d| d.source_table.clone().unwrap_or_default())
                .collect();
            tables.sort();
            tables
        };
        assert_eq!(tables_of("ordered_at"), vec!["order_items", "orders"]);
    }

    #[test]
    fn dbt_document_metric_over_unqualified_columns_is_refused() {
        let e = create_err(include_str!(
            "../tests/data/ossie/dbt-core-1.12-osi_document.json"
        ));
        assert!(
            e.contains("derived metric 'paid_revenue' must not contain aggregate function"),
            "{e}"
        );
    }

    // --- placing another tool's model metrics ---------------------------------

    #[test]
    fn model_metric_aggregating_one_dataset_is_that_tables() {
        let text = doc_011(
            &two_datasets(),
            REL,
            &format!(
                "[{{name: revenue, expression: {}}}, {{name: n, expression: {}}}, \
                 {{name: per_n, expression: {}}}]",
                ansi("SUM(orders.amount)"),
                ansi("COUNT(DISTINCT customers.id)"),
                ansi("revenue / n"),
            ),
        );
        let def = import_ok(&text);
        let on = |n: &str| {
            def.metrics
                .iter()
                .find(|m| m.name == n)
                .unwrap()
                .source_table
                .clone()
        };
        assert_eq!(on("revenue").as_deref(), Some("orders"));
        assert_eq!(on("n").as_deref(), Some("customers"));
        assert_eq!(on("per_n"), None);
    }

    #[test]
    fn model_metric_reading_two_datasets_stays_derived_and_is_refused() {
        // Reads two tables: no table holds it, and a derived metric may not
        // aggregate.
        let text = doc_011(
            &two_datasets(),
            REL,
            &format!(
                "[{{name: mixed, expression: {}}}]",
                ansi("SUM(orders.amount) / COUNT(customers.id)")
            ),
        );
        let e = create_err(&text);
        assert!(e.contains("mixed"), "{e}");
    }

    #[test]
    fn model_metric_named_like_its_column_is_that_tables() {
        // `cost` aggregates the column `orders.cost`: a metric's own name, or
        // another metric's, is still a column when it is qualified inside an
        // aggregate on one dataset.
        let text = doc_011(
            &two_datasets(),
            REL,
            &format!(
                "[{{name: cost, expression: {}}}, {{name: avg_cost, expression: {}}}]",
                ansi("SUM(orders.cost)"),
                ansi("AVG(orders.cost)"),
            ),
        );
        let mut def = import_ok(&text);
        for n in ["cost", "avg_cost"] {
            let m = def.metrics.iter().find(|m| m.name == n).unwrap();
            assert_eq!(m.source_table.as_deref(), Some("orders"), "{n}");
        }
        crate::graph::check_for_create(&mut def).unwrap_or_else(|e| panic!("{}", e.message));
    }

    #[test]
    fn metric_named_like_its_column_over_two_datasets_is_refused() {
        // A metric's own name is no metric reference: `orders.cost` is a column
        // here, so this reads two tables, as it would under any other name.
        let text = doc_011(
            &two_datasets(),
            REL,
            &format!(
                "[{{name: cost, expression: {}}}]",
                ansi("SUM(orders.cost) + COUNT(customers.id)")
            ),
        );
        assert_eq!(import_ok(&text).metrics[0].source_table, None);
        let e = create_err(&text);
        assert!(e.contains("cost"), "{e}");
    }

    #[test]
    fn empty_model_and_dataset_descriptions_are_no_comment() {
        let text = doc_011(
            &two_datasets().replacen(
                "primary_key: [id],",
                "primary_key: [id], description: '',",
                1,
            ),
            "[]",
            "[]",
        )
        .replace("    datasets:", "    description: ''\n    datasets:");
        let def = import_ok(&text);
        assert_eq!(def.comment, None);
        assert_eq!(def.tables[0].comment, None);
    }

    #[test]
    fn common_entry_with_mapping_data_is_ours_too() {
        // A YAML tool may rewrite our JSON-string data as a mapping.
        for data in [
            format!("'{{\"{OSSIE_011_EXTENSION_KEY}\":{{\"source_table\":\"orders\"}}}}'"),
            format!("{{{OSSIE_011_EXTENSION_KEY}: {{source_table: orders}}}}"),
        ] {
            let text = doc_011(
                &two_datasets(),
                REL,
                &format!(
                    "[{{name: n, expression: {}, custom_extensions: \
                     [{{vendor_name: COMMON, data: {data}}}]}}]",
                    ansi("COUNT(*)"),
                ),
            );
            let def = import_ok(&text);
            assert_eq!(
                def.metrics[0].source_table.as_deref(),
                Some("orders"),
                "{data}"
            );
        }
    }

    #[test]
    fn qualified_member_reference_is_not_a_column() {
        // `orders.revenue` names a metric, so `SUM(orders.revenue)` would read
        // a member; only `customers.id` is a column.
        let text = doc_011(
            &two_datasets(),
            REL,
            &format!(
                "[{{name: revenue, expression: {}}}, {{name: odd, expression: {}}}]",
                ansi("SUM(orders.amount)"),
                ansi("MAX(orders.revenue) + COUNT(customers.id)"),
            ),
        );
        let def = import_ok(&text);
        let odd = def.metrics.iter().find(|m| m.name == "odd").unwrap();
        assert_eq!(odd.source_table.as_deref(), Some("customers"));
    }

    // --- expressions and dialects --------------------------------------------

    #[test]
    fn dialect_order_prefers_ansi_over_vendor_dialects() {
        let field = "{name: status, expression: {dialects: [{dialect: SNOWFLAKE, expression: sf}, \
                     {dialect: ANSI_SQL, expression: ansi}, {dialect: DATABRICKS, expression: dbx}]}, \
                     dimension: {}}";
        let text = doc_011(
            &format!("[{{name: t, source: db.t, primary_key: [id], fields: [{field}]}}]"),
            "[]",
            "[]",
        );
        assert_eq!(import_ok(&text).dimensions[0].expr, "ansi");
    }

    #[test]
    fn no_readable_dialect_names_the_ones_found() {
        let field = "{name: status, expression: {dialects: [{dialect: MDX, expression: x}, \
                     {dialect: TABLEAU, expression: y}]}, dimension: {}}";
        let text = doc_011(
            &format!("[{{name: t, source: db.t, primary_key: [id], fields: [{field}]}}]"),
            "[]",
            "[]",
        );
        let e = import_err(&text);
        assert!(e.contains("field 'status' of dataset 't'"), "{e}");
        assert!(e.contains("it has: MDX, TABLEAU"), "{e}");
    }

    #[test]
    fn query_source_is_an_inline_query_table() {
        let text = doc_011(
            &format!(
                "[{{name: t, source: '  select * from x where y', primary_key: [id], fields: [\
                 {{name: status, expression: {}, dimension: {{}}}}]}}, \
                 {{name: u, source: selections.main.t2, primary_key: [id], fields: []}}]",
                ansi("status")
            ),
            "[]",
            "[]",
        );
        let def = import_ok(&text);
        assert_eq!(
            def.tables[0].definition.as_deref(),
            Some("select * from x where y")
        );
        assert_eq!(def.tables[0].table, "");
        assert_eq!(def.tables[1].definition, None);
        assert_eq!(def.tables[1].table, "selections.main.t2");
    }

    #[test]
    fn ai_context_text_and_object_both_read() {
        let base = two_datasets().replace(
            "{name: country,",
            "{name: country, ai_context: {synonyms: [nation, land], instructions: ignored},",
        );
        for (ctx, want) in [
            ("'Be brief'", Some("Be brief")),
            (
                "{instructions: 'Be brief', synonyms: [x]}",
                Some("Be brief"),
            ),
            ("{synonyms: [x]}", None),
        ] {
            let text = doc_011(&base, "[]", "[]").replace(
                "    datasets:",
                &format!("    ai_context: {ctx}\n    datasets:"),
            );
            let def = import_ok(&text);
            assert_eq!(
                def.module_custom_instructions.sql_generation.as_deref(),
                want,
                "{ctx}"
            );
            let country = def.dimensions.iter().find(|d| d.name == "country").unwrap();
            assert_eq!(country.synonyms, ["nation", "land"]);
        }
    }

    #[test]
    fn names_that_need_quotes_are_quoted() {
        let text = doc_011(
            &format!(
                "[{{name: Ship To, source: db.t, primary_key: [Order ID], fields: [\
                 {{name: order date, expression: {}, dimension: {{}}}}, \
                 {{name: select, expression: {}, dimension: {{}}}}, \
                 {{name: Région, expression: {}, dimension: {{}}}}]}}]",
                ansi("d"),
                ansi("s"),
                ansi("r"),
            ),
            "[]",
            "[]",
        );
        let def = import_ok(&text);
        assert_eq!(def.tables[0].alias, "\"Ship To\"");
        assert_eq!(def.tables[0].pk_columns, ["\"Order ID\""]);
        let names: Vec<&str> = def.dimensions.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["\"order date\"", "\"select\"", "Région"]);
        assert_eq!(
            def.dimensions[0].source_table.as_deref(),
            Some("\"Ship To\"")
        );
    }

    // --- relationships ---------------------------------------------------------

    #[test]
    fn relationship_columns_must_pair_up() {
        let text = doc_011(
            &two_datasets(),
            "[{name: r, from: orders, to: customers, from_columns: [a, b], to_columns: [id]}]",
            "[]",
        );
        let e = import_err(&text);
        assert!(
            e.contains("relationship 'r' has 2 from_columns and 1 to_columns"),
            "{e}"
        );
    }

    #[test]
    fn relationship_to_an_unknown_dataset_is_refused() {
        let text = doc_011(
            &two_datasets(),
            "[{name: r, from: orders, to: stores, from_columns: [a], to_columns: [id]}]",
            "[]",
        );
        let e = import_err(&text);
        assert!(e.contains("relationship 'r' names dataset 'stores'"), "{e}");
    }

    // --- document shape --------------------------------------------------------

    #[test]
    fn version_must_be_one_we_read() {
        let e = import_err("version: '0.2.0'\nsemantic_model: []\n");
        assert!(e.contains("unsupported Ossie version '0.2.0'"), "{e}");
        let e = import_err("semantic_model: []\n");
        assert!(e.contains("it has no 'version'"), "{e}");
        let e = import_err("- a\n- b\n");
        assert!(e.contains("not a mapping"), "{e}");
        let e = import_err("version: [\n");
        assert!(
            e.starts_with("invalid Ossie document for semantic view 'v': "),
            "{e}"
        );
    }

    #[test]
    fn model_is_the_only_one_or_the_one_named_like_the_view() {
        let one = |name: &str, field: &str| {
            format!(
                "  - name: {name}\n    datasets: [{{name: t, source: db.t, primary_key: [id], \
                 fields: [{{name: {field}, expression: {}, dimension: {{}}}}]}}]\n",
                ansi(field)
            )
        };
        let text = format!(
            "version: '0.1.1'\nsemantic_model:\n{}{}",
            one("a", "fa"),
            one("V", "fv")
        );
        // `v` matches `V` case-insensitively.
        assert_eq!(import_ok(&text).dimensions[0].name, "fv");
        let e = definition_from_ossie("other", &text).unwrap_err();
        assert!(
            e.contains("holds 2 semantic models and none is named 'other'"),
            "{e}"
        );
        assert!(e.contains("'a', 'V'"), "{e}");
        let e = import_err("version: '0.1.1'\nsemantic_model: []\n");
        assert!(e.contains("semantic_model list is empty"), "{e}");
    }

    #[test]
    fn two_datasets_with_one_name_are_refused() {
        let text = doc_011(
            "[{name: t, source: db.a, primary_key: [id]}, {name: T, source: db.b, primary_key: [id]}]",
            "[]",
            "[]",
        );
        let e = import_err(&text);
        assert!(e.contains("two datasets named 'T'"), "{e}");
    }

    #[test]
    fn two_extension_entries_of_ours_are_refused() {
        let entry =
            format!("{{vendor_name: COMMON, data: '{{\"{OSSIE_011_EXTENSION_KEY}\":{{}}}}'}}");
        let text = doc_011(&two_datasets(), "[]", "[]").replace(
            "    datasets:",
            &format!("    custom_extensions: [{entry}, {entry}]\n    datasets:"),
        );
        let e = import_err(&text);
        assert!(
            e.contains("the model has more than one DuckDB extension entry"),
            "{e}"
        );
    }

    #[test]
    fn other_common_entries_are_ignored() {
        // Another tool's COMMON data, JSON or not, is not ours.
        let text = doc_011(&two_datasets(), "[]", "[]").replace(
            "    datasets:",
            "    custom_extensions: [{vendor_name: COMMON, data: 'not json'}, \
             {vendor_name: COMMON, data: '{\"s_layer\":{\"x\":1}}'}]\n    datasets:",
        );
        assert_eq!(import_ok(&text).tables.len(), 2);
    }

    #[test]
    fn size_cap_applies() {
        let big = "x".repeat(SemanticViewDefinition::YAML_SIZE_CAP + 1);
        let e = import_err(&big);
        assert!(e.contains("exceeds size limit"), "{e}");
    }

    // --- 0.3.0 -------------------------------------------------------------------

    /// A 0.3.0 document: `orders` with key field `oid` (expression
    /// `order_id`) and `cust` (`customer_id`), `customers` with key field
    /// `cid` (`id`); the relationship `rel` as given.
    fn doc_030(rel: &str) -> String {
        "version: '0.3.0.dev0'\nname: v\ndatasets:\n\
         - {name: orders, source: db.orders, primary_key: [oid], fields: [\
           {name: oid, expression: {sql: order_id}}, \
           {name: cust, expression: {sql: orders.customer_id}}, \
           {name: status, expression: {sql: status, nonportable_dialects: [{dialect: DUCKDB, expression: lower(status)}]}, dimension: {}}]}\n\
         - {name: customers, source: db.customers, primary_key: [cid], unique_keys: [[cid, cid]], fields: [\
           {name: cid, expression: {sql: id}}]}\n"
            .to_string()
            + &format!("relationships: [{rel}]\n")
    }

    #[test]
    fn v030_keys_name_fields_and_read_their_columns() {
        let def = import_ok(&doc_030(
            "{name: r, from: orders, to: customers, from_columns: [cust], to_columns: [cid]}",
        ));
        assert_eq!(def.tables[0].pk_columns, ["order_id"]);
        // A duplicated key column reads once.
        assert_eq!(def.tables[1].unique_constraints, [vec!["id".to_string()]]);
        let j = &def.joins[0];
        assert_eq!(j.fk_columns, ["customer_id"]);
        assert_eq!(j.ref_columns, ["id"]);
        assert_eq!(j.cardinality, Cardinality::ManyToOne);
        // DUCKDB first, then the portable text.
        let status = def.dimensions.iter().find(|d| d.name == "status").unwrap();
        assert_eq!(status.expr, "lower(status)");
        let oid = def.facts.iter().find(|f| f.name == "oid").unwrap();
        assert_eq!(oid.expr, "order_id");
    }

    #[test]
    fn v030_one_to_many_reads_as_many_to_one_the_other_way() {
        let def = import_ok(&doc_030(
            "{name: r, from: customers, to: orders, from_columns: [cid], to_columns: [cust], \
             cardinality: OneToMany}",
        ));
        let j = &def.joins[0];
        assert_eq!(
            (j.from_alias.as_str(), j.table.as_str()),
            ("orders", "customers")
        );
        assert_eq!(
            (j.fk_columns.as_slice(), j.ref_columns.as_slice()),
            (&["customer_id".to_string()][..], &["id".to_string()][..])
        );
    }

    #[test]
    fn v030_one_to_one_is_kept() {
        let def = import_ok(&doc_030(
            "{name: r, from: orders, to: customers, from_columns: [cust], to_columns: [cid], \
             cardinality: OneToOne}",
        ));
        assert_eq!(def.joins[0].cardinality, Cardinality::OneToOne);
    }

    #[test]
    fn v030_key_field_must_read_one_column() {
        let text = doc_030("").replace("{sql: orders.customer_id}", "{sql: 'customer_id + 1'}")
            .replace("relationships: []", "relationships: [{name: r, from: orders, to: customers, from_columns: [cust], to_columns: [cid]}]");
        let e = import_err(&text);
        assert!(
            e.contains("names field 'cust' of dataset 'orders', whose expression"),
            "{e}"
        );
        let text = doc_030(
            "{name: r, from: orders, to: customers, from_columns: [nope], to_columns: [cid]}",
        );
        let e = import_err(&text);
        assert!(
            e.contains("names field 'nope', which dataset 'orders' does not have"),
            "{e}"
        );
    }
}
