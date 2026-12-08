//! Serialized model of a stored semantic-view definition.
//!
//! # Wire-format freeze (C-11, code-review 2026-07-11)
//!
//! These structs ARE the on-disk format: every definition is persisted as JSON
//! in the catalog and re-emitted verbatim by YAML export, so the serde surface
//! is a compatibility contract, not an implementation detail. Two conventions
//! look inconsistent but are deliberate and frozen — do not "tidy" them, and
//! match them when adding fields:
//!
//! - **`source_table` and `output_type` serialize explicit `null`s** (they carry
//!   `#[serde(default)]` but *not* `skip_serializing_if`), whereas every sibling
//!   optional/collection field is omitted when empty. These two predate the
//!   `skip_serializing_if` convention; stored JSON in the wild already contains
//!   their explicit `null`s, so adding the skip now would change bytes for
//!   round-tripped definitions. New fields should use `skip_serializing_if`.
//! - **Enum variants persist in their Rust casing** (e.g. `AccessModifier`,
//!   `Cardinality`, `SortOrder`, `NullsOrder`) — no `#[serde(rename_all)]`. That
//!   casing is now baked into stored JSON and the YAML export, so renaming a
//!   variant or adding a rename attribute is a breaking format change.

use serde::{Deserialize, Serialize};

/// A table alias entry for the `tables` DDL parameter.
/// Maps a short alias (e.g., `"o"`) to a physical table name (e.g., `"orders"`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TableRef {
    pub alias: String,
    /// The physical table, as written. Empty for an inline-query table
    /// ([`Self::definition`]); never serialized empty, so a physical table's
    /// JSON is unchanged.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub table: String,
    /// The query of an inline-query logical table (Snowflake's
    /// `alias AS (<query>)`, Phase 6.4), as written between its parentheses.
    /// `None` for a physical table. A table has one or the other, never both.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Primary key columns for this table (Phase 24: PK/FK model).
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pk_columns: Vec<String>,
    /// UNIQUE constraints on this table. Each inner Vec is one constraint's column list.
    /// A table can have zero or more UNIQUE constraints (composite allowed).
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique_constraints: Vec<Vec<String>>,
    /// Optional human-readable comment for this table entry.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Informational synonyms (aliases) for this table entry.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Snowflake object tags (`[WITH] TAG (name = 'value', ...)`), in the order
    /// they were written. Metadata only: no tag object needs to exist.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Phase 7.2: the table's `CONSTRAINT name DISTINCT RANGE BETWEEN s AND e
    /// EXCLUSIVE` declarations, in the order written. A range relationship
    /// (`Join::range_end`) may reference this table only through one of them.
    /// As with a primary key, the data is not checked: Snowflake does not
    /// refuse overlapping rows either. Stored JSON without it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub distinct_ranges: Vec<DistinctRange>,
}

/// Phase 7.2: a `CONSTRAINT name DISTINCT RANGE BETWEEN start AND end
/// EXCLUSIVE` on a logical table: its rows are half-open periods
/// `[start, end)` that are declared not to overlap, a NULL bound being open on
/// that side. Columns are stored as written, like key columns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct DistinctRange {
    pub name: String,
    pub start: String,
    pub end: String,
}

impl TableRef {
    /// The name `DESCRIBE` and the `SHOW` listings give the table: its alias,
    /// as Snowflake lists every logical table (fixture 8 lists `qty` under
    /// `LI`, the alias of `line_items`). Only `DESCRIBE`'s `BASE_TABLE_NAME`
    /// names the physical table, so two logical tables over one physical table
    /// stay apart.
    ///
    /// The alias is given as its identifier, without the quotes it may be
    /// declared with (`"Ship To"` lists as `Ship To`), as Snowflake lists a
    /// quoted name.
    #[must_use]
    pub fn listed_name(&self) -> String {
        match crate::ident::parse_qualified_identifier_with_quoting(self.alias.trim()) {
            Ok(mut parts) if parts.len() == 1 => parts.remove(0).0,
            _ => self.alias.clone(),
        }
    }
}

/// A view's tables by the name SHOW and DESCRIBE list them by
/// ([`TableRef::listed_name`]), from [`SemanticViewDefinition::alias_to_table_map`].
#[derive(Debug, Clone, Default)]
pub struct ListedTables(std::collections::HashMap<String, String>);

impl ListedTables {
    /// The listed name of the table a member or relationship names by `alias`.
    /// A member's alias is stored as written, so it is matched as `DuckDB`
    /// matches identifiers, case-insensitively and with or without quotes
    /// (`LI.qty` is on the table declared `li`). `None` for an alias the view
    /// does not declare.
    #[must_use]
    pub fn get(&self, alias: &str) -> Option<&String> {
        self.0.get(&crate::ident::normalize_ident_part(alias))
    }
}

/// The name of a Snowflake object tag: `tag`, `schema.tag` or `database.schema.tag`.
///
/// Each part is stored unquoted, as written (case kept; matched
/// case-insensitively, the `DuckDB` convention). The serde shape is Snowflake's
/// YAML spec: `name: {database: .., schema: .., tag: ..}`, the qualifiers
/// omitted when absent. A `database` with no `schema` is not a name the DDL can
/// write, so [`tag_error`] refuses it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TagName {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub tag: String,
}

impl TagName {
    /// The name's parts, outermost first.
    #[must_use]
    pub fn parts(&self) -> Vec<&str> {
        self.database
            .iter()
            .chain(self.schema.iter())
            .chain(std::iter::once(&self.tag))
            .map(String::as_str)
            .collect()
    }

    /// The name as DDL writes it: dotted, each part bare when it is a plain
    /// identifier and double-quoted otherwise. `GET_DDL` and `DESCRIBE` both
    /// show this form, and the TAG parser reads it back to the same parts.
    #[must_use]
    pub fn render(&self) -> String {
        self.parts()
            .into_iter()
            .map(render_tag_name_part)
            .collect::<Vec<_>>()
            .join(".")
    }

    /// Case-insensitive identity, for duplicate detection.
    fn key(&self) -> Vec<String> {
        self.parts()
            .into_iter()
            .map(str::to_ascii_lowercase)
            .collect()
    }
}

/// One part of a tag name, bare when it re-reads as itself and quoted otherwise.
fn render_tag_name_part(part: &str) -> String {
    let bytes = part.as_bytes();
    let plain = bytes
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        && !crate::ident::is_refused_as_name(part);
    if plain {
        part.to_string()
    } else {
        crate::expand::quote_ident(part)
    }
}

/// A Snowflake object tag on a semantic view, logical table, fact, dimension
/// or metric: `name = 'value'`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Tag {
    pub name: TagName,
    pub value: String,
}

/// Snowflake's limit on a tag value, in characters.
pub const TAG_VALUE_MAX_CHARS: usize = 256;

/// The first tag in `tags` that the DDL grammar could not have produced, by
/// index, with the reason: an empty name part, a database with no schema, a
/// value over [`TAG_VALUE_MAX_CHARS`], or a name already used earlier in the
/// list (compared case-insensitively).
///
/// The TAG clause parser and the YAML choke point both apply this, so a tag
/// that imports is one `GET_DDL` renders and the parser reads back unchanged.
#[must_use]
pub fn tag_error(tags: &[Tag]) -> Option<(usize, String)> {
    let mut seen: Vec<Vec<String>> = Vec::with_capacity(tags.len());
    for (i, t) in tags.iter().enumerate() {
        if t.name.parts().iter().any(|p| p.is_empty()) {
            return Some((i, "a tag name part is empty".to_string()));
        }
        if t.name.database.is_some() && t.name.schema.is_none() {
            return Some((
                i,
                format!(
                    "tag '{}' names a database but no schema; a qualified tag name is \
                     'schema.tag' or 'database.schema.tag'",
                    t.name.tag
                ),
            ));
        }
        let chars = t.value.chars().count();
        if chars > TAG_VALUE_MAX_CHARS {
            return Some((
                i,
                format!(
                    "the value of tag '{}' is {chars} characters long; a tag value is at \
                     most {TAG_VALUE_MAX_CHARS} characters",
                    t.name.render()
                ),
            ));
        }
        let key = t.name.key();
        if seen.contains(&key) {
            return Some((i, format!("duplicate tag '{}'", t.name.render())));
        }
        seen.push(key);
    }
    None
}

/// Tags as a JSON object, `{"name":"value",...}`, in declaration order: the
/// value of `DESCRIBE SEMANTIC VIEW`'s `TAGS` rows.
///
/// Each key is the tag's name as DDL writes it ([`TagName::render`]): dotted,
/// each part bare unless it needs quoting, so `S_LAYER_KIND` reads as itself.
/// [`tag_error`] refuses duplicate names on every path in, so no key repeats.
#[must_use]
pub fn tags_json(tags: &[Tag]) -> String {
    let entries: Vec<String> = tags
        .iter()
        .map(|t| {
            // Serializing a `&str` to JSON is infallible.
            let key = serde_json::to_string(&t.name.render()).expect("a str serializes");
            let value = serde_json::to_string(&t.value).expect("a str serializes");
            format!("{key}:{value}")
        })
        .collect();
    format!("{{{}}}", entries.join(","))
}

/// The Cortex Search Service a dimension names, Snowflake's
/// `WITH CORTEX SEARCH SERVICE <name> [USING <column>]`. Metadata only: no
/// service needs to exist.
///
/// The serde shape is Snowflake's YAML spec: `service`, then the optional
/// `literal_column`, `database` and `schema`. Each name part is stored unquoted,
/// as written, like a [`TagName`] part, and DDL writes it bare when it re-reads as
/// itself and double-quoted otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct CortexSearchService {
    pub service: String,
    /// The `USING` column of the service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal_column: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
}

impl CortexSearchService {
    /// The service name's parts, outermost first.
    #[must_use]
    pub fn name_parts(&self) -> Vec<&str> {
        self.database
            .iter()
            .chain(self.schema.iter())
            .chain(std::iter::once(&self.service))
            .map(String::as_str)
            .collect()
    }

    /// The service name as DDL writes it: dotted, each part bare or quoted.
    #[must_use]
    pub fn render_name(&self) -> String {
        self.name_parts()
            .into_iter()
            .map(render_tag_name_part)
            .collect::<Vec<_>>()
            .join(".")
    }

    /// The `USING` column as DDL writes it, if any.
    #[must_use]
    pub fn render_column(&self) -> Option<String> {
        self.literal_column.as_deref().map(render_tag_name_part)
    }
}

/// Why a Cortex Search Service reference cannot be written in DDL: an empty
/// name part or column, or a database with no schema.
#[must_use]
pub fn cortex_search_service_error(c: &CortexSearchService) -> Option<String> {
    if c.name_parts().iter().any(|p| p.is_empty()) {
        return Some("a Cortex Search Service name part is empty".to_string());
    }
    if c.database.is_some() && c.schema.is_none() {
        return Some(format!(
            "Cortex Search Service '{}' names a database but no schema; a qualified name is \
             'schema.service' or 'database.schema.service'",
            c.service
        ));
    }
    if c.literal_column.as_deref() == Some("") {
        return Some("the Cortex Search Service USING column is empty".to_string());
    }
    None
}

/// A view's `MAX_STALENESS`: integer seconds, as Snowflake's CREATE reference
/// writes it, or a quoted interval such as `'1 hour'`, as its materializations
/// guide does. Metadata only: this extension has no automatic refresh to bound.
///
/// Untagged in serde, so YAML writes `max_staleness: 120` or
/// `max_staleness: '1 hour'`, Snowflake's YAML shape for the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(untagged)]
pub enum MaxStaleness {
    Seconds(u64),
    Interval(String),
}

/// Snowflake's minimum `MAX_STALENESS`, in seconds.
pub const MAX_STALENESS_MIN_SECONDS: u64 = 120;

impl MaxStaleness {
    /// The value as `DESCRIBE` shows it: the seconds, or the interval's text.
    #[must_use]
    pub fn display(&self) -> String {
        match self {
            Self::Seconds(s) => s.to_string(),
            Self::Interval(i) => i.clone(),
        }
    }

    /// The value in seconds, or why it is not a staleness: an interval that is
    /// not `<number> <unit>` with a unit of seconds, minutes, hours or days, or a
    /// value under [`MAX_STALENESS_MIN_SECONDS`].
    pub fn seconds(&self) -> Result<u64, String> {
        let secs = match self {
            Self::Seconds(s) => *s,
            Self::Interval(text) => interval_seconds(text).ok_or_else(|| {
                format!(
                    "MAX_STALENESS '{text}' is not an interval; write '<number> \
                     {{seconds | minutes | hours | days}}', or a number of seconds"
                )
            })?,
        };
        if secs < MAX_STALENESS_MIN_SECONDS {
            return Err(format!(
                "MAX_STALENESS is {secs} seconds; the minimum is \
                 {MAX_STALENESS_MIN_SECONDS} seconds"
            ));
        }
        Ok(secs)
    }
}

/// `<number> <unit>`, the unit singular or plural, any case.
fn interval_seconds(text: &str) -> Option<u64> {
    let mut words = text.split_ascii_whitespace();
    let (number, unit, rest) = (words.next()?, words.next()?, words.next());
    if rest.is_some() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u64 = number.parse().ok()?;
    let unit = unit.to_ascii_lowercase();
    let per = match unit.strip_suffix('s').unwrap_or(&unit) {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        "day" => 86_400,
        _ => return None,
    };
    number.checked_mul(per)
}

/// Cortex Analyst's instructions for a view: Snowflake's `AI_SQL_GENERATION`
/// and `AI_QUESTION_CATEGORIZATION` clauses, shown by `DESCRIBE` as
/// `CUSTOM_INSTRUCTIONS` rows. The serde shape is Snowflake's YAML
/// `module_custom_instructions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct CustomInstructions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql_generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_categorization: Option<String>,
}

impl CustomInstructions {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sql_generation.is_none() && self.question_categorization.is_none()
    }
}

/// One entry of Snowflake's `AI_VERIFIED_QUERIES`: a question and the SQL that
/// answers it, for Cortex Analyst. Metadata only: the SQL is stored, not run or
/// checked. The serde shape is Snowflake's YAML `verified_queries` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct VerifiedQuery {
    /// Stored as written, quotes kept, like a member name.
    pub name: String,
    pub question: String,
    /// When the query was verified, in seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<u64>,
    /// Who verified it, as written: `'(<purpose> = <contact>)'`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_by: Option<String>,
    /// `ONBOARDING_QUESTION TRUE`. Snowflake's default is `FALSE`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub use_as_onboarding_question: bool,
    pub sql: String,
}

/// The first verified query, by index, whose name repeats an earlier one,
/// matched as identifiers are: case-insensitively, quoted or not
/// ([`crate::ident::ident_matches`]).
#[must_use]
pub fn duplicate_verified_query(queries: &[VerifiedQuery]) -> Option<usize> {
    queries.iter().enumerate().position(|(i, q)| {
        queries[..i]
            .iter()
            .any(|p| crate::ident::ident_matches(&p.name, &q.name))
    })
}

/// Why `name` cannot name a verified query, or `None`. One rule for the DDL
/// parser and YAML, so the name `GET_DDL` writes (as stored) always reads back:
/// one bare identifier other than `AS`, or one double-quoted identifier. As in
/// Snowflake, the name is never qualified.
#[must_use]
pub fn verified_query_name_error(name: &str) -> Option<String> {
    if name.starts_with('"') {
        return match crate::ident::parse_qualified_identifier(name) {
            Ok(parts) if parts.len() == 1 && name.ends_with('"') => None,
            _ => Some(format!("'{name}' is not one quoted identifier")),
        };
    }
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes[0].is_ascii_digit()
        || !bytes.iter().all(|&b| crate::util::is_ident_continue(b))
    {
        return Some(format!("'{name}' is not one identifier; double-quote it"));
    }
    if name.eq_ignore_ascii_case("AS") {
        return Some("'AS' must be double-quoted to be a name".to_string());
    }
    None
}

/// A named SQL column expression used as a dimension.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Dimension {
    pub name: String,
    pub expr: String,
    /// Optional source table — declares which join table this dimension comes from.
    /// If `None`, the dimension is assumed to come from the base table.
    #[serde(default)]
    pub source_table: Option<String>,
    /// Optional user-declared output type for this dimension column.
    /// When set, the generated SQL wraps the expression in `CAST(expr AS <type>)`
    /// AND declares the output column as this type in `bind()`.
    /// If None, the inferred or fallback type is used.
    #[serde(default)]
    pub output_type: Option<String>,
    /// Optional human-readable comment for this dimension.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Informational synonyms (aliases) for this dimension.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Snowflake object tags (`[WITH] TAG (name = 'value', ...)`), in the order
    /// they were written. Metadata only: no tag object needs to exist.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Marks this member as a **named filter** — Snowflake's `LABELS = (FILTER)`.
    ///
    /// A filter is an ordinary boolean-valued member that is intended to be
    /// referenced bare in a query's pre-aggregation predicate
    /// (`where_clause := 'is_domestic'`) rather than selected as output. The
    /// flag is metadata: resolution already substitutes any dimension/fact name
    /// appearing in the predicate, so this records *intent* and drives
    /// introspection (`DESCRIBE`, `SHOW`, `GET_DDL`).
    ///
    /// The BOOLEAN requirement is not checked here. We cannot evaluate the
    /// expression's type without a binder, so a non-boolean filter surfaces as
    /// `DuckDB`'s own type error at query time rather than a guess at define
    /// time.
    ///
    /// Old stored JSON without this field deserializes to `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_filter: bool,
    /// Snowflake's `SAMPLE_VALUES ('a', ...)`: representative values for
    /// Cortex Analyst, in the order written. Metadata only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample_values: Vec<String>,
    /// Snowflake's `IS_ENUM`: the sample values are every value the dimension
    /// takes. Metadata only; nothing checks the data against them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_enum: bool,
    /// Snowflake's `WITH CORTEX SEARCH SERVICE <name> [USING <column>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cortex_search_service: Option<CortexSearchService>,
}

/// Sort order for NON ADDITIVE BY dimension ordering.
/// Default: Asc (matches Snowflake default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

impl SortOrder {
    /// Returns `true` when the variant is the default (`Asc`).
    /// Used by `serde(skip_serializing_if)` to omit the field from JSON
    /// when it matches the default, preserving backward-compatible output.
    #[must_use]
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Asc)
    }
}

/// NULLS placement for NON ADDITIVE BY dimension ordering.
/// Default: Last (matches `DuckDB` ASC default and Snowflake ASC default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum NullsOrder {
    #[default]
    Last,
    First,
}

impl NullsOrder {
    /// Returns `true` when the variant is the default (`Last`).
    /// Used by `serde(skip_serializing_if)` to omit the field from JSON
    /// when it matches the default, preserving backward-compatible output.
    #[must_use]
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Last)
    }
}

/// A dimension reference in a NON ADDITIVE BY clause.
/// Specifies which dimension(s) a metric is non-additive by,
/// with sort order and nulls placement for snapshot selection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct NonAdditiveDim {
    pub dimension: String,
    #[serde(default, skip_serializing_if = "SortOrder::is_default")]
    pub order: SortOrder,
    #[serde(default, skip_serializing_if = "NullsOrder::is_default")]
    pub nulls: NullsOrder,
}

/// Parsed window function specification for window metrics.
/// Stored alongside the raw expression for expansion-time rewriting.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct WindowSpec {
    /// The window function name (e.g., "AVG", "LAG", "SUM")
    pub window_function: String,
    /// The metric name referenced inside the window function
    pub inner_metric: String,
    /// Additional arguments after the inner metric (e.g., "30" in LAG(metric, 30))
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_args: Vec<String>,
    /// Dimensions to EXCLUDE from partitioning (PARTITION BY EXCLUDING semantics)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluding_dims: Vec<String>,
    /// Explicit partition dimensions (PARTITION BY semantics, mutually exclusive with `excluding_dims`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partition_dims: Vec<String>,
    /// ORDER BY clause entries (dimension/expression + direction + nulls)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_by: Vec<WindowOrderBy>,
    /// Raw frame clause (e.g., "RANGE BETWEEN INTERVAL '6 days' PRECEDING AND CURRENT ROW")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_clause: Option<String>,
}

/// An ORDER BY entry in a window function specification.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct WindowOrderBy {
    pub expr: String,
    #[serde(default, skip_serializing_if = "SortOrder::is_default")]
    pub order: SortOrder,
    #[serde(default, skip_serializing_if = "NullsOrder::is_default")]
    pub nulls: NullsOrder,
}

/// A named aggregation expression used as a metric.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Metric {
    pub name: String,
    pub expr: String,
    /// Optional source table — declares which join table this metric comes from.
    /// If `None`, the metric is assumed to come from the base table.
    #[serde(default)]
    pub source_table: Option<String>,
    /// Optional user-declared output type for this metric column.
    /// When set, the generated SQL wraps the expression in `CAST(expr AS <type>)`
    /// AND declares the output column as this type in `bind()`.
    /// If None, the inferred or fallback type is used.
    #[serde(default)]
    pub output_type: Option<String>,
    /// Phase 32: Named relationships that this metric traverses.
    /// When non-empty, the expansion engine uses these relationship names
    /// to resolve which join path to follow (role-playing dimensions).
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub using_relationships: Vec<String>,
    /// Optional human-readable comment for this metric.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Informational synonyms (aliases) for this metric.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Snowflake object tags (`[WITH] TAG (name = 'value', ...)`), in the order
    /// they were written. Metadata only: no tag object needs to exist.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Access modifier: PUBLIC (default, queryable) or PRIVATE (hidden from queries,
    /// usable only in derived metric expressions).
    /// Old stored JSON without this field deserializes as Public.
    #[serde(default, skip_serializing_if = "AccessModifier::is_default")]
    pub access: AccessModifier,
    /// Dimensions this metric is non-additive by (snapshot aggregation).
    /// When non-empty, expansion uses a `RANK`-based CTE for snapshot
    /// selection (rows tied at the snapshot value all aggregate).
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_additive_by: Vec<NonAdditiveDim>,
    /// Window function specification for window metrics.
    /// When Some, this metric uses a window function wrapping another metric.
    /// Old stored JSON without this field deserializes to None.
    /// Not serialized when None to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_spec: Option<WindowSpec>,
}

impl Metric {
    /// Returns true if this metric is a window function metric.
    #[must_use]
    pub fn is_window(&self) -> bool {
        self.window_spec.is_some()
    }
}

/// A named materialization declaration mapping a pre-aggregated table
/// to the dimensions and metrics it covers.
///
/// At define time, only the dimension/metric name references are validated
/// (must match declared names). The TABLE is not validated for existence
/// (it may be created later by external tools like dbt).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Materialization {
    /// User-assigned name for this materialization (e.g., `daily_revenue_by_region`).
    pub name: String,
    /// Fully qualified table name of the pre-aggregated table
    /// (e.g., `catalog.schema.daily_revenue_agg`).
    pub table: String,
    /// Dimension names covered by this materialization.
    /// Must be a subset of the semantic view's declared dimensions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<String>,
    /// Metric names covered by this materialization.
    /// Must be a subset of the semantic view's declared metrics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metrics: Vec<String>,
    /// The expansion's working copy only, never stored: for a member two
    /// tables share, its internal name's key and the column of `table` that
    /// holds it, the declared name (`"o.region"` -> `region`), which
    /// `expand::shared_names` records when it renames the member.
    #[serde(skip)]
    pub columns: Vec<(String, String)>,
}

/// A view-level variable (Snowflake's `VARIABLES` clause, Phase 6.5):
/// `name [data_type] [{DEFAULT | :=} default] [COMMENT '...']`.
///
/// A fact, dimension or metric expression, and a query's `where_clause`, may
/// refer to it by its unqualified name. A query sets it (`VARIABLES name =
/// value` in `SEMANTIC_VIEW(...)`, `variables := {'name': value}` for
/// `semantic_view()`), or else its default applies; a variable with neither
/// fails the query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Variable {
    /// The name, as written (a quoted name keeps its quotes, like a member's).
    pub name: String,
    /// The type a value is cast to, in `DuckDB`'s spelling; `None` keeps the
    /// value's own type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_type: Option<String>,
    /// The expression used when a query does not set the variable, evaluated
    /// in each query that uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// A named raw SQL column expression — a pre-aggregation fact, scoped to a table alias.
/// Added in Phase 11 for the FACTS clause of CREATE SEMANTIC VIEW.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Fact {
    pub name: String,
    pub expr: String,
    /// Which table alias this fact is scoped to.
    #[serde(default)]
    pub source_table: Option<String>,
    /// Optional output type for this fact, used by SHOW FACTS `data_type` column.
    /// Populated at define time via type inference when possible.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default)]
    pub output_type: Option<String>,
    /// Optional human-readable comment for this fact.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Informational synonyms (aliases) for this fact.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Snowflake object tags (`[WITH] TAG (name = 'value', ...)`), in the order
    /// they were written. Metadata only: no tag object needs to exist.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Marks this member as a **named filter** — Snowflake's `LABELS = (FILTER)`.
    ///
    /// A filter is an ordinary boolean-valued member that is intended to be
    /// referenced bare in a query's pre-aggregation predicate
    /// (`where_clause := 'is_domestic'`) rather than selected as output. The
    /// flag is metadata: resolution already substitutes any dimension/fact name
    /// appearing in the predicate, so this records *intent* and drives
    /// introspection (`DESCRIBE`, `SHOW`, `GET_DDL`).
    ///
    /// The BOOLEAN requirement is not checked here. We cannot evaluate the
    /// expression's type without a binder, so a non-boolean filter surfaces as
    /// `DuckDB`'s own type error at query time rather than a guess at define
    /// time.
    ///
    /// Old stored JSON without this field deserializes to `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_filter: bool,
    /// Access modifier: PUBLIC (default, queryable) or PRIVATE (hidden from queries,
    /// usable only in derived metric expressions).
    /// Old stored JSON without this field deserializes as Public.
    #[serde(default, skip_serializing_if = "AccessModifier::is_default")]
    pub access: AccessModifier,
    /// Snowflake's `SAMPLE_VALUES ('a', ...)`: representative values for
    /// Cortex Analyst, in the order written. Metadata only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample_values: Vec<String>,
}

/// Cardinality of a relationship between two tables.
///
/// Inferred from PK/UNIQUE constraints at define time (Phase 33).
/// `ManyToOne`: FK columns on the from-side table are bare (no PK/UNIQUE match).
/// `OneToOne`: FK columns on the from-side table match a PK or UNIQUE constraint.
/// `ManyToMany` (Phase 8.4): the referenced columns are not a PK or UNIQUE
/// key of the referenced table, so a row on either side can match many on the
/// other (Snowflake's direct many-to-many relationship).
/// Defaults to `ManyToOne` when deserialized from JSON without this field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum Cardinality {
    #[default]
    ManyToOne,
    OneToOne,
    ManyToMany,
}

impl Cardinality {
    /// Returns `true` when the variant is the default (`ManyToOne`).
    /// Used by `serde(skip_serializing_if)` to omit the field from JSON
    /// when it matches the default, preserving backward-compatible output.
    #[must_use]
    pub fn is_default(&self) -> bool {
        matches!(self, Self::ManyToOne)
    }
}

/// Access modifier for facts and metrics.
/// Default is Public -- private items cannot be queried directly
/// but can be referenced by derived metric expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum AccessModifier {
    #[default]
    Public,
    Private,
}

impl AccessModifier {
    /// Returns `true` when the variant is the default (`Public`).
    /// Used by `serde(skip_serializing_if)` to omit the field from JSON
    /// when it matches the default, preserving backward-compatible output.
    #[must_use]
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Public)
    }
}

/// A JOIN relationship between the base table and another source table.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Join {
    pub table: String,
    // AR-4 (PR-2): the pre-Phase-24 FK encodings `on` (raw SQL ON clause),
    // `from_cols`, and `join_columns` were removed here. They were
    // deserialize-only backward-compat shims with no runtime reads; current
    // DDL emits `from_alias` + `fk_columns`. Old stored JSON that still
    // carries those keys deserializes fine (serde ignores unknown fields),
    // and the AR-4 upgrade pass / fan-trap guard handle rows that lack the
    // current FK metadata.
    /// Phase 24: The source table alias from which FK columns are defined.
    /// In `order_to_customer AS o(customer_id) REFERENCES c`, this is `"o"`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from_alias: String,
    /// Phase 24: FK column names from the source alias (`from_alias`) side.
    /// In `order_to_customer AS o(customer_id) REFERENCES c`, this is `["customer_id"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fk_columns: Vec<String>,
    /// Phase 33: Resolved referenced columns on the target table.
    /// Populated during inference: either the target's PK or the explicit UNIQUE columns.
    /// Used by `synthesize_on_clause` to generate ON clause.
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ref_columns: Vec<String>,
    /// Phase 24: Optional relationship name for multi-table FK declarations.
    /// In `order_to_customer AS o(customer_id) REFERENCES c`, this is `Some("order_to_customer")`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Phase 31: Cardinality of this relationship.
    /// Defaults to `ManyToOne` when omitted in DDL (most common FK pattern).
    /// Old stored JSON without this field deserializes as `ManyToOne`.
    /// Not serialized when `ManyToOne` to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Cardinality::is_default")]
    pub cardinality: Cardinality,
    /// Phase 7.1: the position in `fk_columns` / `ref_columns` of the ASOF
    /// column pair, for `REFERENCES a (k, ASOF d)`. The pair matches on
    /// `from.fk >= to.ref` and the join takes, per referencing row, the
    /// referenced row with the greatest `ref` among those that match (a LEFT
    /// ASOF join); the other pairs stay equalities. `None` is a plain
    /// equi-join. Stored JSON without it is a plain relationship; a view that
    /// sets it needs storage format 3, since an older reader would drop it and
    /// join on equality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asof: Option<usize>,
    /// Phase 7.2: the end column of a range relationship, `REFERENCES p
    /// (BETWEEN s AND e EXCLUSIVE)`. Such a relationship has exactly one
    /// column pair: `fk_columns` holds the value column and `ref_columns` the
    /// start column `s`, and a row matches the referenced rows whose half-open
    /// period `[s, e)` holds its value, a NULL bound being open. `None` is not
    /// a range relationship. Like `asof`, it needs storage format 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_end: Option<String>,
    /// Phase 8: the relationship was declared without a name
    /// (`o(customer_id) REFERENCES c`, as Snowflake allows), so `name` holds a
    /// generated `SYS_RELATIONSHIP_<uuid>`. `DESCRIBE` shows that name;
    /// `GET_DDL` and the YAML export leave it out, so the entry reads back
    /// unnamed. Stored JSON without it is a named relationship. It needs no
    /// new storage format: an older release reads the generated name as an
    /// ordinary one and answers the same, only writing that name in `GET_DDL`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated_name: bool,
}

impl Join {
    /// The name an unnamed relationship gets: `SYS_RELATIONSHIP_` and a
    /// lowercase, hyphenated 128-bit hex id, the shape Snowflake gives one
    /// (fixture 12). Snowflake draws a random UUID on every `CREATE`; this one is
    /// derived from the entry's position, its tables and its foreign-key
    /// columns, so the same view always names it the same, through `GET_DDL` and
    /// the YAML export too, and two entries differ by position at least. The
    /// position makes it change when an entry is inserted before it.
    #[must_use]
    pub fn generated_name_at(&self, index: usize) -> String {
        // FNV-1a over the entry, twice with different offsets, for 128 bits that
        // stay the same across builds (std's hasher makes no such promise).
        // Not the REFERENCES columns: CREATE fills an empty list from the
        // target's key and `GET_DDL` drops one that matches it, so they differ
        // between the written and the stored form. The position already tells
        // two entries apart.
        let key = format!(
            "{index}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.from_alias.to_ascii_lowercase(),
            self.fk_columns.join("\u{1e}").to_ascii_lowercase(),
            self.table.to_ascii_lowercase(),
        );
        let fnv = |offset: u64| {
            key.bytes().fold(offset, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        };
        let hi = fnv(0xcbf2_9ce4_8422_2325);
        let lo = fnv(0x6c62_272e_07bb_0142);
        let hex = format!("{hi:016x}{lo:016x}");
        format!(
            "SYS_RELATIONSHIP_{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        )
    }
}

/// Current storage-format version stamped into freshly written definitions
/// (AR-4). A `schema_version` key is injected into the stored JSON at write
/// time via the same `json_merge_patch` that records `created_on` etc.
/// (see `parse::native_sql::emit_native_create_sql`), so it is not a field
/// on [`SemanticViewDefinition`] — it never appears in YAML export and adds
/// no construction-site burden. Absent / `0` in stored JSON denotes a
/// pre-versioning ("legacy") row; the `init_catalog` upgrade pass stamps
/// completed rows up to the format each needs. Bump when the stored JSON shape changes
/// in a way the upgrade pass must normalise.
///
/// 2 (v0.18.0): variables, query-defined tables and same-table metric
/// references, which a version-1 reader misreads or cannot load.
///
/// 3 (Phase 7.1, 7.2): ASOF and range relationships (`Join::asof`,
/// `Join::range_end`), which a version-2 reader would join on equality.
///
/// 4 (Phase 8.2): a dimension written as another table's dimension
/// (`region.d_region_name`), which a version-3 reader reads as a column of
/// that table: a binder error, or that column's value where the dimension's
/// is meant. A stamp above this value is refused by
/// [`SemanticViewDefinition::from_json`], so the next such change is reported
/// instead of misread.
///
/// This is the newest format this release reads and writes, not the stamp
/// every row gets: a view is stamped with
/// [`SemanticViewDefinition::required_schema_version`], the lowest format
/// that reads it, so a view that uses nothing newer stays readable by an
/// older release after a newer one has opened the database.
pub const CURRENT_SCHEMA_VERSION: u32 = 5;

/// Top-level definition of a semantic view.
///
/// Stored as JSON in `semantic_layer._definitions`.
/// Required fields: `tables`, `dimensions`, `metrics`.
/// Optional fields: `joins` (defaults to []), `facts` (defaults to []).
/// Note: `deny_unknown_fields` is intentionally NOT set — old stored JSON with extra
/// fields (e.g., from future schema changes) must still load without error.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct SemanticViewDefinition {
    /// Table alias registry for multi-table views.
    #[serde(default)]
    pub tables: Vec<TableRef>,
    pub dimensions: Vec<Dimension>,
    pub metrics: Vec<Metric>,
    #[serde(default)]
    pub joins: Vec<Join>,
    #[serde(default)]
    pub facts: Vec<Fact>,
    /// The `VARIABLES` clause (Phase 6.5), in the order written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Variable>,
    /// Named materializations mapping pre-aggregated tables to covered dims/metrics.
    /// Old stored JSON without this field deserializes with empty Vec.
    /// Not serialized when empty to preserve backward-compatible JSON.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materializations: Vec<Materialization>,
    // AR-4 (PR-2): the parallel DDL-time type-inference vectors
    // `column_type_names` / `column_types_inferred` were removed here. They
    // were never populated for post-v0.10.0 rows (D-16/D-17 deferred type
    // inference to read-side bind), so they were dead for new definitions;
    // legacy v0.7.1-era rows that still carry the keys now fall through to
    // the same read-side bind inference as new rows. Old JSON with these
    // keys deserializes fine (serde ignores unknown fields).
    /// ISO 8601 timestamp of when this semantic view was created.
    /// Captured at define time via `DuckDB` `now()`.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_on: Option<String>,
    /// Database name from the connection context at define time.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_name: Option<String>,
    /// Schema this semantic view lives in — the qualifier written on the
    /// CREATE name, or the creating session's schema when it was unqualified.
    /// Mirrors the `schema_name` **column** of the catalog table, which is what
    /// the `(schema_name, name)` primary key scopes the view by; the two are
    /// written together and kept in lockstep.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_name: Option<String>,
    /// Schema that unqualified table references in the body resolve against —
    /// the creating session's `current_schema()`, following `DuckDB`'s rule
    /// that a view body is resolved in the creating session's context rather
    /// than in the schema the view happens to live in.
    ///
    /// Separate from [`Self::schema_name`] only because the two can now differ:
    /// `CREATE SEMANTIC VIEW analytics.sales AS TABLES (o AS orders …)` issued
    /// from `main` puts the view in `analytics` while `orders` still means
    /// `main.orders`. Before views were schema-scoped there was one schema in
    /// play and `schema_name` served both roles, so rows written then have no
    /// value here and fall back to `schema_name` — exactly their old behaviour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_schema_name: Option<String>,
    /// The `TABLES` entries and materialization tables, by unquoted name, that
    /// resolved to a temporary table in the creating session (written without a
    /// schema, or as `main.<name>`: `DuckDB` looks in `temp.main` first for
    /// both), so the expansion qualifies these with `temp.main` rather than with
    /// [`Self::database_name`] / [`Self::resolution_schema_name`]. Such a view
    /// can be queried in the session that has the table, and fails with
    /// "does not exist" in any other. Stamped at CREATE, like the fields
    /// above, and stripped from a YAML export with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temp_tables: Vec<String>,
    /// The column names of each table, keyed by its alias as stored, as the
    /// CREATE's caller saw them (`ddl::read_ffi::check_create_members`). The
    /// expansion qualifies a bare column of a member expression with the
    /// member's own table when that table has the column, which is
    /// Snowflake's scoping rule (TECH-DEBT #83). A view stored before 0.19.0
    /// has none, and its bare columns are spliced as written, as then.
    /// Stamped at CREATE, and stripped from a YAML export.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub table_columns: std::collections::BTreeMap<String, Vec<String>>,
    /// View-level comment describing the purpose of this semantic view.
    /// Old stored JSON without this field deserializes to None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// View-level Snowflake object tags (`[WITH] TAG (name = 'value', ...)`), in the order
    /// they were written. Metadata only: no tag object needs to exist.
    /// Old stored JSON without this field deserializes to empty Vec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Snowflake's `MAX_STALENESS`. Metadata only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_staleness: Option<MaxStaleness>,
    /// Snowflake's `AI_SQL_GENERATION` and `AI_QUESTION_CATEGORIZATION`.
    #[serde(default, skip_serializing_if = "CustomInstructions::is_empty")]
    pub module_custom_instructions: CustomInstructions,
    /// Snowflake's `AI_VERIFIED_QUERIES`, in the order written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_queries: Vec<VerifiedQuery>,
}

impl SemanticViewDefinition {
    /// Listed name ([`TableRef::listed_name`]) of the primary (first) table
    /// in the view: the one whose members are written unqualified.
    #[must_use]
    pub fn base_table(&self) -> String {
        self.tables
            .first()
            .map_or_else(String::new, TableRef::listed_name)
    }

    /// The names SHOW/DESCRIBE `VTabs` list the view's tables by, looked up
    /// by a member's or relationship's stored alias ([`ListedTables::get`]).
    #[must_use]
    pub fn alias_to_table_map(&self) -> ListedTables {
        ListedTables(
            self.tables
                .iter()
                .map(|t| {
                    (
                        crate::ident::normalize_ident_part(&t.alias),
                        t.listed_name(),
                    )
                })
                .collect(),
        )
    }
}

impl SemanticViewDefinition {
    /// Parse and validate a JSON string, returning a typed definition.
    ///
    /// Returns an error if the JSON is invalid or missing required fields.
    ///
    /// The `name` parameter is used only in the error message for context.
    pub fn from_json(name: &str, json: &str) -> Result<Self, String> {
        let version = Self::stored_schema_version(json);
        if version > CURRENT_SCHEMA_VERSION {
            return Err(format!(
                "semantic view '{name}' was written by a newer version of semantic_views \
                 (storage format {version}; this version reads up to {CURRENT_SCHEMA_VERSION}); \
                 upgrade the extension to read it"
            ));
        }
        let def: Self = serde_json::from_str(json)
            .map_err(|e| format!("invalid definition for semantic view '{name}': {e}"))?;
        Ok(def)
    }

    /// Read the `schema_version` recorded in a stored definition's JSON
    /// without fully deserializing it (AR-4).
    ///
    /// The version lives only in the stored JSON (injected at write time via
    /// `json_merge_patch`), not on this struct, so it is read with a minimal
    /// probe. Absent, non-integer, or unparseable JSON all map to `0` — the
    /// "legacy / pre-versioning" sentinel — so callers treat anything they
    /// cannot positively identify as current-format as legacy.
    #[must_use]
    pub fn stored_schema_version(json: &str) -> u32 {
        #[derive(Deserialize)]
        struct Probe {
            #[serde(default)]
            schema_version: u32,
        }
        serde_json::from_str::<Probe>(json).map_or(0, |p| p.schema_version)
    }

    /// The lowest storage format that reads this definition correctly, which
    /// is what CREATE stamps it with and what the load-time upgrade pass raises
    /// an older stamp to. A view that uses nothing newer than format 1 keeps
    /// format 1, so a release that reads only format 1 can still read it.
    ///
    /// Format 2 (v0.18.0) is needed by variables, a query-defined table and a
    /// metric written over a metric on its own table: a format-1 reader drops
    /// the first two and reads the third as a column, so it would answer with
    /// a wrong number or a misleading error rather than refuse.
    ///
    /// Format 3 (v0.19.0) is needed by ASOF and range relationships, a
    /// `DISTINCT RANGE` constraint, and a graph 0.18.0's CREATE refused: a
    /// table other than the first declared one referenced by two different
    /// tables. An older reader joins the first two on equality, and walks
    /// such a graph along its first-declared path without saying so.
    ///
    /// Format 5 (v0.22.0) is needed by members of two tables that share a
    /// name. An older reader keys members by name alone, so it would read
    /// whichever member was declared first for either. It is needed too by a
    /// member reading a dimension of its own table that is not just the
    /// column of its name, and by a plain fact or a metric reading another
    /// table's dimension (TECH-DEBT #116): an older reader reads the column,
    /// or refuses the view. Opening a database restamps a stored view that
    /// reads a dimension so (`catalog`), since an older reader would answer
    /// it with other numbers.
    #[must_use]
    pub fn required_schema_version(&self) -> u32 {
        // A member reading a dimension of its own table, or a plain fact or a
        // metric reading another table's: an older reader reads the column,
        // or refuses the view.
        if crate::expand::SharedNames::of(self).is_some()
            || crate::graph::has_member_dimension_references(self)
        {
            return 5;
        }
        // Phase 8.3: a window fact's reference to another table's dimension
        // is stored the same way, and an older reader would read it as a
        // column.
        // Phase 8.4: a direct many-to-many relationship, which an older
        // reader would join as many-to-one and count each row once per match.
        // Phase 8.5: an LOD expression, which an older reader would splice
        // as written.
        if crate::graph::has_foreign_dimension_references(self)
            || crate::graph::lod::has_lod(self)
            || self
                .joins
                .iter()
                .any(|j| j.cardinality == Cardinality::ManyToMany)
        {
            return 4;
        }
        if self
            .joins
            .iter()
            .any(|j| j.asof.is_some() || j.range_end.is_some())
            || self.tables.iter().any(|t| !t.distinct_ranges.is_empty())
            || self.has_a_table_referenced_by_two_tables()
        {
            return 3;
        }
        let needs_two = !self.variables.is_empty()
            || self.tables.iter().any(|t| t.definition.is_some())
            || crate::graph::has_same_table_metric_refs(self);
        if needs_two {
            2
        } else {
            1
        }
    }

    /// Whether some table other than the first declared one is referenced by
    /// two different tables (0.18.0's `check_no_diamonds`, which refused it at
    /// CREATE). One table referencing another twice (role-playing) and fan-in
    /// onto the first table are not.
    fn has_a_table_referenced_by_two_tables(&self) -> bool {
        use crate::ident::normalize_ident_part;
        let first = self.tables.first().map(|t| normalize_ident_part(&t.alias));
        let mut sources: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        for j in &self.joins {
            let target = normalize_ident_part(&j.table);
            if Some(&target) == first.as_ref() {
                continue;
            }
            let from = sources.entry(target).or_default();
            from.insert(normalize_ident_part(&j.from_alias));
            if from.len() > 1 {
                return true;
            }
        }
        false
    }

    /// True when any relationship lacks foreign-key column metadata
    /// (`fk_columns`) — a legacy (pre-Phase-24) encoding the graph/fan-trap
    /// machinery silently skips.
    ///
    /// Such a row cannot be verified for fan-trap safety (SG-7) and cannot be
    /// completed by the `init_catalog` upgrade pass, so it is treated as an
    /// un-upgradeable legacy definition that hard-errors on read.
    #[must_use]
    pub fn has_incomplete_relationships(&self) -> bool {
        self.joins.iter().any(|j| j.fk_columns.is_empty())
    }
}

fn trim_in_place(text: &mut String) {
    let trimmed = text.trim();
    if trimmed.len() != text.len() {
        *text = trimmed.to_string();
    }
}

impl SemanticViewDefinition {
    /// Maximum YAML input size (1 MiB). Sanity guard against oversized input.
    /// This is NOT a security boundary -- creating semantic views is a
    /// privileged operation guarded by warehouse auth. See trust assumption docs.
    pub const YAML_SIZE_CAP: usize = 1_048_576;

    /// Parse a YAML string into a typed semantic view definition.
    ///
    /// Returns an error if the YAML is syntactically invalid or missing
    /// required fields. The `name` parameter appears in the error message.
    pub fn from_yaml(name: &str, yaml: &str) -> Result<Self, String> {
        let mut def: Self = yaml_serde::from_str(yaml)
            .map_err(|e| format!("invalid YAML definition for semantic view '{name}': {e}"))?;
        def.normalize_loaded();
        Ok(def)
    }

    /// What reading a definition from a document (native YAML, or an Ossie
    /// import) does after deserializing it, so it reads as the DDL form
    /// would: queries and variable texts trimmed, and unnamed relationships
    /// given their generated names.
    pub fn normalize_loaded(&mut self) {
        let def = self;
        // An inline query is usually a `|` block scalar, which ends in a line
        // break. The DDL parser trims the query it reads between the
        // parentheses, so the YAML form stores it trimmed as well.
        for t in &mut def.tables {
            if let Some(query) = &mut t.definition {
                trim_in_place(query);
            }
        }
        // A relationship may be declared without a name, as in the DDL form;
        // it gets the same generated name the DDL parser would give it.
        // A body's flag is believed only when its name is exactly the one
        // this entry would be given (so a serialized definition reads back
        // unchanged); any other name is a written one and gets the name
        // checks, flag or not.
        for (index, j) in def.joins.iter_mut().enumerate() {
            let generated = j.generated_name_at(index);
            j.generated_name = match j.name.as_deref() {
                None => true,
                Some(name) => j.generated_name && name == generated,
            };
            if j.generated_name {
                j.name = Some(generated);
            }
        }
        // A variable's type and default, likewise.
        for v in &mut def.variables {
            for text in v.data_type.iter_mut().chain(v.default.iter_mut()) {
                trim_in_place(text);
            }
        }
    }

    /// Parse YAML with a size cap check.
    ///
    /// Rejects input exceeding [`YAML_SIZE_CAP`] (1 MiB) before parsing.
    /// Returns an error including the actual size and the cap.
    pub fn from_yaml_with_size_cap(name: &str, yaml: &str) -> Result<Self, String> {
        if yaml.len() > Self::YAML_SIZE_CAP {
            return Err(format!(
                "YAML definition for semantic view '{name}' exceeds size limit \
                 ({} bytes > {} byte cap)",
                yaml.len(),
                Self::YAML_SIZE_CAP,
            ));
        }
        let def = Self::from_yaml(name, yaml)?;
        // RT-5 / RT-6: YAML is the only path into a definition that bypasses
        // the clause parsers, so the identifier rules they enforce are applied
        // here instead. Without this, GET_DDL can render a definition its own
        // parser rejects — or, worse, one that re-parses to a different model.
        validate_ddl_representable(&def)
            .map_err(|e| format!("invalid YAML definition for semantic view '{name}': {e}"))?;
        Ok(def)
    }
}

/// What EVERY identifier slot must satisfy: `identifier_slot_error`, plus the
/// two things that helper deliberately does not cover.
///
/// A slot may carry a SQL comment marker and survive every identifier check —
/// the front door blanks comments BEFORE parsing, so `PRIMARY KEY (a--b)` comes
/// back truncated to end-of-line. `identifier_slot_error` has no comment
/// awareness, so that is a separate check rather than part of it.
///
/// And a slot may be EMPTY: `identifier_slot_error` returns `None` for an
/// all-whitespace value on purpose, because its DDL call sites report emptiness
/// with a clause-specific "missing name/alias" message built from context it
/// does not have. Here there is no such call site, so the check belongs here.
fn slot_common(kind: &str, what: &str, value: &str) -> Result<(), String> {
    // Load-bearing, not defensive: a relationship named `"  "` renders as
    // `      AS o(cid) REFERENCES c`, which the RELATIONSHIPS parser rejects
    // with "Relationship name is required" (PR #209 review).
    if value.trim().is_empty() {
        return Err(format!("{kind} {what} is empty"));
    }
    if let Some(e) = crate::body_parser::identifier_slot_error(value) {
        return Err(format!("{kind} {what} '{value}' is invalid: {e}"));
    }
    if crate::util::blank_sql_comments(value) != value {
        return Err(format!(
            "{kind} {what} '{value}' contains a SQL comment marker"
        ));
    }
    Ok(())
}

/// A slot the grammar fills with exactly ONE identifier: an alias, a table, a
/// member name, a column.
///
/// A dot here re-parses as a qualifier and silently yields a DIFFERENT model —
/// `source_table: "a.b"` with `name: "region"` renders `a.b.region`, which
/// comes back as alias `a`, name `b.region`, with no error anywhere.
/// `identifier_slot_error` accepts it, because a qualified identifier is a
/// perfectly good identifier; it is the SLOT that admits only one part.
fn slot_single(kind: &str, what: &str, value: &str) -> Result<(), String> {
    slot_common(kind, what, value)?;
    match crate::ident::parse_qualified_identifier(value) {
        Ok(parts) if parts.len() == 1 => Ok(()),
        Ok(_) => Err(format!(
            "{kind} {what} '{value}' must be a single identifier, not a qualified one"
        )),
        Err(e) => Err(format!("{kind} {what} '{value}' is invalid: {e}")),
    }
}

/// A slot the grammar fills with ONE identifier that may legitimately be
/// dot-qualified — a relationship name, a materialization's physical table.
///
/// Both are emitted verbatim by the renderer and both are read back as a single
/// value, so `a.b` renders as `a.b` and re-parses as `a.b`: the same model, no
/// drift. The DDL parsers for these slots agree — RELATIONSHIPS validates its
/// name with `identifier_slot_error`, which accepts a qualified identifier, and
/// a materialization's TABLE is a *physical* table, where `schema.table` is the
/// ordinary spelling. Sending these through [`slot_single`] would have made
/// YAML refuse definitions the DDL path accepts and `GET_DDL` round-trips
/// unchanged (PR #209 review, both verified against the parser).
///
/// What [`slot_common`] still refuses is what actually breaks: an empty or
/// blank slot, a multi-token run (`my table`, `a DIMENSIONS`), and a comment
/// marker.
fn slot_qualified(kind: &str, what: &str, value: &str) -> Result<(), String> {
    slot_common(kind, what, value)
}

/// A slot that legitimately accepts `alias.name` as well as a bare name — a
/// member REFERENCE, per the D-08 dotted form.
fn slot_reference(kind: &str, what: &str, value: &str) -> Result<(), String> {
    slot_common(kind, what, value)?;
    match crate::ident::parse_qualified_identifier(value) {
        Ok(parts) if parts.len() <= 2 => Ok(()),
        Ok(_) => Err(format!(
            "{kind} {what} '{value}' has too many qualifier parts"
        )),
        Err(e) => Err(format!("{kind} {what} '{value}' is invalid: {e}")),
    }
}

/// One element of a `(a, b, …)` column list.
fn slot_column(kind: &str, what: &str, value: &str) -> Result<(), String> {
    slot_single(kind, what, value)?;
    if crate::body_parser::column_roundtrips_verbatim(value) {
        Ok(())
    } else {
        Err(format!(
            "{kind} {what} '{value}' does not round-trip as one column"
        ))
    }
}

fn validate_yaml_tables(def: &SemanticViewDefinition) -> Result<(), String> {
    for t in &def.tables {
        slot_single("table", "alias", &t.alias)?;
        // The physical table name goes out through `emit_table`, which quotes
        // anything that would not re-parse verbatim — a space, a depth-0 comma
        // and a `--` run all survive that way (each probed). The one value it
        // cannot protect is the empty string: `quote_ident("")` is `""`, which
        // the TABLES parser rejects as an empty quoted identifier. So this is
        // deliberately an emptiness check and not a `slot_*` call — the wider
        // check would reject names `GET_DDL` renders correctly (PR #209 review).
        // An inline-query table (Phase 6.4) has a `definition` and no table
        // name; every other table has a name. Its query is held to what the
        // DDL form's parser checks, since GET_DDL writes it between
        // parentheses.
        match (&t.definition, t.table.is_empty()) {
            (Some(_), false) => {
                return Err(format!(
                    "table '{}' has both a table name and a definition; give one",
                    t.alias
                ));
            }
            (None, true) => {
                return Err(format!(
                    "table '{}' has an empty table name; a TABLES entry is \
                     'alias AS table_name' or 'alias AS (<query>)'",
                    t.alias
                ));
            }
            (Some(query), true) => {
                // Beyond the parser's own checks, the query must come back
                // from GET_DDL -> CREATE as the same text: the parser trims
                // it, and the front door blanks comments before parsing.
                let reason = crate::body_parser::inline_query_error(query).or_else(|| {
                    if query.trim() != query {
                        Some("it has surrounding whitespace".to_string())
                    } else if crate::util::blank_sql_comments(query) != *query {
                        Some(
                            "it holds a SQL comment, which CREATE would drop from \
                             the stored query"
                                .to_string(),
                        )
                    } else {
                        None
                    }
                });
                if let Some(reason) = reason {
                    return Err(format!(
                        "table '{}' has an invalid inline query: {reason}",
                        t.alias
                    ));
                }
            }
            (None, false) => {}
        }
        for c in &t.pk_columns {
            slot_column("table", "PRIMARY KEY column", c)?;
        }
        for uc in &t.unique_constraints {
            for c in uc {
                slot_column("table", "UNIQUE column", c)?;
            }
        }
        for r in &t.distinct_ranges {
            slot_single("table", "DISTINCT RANGE constraint name", &r.name)?;
            slot_column("table", "DISTINCT RANGE start column", &r.start)?;
            slot_column("table", "DISTINCT RANGE end column", &r.end)?;
            if let Some(reason) = crate::body_parser::distinct_range_error(&t.alias, r) {
                return Err(reason);
            }
        }
    }
    Ok(())
}

/// A variable (Phase 6.5) is held to [`crate::variables::validate`], and its
/// entry must read back from `GET_DDL` as written: the DDL parser splits an
/// entry at a depth-0 `DEFAULT`, `:=` or `COMMENT`, so a type or default that
/// holds one would come back as a different variable, and the front door
/// blanks comments before parsing.
fn validate_yaml_variables(def: &SemanticViewDefinition) -> Result<(), String> {
    crate::variables::validate(def)?;
    for v in &def.variables {
        let entry = crate::variables::render_entry(v);
        if crate::util::blank_sql_comments(&entry) != entry {
            return Err(format!(
                "variable '{}' holds a SQL comment marker, which CREATE would drop",
                v.name
            ));
        }
        let back = crate::body_parser::parse_variable_entry(&entry, 0);
        if !matches!(&back, Ok(b) if b == v) {
            return Err(format!(
                "variable '{}' does not read back from GET_DDL as written ('{entry}'); a \
                 type or default can't hold surrounding whitespace, or a DEFAULT, := or \
                 COMMENT of its own outside brackets",
                v.name
            ));
        }
    }
    Ok(())
}

fn validate_yaml_joins(def: &SemanticViewDefinition) -> Result<(), String> {
    for j in &def.joins {
        // `from_yaml` gives every unnamed relationship its generated name, so
        // only the name a definition was written with is checked here.
        let name = j.name.as_deref().unwrap_or_default();
        if !j.generated_name {
            slot_qualified("relationship", "name", name)?;
        }
        slot_single("relationship", "from_alias", &j.from_alias)?;
        slot_single("relationship", "table", &j.table)?;
        for c in &j.fk_columns {
            slot_column("relationship", "FK column", c)?;
        }
        for c in &j.ref_columns {
            slot_column("relationship", "REFERENCES column", c)?;
        }
        if let Some(end) = &j.range_end {
            slot_column("relationship", "range_end column", end)?;
            if let [start] = j.ref_columns.as_slice() {
                if let Some(reason) = crate::body_parser::range_reference_error(name, start, end) {
                    return Err(reason);
                }
            }
        }
    }
    Ok(())
}

/// Dimensions and facts must be qualified; metrics need not be.
///
/// Probed against the grammar rather than assumed: a metric with no
/// `source_table` is a DERIVED metric, and `profit AS revenue - cost` is
/// accepted unqualified. Sweeping metrics into the same rule would reject every
/// YAML-imported derived metric.
/// Every member is `name AS expr`, and the clause parsers reject an entry whose
/// expression is missing ("Missing expression after 'AS'"). A blank one renders
/// as exactly that — `e.p AS ` — so `GET_DDL` emits DDL it cannot read back.
///
/// Whitespace-only counts as blank: the parser trims before deciding, so
/// `e.p AS    ` fails the same way. Found by `fuzz_render_roundtrip`; bisecting
/// its crash cleared every other field in the definition (a NUL-bearing alias,
/// a table name full of spaces, a trailing-space member name — the renderer
/// quotes all of those and they round-trip).
///
/// Deliberately narrow: it is the *expression* that the grammar requires, not
/// the rest of a member's payload. Comments, synonyms and `output_type` were
/// probed with quotes, newlines, parens and empty values, and all round-trip,
/// so none of them is checked here.
/// What EVERY free-form SQL slot must satisfy — a member expression, a window
/// function's extra argument, a window frame clause.
///
/// Two rules, both of them about what the RENDERER can carry. Unlike an
/// identifier a free expression cannot be quote-protected on the way out: it is
/// emitted verbatim, so whatever structure it carries is structure the clause
/// parser will read.
///
/// 1. `column_roundtrips_verbatim` — balanced quotes and brackets that never
///    dip negative (an unbalanced `)` closes the enclosing clause early), each
///    closer of the same kind as its opener (the clause scan refuses `(]`), no
///    depth-0 comma (which would split one member or argument into two), and no
///    surrounding whitespace (which the parser trims, silently storing a
///    different string than the one given).
/// 2. No SQL comment marker (RT-8, code-review 2026-08-08). This is the rule
///    `slot_common` has always applied to identifier slots and that
///    `member_expr` was missing: `column_roundtrips_verbatim` has no comment
///    awareness (`crate::body_parser::scan` documents that itself), so
///    `o.a -- x` passed. The front door blanks comments BEFORE parsing, so on
///    replay everything from the `--` to end-of-line disappeared — including
///    the comma separating the member from the next one. Executed at 57e38fd:
///    two dimensions came back as ONE, the second's definition absorbed into
///    the first's expression, with no error anywhere.
///
/// Block comments are refused on the same rule rather than a narrower one.
/// `/* x */` inside a single member does not move a member boundary, but
/// blanking still replaces it with spaces, so the replayed expression is a
/// different string — drift, just quieter. `blank_sql_comments` is string- and
/// dollar-quote-aware, so a `--` inside a literal is not a comment and is not
/// refused (pinned by a control test).
fn free_expr_common(kind: &str, what: &str, expr: &str) -> Result<(), String> {
    if !crate::body_parser::column_roundtrips_verbatim(expr) {
        return Err(format!(
            "{kind} {what} the DDL grammar cannot carry ('{expr}'); an expression \
             must have balanced quotes and brackets, no top-level comma, and no \
             surrounding whitespace"
        ));
    }
    if crate::util::blank_sql_comments(expr) != expr {
        return Err(format!(
            "{kind} {what} containing a SQL comment marker ('{expr}'); comments are \
             blanked before the DDL body is parsed, so a comment inside an \
             expression silently deletes the rest of the line — including the \
             comma that ends the entry"
        ));
    }
    Ok(())
}

fn member_expr(kind: &str, name: &str, expr: &str) -> Result<(), String> {
    if expr.trim().is_empty() {
        return Err(format!(
            "{kind} '{name}' has an empty expression; a {kind} is '{name} AS <expr>'"
        ));
    }
    // An expression is free-form SQL, so unlike an identifier it CANNOT be
    // quote-protected on the way out — the renderer must emit it verbatim, and
    // whatever structure it carries is structure the clause parser will read.
    // The fuzz target's own header has always said as much ("a free-form `expr`
    // cannot be quote-protected"); what was missing was the matching
    // precondition, so an expression the grammar cannot carry looked like
    // render/parse drift instead of an unstorable definition.
    //
    // `column_roundtrips_verbatim` is exactly the rule that matters here, for
    // the same reason it matters for a column: balanced quotes and brackets
    // that never dip negative (an unbalanced `)` closes the CLAUSE early — the
    // shape the fuzzer found, `AS )   P ; rip`), no depth-0 comma (which would
    // split one member into two), and no surrounding whitespace (which the
    // parser trims, silently storing a different expression than the one given).
    free_expr_common(kind, &format!("'{name}' has an expression"), expr)?;
    // After `AS`, the keyword grammar ends the expression at the first
    // depth-0 annotation keyword (`COMMENT`, `LABELS`, `WITH SYNONYMS`, a tag
    // or Cortex Analyst clause; see `find_annotation_start`) and reads the rest as
    // the entry's annotations, so an expression holding one renders to DDL
    // that no longer plans (fuzz_create_text, CI run 40184213171). Window
    // arguments are not checked: they sit inside `OVER (…)`, below depth 0.
    if let Some(at) = crate::body_parser::find_annotation_start(expr) {
        let mut words = expr[at..]
            .split(|c: char| !c.is_ascii_alphabetic() && c != '_')
            .filter(|w| !w.is_empty());
        let word = words.next().unwrap_or_default();
        // `WITH` starts annotations only as `WITH SYNONYMS`, `WITH TAG` or
        // `WITH CORTEX`; name both words.
        let keyword = if word.eq_ignore_ascii_case("WITH") {
            format!("{word} {}", words.next().unwrap_or_default())
        } else {
            word.to_string()
        };
        return Err(format!(
            "{kind} '{name}' has an expression the DDL grammar cannot carry ('{expr}'); \
             '{keyword}' at depth 0 starts the entry's annotations. Quote it as an \
             identifier if it names a column"
        ));
    }
    Ok(())
}

/// `output_type` has NO DDL surface: no clause declares it and
/// [`crate::render_ddl`] has no emit site for it, so `GET_DDL` drops it
/// silently and the replayed view loses the `CAST(expr AS <type>)` the field
/// asks for (`expand/materialization.rs`, `expand/per_grain.rs`,
/// `expand/sql_gen.rs`, `expand/window.rs`, `expand/semi_additive.rs`) along
/// with the `data_type` every SHOW / DESCRIBE surface reports from it.
///
/// RT-7 (code-review 2026-08-08). Rejecting is the honest answer, and the
/// alternative was MEASURED rather than assumed: rendering the field as
/// `CAST(expr AS T)` inside the expression would ALSO change what referencing
/// members compute, because `expand::facts::inline_facts` and
/// `inline_derived_metrics` splice a member's RAW `expr` into its referrers and
/// never apply the cast (pinned by
/// `tests/yaml_proptest.rs::output_type_is_not_applied_when_a_member_is_inlined`).
/// So `CAST`-rendering would silently change numbers for every referrer — and
/// it would still not restore `output_type`, leaving this contract false.
///
/// Existing stored definitions are unaffected: they load through `from_json`,
/// which does not run this validator. Only new YAML ingest is refused, and the
/// message names the workaround that is exactly equivalent for the member
/// itself.
fn reject_output_type(kind: &str, name: &str, output_type: Option<&str>) -> Result<(), String> {
    if let Some(t) = output_type {
        return Err(format!(
            "{kind} '{name}' declares output_type '{t}', which no DDL clause can \
             express — GET_DDL would drop it and the restored view would lose the \
             cast. Write the cast into the expression instead \
             (expr: CAST(<expr> AS {t}))"
        ));
    }
    Ok(())
}

/// A `WindowSpec` is emitted RAW, field by field, by
/// `render_ddl::emit_window_expr`, and re-read by the OVER-clause parser. That
/// makes every one of its fields an RT-6 slot, and MODEL-1's model-changing
/// repro lived in the least identifier-like of them: a `frame_clause` of
/// `'ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) , junk AS ('` rendered DDL that
/// replayed to THREE metrics — one injected out of a frame-clause string.
///
/// Two layers, deliberately:
///
/// 1. Per-slot rules the round-trip cannot see. Comment markers survive a
///    render → parse round trip untouched (the parser does not blank comments;
///    the front door does, upstream), so they must be refused by name. The
///    identifier slots additionally get their usual emptiness / single-token
///    checks, which produce a message naming the offending value.
/// 2. The round trip itself: render the spec and re-parse it with the REAL
///    OVER-clause parser, then require the result to equal what was stored.
///    This is what makes the check complete rather than a growing list of
///    hazards — a partition dimension named `rows`, an extra argument carrying
///    a depth-0 comma and the frame-clause injection above are all caught by
///    the same comparison, and anything that genuinely round-trips is accepted.
fn validate_window_spec(metric_name: &str, ws: &WindowSpec) -> Result<(), String> {
    let kind = "metric";
    slot_qualified(
        kind,
        &format!("'{metric_name}' window function"),
        &ws.window_function,
    )?;
    slot_reference(
        kind,
        &format!("'{metric_name}' window inner metric"),
        &ws.inner_metric,
    )?;
    for arg in &ws.extra_args {
        free_expr_common(kind, &format!("'{metric_name}' has a window argument"), arg)?;
    }
    for dim in ws.excluding_dims.iter().chain(&ws.partition_dims) {
        slot_reference(
            kind,
            &format!("'{metric_name}' window PARTITION BY dimension"),
            dim,
        )?;
    }
    for ob in &ws.order_by {
        slot_reference(
            kind,
            &format!("'{metric_name}' window ORDER BY dimension"),
            &ob.expr,
        )?;
    }
    if let Some(ref frame) = ws.frame_clause {
        free_expr_common(
            kind,
            &format!("'{metric_name}' has a window frame clause"),
            frame,
        )?;
    }

    let rendered = crate::render_ddl::render_window_spec(ws);
    let replayed = crate::body_parser::reparse_window_expr(&rendered).map_err(|e| {
        format!(
            "metric '{metric_name}' has a window specification the DDL grammar \
             cannot carry: rendered as '{rendered}', which does not parse back ({})",
            e.message
        )
    })?;
    if replayed.as_ref() == Some(ws) {
        Ok(())
    } else {
        // Both specs go in the message. The rejections this fires on are
        // subtle by nature — a `frame_clause` that escapes its parentheses, a
        // partition dimension named `rows` that reads back as a frame — and
        // "reads back as something different" without saying *what* leaves the
        // author diffing two invisible values. `{:?}` on both is verbose but it
        // is the only thing that makes a whitespace or keyword-boundary case
        // diagnosable from the error alone.
        Err(format!(
            "metric '{metric_name}' has a window specification that does not \
             round-trip: it renders as '{rendered}', which reads back as a \
             DIFFERENT window specification.\n  stored:   {ws:?}\n  re-parsed: {replayed:?}"
        ))
    }
}

fn validate_yaml_members(def: &SemanticViewDefinition) -> Result<(), String> {
    for d in &def.dimensions {
        slot_single("dimension", "name", &d.name)?;
        member_expr("dimension", &d.name, &d.expr)?;
        reject_output_type("dimension", &d.name, d.output_type.as_deref())?;
        // An LOD dimension has no table prefix in the DDL, so no source_table.
        if d.source_table.is_none() && crate::graph::lod::member_lod(&d.expr).is_some() {
            continue;
        }
        let Some(src) = d.source_table.as_deref() else {
            return Err(format!(
                "dimension '{}' has no source_table; a dimension must name its table \
                 (the DDL form is 'alias.name AS expr')",
                d.name
            ));
        };
        slot_single("dimension", "source_table", src)?;
    }
    for f in &def.facts {
        slot_single("fact", "name", &f.name)?;
        member_expr("fact", &f.name, &f.expr)?;
        reject_output_type("fact", &f.name, f.output_type.as_deref())?;
        // An LOD fact has no table prefix in the DDL, so no source_table.
        if f.source_table.is_none() && crate::graph::lod::member_lod(&f.expr).is_some() {
            continue;
        }
        let Some(src) = f.source_table.as_deref() else {
            return Err(format!(
                "fact '{}' has no source_table; a fact must name its table \
                 (the DDL form is 'alias.name AS expr')",
                f.name
            ));
        };
        slot_single("fact", "source_table", src)?;
    }
    for m in &def.metrics {
        slot_single("metric", "name", &m.name)?;
        member_expr("metric", &m.name, &m.expr)?;
        // The render writes the expression after `AS`, where the metric
        // grammar refuses a depth-0 `USING` or `NON ADDITIVE BY`
        // (fuzz_create_text, CI run 40234410533: a metric over one named
        // `USING`). Quoted, the name is not the keyword.
        if let Some((_, message)) = crate::body_parser::misplaced_metric_clause(&m.expr) {
            return Err(format!(
                "metric '{}' has an expression the DDL grammar cannot carry ('{}'): {message} \
                 Quote it as an identifier if it names a member or column",
                m.name, m.expr
            ));
        }
        reject_output_type("metric", &m.name, m.output_type.as_deref())?;
        if let Some(ref ws) = m.window_spec {
            validate_window_spec(&m.name, ws)?;
        }
        if let Some(src) = m.source_table.as_deref() {
            slot_single("metric", "source_table", src)?;
        } else {
            // A metric with no source table is a DERIVED metric, and
            // `body_parser/metrics.rs` refuses three clauses on that form —
            // each with its own error. YAML could set all three anyway, and
            // `GET_DDL` then rendered e.g. `ZZZZ NON ADDITIVE BY (v) AS ZZZZ`,
            // which this project's own parser rejects. Found by
            // `fuzz_render_roundtrip`; the three are listed together because
            // they are one rule in the grammar ("only qualified metrics may
            // use these"), and fixing them one at a time would just mean three
            // more red CI runs.
            for (present, clause) in [
                (!m.using_relationships.is_empty(), "USING"),
                (!m.non_additive_by.is_empty(), "NON ADDITIVE BY"),
                (m.window_spec.is_some(), "OVER"),
            ] {
                if present {
                    return Err(format!(
                        "metric '{}' has no source_table, making it a derived metric, \
                         but carries a {clause} clause; only a qualified metric \
                         ('alias.name AS expr') may use {clause}",
                        m.name
                    ));
                }
            }
        }
        for r in &m.using_relationships {
            slot_reference("metric", "USING relationship", r)?;
        }
        for na in &m.non_additive_by {
            slot_reference("metric", "NON ADDITIVE BY dimension", &na.dimension)?;
        }
    }
    Ok(())
}

fn validate_yaml_materializations(def: &SemanticViewDefinition) -> Result<(), String> {
    for mat in &def.materializations {
        slot_single("materialization", "name", &mat.name)?;
        slot_qualified("materialization", "table", &mat.table)?;
        for d in &mat.dimensions {
            slot_reference("materialization", "dimension reference", d)?;
        }
        for m in &mat.metrics {
            slot_reference("materialization", "metric reference", m)?;
        }
        // MODEL-1: `parse_materializations_clause` requires at least one of the
        // two sub-clauses, and renders nothing for an empty list — so a
        // materialization with neither renders `MATERIALIZATIONS ( m AS TABLE t
        // )`, which its own parser refuses. Kept here rather than in
        // `cross_refs` because it is a clause-STRUCTURE rule (the parser
        // enforces it while reading one entry, not by resolving names).
        if mat.dimensions.is_empty() && mat.metrics.is_empty() {
            return Err(format!(
                "Materialization '{}': must specify at least one of DIMENSIONS or METRICS.",
                mat.name
            ));
        }
    }
    Ok(())
}

/// The tag rules of [`tag_error`], on every object that carries tags.
fn validate_yaml_tags(def: &SemanticViewDefinition) -> Result<(), String> {
    let check = |owner: String, tags: &[Tag]| match tag_error(tags) {
        Some((_, e)) => Err(format!("{owner} has an invalid tag: {e}")),
        None => Ok(()),
    };
    check("the view".to_string(), &def.tags)?;
    for t in &def.tables {
        check(format!("table '{}'", t.alias), &t.tags)?;
    }
    for d in &def.dimensions {
        check(format!("dimension '{}'", d.name), &d.tags)?;
    }
    for f in &def.facts {
        check(format!("fact '{}'", f.name), &f.tags)?;
    }
    for m in &def.metrics {
        check(format!("metric '{}'", m.name), &m.tags)?;
    }
    Ok(())
}

/// The metadata-only clauses' rules, as their DDL parsers apply them: a Cortex
/// Search Service name the grammar can write, a `MAX_STALENESS` of at least
/// [`MAX_STALENESS_MIN_SECONDS`] (an interval written as `<number> <unit>`), and
/// verified queries with identifier names, none repeated.
fn validate_yaml_metadata(def: &SemanticViewDefinition) -> Result<(), String> {
    for d in &def.dimensions {
        if let Some(ref c) = d.cortex_search_service {
            if let Some(e) = cortex_search_service_error(c) {
                return Err(format!("dimension '{}': {e}", d.name));
            }
        }
    }
    if let Some(ref staleness) = def.max_staleness {
        staleness.seconds()?;
    }
    for q in &def.verified_queries {
        if let Some(e) = verified_query_name_error(&q.name) {
            return Err(format!("verified query name '{}' is invalid: {e}", q.name));
        }
    }
    if let Some(i) = duplicate_verified_query(&def.verified_queries) {
        return Err(format!(
            "duplicate verified query '{}'",
            def.verified_queries[i].name
        ));
    }
    Ok(())
}

/// Reject a definition whose CLAUSE STRUCTURE the DDL grammar could not have
/// produced, independently of what its identifier slots contain.
///
/// `find_clause_bounds` requires TABLES, and requires at least one of
/// DIMENSIONS / METRICS. A definition with neither renders a lone TABLES clause
/// — a body its own parser refuses with "At least one of 'DIMENSIONS' or
/// 'METRICS' is required." — so `GET_DDL` emits DDL that cannot be replayed.
///
/// Found by `fuzz_render_roundtrip` within minutes of RT-5 removing that
/// target's parse-fail escape, which is the point: the escape had been
/// classifying exactly this finding as uninteresting input.
fn validate_yaml_structure(def: &SemanticViewDefinition) -> Result<(), String> {
    // TECH-DEBT #94 (Snowflake parity): a view needs at least one table, as
    // `TABLES ()` is refused in the DDL. This also refuses the legacy stored
    // format (an empty `tables`), which `render_create_ddl` declines to render.
    if def.tables.is_empty() {
        return Err(
            "definition has no tables; a semantic view needs at least one table".to_string(),
        );
    }
    if def.dimensions.is_empty() && def.metrics.is_empty() {
        return Err(
            "definition has neither dimensions nor metrics; at least one of the two is \
             required (the DDL grammar requires a DIMENSIONS or a METRICS clause)"
                .to_string(),
        );
    }
    Ok(())
}

/// Reject a definition the DDL grammar could not have produced — in its
/// identifier slots or in its clause structure (RT-5 / RT-6, code-review
/// 2026-08-06).
///
/// This is the reachability rule for a stored definition: the DDL path enforces
/// it through the clause grammar, and YAML — the one surface that reaches
/// `SemanticViewDefinition` without going through the clause parsers — enforces
/// it by calling this. `fuzz_render_roundtrip` uses it as its PRECONDITION, so
/// that a parse failure after it is a genuine render-contract break rather than
/// something to shrug at.
///
/// YAML is the one surface that reaches `SemanticViewDefinition` without going
/// through the clause parsers, so it was the one surface with no
/// identifier-syntax validation at all. `GET_DDL` then rendered those slots
/// verbatim, and the results ranged from bad to silent:
///
/// - a join with no `name` rendered `     AS o(customer_id) REFERENCES c`, DDL
///   this project's own parser rejects;
/// - a dimension with no `source_table` rendered `region AS c.region`, likewise
///   rejected;
/// - `source_table: "a.b"` rendered `a.b.region AS …`, which re-parses cleanly
///   as source table `a` and name `b.region` — a DIFFERENT model, no error;
/// - `pk_columns: ["a--b"]` rendered `PRIMARY KEY (a--b)`, which the front
///   door's comment-blanking pre-pass truncates to end-of-line.
pub fn validate_ddl_representable(def: &SemanticViewDefinition) -> Result<(), String> {
    validate_yaml_structure(def)?;
    validate_yaml_tables(def)?;
    validate_yaml_joins(def)?;
    validate_yaml_members(def)?;
    validate_yaml_materializations(def)?;
    validate_yaml_tags(def)?;
    validate_yaml_metadata(def)?;
    validate_yaml_variables(def)?;
    // MODEL-1 (code-review 2026-08-08): the semantic cross-reference checks —
    // NON ADDITIVE BY, a window metric's dimensions and inner metric,
    // materialization names and references — lived only in
    // `parse_keyword_body`, so YAML skipped every one of them. They are the
    // same function now, so a definition that imports is one whose GET_DDL its
    // own parser accepts.
    crate::body_parser::cross_refs::validate_cross_references(
        &def.dimensions,
        &def.metrics,
        &def.materializations,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // RT-5 / RT-6 (code-review 2026-08-06): YAML import performed NO
    // identifier-syntax validation, while the DDL path validates every slot.
    // So YAML could produce definitions the DDL grammar cannot express — and
    // `GET_DDL` then rendered them back as DDL its own parser rejects, or,
    // worse, as DDL that re-parses to a DIFFERENT model.
    //
    // Verified against the renderer before the fix:
    //   - a join with no `name`      -> `     AS o(customer_id) REFERENCES c`
    //   - a dimension with no `source_table` -> `region AS c.region`
    //   - `source_table: "a.b"`      -> `a.b.region AS c.region`, which
    //     re-parses as source_table `a`, name `b.region` — silently a
    //     different model, no error anywhere.
    //
    // The grammar's actual requirements, probed rather than assumed:
    // dimensions and facts REQUIRE a source table; metrics do NOT (a derived
    // metric is legitimately unqualified); relationships REQUIRE a name.

    fn yaml_err(yaml: &str) -> String {
        SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect_err("YAML the DDL grammar could not express must be rejected")
    }

    const VALID_TABLES: &str = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n";

    /// A YAML body cannot mark its own name as generated to skip the name
    /// checks: the flag is set only on a relationship with no name (PR #358
    /// review).
    #[test]
    fn yaml_generated_name_flag_is_not_taken_from_the_body() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - name: \"a b; x\"\n    generated_name: true\n    from_alias: o\n    \
             table: c\n    fk_columns: [customer_id]\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("relationship"), "{e}");
    }

    #[test]
    fn yaml_join_without_a_name_gets_the_generated_name() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - from_alias: o\n    table: c\n    fk_columns: [customer_id]\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let def = SemanticViewDefinition::from_yaml_with_size_cap("v", yaml).expect("accepted");
        let j = &def.joins[0];
        assert!(j.generated_name);
        assert_eq!(j.name.as_deref(), Some(j.generated_name_at(0).as_str()));
        // The export leaves the name out again, so it round-trips unchanged.
        let out = crate::render_yaml::render_yaml_export(&def).expect("export");
        assert!(!out.contains("SYS_RELATIONSHIP"), "{out}");
        assert!(!out.contains("generated_name"), "{out}");
        let back = SemanticViewDefinition::from_yaml_with_size_cap("v", &out).expect("re-import");
        assert_eq!(back.joins, def.joins);
    }

    /// An LOD fact or dimension has no `source_table` (its DDL form has no
    /// table prefix), and the YAML import takes it and round-trips it (review
    /// of #368: the import refused every one). A plain member still needs one.
    #[test]
    fn yaml_lod_members_have_no_source_table() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - name: oc\n    from_alias: o\n    table: c\n    fk_columns: [customer_id]\n\
             facts:\n  - name: opc\n    expr: COUNT(o.id) FIXED DIMENSIONS (c.region)\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n  \
             - name: obr\n    expr: COUNT(o.id) FIXED DIMENSIONS (c.region)\n\
             metrics:\n  - name: avg_opc\n    expr: AVG(opc)\n";
        let def = SemanticViewDefinition::from_yaml_with_size_cap("v", yaml).expect("accepted");
        assert_eq!(def.facts[0].source_table, None);
        let out = crate::render_yaml::render_yaml_export(&def).expect("export");
        let back = SemanticViewDefinition::from_yaml_with_size_cap("v", &out).expect("re-import");
        assert_eq!(back.facts, def.facts);
        assert_eq!(back.dimensions, def.dimensions);
        let plain = yaml.replace(
            "expr: COUNT(o.id) FIXED DIMENSIONS (c.region)\n\ndimensions",
            "expr: o.id\ndimensions",
        );
        let plain = plain.replacen(
            "expr: COUNT(o.id) FIXED DIMENSIONS (c.region)\n",
            "expr: o.id\n",
            1,
        );
        let e = yaml_err(&plain);
        assert!(e.contains("fact 'opc' has no source_table"), "{e}");
    }

    /// A parsed definition serialized with serde (as `fuzz_yaml_parse` does)
    /// and parsed again is unchanged: a generated name written back with its
    /// flag is still recognised as generated (fuzz crash on PR #358).
    #[test]
    fn yaml_serde_round_trip_keeps_a_generated_name() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - from_alias: o\n    table: c\n    fk_columns: [customer_id]\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let def = SemanticViewDefinition::from_yaml("v", yaml).expect("accepted");
        let out = yaml_serde::to_string(&def).expect("serialize");
        let back = SemanticViewDefinition::from_yaml("v", &out).expect("re-parse");
        assert_eq!(back, def);
    }

    /// A body flag on a name that is not this entry's generated name is
    /// ignored: the name is kept as a written one (and gets the name checks).
    #[test]
    fn yaml_generated_flag_on_another_entrys_generated_name_is_ignored() {
        let mut j = Join {
            table: "c".into(),
            from_alias: "o".into(),
            fk_columns: vec!["customer_id".into()],
            ..Join::default()
        };
        let other = j.generated_name_at(1);
        j.name = Some(other.clone());
        let yaml = format!(
            "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - name: \"{other}\"\n    generated_name: true\n    from_alias: o\n    \
             table: c\n    fk_columns: [customer_id]\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let def = SemanticViewDefinition::from_yaml("v", &yaml).expect("accepted");
        assert!(!def.joins[0].generated_name);
        assert_eq!(def.joins[0].name.as_deref(), Some(other.as_str()));
    }

    #[test]
    fn yaml_dimension_without_a_source_table_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: region\n    expr: o.region\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("dimension"), "{e}");
        assert!(
            e.contains("source_table") || e.contains("source table"),
            "{e}"
        );
    }

    #[test]
    fn yaml_fact_without_a_source_table_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}facts:\n  - name: net\n    expr: o.a * 2\n\
             dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("fact"), "{e}");
    }

    #[test]
    fn yaml_dotted_source_table_is_rejected() {
        // The silent one: `a.b` + `region` renders `a.b.region`, which
        // re-parses as alias `a`, name `b.region`.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: region\n    expr: o.region\n    source_table: a.b\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("a.b"),
            "the error must quote the offending slot: {e}"
        );
    }

    #[test]
    fn yaml_member_name_with_a_space_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: my dim\n    expr: o.region\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("my dim"), "{e}");
    }

    #[test]
    fn yaml_pk_column_containing_a_comment_marker_is_rejected() {
        // `a--b` passes the render-side column predicate (QuoteState has no
        // comment awareness) and renders `PRIMARY KEY (a--b)`, which the front
        // door's comment-blanking pre-pass then truncates to end-of-line.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [a--b]\n\
                    dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("a--b"), "{e}");
    }

    // --- Phase 7.2 review (PR #338): YAML range fields ---
    //
    // `range_end` and a table's `distinct_ranges` reach GET_DDL like the key
    // columns do, so they are held to the same rule: a definition that imports
    // is one whose GET_DDL the DDL parser reads back.

    /// A range view in YAML, with the constraint's `name`, `start` and `end`
    /// and the relationship's `range_end` as given (the start is `start`).
    fn range_yaml(name: &str, start: &str, end: &str, range_end: &str) -> String {
        format!(
            "tables:\n  - alias: e\n    table: events\n    pk_columns: [id]\n  \
             - alias: p\n    table: periods\n    pk_columns: [pid]\n    \
             distinct_ranges:\n      - {{name: '{name}', start: '{start}', end: '{end}'}}\n\
             joins:\n  - name: ep\n    from_alias: e\n    table: p\n    fk_columns: [ts]\n    \
             ref_columns: ['{start}']\n    range_end: '{range_end}'\n\
             dimensions:\n  - name: label\n    expr: p.label\n    source_table: p\n\
             metrics:\n  - name: total\n    expr: sum(e.v)\n    source_table: e\n"
        )
    }

    #[test]
    fn yaml_range_relationship_imports() {
        let def = SemanticViewDefinition::from_yaml_with_size_cap(
            "v",
            &range_yaml("period_range", "start_ts", "end_ts", "end_ts"),
        );
        assert!(def.is_ok(), "{def:?}");
    }

    #[test]
    fn yaml_range_with_one_column_for_both_bounds_is_rejected() {
        let e = yaml_err(&range_yaml("period_range", "s", "s", "s"));
        assert!(e.contains("both its start and its end"), "{e}");
    }

    #[test]
    fn yaml_range_end_that_is_a_keyword_is_rejected() {
        let e = yaml_err(&range_yaml(
            "period_range",
            "start_ts",
            "exclusive",
            "exclusive",
        ));
        assert!(e.contains("does not read back"), "{e}");
    }

    #[test]
    fn yaml_range_end_with_a_space_is_rejected() {
        let e = yaml_err(&range_yaml("period_range", "start_ts", "end_ts", "end ts"));
        assert!(e.contains("range_end column 'end ts'"), "{e}");
    }

    #[test]
    fn yaml_distinct_range_bound_with_a_space_is_rejected() {
        let e = yaml_err(&range_yaml("period_range", "start ts", "end_ts", "end_ts"));
        assert!(e.contains("DISTINCT RANGE start column 'start ts'"), "{e}");
    }

    #[test]
    fn yaml_distinct_range_with_an_empty_name_is_rejected() {
        let e = yaml_err(&range_yaml("", "start_ts", "end_ts", "end_ts"));
        assert!(e.contains("constraint name"), "{e}");
    }

    /// `unique` is not a keyword where GET_DDL writes it, so it imports, and
    /// the DDL it renders reads back (PR #338 review).
    #[test]
    fn yaml_distinct_range_named_unique_round_trips() {
        let def = SemanticViewDefinition::from_yaml_with_size_cap(
            "v",
            &range_yaml("unique", "start_ts", "end_ts", "end_ts"),
        )
        .unwrap();
        let ddl = crate::render_ddl::render_create_ddl("v", &def).unwrap();
        let body = &ddl[ddl.find("TABLES").unwrap()..];
        let back = crate::body_parser::parse_keyword_body(body, 0).unwrap();
        assert_eq!(
            back.tables[1].distinct_ranges,
            def.tables[1].distinct_ranges
        );
    }

    #[test]
    fn yaml_distinct_range_named_distinct_is_rejected() {
        let e = yaml_err(&range_yaml("distinct", "start_ts", "end_ts", "end_ts"));
        assert!(e.contains("does not read back"), "{e}");
    }

    // --- PR #209 review + fuzz_render_roundtrip, 2026-08-07 ---
    //
    // Removing the fuzz oracle's parse-fail escape immediately paid: the target
    // shrank to a definition with TABLES and nothing else, which
    // `validate_ddl_representable` waved through and `GET_DDL` then rendered as
    // a body its own parser rejects. Three more shapes came out of probing the
    // same boundary by hand, two of them in the opposite direction — slots this
    // validator refused that the DDL grammar accepts and that round-trip
    // unchanged.

    /// TECH-DEBT #94 (Snowflake parity): a view needs at least one table,
    /// so an empty `tables` is rejected at CREATE like `TABLES ()`, even with
    /// members (corpus row S-358).
    #[test]
    fn yaml_with_no_tables_is_rejected() {
        let e = yaml_err("base_table: t\ntables: []\ndimensions: []\nmetrics: []\n");
        assert!(e.contains("at least one table"), "got: {e}");
    }

    #[test]
    fn yaml_with_no_tables_is_rejected_even_with_members() {
        let e = yaml_err(
            "base_table: t\ntables: []\n\
             dimensions:\n  - name: region\n    expr: t.region\n    source_table: t\nmetrics: []\n",
        );
        assert!(e.contains("at least one table"), "got: {e}");
    }

    #[test]
    fn yaml_with_neither_dimensions_nor_metrics_is_rejected() {
        // `clause_bounds.rs`: TABLES is required and so is at least one of
        // DIMENSIONS / METRICS. Rendered, this definition is a lone TABLES
        // clause -- "At least one of 'DIMENSIONS' or 'METRICS' is required."
        let yaml = format!("{VALID_TABLES}dimensions: []\nmetrics: []\n");
        let e = yaml_err(&yaml);
        assert!(
            e.contains("dimension") && e.contains("metric"),
            "the error must name the required clauses: {e}"
        );
    }

    #[test]
    fn the_shape_ci_fuzzing_found_is_covered_by_the_oracles_precondition() {
        // `fuzz_render_roundtrip` skips only what `validate_ddl_representable`
        // rejects, so the target stays red until this definition is one of
        // them. Reconstructed field-for-field from the crash artifact
        // (`fuzz/seeds/fuzz_render_roundtrip/regression_tables_only_no_members.txt`,
        // byte-identical to the one CI uploaded): TABLES and nothing else.
        //
        // Asserted on a directly-constructed definition rather than through
        // YAML because that is how the fuzz target builds one — the YAML route
        // is covered separately by
        // `yaml_with_neither_dimensions_nor_metrics_is_rejected`.
        let def = SemanticViewDefinition {
            tables: vec![TableRef {
                alias: "emantic".to_string(),
                table: " view".to_string(),
                comment: Some("nder roundtrip seed: ".to_string()),
                synonyms: vec!["e".to_string(), String::new(), String::new()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = validate_ddl_representable(&def)
            .expect_err("the definition CI's fuzzer found must not pass the precondition");
        assert!(
            e.contains("dimension") && e.contains("metric"),
            "it fails for the reason the parser fails on it -- a missing \
             DIMENSIONS/METRICS clause, not its table name: {e}"
        );
    }

    // Round two of the same fuzz oracle (2026-08-07). The shrunk definition
    // rendered `e.p  AS ` -- a metric with an EMPTY expression. Bisecting the
    // crash field-by-field cleared every other suspect in it: a NUL-bearing
    // alias, a table name full of spaces, and a trailing-space member name all
    // round-trip (the renderer quotes them). Only the blank expression breaks,
    // and it breaks identically for all three member kinds, so all three are
    // pinned here rather than just the one the fuzzer happened to reach.
    //
    // Every other payload field that reaches the renderer was probed in the
    // same batch and is fine: comments containing quotes / newlines / nothing,
    // synonyms containing quotes / parens / nothing, and `output_type` empty,
    // spacey or malformed.

    #[test]
    fn yaml_derived_metric_carrying_a_qualified_only_clause_is_rejected() {
        // `body_parser/metrics.rs` refuses USING / NON ADDITIVE BY / OVER on an
        // unqualified metric. All three are checked here because they are one
        // rule in the grammar; the fuzzer only ever reached NON ADDITIVE BY.
        for (field, clause) in [
            ("using_relationships: [r]", "USING"),
            ("non_additive_by:\n      - dimension: d", "NON ADDITIVE BY"),
        ] {
            let yaml = format!(
                "{VALID_TABLES}dimensions: []\n\
                 metrics:\n  - name: derived\n    expr: base * 2\n    {field}\n"
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("derived") && e.contains(clause),
                "the error must name the metric and the offending clause ({clause}): {e}"
            );
        }
    }

    #[test]
    fn yaml_member_expression_the_grammar_cannot_carry_is_rejected() {
        // An expression is free-form SQL and CANNOT be quote-protected on the
        // way out, so the precondition has to refuse the shapes that would
        // re-parse as something else. The unbalanced `)` is the one the fuzzer
        // found: it closes the DIMENSIONS clause early.
        for expr in [
            "')'",        // fine -- inside a string literal (control, below)
            ")  P ; rip", // unbalanced close paren: ends the clause
            "a, b",       // depth-0 comma: splits one member into two
            "sum(o.a) ",  // trailing space: the parser trims, storing a different expr
            "sum((o.a)",  // unbalanced open paren: swallows the rest of the clause
        ]
        .iter()
        .skip(1)
        {
            let yaml = format!(
                "{VALID_TABLES}dimensions: []\n\
                 metrics:\n  - name: total\n    expr: '{}'\n    source_table: o\n",
                expr.replace('\'', "''")
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("total"),
                "the error must name the offending metric (expr {expr:?}): {e}"
            );
        }
    }

    #[test]
    fn yaml_expression_with_punctuation_inside_a_literal_still_imports() {
        // Control: parens and commas inside a string literal are inert, and a
        // nested call is ordinary. Neither may be swept up by the rule above.
        let yaml = format!(
            "{VALID_TABLES}dimensions: []\n\
             metrics:\n  - name: total\n    expr: \"coalesce(sum(o.amount), 0) || ')'\"\n    source_table: o\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
            .expect("balanced nesting and quoted punctuation are ordinary SQL");
    }

    #[test]
    fn yaml_metric_with_an_empty_expression_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions: []\n\
             metrics:\n  - name: total\n    expr: ''\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("metric") && e.contains("total"), "{e}");
    }

    #[test]
    fn yaml_dimension_with_an_empty_expression_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: region\n    expr: ''\n    source_table: o\n\
             metrics: []\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("dimension") && e.contains("region"), "{e}");
    }

    #[test]
    fn yaml_fact_with_a_blank_expression_is_rejected() {
        // Whitespace-only, not empty: the parser trims before deciding, so
        // `f AS    ` is the same "Missing expression after 'AS'" as `f AS `.
        let yaml = format!(
            "{VALID_TABLES}facts:\n  - name: net\n    expr: '   '\n    source_table: o\n\
             dimensions: []\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("fact") && e.contains("net"), "{e}");
    }

    #[test]
    fn yaml_member_payloads_that_do_round_trip_still_import() {
        // Control for the three above: the renderer handles quotes, newlines
        // and parens in comments and synonyms, so neither may be swept up by an
        // over-broad "payload must be tame" rule.
        //
        // `output_type: 'DECIMAL(10, 2)'` used to be asserted here too, under a
        // comment claiming types "round-trip". They never did — RT-7
        // (code-review 2026-08-08) found that `render_ddl` has no emit site for
        // the field at all, so `GET_DDL` DROPS it and the replayed view loses
        // its casts. The probe behind the old assertion had checked that the
        // value survives YAML import, not that it survives the round trip, so a
        // passing test read as coverage of something it never touched. The
        // field is now refused at import (`reject_output_type`); the three
        // `yaml_output_type_on_a_*_is_rejected` tests own that behaviour.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
                    \x20   comment: \"it's a metric\"\n\
                    \x20   synonyms: [\"a)\", \"it's\"]\n";
        SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("comments and synonyms with punctuation all round-trip");
    }

    #[test]
    fn yaml_empty_physical_table_name_is_rejected() {
        // The one table-name value `emit_table` cannot protect: everything
        // else that would not re-parse verbatim gets quoted (a space, a comma,
        // even `--`), but `quote_ident("")` is `""`, which the TABLES parser
        // rejects as an empty quoted identifier.
        let yaml = "tables:\n  - alias: o\n    table: ''\ndimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("table"), "{e}");
    }

    // Phase 6.4: an inline-query table in YAML is `definition:` in place of
    // `table:`.
    #[test]
    fn yaml_inline_query_table_imports_and_exports() {
        let yaml = "tables:\n  - alias: o\n    definition: SELECT * FROM orders WHERE amount > 0\n\
                    \x20   pk_columns: [id]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let def = SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("an inline-query table imports");
        assert_eq!(def.tables[0].table, "");
        assert_eq!(
            def.tables[0].definition.as_deref(),
            Some("SELECT * FROM orders WHERE amount > 0")
        );
        let json = serde_json::to_string(&def.tables[0]).unwrap();
        assert!(
            !json.contains("\"table\""),
            "no empty table name is stored: {json}"
        );
        let exported = crate::render_yaml::render_yaml_export(&def).unwrap();
        let back = SemanticViewDefinition::from_yaml_with_size_cap("v", &exported).unwrap();
        assert_eq!(back.tables, def.tables);
    }

    #[test]
    fn yaml_inline_query_table_with_a_table_name_too_is_rejected() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    definition: SELECT 1 AS id\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: count(*)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("both a table name and a definition"), "{e}");
    }

    #[test]
    fn yaml_inline_query_that_is_not_one_query_is_rejected() {
        // Nothing balanced the YAML form's parentheses, so a query that would
        // close the subquery early and open another is refused.
        for (query, reason) in [
            ("'SELECT 1 AS id) AS x, (SELECT 2'", "do not nest"),
            ("'SELECT 1 AS id /* open'", "never closed"),
            ("'SELECT $1 AS id'", "parameter $1"),
            ("'  '", "empty"),
        ] {
            let yaml = format!(
                "tables:\n  - alias: o\n    definition: {query}\n\
                 dimensions: []\n\
                 metrics:\n  - name: total\n    expr: count(*)\n    source_table: o\n"
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("invalid inline query") && e.contains(reason),
                "{query}: {e}"
            );
        }
    }

    #[test]
    fn yaml_inline_query_block_scalar_is_stored_trimmed() {
        // A `|` block scalar ends in a line break. The DDL parser trims the
        // query it reads between the parentheses, so the YAML form stores it
        // trimmed too, or GET_DDL -> CREATE would store a different text.
        let yaml = "tables:\n  - alias: o\n    definition: |\n      SELECT 1 AS id\n      \
                    WHERE true\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: count(*)\n    source_table: o\n";
        let def = SemanticViewDefinition::from_yaml_with_size_cap("v", yaml).unwrap();
        assert_eq!(
            def.tables[0].definition.as_deref(),
            Some("SELECT 1 AS id\nWHERE true")
        );
    }

    #[test]
    fn yaml_inline_query_with_a_comment_is_rejected() {
        // The DDL front door blanks comments before the query is parsed, so a
        // comment kept by YAML would not survive GET_DDL -> CREATE.
        let accepted: Vec<&str> = ["'SELECT 1 AS id -- note'", "'SELECT /* note */ 1 AS id'"]
            .into_iter()
            .filter(|query| {
                let yaml = format!(
                    "tables:\n  - alias: o\n    definition: {query}\n\
                     dimensions: []\n\
                     metrics:\n  - name: total\n    expr: count(*)\n    source_table: o\n"
                );
                !SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
                    .is_err_and(|e| e.contains("invalid inline query") && e.contains("comment"))
            })
            .collect();
        assert!(accepted.is_empty(), "not refused: {accepted:?}");
    }

    #[test]
    fn inline_query_with_surrounding_whitespace_is_not_representable() {
        // A definition built in code skips the YAML load's trim; the DDL
        // parser would trim it on the way back in.
        let mut def = SemanticViewDefinition::from_yaml_with_size_cap(
            "v",
            "tables:\n  - alias: o\n    definition: SELECT 1 AS id\n\
             dimensions: []\n\
             metrics:\n  - name: total\n    expr: count(*)\n    source_table: o\n",
        )
        .unwrap();
        def.tables[0].definition = Some("SELECT 1 AS id\n".to_string());
        let e = validate_ddl_representable(&def).unwrap_err();
        assert!(e.contains("surrounding whitespace"), "{e}");
    }

    #[test]
    fn yaml_blank_relationship_name_is_rejected() {
        // `identifier_slot_error` returns `None` for an all-whitespace slot --
        // its DDL call sites report emptiness themselves, from context this
        // validator does not have. Rendered, a blank name yields
        // `      AS o(cid) REFERENCES c`.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
                    - alias: c\n    table: customers\n    pk_columns: [id]\n\
                    joins:\n  - name: '  '\n    from_alias: o\n    table: c\n    fk_columns: [cid]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("relationship"), "{e}");
    }

    #[test]
    fn yaml_dotted_relationship_name_still_imports() {
        // The RELATIONSHIPS parser validates the name with
        // `identifier_slot_error`, which accepts a qualified identifier, and
        // the renderer emits it verbatim -- `a.b` re-parses to `a.b`. Refusing
        // it here would reject YAML the DDL path accepts.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
                    - alias: c\n    table: customers\n    pk_columns: [id]\n\
                    joins:\n  - name: a.b\n    from_alias: o\n    table: c\n    fk_columns: [cid]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("a dot-qualified relationship name is what the DDL parser accepts");
    }

    #[test]
    fn yaml_qualified_materialization_table_still_imports() {
        // A materialization's TABLE is a PHYSICAL table, so `schema.table` is
        // the ordinary spelling, not a hostile one -- and it round-trips.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
                    materializations:\n  - name: m\n    table: sch.mt\n    metrics: [total]\n";
        SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("a schema-qualified materialization table is a legal physical table name");
    }

    #[test]
    fn yaml_multi_token_materialization_table_is_still_rejected() {
        // Control for the two relaxations above: `mat.table` is emitted RAW,
        // so a multi-token value really does break -- `TABLE my table,` comes
        // back as "duplicate TABLE sub-clause".
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
                    materializations:\n  - name: m\n    table: my table\n    metrics: [total]\n";
        let e = yaml_err(yaml);
        assert!(e.contains("my table"), "{e}");
    }

    #[test]
    fn yaml_multi_token_relationship_name_is_still_rejected() {
        // Control: relaxing to "may be qualified" must not relax to "anything".
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
                    - alias: c\n    table: customers\n    pk_columns: [id]\n\
                    joins:\n  - name: x y\n    from_alias: o\n    table: c\n    fk_columns: [cid]\n\
                    dimensions: []\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        let e = yaml_err(yaml);
        assert!(e.contains("x y"), "{e}");
    }

    /// Controls: the legitimate shapes must still import. Without these,
    /// "validate YAML" could degenerate into "reject YAML".
    #[test]
    fn yaml_valid_definition_still_imports() {
        let yaml = format!(
            "tables:\n  - alias: o\n    table: orders\n    pk_columns: [id]\n  \
             - alias: c\n    table: customers\n    pk_columns: [id]\n\
             joins:\n  - name: o_to_c\n    from_alias: o\n    table: c\n    fk_columns: [customer_id]\n\
             facts:\n  - name: net\n    expr: o.a * 2\n    source_table: o\n\
             dimensions:\n  - name: region\n    expr: c.region\n    source_table: c\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
            .expect("a well-formed YAML definition must import");
    }

    /// Tags use Snowflake's YAML shape: `name` is a map of `database` /
    /// `schema` / `tag`, the qualifiers optional.
    #[test]
    fn yaml_tags_import_in_snowflakes_shape_on_every_object() {
        let yaml = "tables:\n  - alias: o\n    table: orders\n    tags:\n      \
                    - name: {schema: gov, tag: pii}\n        value: none\n\
                    dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n    tags:\n      \
                    - name: {tag: S_LAYER_KIND}\n        value: dimension\n\
                    facts:\n  - name: f\n    expr: o.f\n    source_table: o\n    tags:\n      \
                    - name: {database: db, schema: gov, tag: x}\n        value: ''\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n    tags:\n      \
                    - name: {tag: s_layer_kind}\n        value: metric\n\
                    tags:\n  - name: {tag: s_layer_kind}\n    value: view\n";
        let def = SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("tagged YAML must import");
        assert_eq!(def.tags[0].value, "view");
        assert_eq!(def.tables[0].tags[0].name.render(), "gov.pii");
        assert_eq!(def.dimensions[0].tags[0].name.render(), "S_LAYER_KIND");
        assert_eq!(def.facts[0].tags[0].name.render(), "db.gov.x");
        assert_eq!(def.metrics[0].tags[0].value, "metric");
        // And it serializes back to the same shape, absent qualifiers omitted.
        let out = crate::render_yaml::render_yaml_export(&def).unwrap();
        assert!(out.contains("tag: S_LAYER_KIND"), "{out}");
        assert!(!out.contains("database: null"), "{out}");
        assert_eq!(SemanticViewDefinition::from_yaml("v", &out).unwrap(), def);
    }

    #[test]
    fn yaml_tags_the_ddl_cannot_write_are_rejected() {
        let long = "v".repeat(TAG_VALUE_MAX_CHARS + 1);
        for (tags, needle) in [
            ("[{name: {tag: ''}, value: x}]", "name part is empty"),
            ("[{name: {database: db, tag: t}, value: x}]", "no schema"),
            (
                &*format!("[{{name: {{tag: t}}, value: {long}}}]"),
                "257 characters",
            ),
            (
                "[{name: {tag: t}, value: a}, {name: {tag: T}, value: b}]",
                "duplicate tag 'T'",
            ),
        ] {
            let yaml = format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n    \
                 tags: {tags}\nmetrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("dimension 'd' has an invalid tag") && e.contains(needle),
                "{tags}: {e}"
            );
        }
    }

    #[test]
    fn a_yaml_expression_holding_a_tag_clause_names_the_clause_it_found() {
        for (expr, keyword) in [
            ("o.d WITH TAG (a = '1')", "'WITH TAG'"),
            ("o.d TAG (a = '1')", "'TAG'"),
            ("o.d WITH SYNONYMS = ('x')", "'WITH SYNONYMS'"),
            ("o.d SAMPLE_VALUES ('x')", "'SAMPLE_VALUES'"),
            ("o.d IS_ENUM", "'IS_ENUM'"),
            ("o.d WITH CORTEX SEARCH SERVICE s", "'WITH CORTEX'"),
        ] {
            let yaml = format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: \"{expr}\"\n    source_table: o\n\
                 metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("cannot carry") && e.contains(&format!("{keyword} at depth 0")),
                "{expr}: {e}"
            );
        }
    }

    #[test]
    fn tag_names_differing_beyond_ascii_case_are_not_duplicates() {
        // Tag names fold ASCII case only, as identifiers do (`ident_matches`).
        let tag = |name: &str| Tag {
            name: TagName {
                database: None,
                schema: None,
                tag: name.to_string(),
            },
            value: "v".to_string(),
        };
        assert_eq!(tag_error(&[tag("É"), tag("é")]), None);
        assert_eq!(tag_error(&[tag("k"), tag("\u{212A}")]), None);
        assert!(tag_error(&[tag("Ab"), tag("aB")]).is_some());
    }

    #[test]
    fn stored_json_without_tags_still_loads_and_untagged_json_has_no_tags_key() {
        let json = r#"{"tables":[{"alias":"o","table":"orders"}],
            "dimensions":[{"name":"d","expr":"o.d","source_table":"o"}],"metrics":[]}"#;
        let def = SemanticViewDefinition::from_json("v", json).unwrap();
        assert!(def.tags.is_empty() && def.dimensions[0].tags.is_empty());
        assert!(!serde_json::to_string(&def).unwrap().contains("tags"));
    }

    #[test]
    fn stored_json_without_metadata_clauses_still_loads_and_writes_none_of_their_keys() {
        let json = r#"{"tables":[{"alias":"o","table":"orders"}],
            "dimensions":[{"name":"d","expr":"o.d","source_table":"o"}],
            "facts":[{"name":"f","expr":"o.f","source_table":"o"}],"metrics":[]}"#;
        let def = SemanticViewDefinition::from_json("v", json).unwrap();
        assert!(def.max_staleness.is_none() && def.module_custom_instructions.is_empty());
        assert!(def.verified_queries.is_empty());
        let d = &def.dimensions[0];
        assert!(d.sample_values.is_empty() && !d.is_enum && d.cortex_search_service.is_none());
        assert!(def.facts[0].sample_values.is_empty());
        let out = serde_json::to_string(&def).unwrap();
        for key in [
            "max_staleness",
            "module_custom_instructions",
            "verified_queries",
            "sample_values",
            "is_enum",
            "cortex_search_service",
        ] {
            assert!(!out.contains(key), "{key} in {out}");
        }
    }

    #[test]
    fn max_staleness_takes_whole_seconds_or_an_interval_of_at_least_120_seconds() {
        let secs = |m: MaxStaleness| m.seconds();
        let interval = |t: &str| MaxStaleness::Interval(t.to_string()).seconds();
        assert_eq!(secs(MaxStaleness::Seconds(120)), Ok(120));
        assert_eq!(interval("2 minutes"), Ok(120));
        assert_eq!(interval("1 HOUR"), Ok(3600));
        assert_eq!(interval("  3\tdays "), Ok(259_200));
        for t in ["1 second", "1 minute"] {
            assert!(
                interval(t)
                    .unwrap_err()
                    .contains("the minimum is 120 seconds"),
                "{t}"
            );
        }
        assert!(secs(MaxStaleness::Seconds(119))
            .unwrap_err()
            .contains("MAX_STALENESS is 119 seconds"));
        for t in [
            "",
            "hour",
            "1",
            "1 fortnight",
            "1.5 hours",
            "-2 hours",
            "2 hours ago",
        ] {
            assert!(
                interval(t).unwrap_err().contains("is not an interval"),
                "{t:?}"
            );
        }
        // Overflow is not an interval either, rather than wrapping to a small value.
        assert!(interval("18446744073709551615 days").is_err());
        // YAML writes a number as seconds and quoted text as an interval.
        assert_eq!(
            serde_json::from_str::<MaxStaleness>("3600").unwrap(),
            MaxStaleness::Seconds(3600)
        );
        assert_eq!(
            serde_json::from_str::<MaxStaleness>(r#""3600""#).unwrap(),
            MaxStaleness::Interval("3600".to_string())
        );
    }

    #[test]
    fn yaml_metadata_the_ddl_cannot_write_is_rejected() {
        let dim = |extra: &str| {
            format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n{extra}\
                 metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
            )
        };
        let view = |extra: &str| format!("{}{extra}", dim(""));
        for (yaml, needle) in [
            (
                dim("    cortex_search_service: {service: s, database: db}\n"),
                "dimension 'd': Cortex Search Service 's' names a database but no schema",
            ),
            (
                dim("    cortex_search_service: {service: s, schema: ''}\n"),
                "name part is empty",
            ),
            (
                dim("    cortex_search_service: {service: s, literal_column: ''}\n"),
                "USING column is empty",
            ),
            (view("max_staleness: 60\n"), "the minimum is 120 seconds"),
            (view("max_staleness: '1 fortnight'\n"), "is not an interval"),
            (
                view("verified_queries:\n  - {name: a b, question: q, sql: s}\n"),
                "verified query name 'a b'",
            ),
            (
                view(
                    "verified_queries:\n  - {name: q1, question: q, sql: s}\n  \
                     - {name: Q1, question: q, sql: s}\n",
                ),
                "duplicate verified query 'Q1'",
            ),
        ] {
            let e = yaml_err(&yaml);
            assert!(e.contains(needle), "{yaml}\n=> {e}");
        }
        // And the same clauses, well formed, import.
        let ok = format!(
            "{}max_staleness: '1 hour'\nverified_queries:\n  - {{name: q1, question: q, sql: s}}\n",
            dim("    sample_values: [a]\n    is_enum: true\n    \
                 cortex_search_service: {service: s, schema: sc, database: db}\n")
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &ok).expect("well-formed metadata");
    }

    #[test]
    fn yaml_verified_query_names_get_ddl_could_not_read_back_are_rejected() {
        for name in ["'a,b'", "'q)'", "as", "db.q", "'(q'"] {
            let yaml = format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
                 metrics: []\nverified_queries:\n  - {{name: {name}, question: q, sql: s}}\n"
            );
            let e = yaml_err(&yaml);
            assert!(e.contains("verified query name"), "{name}: {e}");
        }
        // Quoted, the same names are fine.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics: []\nverified_queries:\n  - {{name: '\"a,b\"', question: q, sql: s}}\n  \
             - {{name: '\"AS\"', question: q, sql: s}}\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml).expect("quoted names import");
    }

    #[test]
    fn yaml_verified_query_names_differing_only_by_quotes_are_duplicates() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics: []\nverified_queries:\n  - {{name: q, question: q, sql: s}}\n  \
             - {{name: '\"Q\"', question: q, sql: s}}\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("duplicate verified query"), "{e}");
    }

    #[test]
    fn tags_json_keeps_order_and_writes_names_as_ddl_does() {
        let tags = vec![
            Tag {
                name: TagName {
                    database: None,
                    schema: None,
                    tag: "S_LAYER_KIND".to_string(),
                },
                value: "dimension".to_string(),
            },
            Tag {
                name: TagName {
                    database: Some("db".to_string()),
                    schema: Some("Gov".to_string()),
                    tag: "a\"b".to_string(),
                },
                value: "it's \"q\"".to_string(),
            },
        ];
        let json = tags_json(&tags);
        assert_eq!(
            json,
            r#"{"S_LAYER_KIND":"dimension","db.Gov.\"a\"\"b\"":"it's \"q\""}"#
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed["S_LAYER_KIND"], "dimension");
    }

    #[test]
    fn yaml_derived_metric_without_a_source_table_still_imports() {
        // A metric with no source_table is a DERIVED metric — the grammar
        // accepts `profit AS revenue - cost` unqualified, so this must not be
        // swept up by the dimension/fact rule.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: derived\n    expr: base * 2\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
            .expect("a derived metric is legitimately unqualified");
    }

    #[test]
    fn yaml_quoted_identifier_slots_still_import() {
        // Quoting is a legal spelling, not a hostile one.
        let yaml = "tables:\n  - alias: o\n    table: orders\n    pk_columns: ['\"my id\"']\n\
                    dimensions:\n  - name: '\"my dim\"'\n    expr: o.d\n    source_table: o\n\
                    metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n";
        SemanticViewDefinition::from_yaml_with_size_cap("v", yaml)
            .expect("a well-formed quoted identifier is a legal slot value");
    }

    // -----------------------------------------------------------------------
    // Code review 2026-08-08 §6 — the YAML-ingress class RT-5/RT-6 did not
    // reach. RT-5/RT-6 enumerated identifier SLOTS; every shape below sits in
    // a field that is not a slot. Each was executed at 57e38fd: it passed the
    // full YAML gate, and replaying its own `GET_DDL` through the front door
    // then produced a DIFFERENT model, or none at all.
    // -----------------------------------------------------------------------

    // --- RT-8: comment markers in a free-form member expression ---
    //
    // `member_expr` checked `column_roundtrips_verbatim`, which has no comment
    // awareness (`model.rs` documents that itself), while `slot_common` — the
    // rule for every identifier slot — rejects comment markers outright. So a
    // `--` in a YAML expression passed, and the front door, which blanks
    // comments BEFORE parsing, then blanked from the `--` through the comma
    // that separates one member from the next: two dimensions came back as
    // ONE, with the second's definition absorbed into the first's expression.
    // Silent model corruption through the documented dump/restore path.

    // --- Brackets that don't nest by kind (#286) ---
    //
    // The DDL parser refuses a clause whose brackets don't pair up by kind, so
    // an expression like `SUM(o.a[1)]`, whose `(`/`)` and all-kinds counts both
    // balance, would import and then render a GET_DDL that CREATE refuses.

    #[test]
    fn yaml_metric_expression_with_brackets_of_the_wrong_kind_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: 'SUM(o.a[1)]'\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("total") && e.contains("balanced quotes and brackets"),
            "the error must name the member and the bracket rule: {e}"
        );
    }

    #[test]
    fn yaml_dimension_expression_with_a_line_comment_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d1\n    expr: 'o.a -- x'\n    source_table: o\n  \
             - name: d2\n    expr: o.b\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("d1") && e.contains("comment"),
            "the error must name the member and say a comment marker is the problem: {e}"
        );
    }

    #[test]
    fn yaml_metric_expression_with_a_line_comment_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: 'sum(o.amount) -- oops'\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("total") && e.contains("comment"),
            "the error must name the metric and the comment marker: {e}"
        );
    }

    #[test]
    fn yaml_fact_expression_with_a_block_comment_is_rejected() {
        // Block comments are refused on the same rule rather than a narrower
        // one: `blank_sql_comments` replaces them with spaces, so the replayed
        // expression is a DIFFERENT string even when no member boundary moves.
        let yaml = format!(
            "{VALID_TABLES}facts:\n  - name: net\n    expr: 'o.a /* x */ * 2'\n    source_table: o\n\
             dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("net") && e.contains("comment"),
            "the error must name the fact and the comment marker: {e}"
        );
    }

    #[test]
    fn yaml_expression_with_a_double_dash_inside_a_string_literal_still_imports() {
        // Control for the three above. `blank_sql_comments` is string-aware, so
        // a `--` inside a literal is not a comment and the expression survives
        // the front door unchanged. A rule that rejected it would refuse valid
        // SQL for no round-trip gain.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: \"o.a || '--'\"\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
            .expect("a double dash inside a string literal is not a comment");
    }

    // --- An annotation keyword at depth 0 in a member expression ---
    //
    // After `AS`, the keyword grammar ends the expression at the first depth-0
    // `COMMENT`, `LABELS` or `WITH SYNONYMS`, so a YAML expression holding one
    // rendered a GET_DDL that CREATE refuses (fuzz_create_text).

    #[test]
    fn yaml_expression_with_a_depth0_annotation_keyword_is_rejected() {
        for (expr, keyword) in [
            ("o.a COMMENT 'x'", "COMMENT"),
            ("o.a labels", "labels"),
            ("o.a WITH SYNONYMS", "WITH SYNONYMS"),
        ] {
            let yaml = format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: \"{expr}\"\n    source_table: o\n\
                 metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
            );
            let e = yaml_err(&yaml);
            assert!(
                e.contains("dimension 'd'") && e.contains(&format!("'{keyword}' at depth 0")),
                "the error must name the member and the keyword: {e}"
            );
        }
        // Facts and metrics go through the same rule.
        let fact = format!(
            "{VALID_TABLES}facts:\n  - name: f\n    expr: \"o.a COMMENT 'x'\"\n    source_table: o\n\
             dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&fact);
        assert!(
            e.contains("fact 'f'") && e.contains("'COMMENT' at depth 0"),
            "{e}"
        );
        let metric = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: \"sum(o.amount) COMMENT 'x'\"\n    source_table: o\n"
        );
        let e = yaml_err(&metric);
        assert!(
            e.contains("metric 'total'") && e.contains("'COMMENT' at depth 0"),
            "{e}"
        );
    }

    #[test]
    fn yaml_expression_with_an_annotation_word_below_depth0_still_imports() {
        // Controls: the keyword grammar splits none of these, so neither may
        // the YAML rule.
        for expr in [
            "o.comment",
            "o.\\\"comment\\\"",
            "coalesce(o.a, comment)",
            "o.a || ' COMMENT '",
            "o.comment_count",
            "o.a WITH_X",
        ] {
            let yaml = format!(
                "{VALID_TABLES}dimensions:\n  - name: d\n    expr: \"{expr}\"\n    source_table: o\n\
                 metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
            );
            SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
                .unwrap_or_else(|e| panic!("{expr} must import: {e}"));
        }
    }

    // --- MODEL-1: semantic cross-references ---
    //
    // These checks lived ONLY in `parse_keyword_body`, so the YAML path never
    // ran them. Each definition below is YAML-valid and renders `GET_DDL` that
    // this project's own parser rejects.

    #[test]
    fn yaml_non_additive_by_naming_an_undeclared_dimension_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             \x20   non_additive_by:\n      - dimension: ghost\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_window_inner_metric_naming_an_undeclared_metric_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(ghost) OVER ()\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: ghost\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_window_partition_dim_naming_an_undeclared_dimension_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER (PARTITION BY ghost)\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: base\n\
             \x20     partition_dims: [ghost]\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_window_order_by_naming_an_undeclared_dimension_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER (ORDER BY ghost)\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: base\n\
             \x20     order_by:\n        - expr: ghost\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_materialization_naming_an_undeclared_dimension_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             materializations:\n  - name: m\n    table: mt\n    dimensions: [ghost]\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_materialization_naming_an_undeclared_metric_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             materializations:\n  - name: m\n    table: mt\n    metrics: [ghost]\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("ghost"), "{e}");
    }

    #[test]
    fn yaml_duplicate_materialization_names_are_rejected() {
        // Case-folded: `m1` and `M1` are one name to the parser, which refuses
        // the pair. `graph/names.rs` folds MEMBER names the same way; the
        // materialization-name gap is this one.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             materializations:\n  - name: m1\n    table: mt\n    metrics: [total]\n  \
             - name: M1\n    table: mt2\n    metrics: [total]\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.to_ascii_lowercase().contains("duplicate"),
            "the error must say the names collide: {e}"
        );
    }

    #[test]
    fn yaml_materialization_with_no_members_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             materializations:\n  - name: m\n    table: mt\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("DIMENSIONS") && e.contains("METRICS"),
            "the error must name the required sub-clauses: {e}"
        );
    }

    // --- MODEL-1, syntactic half: the whole `WindowSpec` payload is emitted
    // RAW by `emit_window_expr`, so it is the RT-6 slot class, not the
    // cross-reference class TECH-DEBT #60 consciously deferred.

    #[test]
    fn yaml_window_frame_clause_that_escapes_its_parens_is_rejected() {
        // The model-CHANGING one. Rendered, this frame clause closes the OVER
        // parenthesis and opens a new METRICS entry: replay parsed THREE
        // metrics where the definition declared two — a metric injected out of
        // a frame-clause string.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER ()\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: base\n\
             \x20     frame_clause: 'ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) , junk AS ('\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("'w'") && e.contains("junk"),
            "the error must name the metric and quote the offending frame clause: {e}"
        );
    }

    #[test]
    fn yaml_window_frame_clause_with_a_comment_is_rejected() {
        // Renders inside the OVER parens, where the front door's comment
        // blanking erases it and everything after it on the line — including
        // the `)` that closes OVER.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER ()\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: base\n\
             \x20     frame_clause: 'ROWS UNBOUNDED PRECEDING -- x'\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("'w'") && e.contains("comment"),
            "the error must name the metric and the comment marker: {e}"
        );
    }

    #[test]
    fn yaml_window_partition_dim_named_like_a_frame_keyword_is_rejected() {
        // Silent: `PARTITION BY rows` re-parsed with an EMPTY dim list and
        // `frame_clause: Some("rows")` — the partition key disappeared and a
        // frame appeared, with no error anywhere. The re-parse now refuses the
        // empty `PARTITION BY` list, so the YAML is refused on that.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: rows\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER (PARTITION BY rows)\n    source_table: o\n\
             \x20   window_spec:\n      window_function: AVG\n      inner_metric: base\n\
             \x20     partition_dims: [rows]\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("'w'")
                && e.contains("does not parse back")
                && e.contains("PARTITION BY names no dimension"),
            "the error must name the metric and the empty PARTITION BY it parses back to: {e}"
        );
    }

    #[test]
    fn yaml_window_extra_arg_with_a_top_level_comma_is_rejected() {
        // `extra_args` are joined with `, ` inside the function-call parens, so
        // one argument carrying a depth-0 comma comes back as two.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: LAG(base, 1) OVER ()\n    source_table: o\n\
             \x20   window_spec:\n      window_function: LAG\n      inner_metric: base\n\
             \x20     extra_args: ['1, 2']\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("'w'") && e.contains("1, 2"),
            "the error must name the metric and the offending argument: {e}"
        );
    }

    #[test]
    fn yaml_window_function_that_is_not_an_identifier_is_rejected() {
        // `window_function` is emitted verbatim immediately before the argument
        // parens; anything that is not a plain identifier chain there re-reads
        // as something else.
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: AVG(base) OVER ()\n    source_table: o\n\
             \x20   window_spec:\n      window_function: '1 + AVG'\n      inner_metric: base\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("1 + AVG"), "{e}");
    }

    #[test]
    fn yaml_valid_window_metric_still_imports() {
        // Control for the six window rejections: an ordinary window metric —
        // partition, order, frame, extra argument — must still import, or
        // "validate the window spec" has degenerated into "refuse it".
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: base\n    expr: sum(o.amount)\n    source_table: o\n  \
             - name: w\n    expr: x\n    source_table: o\n\
             \x20   window_spec:\n      window_function: LAG\n      inner_metric: base\n\
             \x20     extra_args: ['1']\n      partition_dims: [d]\n\
             \x20     order_by:\n        - expr: d\n\
             \x20     frame_clause: 'ROWS BETWEEN 1 PRECEDING AND CURRENT ROW'\n"
        );
        SemanticViewDefinition::from_yaml_with_size_cap("v", &yaml)
            .expect("an ordinary window metric must import");
    }

    // --- RT-7: `output_type` has no DDL surface at all ---

    #[test]
    fn yaml_output_type_on_a_dimension_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             \x20   output_type: 'VARCHAR(10)'\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(
            e.contains("output_type") && e.contains("CAST"),
            "the error must name the field and point at the workaround: {e}"
        );
    }

    #[test]
    fn yaml_output_type_on_a_metric_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n\
             \x20   output_type: DOUBLE\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("output_type") && e.contains("total"), "{e}");
    }

    #[test]
    fn yaml_output_type_on_a_fact_is_rejected() {
        let yaml = format!(
            "{VALID_TABLES}facts:\n  - name: net\n    expr: o.a\n    source_table: o\n\
             \x20   output_type: 'DECIMAL(10, 2)'\n\
             dimensions:\n  - name: d\n    expr: o.d\n    source_table: o\n\
             metrics:\n  - name: total\n    expr: sum(o.amount)\n    source_table: o\n"
        );
        let e = yaml_err(&yaml);
        assert!(e.contains("output_type") && e.contains("net"), "{e}");
    }

    // --- AR-4: schema_version probe + incomplete-relationship detection ---

    #[test]
    fn stored_schema_version_reads_injected_value() {
        assert_eq!(
            SemanticViewDefinition::stored_schema_version(r#"{"schema_version":1}"#),
            1
        );
        assert_eq!(
            SemanticViewDefinition::stored_schema_version(r#"{"schema_version":7,"tables":[]}"#),
            7
        );
    }

    /// A row stamped by a later release is refused by name, not read with
    /// whatever fields this release happens to know (v0.18.0 review F2).
    #[test]
    fn from_json_refuses_a_newer_schema_version() {
        let newer = format!(
            r#"{{"schema_version":{},"tables":[],"dimensions":[],"metrics":[]}}"#,
            CURRENT_SCHEMA_VERSION + 1
        );
        let err = SemanticViewDefinition::from_json("future_v", &newer).unwrap_err();
        assert!(
            err.contains("semantic view 'future_v' was written by a newer version"),
            "{err}"
        );
        assert!(err.contains("upgrade"), "{err}");
    }

    /// The current stamp and every older one still load.
    #[test]
    fn from_json_reads_current_and_older_schema_versions() {
        for version in 0..=CURRENT_SCHEMA_VERSION {
            let json = format!(
                r#"{{"schema_version":{version},"tables":[],"dimensions":[],"metrics":[]}}"#
            );
            assert!(
                SemanticViewDefinition::from_json("v", &json).is_ok(),
                "version {version}"
            );
        }
    }

    /// Each release that stores constructs an older reader misreads moves the
    /// newest format: 2 in v0.18.0, 3 for ASOF and range relationships, 4 for
    /// cross-table dimension references, 5 for names two tables share.
    #[test]
    fn current_schema_version_is_five() {
        assert_eq!(CURRENT_SCHEMA_VERSION, 5);
    }

    /// Two tables holding a member of one name need format 5: a format-4
    /// reader would read the first one declared for both.
    #[test]
    fn required_schema_version_is_five_with_a_name_two_tables_share() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
  - alias: c
    table: customers
    pk_columns: [id]
joins:
  - name: oc
    from_alias: o
    table: c
    fk_columns: [cid]
dimensions:
  - name: region
    expr: region
    source_table: o
  - name: c_region
    expr: region
    source_table: c
metrics: []
";
        let mut def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 1);
        def.dimensions[1].name = "Region".to_string();
        assert_eq!(def.required_schema_version(), 5);
    }

    /// TECH-DEBT #116: a member reading a dimension of its own table that
    /// differs from the column of its name needs format 5, since an older
    /// reader reads the column. One that is just that column reads the same
    /// in an older reader, so it needs none, and a database opened by this
    /// release keeps such a view readable by older ones.
    #[test]
    fn required_schema_version_with_an_own_table_dimension_reference() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
dimensions:
  - name: status
    expr: status
    source_table: o
  - name: label
    expr: o.status || '!'
    source_table: o
facts:
  - name: is_open
    expr: status = 'open'
    source_table: o
metrics:
  - name: n_open
    expr: COUNT_IF(status = 'open')
    source_table: o
";
        let mut def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 1);
        def.dimensions[0].expr = "o.status".into();
        assert_eq!(def.required_schema_version(), 1);
        def.dimensions[0].expr = "\"O\".\"Status\"".into();
        assert_eq!(def.required_schema_version(), 1);
        def.dimensions[0].expr = "UPPER(status)".into();
        assert_eq!(def.required_schema_version(), 5);
        // Each kind of reader on its own.
        for keep in ["dimension", "fact", "metric"] {
            let mut one = def.clone();
            if keep != "dimension" {
                one.dimensions.truncate(1);
            }
            if keep != "fact" {
                one.facts.clear();
            }
            if keep != "metric" {
                one.metrics.clear();
            }
            assert_eq!(one.required_schema_version(), 5, "{keep}");
        }
    }

    /// TECH-DEBT #116: a plain fact or a metric reading another table's
    /// dimension needs format 5 (an older release refused it at CREATE and
    /// reads it as that table's column), even one that is just its column; a
    /// dimension reading one stays Phase 8.2's format 4.
    #[test]
    fn required_schema_version_with_another_tables_dimension_reference() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
  - alias: c
    table: customers
    pk_columns: [id]
joins:
  - name: oc
    from_alias: o
    table: c
    fk_columns: [cid]
dimensions:
  - name: tier
    expr: tier
    source_table: c
metrics:
  - name: tiers
    expr: COUNT(DISTINCT c.tier)
    source_table: o
";
        let def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 5);
        let mut fact = def.clone();
        fact.metrics[0].expr = "SUM(tier_len)".into();
        fact.facts.push(Fact {
            name: "tier_len".into(),
            expr: "LENGTH(c.tier)".into(),
            source_table: Some("o".into()),
            ..Default::default()
        });
        assert_eq!(fact.required_schema_version(), 5);
        let mut dimension = def;
        dimension.metrics[0].expr = "COUNT(*)".into();
        dimension.dimensions.push(Dimension {
            name: "cust_tier".into(),
            expr: "c.tier".into(),
            source_table: Some("o".into()),
            ..Default::default()
        });
        assert_eq!(dimension.required_schema_version(), 4);
    }

    /// A dimension written as another table's dimension needs format 4: a
    /// format-3 reader reads it as that table's column.
    #[test]
    fn required_schema_version_is_four_with_a_dimension_reference() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
  - alias: c
    table: customers
    pk_columns: [id]
joins:
  - name: oc
    from_alias: o
    table: c
    fk_columns: [cid]
dimensions:
  - name: region
    expr: c.region
    source_table: c
  - name: o_region
    expr: c.region
    source_table: o
metrics:
  - name: total
    expr: SUM(o.amount)
    source_table: o
";
        let mut def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 4);
        def.dimensions[1].expr = "o.region".into();
        assert_eq!(def.required_schema_version(), 1);
    }

    /// Phase 8.4: so does a many-to-many relationship: a format-3 reader
    /// cannot read its cardinality.
    #[test]
    fn required_schema_version_is_four_with_a_many_to_many_relationship() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
  - alias: p
    table: promotions
joins:
  - name: op
    from_alias: o
    table: p
    fk_columns: [code]
    ref_columns: [code]
    cardinality: ManyToMany
dimensions:
  - name: region
    expr: o.region
    source_table: o
metrics:
  - name: total
    expr: SUM(o.amount)
    source_table: o
";
        let mut def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 4);
        def.joins[0].cardinality = Cardinality::ManyToOne;
        assert_eq!(def.required_schema_version(), 1);
    }

    /// Phase 8.3: so does a window fact written over another table's
    /// dimension; a plain fact holds no reference.
    #[test]
    fn required_schema_version_is_four_with_a_window_facts_dimension_reference() {
        let yaml = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
  - alias: c
    table: customers
    pk_columns: [id]
joins:
  - name: oc
    from_alias: o
    table: c
    fk_columns: [cid]
dimensions:
  - name: region
    expr: c.region
    source_table: c
facts:
  - name: by_region
    expr: SUM(o.amount) OVER (PARTITION BY c.region)
    source_table: o
metrics:
  - name: total
    expr: SUM(o.amount)
    source_table: o
";
        let mut def = format_test_def(yaml);
        assert_eq!(def.required_schema_version(), 4);
        def.facts[0].expr = "SUM(o.amount) OVER (PARTITION BY o.cid)".into();
        assert_eq!(def.required_schema_version(), 1);
    }

    /// A definition from YAML, for the storage-format tests below.
    fn format_test_def(yaml: &str) -> SemanticViewDefinition {
        SemanticViewDefinition::from_yaml("v", yaml).unwrap()
    }

    const FORMAT_ONE_YAML: &str = "
tables:
  - alias: o
    table: orders
    pk_columns: [id]
dimensions:
  - name: region
    expr: o.region
    source_table: o
metrics:
  - name: total
    expr: SUM(o.amount)
    source_table: o
";

    /// A view using nothing newer than format 1 is stamped 1, so a release
    /// that reads up to format 1 can still read it.
    #[test]
    fn required_schema_version_is_one_without_format_two_constructs() {
        assert_eq!(
            format_test_def(FORMAT_ONE_YAML).required_schema_version(),
            1
        );
    }

    #[test]
    fn required_schema_version_is_two_with_variables() {
        let yaml = format!("{FORMAT_ONE_YAML}variables:\n  - name: floor\n    default: '1'\n");
        assert_eq!(format_test_def(&yaml).required_schema_version(), 2);
    }

    #[test]
    fn required_schema_version_is_two_with_a_query_defined_table() {
        let yaml = FORMAT_ONE_YAML.replace(
            "    table: orders\n",
            "    definition: SELECT * FROM orders\n",
        );
        let def = format_test_def(&yaml);
        assert!(
            def.tables[0].definition.is_some(),
            "fixture must set a definition"
        );
        assert_eq!(def.required_schema_version(), 2);
    }

    #[test]
    fn required_schema_version_is_two_with_a_same_table_metric_reference() {
        let yaml = format!(
            "{FORMAT_ONE_YAML}  - name: doubled\n    expr: o.total * 2\n    source_table: o\n"
        );
        assert_eq!(format_test_def(&yaml).required_schema_version(), 2);
    }

    /// A metric named like a column, read inside an aggregate, is a column
    /// read, not a same-table metric reference, so it needs no newer format.
    #[test]
    fn required_schema_version_ignores_a_column_read_inside_an_aggregate() {
        let yaml = format!(
            "{FORMAT_ONE_YAML}  - name: amount\n    expr: MAX(o.amount)\n    source_table: o\n"
        );
        assert_eq!(format_test_def(&yaml).required_schema_version(), 1);
    }

    /// Phase 7.1: an ASOF relationship needs format 3, which a format-2
    /// reader refuses instead of joining on equality.
    #[test]
    fn required_schema_version_is_three_with_an_asof_relationship() {
        let mut def = format_test_def(FORMAT_ONE_YAML);
        def.joins.push(Join {
            from_alias: "o".into(),
            table: "a".into(),
            fk_columns: vec!["k".into(), "d".into()],
            ref_columns: vec!["k".into(), "s".into()],
            asof: Some(1),
            ..Default::default()
        });
        assert_eq!(def.required_schema_version(), 3);
        def.joins[0].asof = None;
        assert_eq!(def.required_schema_version(), 1);
    }

    /// A DISTINCT RANGE constraint alone also needs format 3: an older reader
    /// would load the view and drop the constraint, and a re-save there would
    /// lose it (PR #338 review).
    #[test]
    fn required_schema_version_is_three_with_a_distinct_range_constraint() {
        let mut def = format_test_def(FORMAT_ONE_YAML);
        def.tables[0].distinct_ranges.push(DistinctRange {
            name: "r".into(),
            start: "s".into(),
            end: "e".into(),
        });
        assert_eq!(def.required_schema_version(), 3);
    }

    /// A table other than the first declared one, referenced by two
    /// different tables (a diamond, two children of one parent), needs format
    /// 3: 0.18.0's CREATE refused it, and 0.18.0 reading one walks the
    /// first-declared path silently (v0.19.0 release review F2). Fan-in onto
    /// the first table and one table referencing another twice (role-playing)
    /// are shapes 0.18.0 created itself, so they keep their format.
    #[test]
    fn required_schema_version_is_three_with_a_table_referenced_by_two_tables() {
        let join = |from: &str, to: &str, name: &str| Join {
            from_alias: from.into(),
            table: to.into(),
            fk_columns: vec!["k".into()],
            ref_columns: vec!["k".into()],
            name: Some(name.into()),
            ..Default::default()
        };
        let mut def = format_test_def(FORMAT_ONE_YAML);
        for alias in ["c", "s", "r"] {
            def.tables.push(TableRef {
                alias: alias.into(),
                table: alias.into(),
                ..Default::default()
            });
        }
        // o -> c -> r and o -> s -> r: `r` is not first.
        def.joins = vec![
            join("o", "c", "o_c"),
            join("o", "s", "o_s"),
            join("c", "r", "c_r"),
            join("s", "R", "s_r"),
        ];
        assert_eq!(def.required_schema_version(), 3);
        // The same with `r` declared first: fan-in onto the first table.
        let r = def.tables.pop().unwrap();
        def.tables.insert(0, r);
        assert_eq!(def.required_schema_version(), 1);
        // Role-playing: `o` references `c` twice.
        let mut def = format_test_def(FORMAT_ONE_YAML);
        def.tables.push(TableRef {
            alias: "c".into(),
            table: "c".into(),
            ..Default::default()
        });
        def.joins = vec![join("o", "c", "dep"), join("o", "c", "arr")];
        assert_eq!(def.required_schema_version(), 1);
    }

    #[test]
    fn stored_schema_version_absent_or_bad_is_zero() {
        assert_eq!(
            SemanticViewDefinition::stored_schema_version(r#"{"tables":[]}"#),
            0
        );
        assert_eq!(SemanticViewDefinition::stored_schema_version("not json"), 0);
        assert_eq!(
            SemanticViewDefinition::stored_schema_version(r#"{"schema_version":"x"}"#),
            0
        );
    }

    #[test]
    fn has_incomplete_relationships_detects_empty_fk() {
        let mut def = SemanticViewDefinition::default();
        assert!(!def.has_incomplete_relationships(), "no joins is complete");
        def.joins.push(Join {
            table: "c".into(),
            from_alias: "o".into(),
            fk_columns: vec!["cid".into()],
            ..Default::default()
        });
        assert!(
            !def.has_incomplete_relationships(),
            "join with fk_columns is complete"
        );
        def.joins.push(Join {
            table: "x".into(),
            ..Default::default()
        });
        assert!(
            def.has_incomplete_relationships(),
            "join without fk_columns is incomplete"
        );
    }

    #[test]
    fn valid_definition_roundtrips() {
        let json = r#"{
            "tables": [{"alias": "o", "table": "orders"}],
            "dimensions": [{"name": "region", "expr": "region"}],
            "metrics": [{"name": "revenue", "expr": "sum(amount)"}]
        }"#;
        let def = SemanticViewDefinition::from_json("orders", json).unwrap();
        assert_eq!(def.base_table(), "o");
        assert_eq!(def.dimensions.len(), 1);
        assert_eq!(def.metrics.len(), 1);
        assert!(def.joins.is_empty());
    }

    #[test]
    fn invalid_json_is_error() {
        assert!(SemanticViewDefinition::from_json("test", "{not json}").is_err());
    }

    #[test]
    fn optional_fields_default_to_empty() {
        let json = r#"{"base_table": "t", "dimensions": [], "metrics": []}"#;
        let def = SemanticViewDefinition::from_json("test", json).unwrap();
        assert!(def.joins.is_empty());
    }

    #[test]
    fn old_json_without_source_table_deserializes() {
        // Backward compat: Phase 2 definitions don't have source_table.
        let json = r#"{
            "base_table": "orders",
            "dimensions": [{"name": "region", "expr": "region"}],
            "metrics": [{"name": "revenue", "expr": "sum(amount)"}]
        }"#;
        let def = SemanticViewDefinition::from_json("orders", json).unwrap();
        assert!(def.dimensions[0].source_table.is_none());
        assert!(def.metrics[0].source_table.is_none());
    }

    #[test]
    fn json_with_source_table_deserializes() {
        let json = r#"{
            "base_table": "orders",
            "dimensions": [{"name": "customer_name", "expr": "customers.name", "source_table": "customers"}],
            "metrics": [{"name": "revenue", "expr": "sum(amount)", "source_table": "line_items"}]
        }"#;
        let def = SemanticViewDefinition::from_json("orders", json).unwrap();
        assert_eq!(def.dimensions[0].source_table.as_deref(), Some("customers"));
        assert_eq!(def.metrics[0].source_table.as_deref(), Some("line_items"));
    }

    mod phase11_model_tests {
        use super::*;

        #[test]
        fn fact_roundtrip() {
            // Fact with source_table
            let json = r#"{"name":"rev","expr":"amount","source_table":"orders"}"#;
            let fact: Fact = serde_json::from_str(json).unwrap();
            assert_eq!(fact.name, "rev");
            assert_eq!(fact.expr, "amount");
            assert_eq!(fact.source_table.as_deref(), Some("orders"));

            // Fact without source_table — defaults to None
            let json2 = r#"{"name":"total","expr":"price * qty"}"#;
            let fact2: Fact = serde_json::from_str(json2).unwrap();
            assert_eq!(fact2.name, "total");
            assert!(fact2.source_table.is_none());
        }

        #[test]
        fn legacy_join_fk_encodings_are_ignored_on_load() {
            // AR-4 (PR-2): the removed `on` / `from_cols` / `join_columns`
            // keys must still deserialize — serde ignores unknown fields, so
            // an old stored Join loads carrying only the current fields.
            let json = r#"{"table":"customers","on":"a.id=b.id","from_cols":["cid"],
                "join_columns":[{"from":"cid","to":"id"}],"fk_columns":["cid"],"from_alias":"o"}"#;
            let join: Join = serde_json::from_str(json).unwrap();
            assert_eq!(join.table, "customers");
            assert_eq!(join.from_alias, "o");
            assert_eq!(join.fk_columns, vec!["cid"]);
        }

        #[test]
        fn definition_with_facts() {
            let json = r#"{
                "base_table": "orders",
                "dimensions": [],
                "metrics": [],
                "facts": [{"name":"unit_price","expr":"amount / qty","source_table":"orders"}]
            }"#;
            let def = SemanticViewDefinition::from_json("orders", json).unwrap();
            assert_eq!(def.facts.len(), 1);
            assert_eq!(def.facts[0].name, "unit_price");
            assert_eq!(def.facts[0].expr, "amount / qty");
            assert_eq!(def.facts[0].source_table.as_deref(), Some("orders"));
        }

        #[test]
        fn definition_without_facts_defaults_empty() {
            let json = r#"{"base_table":"orders","dimensions":[],"metrics":[]}"#;
            let def = SemanticViewDefinition::from_json("orders", json).unwrap();
            assert!(def.facts.is_empty(), "facts should default to []");
        }

        #[test]
        fn unknown_fields_are_allowed() {
            // deny_unknown_fields removed — old stored JSON with extra fields must load
            let json = r#"{"base_table": "t", "dimensions": [], "metrics": [], "extra": 1}"#;
            assert!(
                SemanticViewDefinition::from_json("test", json).is_ok(),
                "unknown fields must not cause rejection after deny_unknown_fields removal"
            );
        }
    }

    mod phase11_1_model_tests {
        use super::*;

        #[test]
        fn table_ref_roundtrip() {
            let tr = TableRef {
                alias: "o".to_string(),
                table: "orders".to_string(),
                ..Default::default()
            };
            let json = serde_json::to_string(&tr).unwrap();
            assert_eq!(json, r#"{"alias":"o","table":"orders"}"#);
            let rt: TableRef = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.alias, "o");
            assert_eq!(rt.table, "orders");
        }

        #[test]
        fn semantic_view_definition_with_tables_roundtrip() {
            let def = SemanticViewDefinition {
                variables: Vec::new(),
                tables: vec![TableRef {
                    alias: "o".to_string(),
                    table: "orders".to_string(),
                    ..Default::default()
                }],
                dimensions: vec![],
                metrics: vec![],

                joins: vec![],
                facts: vec![],
                materializations: vec![],

                created_on: None,
                database_name: None,
                schema_name: None,
                resolution_schema_name: None,
                temp_tables: vec![],
                table_columns: std::collections::BTreeMap::new(),
                comment: None,
                tags: Vec::new(),
                max_staleness: None,
                module_custom_instructions: Default::default(),
                verified_queries: Vec::new(),
            };
            let json = serde_json::to_string(&def).unwrap();
            assert!(
                json.contains(r#""tables":[{"alias":"o","table":"orders"}]"#),
                "tables field must appear in serialized JSON: {json}"
            );
            let rt: SemanticViewDefinition = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.tables.len(), 1);
            assert_eq!(rt.tables[0].alias, "o");
            assert_eq!(rt.tables[0].table, "orders");
        }

        #[test]
        fn old_definition_without_tables_deserializes_with_empty_vec() {
            // Old stored JSON without `tables` field — must load with tables: []
            let json = r#"{"base_table":"orders","dimensions":[],"metrics":[]}"#;
            let def: SemanticViewDefinition = serde_json::from_str(json).unwrap();
            assert!(
                def.tables.is_empty(),
                "tables should default to [] for old JSON without tables field"
            );
        }
    }

    mod phase31_cardinality_tests {
        use super::*;

        #[test]
        fn cardinality_serde_roundtrip() {
            // Both variants serialize and deserialize correctly
            for (variant, expected_json) in [
                (Cardinality::ManyToOne, r#""ManyToOne""#),
                (Cardinality::OneToOne, r#""OneToOne""#),
                (Cardinality::ManyToMany, r#""ManyToMany""#),
            ] {
                let json = serde_json::to_string(&variant).unwrap();
                assert_eq!(json, expected_json);
                let rt: Cardinality = serde_json::from_str(&json).unwrap();
                assert_eq!(rt, variant);
            }
        }

        #[test]
        fn join_with_cardinality_roundtrip() {
            let join = Join {
                table: "customers".to_string(),
                from_alias: "o".to_string(),
                fk_columns: vec!["customer_id".to_string()],
                name: Some("order_to_customer".to_string()),
                cardinality: Cardinality::OneToOne,
                ..Default::default()
            };
            let json = serde_json::to_string(&join).unwrap();
            assert!(json.contains(r#""cardinality":"OneToOne""#));
            let rt: Join = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.cardinality, Cardinality::OneToOne);
        }

        #[test]
        fn old_json_without_cardinality_defaults_to_many_to_one() {
            // Backward compat: old JSON without cardinality field
            let json = r#"{"table":"customers","on":"a.id=b.id"}"#;
            let join: Join = serde_json::from_str(json).unwrap();
            assert_eq!(
                join.cardinality,
                Cardinality::ManyToOne,
                "Missing cardinality must default to ManyToOne"
            );
        }

        #[test]
        fn old_json_with_one_to_many_is_rejected() {
            // Phase 33: OneToMany variant removed -- old JSON with it must fail
            let result = serde_json::from_str::<Cardinality>(r#""OneToMany""#);
            assert!(
                result.is_err(),
                "OneToMany should be an unknown variant after Phase 33"
            );
        }

        #[test]
        fn definition_with_cardinality_joins_roundtrips() {
            let def = SemanticViewDefinition {
                dimensions: vec![],
                metrics: vec![],
                joins: vec![Join {
                    table: "c".to_string(),
                    from_alias: "o".to_string(),
                    fk_columns: vec!["customer_id".to_string()],
                    name: Some("order_to_customer".to_string()),
                    cardinality: Cardinality::OneToOne,
                    ..Default::default()
                }],
                ..Default::default()
            };
            let json = serde_json::to_string(&def).unwrap();
            let rt = SemanticViewDefinition::from_json("orders", &json).unwrap();
            assert_eq!(rt.joins.len(), 1);
            assert_eq!(rt.joins[0].cardinality, Cardinality::OneToOne);
        }
    }

    mod phase32_using_relationships_tests {
        use super::*;

        #[test]
        fn metric_with_using_relationships_roundtrips() {
            let met = Metric {
                name: "departure_count".to_string(),
                expr: "COUNT(*)".to_string(),
                source_table: Some("f".to_string()),
                output_type: None,
                using_relationships: vec!["dep_airport".to_string()],
                comment: None,
                synonyms: vec![],
                access: AccessModifier::Public,
                non_additive_by: vec![],
                window_spec: None,
                tags: Vec::new(),
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(json.contains("using_relationships"));
            let rt: Metric = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.using_relationships, vec!["dep_airport"]);
        }

        #[test]
        fn old_json_without_using_relationships_deserializes_with_empty_vec() {
            // Backward compat: Phase 30 definitions don't have using_relationships
            let json = r#"{"name":"revenue","expr":"SUM(amount)","source_table":"o"}"#;
            let met: Metric = serde_json::from_str(json).unwrap();
            assert!(
                met.using_relationships.is_empty(),
                "using_relationships should default to [] for old JSON"
            );
        }

        #[test]
        fn metric_with_empty_using_relationships_does_not_emit_field() {
            // skip_serializing_if = "Vec::is_empty" means no using_relationships key in output
            let met = Metric {
                name: "revenue".to_string(),
                expr: "SUM(amount)".to_string(),
                source_table: Some("o".to_string()),
                output_type: None,
                using_relationships: vec![],
                comment: None,
                synonyms: vec![],
                access: AccessModifier::Public,
                non_additive_by: vec![],
                window_spec: None,
                tags: Vec::new(),
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                !json.contains("using_relationships"),
                "Empty using_relationships should be omitted from JSON: {json}"
            );
        }
    }

    mod phase12_model_tests {
        use super::*;

        #[test]
        fn output_type_on_dimension_roundtrips() {
            let dim = Dimension {
                name: "region".to_string(),
                expr: "region".to_string(),
                source_table: None,
                output_type: Some("BIGINT".to_string()),
                comment: None,
                synonyms: vec![],
                is_filter: false,
                tags: Vec::new(),
                cortex_search_service: None,
                is_enum: false,
                sample_values: Vec::new(),
            };
            let json = serde_json::to_string(&dim).unwrap();
            let rt: Dimension = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.output_type.as_deref(), Some("BIGINT"));
        }

        #[test]
        fn output_type_on_metric_roundtrips() {
            let met = Metric {
                name: "revenue".to_string(),
                expr: "sum(amount)".to_string(),
                source_table: None,
                output_type: Some("DOUBLE".to_string()),
                using_relationships: vec![],
                comment: None,
                synonyms: vec![],
                access: AccessModifier::Public,
                non_additive_by: vec![],
                window_spec: None,
                tags: Vec::new(),
            };
            let json = serde_json::to_string(&met).unwrap();
            let rt: Metric = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.output_type.as_deref(), Some("DOUBLE"));
        }

        #[test]
        fn old_json_without_output_type_deserializes() {
            // Old JSON without output_type field — must deserialize to None
            let json = r#"{
                "base_table": "orders",
                "dimensions": [{"name": "region", "expr": "region"}],
                "metrics": [{"name": "revenue", "expr": "sum(amount)"}]
            }"#;
            let def = SemanticViewDefinition::from_json("orders", json).unwrap();
            assert!(
                def.dimensions[0].output_type.is_none(),
                "output_type should default to None"
            );
            assert!(
                def.metrics[0].output_type.is_none(),
                "output_type should default to None"
            );
        }

        #[test]
        fn old_json_with_removed_type_inference_vecs_still_deserializes() {
            // AR-4 (PR-2): the removed column_type_names / column_types_inferred
            // keys in a legacy row must be ignored, not rejected.
            let json = r#"{"base_table": "orders", "dimensions": [], "metrics": [],
                "column_type_names": ["region"], "column_types_inferred": [17]}"#;
            assert!(
                SemanticViewDefinition::from_json("orders", json).is_ok(),
                "legacy type-inference keys must be ignored on load"
            );
        }
    }

    mod phase33_model_tests {
        use super::*;

        #[test]
        fn table_ref_with_unique_constraints_roundtrip() {
            let tr = TableRef {
                alias: "o".to_string(),
                table: "orders".to_string(),
                definition: None,
                pk_columns: vec!["id".to_string()],
                unique_constraints: vec![
                    vec!["email".to_string()],
                    vec!["first_name".to_string(), "last_name".to_string()],
                ],
                comment: None,
                synonyms: vec![],
                tags: Vec::new(),
                distinct_ranges: vec![],
            };
            let json = serde_json::to_string(&tr).unwrap();
            assert!(json.contains("unique_constraints"));
            let rt: TableRef = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.unique_constraints.len(), 2);
            assert_eq!(rt.unique_constraints[0], vec!["email"]);
            assert_eq!(rt.unique_constraints[1], vec!["first_name", "last_name"]);
        }

        #[test]
        fn old_json_without_unique_constraints_deserializes() {
            // Backward compat: old JSON without unique_constraints field
            let json = r#"{"alias":"o","table":"orders","pk_columns":["id"]}"#;
            let tr: TableRef = serde_json::from_str(json).unwrap();
            assert!(
                tr.unique_constraints.is_empty(),
                "unique_constraints should default to [] for old JSON"
            );
        }

        #[test]
        fn join_with_ref_columns_roundtrip() {
            let join = Join {
                table: "c".to_string(),
                from_alias: "o".to_string(),
                fk_columns: vec!["customer_id".to_string()],
                ref_columns: vec!["id".to_string()],
                name: Some("o_to_c".to_string()),
                ..Default::default()
            };
            let json = serde_json::to_string(&join).unwrap();
            assert!(json.contains("ref_columns"));
            let rt: Join = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.ref_columns, vec!["id"]);
        }

        #[test]
        fn old_json_without_ref_columns_deserializes() {
            // Backward compat: old JSON without ref_columns field
            let json = r#"{"table":"customers","on":"a.id=b.id"}"#;
            let join: Join = serde_json::from_str(json).unwrap();
            assert!(
                join.ref_columns.is_empty(),
                "ref_columns should default to [] for old JSON"
            );
        }

        #[test]
        fn empty_unique_constraints_not_serialized() {
            let tr = TableRef {
                alias: "o".to_string(),
                table: "orders".to_string(),
                definition: None,
                pk_columns: vec!["id".to_string()],
                unique_constraints: vec![],
                comment: None,
                synonyms: vec![],
                tags: Vec::new(),
                distinct_ranges: vec![],
            };
            let json = serde_json::to_string(&tr).unwrap();
            assert!(
                !json.contains("unique_constraints"),
                "Empty unique_constraints should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn empty_ref_columns_not_serialized() {
            let join = Join {
                table: "c".to_string(),
                from_alias: "o".to_string(),
                fk_columns: vec!["customer_id".to_string()],
                ref_columns: vec![],
                ..Default::default()
            };
            let json = serde_json::to_string(&join).unwrap();
            assert!(
                !json.contains("ref_columns"),
                "Empty ref_columns should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn table_ref_without_pk_is_valid() {
            let tr = TableRef {
                alias: "f".to_string(),
                table: "fact_table".to_string(),
                definition: None,
                pk_columns: vec![],
                unique_constraints: vec![],
                comment: None,
                synonyms: vec![],
                tags: Vec::new(),
                distinct_ranges: vec![],
            };
            assert_eq!(tr.alias, "f");
            assert_eq!(tr.table, "fact_table");
            assert!(tr.pk_columns.is_empty());
            // Roundtrip through JSON
            let json = serde_json::to_string(&tr).unwrap();
            let rt: TableRef = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.alias, "f");
            assert!(rt.pk_columns.is_empty());
        }
    }

    mod phase39_metadata_tests {
        use super::*;

        #[test]
        fn created_on_roundtrip() {
            let def = SemanticViewDefinition {
                dimensions: vec![],
                metrics: vec![],
                created_on: Some("2026-04-01T12:00:00Z".to_string()),
                database_name: Some("mydb".to_string()),
                schema_name: Some("main".to_string()),
                resolution_schema_name: Some("main".to_string()),
                temp_tables: vec![],
                table_columns: std::collections::BTreeMap::new(),
                ..Default::default()
            };
            let json = serde_json::to_string(&def).unwrap();
            let rt = SemanticViewDefinition::from_json("orders", &json).unwrap();
            assert_eq!(rt.created_on.as_deref(), Some("2026-04-01T12:00:00Z"));
            assert_eq!(rt.database_name.as_deref(), Some("mydb"));
            assert_eq!(rt.schema_name.as_deref(), Some("main"));
        }

        #[test]
        fn old_json_without_metadata_fields_deserializes() {
            let json = r#"{"base_table":"orders","dimensions":[],"metrics":[]}"#;
            let def = SemanticViewDefinition::from_json("orders", json).unwrap();
            assert!(
                def.created_on.is_none(),
                "created_on should default to None"
            );
            assert!(
                def.database_name.is_none(),
                "database_name should default to None"
            );
            assert!(
                def.schema_name.is_none(),
                "schema_name should default to None"
            );
        }

        #[test]
        fn fact_output_type_roundtrip() {
            let fact = Fact {
                name: "rev".to_string(),
                expr: "amount".to_string(),
                source_table: Some("orders".to_string()),
                output_type: Some("DECIMAL(10,2)".to_string()),
                comment: None,
                synonyms: vec![],
                is_filter: false,
                access: AccessModifier::Public,
                tags: Vec::new(),
                sample_values: Vec::new(),
            };
            let json = serde_json::to_string(&fact).unwrap();
            let rt: Fact = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.output_type.as_deref(), Some("DECIMAL(10,2)"));
        }

        #[test]
        fn old_fact_json_without_output_type_deserializes() {
            let json = r#"{"name":"rev","expr":"amount","source_table":"orders"}"#;
            let fact: Fact = serde_json::from_str(json).unwrap();
            assert!(
                fact.output_type.is_none(),
                "output_type should default to None"
            );
        }
    }

    mod phase43_metadata_tests {
        use super::*;

        #[test]
        fn access_modifier_default_is_public() {
            assert_eq!(AccessModifier::default(), AccessModifier::Public);
        }

        #[test]
        fn access_modifier_is_default() {
            assert!(AccessModifier::Public.is_default());
            assert!(!AccessModifier::Private.is_default());
        }

        #[test]
        fn pre_v060_json_deserializes_with_defaults() {
            // Full v0.5.5 JSON blob with NO comment/synonyms/access fields
            let json = r#"{
                "base_table": "orders",
                "tables": [{"alias": "o", "table": "orders", "pk_columns": ["id"]}],
                "dimensions": [{"name": "region", "expr": "region", "source_table": "o"}],
                "metrics": [{"name": "revenue", "expr": "SUM(amount)", "source_table": "o", "using_relationships": ["rel1"]}],
                "facts": [{"name": "unit_price", "expr": "price / qty", "source_table": "o", "output_type": "DOUBLE"}],
                "joins": [{"table": "c", "from_alias": "o", "fk_columns": ["customer_id"]}],
                "column_type_names": ["region", "revenue"],
                "column_types_inferred": [17, 20],
                "created_on": "2026-04-01T12:00:00Z",
                "database_name": "mydb",
                "schema_name": "main"
            }"#;
            let def = SemanticViewDefinition::from_json("orders", json).unwrap();

            // View-level comment
            assert!(def.comment.is_none(), "view comment should default to None");

            // Table metadata
            assert!(
                def.tables[0].comment.is_none(),
                "table comment should default to None"
            );
            assert!(
                def.tables[0].synonyms.is_empty(),
                "table synonyms should default to []"
            );

            // Dimension metadata
            assert!(
                def.dimensions[0].comment.is_none(),
                "dim comment should default to None"
            );
            assert!(
                def.dimensions[0].synonyms.is_empty(),
                "dim synonyms should default to []"
            );

            // Metric metadata
            assert!(
                def.metrics[0].comment.is_none(),
                "metric comment should default to None"
            );
            assert!(
                def.metrics[0].synonyms.is_empty(),
                "metric synonyms should default to []"
            );
            assert_eq!(
                def.metrics[0].access,
                AccessModifier::Public,
                "metric access should default to Public"
            );

            // Fact metadata
            assert!(
                def.facts[0].comment.is_none(),
                "fact comment should default to None"
            );
            assert!(
                def.facts[0].synonyms.is_empty(),
                "fact synonyms should default to []"
            );
            assert_eq!(
                def.facts[0].access,
                AccessModifier::Public,
                "fact access should default to Public"
            );
        }

        #[test]
        fn metric_with_access_private_roundtrips() {
            let met = Metric {
                name: "internal_rev".to_string(),
                expr: "SUM(amount)".to_string(),
                source_table: None,
                output_type: None,
                using_relationships: vec![],
                comment: None,
                synonyms: vec![],
                access: AccessModifier::Private,
                non_additive_by: vec![],
                window_spec: None,
                tags: Vec::new(),
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                json.contains(r#""access":"Private""#),
                "Private access must appear in JSON: {json}"
            );
            let rt: Metric = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.access, AccessModifier::Private);
        }

        #[test]
        fn metric_with_access_public_omits_field() {
            let met = Metric {
                name: "revenue".to_string(),
                expr: "SUM(amount)".to_string(),
                source_table: None,
                output_type: None,
                using_relationships: vec![],
                comment: None,
                synonyms: vec![],
                access: AccessModifier::Public,
                non_additive_by: vec![],
                window_spec: None,
                tags: Vec::new(),
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                !json.contains("access"),
                "Public access (default) should be omitted from JSON: {json}"
            );
            // Also verify empty synonyms omitted
            assert!(
                !json.contains("synonyms"),
                "Empty synonyms should be omitted from JSON: {json}"
            );
            // Also verify None comment omitted
            assert!(
                !json.contains("comment"),
                "None comment should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn dimension_with_comment_and_synonyms_roundtrips() {
            let dim = Dimension {
                name: "region".to_string(),
                expr: "region".to_string(),
                source_table: None,
                output_type: None,
                comment: Some("Geographic region".to_string()),
                synonyms: vec!["area".to_string(), "territory".to_string()],
                is_filter: false,
                tags: Vec::new(),
                cortex_search_service: None,
                is_enum: false,
                sample_values: Vec::new(),
            };
            let json = serde_json::to_string(&dim).unwrap();
            assert!(
                json.contains(r#""comment":"Geographic region""#),
                "comment in JSON: {json}"
            );
            assert!(
                json.contains(r#""synonyms":["area","territory"]"#),
                "synonyms in JSON: {json}"
            );
            let rt: Dimension = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.comment.as_deref(), Some("Geographic region"));
            assert_eq!(rt.synonyms, vec!["area", "territory"]);
        }

        #[test]
        fn table_ref_with_metadata_roundtrips() {
            let tr = TableRef {
                alias: "o".to_string(),
                table: "orders".to_string(),
                definition: None,
                pk_columns: vec!["id".to_string()],
                unique_constraints: vec![],
                comment: Some("Main orders table".to_string()),
                synonyms: vec!["order_facts".to_string()],
                tags: Vec::new(),
                distinct_ranges: vec![],
            };
            let json = serde_json::to_string(&tr).unwrap();
            assert!(
                json.contains(r#""comment":"Main orders table""#),
                "comment in JSON: {json}"
            );
            assert!(
                json.contains(r#""synonyms":["order_facts"]"#),
                "synonyms in JSON: {json}"
            );
            let rt: TableRef = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.comment.as_deref(), Some("Main orders table"));
            assert_eq!(rt.synonyms, vec!["order_facts"]);
        }

        #[test]
        fn fact_with_access_and_metadata_roundtrips() {
            let fact = Fact {
                name: "unit_price".to_string(),
                expr: "price / qty".to_string(),
                source_table: Some("o".to_string()),
                output_type: None,
                comment: Some("Price per unit".to_string()),
                synonyms: vec!["price_per_item".to_string()],
                is_filter: false,
                access: AccessModifier::Private,
                tags: Vec::new(),
                sample_values: Vec::new(),
            };
            let json = serde_json::to_string(&fact).unwrap();
            assert!(
                json.contains(r#""access":"Private""#),
                "access in JSON: {json}"
            );
            assert!(
                json.contains(r#""comment":"Price per unit""#),
                "comment in JSON: {json}"
            );
            let rt: Fact = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.access, AccessModifier::Private);
            assert_eq!(rt.comment.as_deref(), Some("Price per unit"));
            assert_eq!(rt.synonyms, vec!["price_per_item"]);
        }

        #[test]
        fn view_level_comment_roundtrips() {
            let def = SemanticViewDefinition {
                comment: Some("Revenue analytics view".to_string()),
                ..Default::default()
            };
            let json = serde_json::to_string(&def).unwrap();
            assert!(
                json.contains(r#""comment":"Revenue analytics view""#),
                "view comment in JSON: {json}"
            );
            let rt = SemanticViewDefinition::from_json("orders", &json).unwrap();
            assert_eq!(rt.comment.as_deref(), Some("Revenue analytics view"));
        }
    }

    mod phase47_non_additive_tests {
        use super::*;

        #[test]
        fn sort_order_default_is_asc() {
            assert_eq!(SortOrder::default(), SortOrder::Asc);
        }

        #[test]
        fn nulls_order_default_is_last() {
            assert_eq!(NullsOrder::default(), NullsOrder::Last);
        }

        #[test]
        fn sort_order_is_default() {
            assert!(SortOrder::Asc.is_default());
            assert!(!SortOrder::Desc.is_default());
        }

        #[test]
        fn nulls_order_is_default() {
            assert!(NullsOrder::Last.is_default());
            assert!(!NullsOrder::First.is_default());
        }

        #[test]
        fn non_additive_dim_with_defaults_skips_order_and_nulls() {
            let nad = NonAdditiveDim {
                dimension: "date_dim".to_string(),
                order: SortOrder::Asc,
                nulls: NullsOrder::Last,
            };
            let json = serde_json::to_string(&nad).unwrap();
            assert!(
                !json.contains("order"),
                "Default order (Asc) should be omitted: {json}"
            );
            assert!(
                !json.contains("nulls"),
                "Default nulls (Last) should be omitted: {json}"
            );
        }

        #[test]
        fn non_additive_dim_with_non_defaults_includes_fields() {
            let nad = NonAdditiveDim {
                dimension: "date_dim".to_string(),
                order: SortOrder::Desc,
                nulls: NullsOrder::First,
            };
            let json = serde_json::to_string(&nad).unwrap();
            assert!(
                json.contains(r#""order":"Desc""#),
                "Desc order should appear in JSON: {json}"
            );
            assert!(
                json.contains(r#""nulls":"First""#),
                "First nulls should appear in JSON: {json}"
            );
            // Roundtrip
            let rt: NonAdditiveDim = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.order, SortOrder::Desc);
            assert_eq!(rt.nulls, NullsOrder::First);
        }

        #[test]
        fn metric_without_non_additive_by_deserializes_with_empty_vec() {
            // Backward compat: pre-v0.6.0 JSON without non_additive_by field
            let json = r#"{"name":"revenue","expr":"SUM(amount)"}"#;
            let met: Metric = serde_json::from_str(json).unwrap();
            assert!(
                met.non_additive_by.is_empty(),
                "non_additive_by should default to [] for old JSON"
            );
        }

        #[test]
        fn metric_with_empty_non_additive_by_omits_field() {
            let met = Metric {
                name: "revenue".to_string(),
                expr: "SUM(amount)".to_string(),
                non_additive_by: vec![],
                ..Default::default()
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                !json.contains("non_additive_by"),
                "Empty non_additive_by should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn metric_with_non_additive_by_roundtrips() {
            let met = Metric {
                name: "balance".to_string(),
                expr: "SUM(amount)".to_string(),
                source_table: Some("a".to_string()),
                non_additive_by: vec![
                    NonAdditiveDim {
                        dimension: "date_dim".to_string(),
                        order: SortOrder::Desc,
                        nulls: NullsOrder::First,
                    },
                    NonAdditiveDim {
                        dimension: "account".to_string(),
                        order: SortOrder::Asc,
                        nulls: NullsOrder::Last,
                    },
                ],
                ..Default::default()
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                json.contains("non_additive_by"),
                "non_additive_by with entries should appear in JSON: {json}"
            );
            let rt: Metric = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.non_additive_by.len(), 2);
            assert_eq!(rt.non_additive_by[0].dimension, "date_dim");
            assert_eq!(rt.non_additive_by[0].order, SortOrder::Desc);
            assert_eq!(rt.non_additive_by[0].nulls, NullsOrder::First);
            assert_eq!(rt.non_additive_by[1].dimension, "account");
            assert_eq!(rt.non_additive_by[1].order, SortOrder::Asc);
            assert_eq!(rt.non_additive_by[1].nulls, NullsOrder::Last);
        }
    }

    mod window_spec_tests {
        use super::*;

        #[test]
        fn window_spec_roundtrip_serde() {
            let ws = WindowSpec {
                window_function: "AVG".to_string(),
                inner_metric: "total_qty".to_string(),
                extra_args: vec![],
                excluding_dims: vec!["date_dim".to_string()],
                partition_dims: vec![],
                order_by: vec![WindowOrderBy {
                    expr: "date_dim".to_string(),
                    order: SortOrder::Asc,
                    nulls: NullsOrder::Last,
                }],
                frame_clause: None,
            };
            let json = serde_json::to_string(&ws).unwrap();
            let rt: WindowSpec = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.window_function, "AVG");
            assert_eq!(rt.inner_metric, "total_qty");
            assert_eq!(rt.excluding_dims, vec!["date_dim"]);
            assert_eq!(rt.order_by.len(), 1);
            assert_eq!(rt.order_by[0].expr, "date_dim");
            assert!(rt.frame_clause.is_none());
        }

        #[test]
        fn metric_without_window_spec_deserializes_from_old_json() {
            // Backward compat: pre-Phase 48 JSON has no window_spec field
            let json = r#"{"name":"revenue","expr":"SUM(amount)"}"#;
            let met: Metric = serde_json::from_str(json).unwrap();
            assert!(met.window_spec.is_none());
            assert!(!met.is_window());
        }

        #[test]
        fn window_spec_full_roundtrip() {
            let ws = WindowSpec {
                window_function: "LAG".to_string(),
                inner_metric: "balance".to_string(),
                extra_args: vec!["30".to_string()],
                excluding_dims: vec!["region".to_string(), "status".to_string()],
                partition_dims: vec![],
                order_by: vec![
                    WindowOrderBy {
                        expr: "date_dim".to_string(),
                        order: SortOrder::Desc,
                        nulls: NullsOrder::First,
                    },
                    WindowOrderBy {
                        expr: "account".to_string(),
                        order: SortOrder::Asc,
                        nulls: NullsOrder::Last,
                    },
                ],
                frame_clause: Some(
                    "RANGE BETWEEN INTERVAL '6 days' PRECEDING AND CURRENT ROW".to_string(),
                ),
            };
            let json = serde_json::to_string(&ws).unwrap();
            let rt: WindowSpec = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.window_function, "LAG");
            assert_eq!(rt.inner_metric, "balance");
            assert_eq!(rt.extra_args, vec!["30"]);
            assert_eq!(rt.excluding_dims, vec!["region", "status"]);
            assert_eq!(rt.order_by.len(), 2);
            assert_eq!(rt.order_by[0].expr, "date_dim");
            assert_eq!(rt.order_by[0].order, SortOrder::Desc);
            assert_eq!(rt.order_by[0].nulls, NullsOrder::First);
            assert_eq!(rt.order_by[1].expr, "account");
            assert_eq!(rt.order_by[1].order, SortOrder::Asc);
            assert_eq!(rt.order_by[1].nulls, NullsOrder::Last);
            assert_eq!(
                rt.frame_clause.as_deref(),
                Some("RANGE BETWEEN INTERVAL '6 days' PRECEDING AND CURRENT ROW")
            );
        }

        #[test]
        fn window_order_by_non_default_sort_nulls_roundtrips() {
            let wob = WindowOrderBy {
                expr: "ts".to_string(),
                order: SortOrder::Desc,
                nulls: NullsOrder::First,
            };
            let json = serde_json::to_string(&wob).unwrap();
            assert!(json.contains("\"order\":\"Desc\""));
            assert!(json.contains("\"nulls\":\"First\""));
            let rt: WindowOrderBy = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.order, SortOrder::Desc);
            assert_eq!(rt.nulls, NullsOrder::First);
        }

        #[test]
        fn metric_with_empty_window_spec_omits_field() {
            let met = Metric {
                name: "revenue".to_string(),
                expr: "SUM(amount)".to_string(),
                window_spec: None,
                ..Default::default()
            };
            let json = serde_json::to_string(&met).unwrap();
            assert!(
                !json.contains("window_spec"),
                "None window_spec should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn metric_is_window_returns_true_when_set() {
            let met = Metric {
                name: "avg_qty_7d".to_string(),
                expr: "AVG(total_qty) OVER (...)".to_string(),
                window_spec: Some(WindowSpec {
                    window_function: "AVG".to_string(),
                    inner_metric: "total_qty".to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            };
            assert!(met.is_window());
        }
    }

    mod yaml_tests {
        use super::*;

        #[test]
        fn minimal_yaml_deserializes() {
            let yaml = "tables:\n  - alias: o\n    table: orders\ndimensions:\n  - name: region\n    expr: region\nmetrics:\n  - name: revenue\n    expr: SUM(amount)\n";
            let def = SemanticViewDefinition::from_yaml("orders", yaml).unwrap();
            assert_eq!(def.base_table(), "o");
            assert_eq!(def.dimensions.len(), 1);
            assert_eq!(def.dimensions[0].name, "region");
            assert_eq!(def.dimensions[0].expr, "region");
            assert_eq!(def.metrics.len(), 1);
            assert_eq!(def.metrics[0].name, "revenue");
            assert_eq!(def.metrics[0].expr, "SUM(amount)");
        }

        #[test]
        fn full_yaml_all_fields() {
            let yaml = r#"
base_table: orders
tables:
  - alias: o
    table: orders
    pk_columns:
      - id
    unique_constraints:
      - - email
      - - first_name
        - last_name
    comment: Main orders table
    synonyms:
      - order_facts
  - alias: c
    table: customers
    pk_columns:
      - id
joins:
  - table: c
    from_alias: o
    fk_columns:
      - customer_id
    ref_columns:
      - id
    name: order_to_customer
    cardinality: ManyToOne
facts:
  - name: unit_price
    expr: "o.price / o.qty"
    source_table: o
    output_type: DOUBLE
    comment: Price per unit
    synonyms:
      - price_per_item
    access: Private
dimensions:
  - name: region
    expr: o.region
    source_table: o
    output_type: VARCHAR
    comment: Geographic region
    synonyms:
      - area
      - territory
metrics:
  - name: revenue
    expr: SUM(o.amount)
    source_table: o
    output_type: "DECIMAL(18,2)"
    comment: Total revenue
    synonyms:
      - total_revenue
    access: Public
    using_relationships:
      - order_to_customer
  - name: balance
    expr: SUM(o.amount)
    source_table: o
    non_additive_by:
      - dimension: date_dim
        order: Desc
        nulls: First
  - name: avg_qty_7d
    expr: AVG(total_qty)
    window_spec:
      window_function: AVG
      inner_metric: total_qty
      excluding_dims:
        - date_dim
      order_by:
        - expr: date_dim
          order: Asc
          nulls: Last
      frame_clause: "RANGE BETWEEN INTERVAL '6 days' PRECEDING AND CURRENT ROW"
comment: Revenue analytics view
"#;
            let def = SemanticViewDefinition::from_yaml("orders", yaml).unwrap();
            // Tables
            assert_eq!(def.tables.len(), 2);
            assert_eq!(def.tables[0].alias, "o");
            assert_eq!(def.tables[0].table, "orders");
            assert_eq!(def.tables[0].pk_columns, vec!["id"]);
            assert_eq!(def.tables[0].unique_constraints.len(), 2);
            assert_eq!(def.tables[0].comment.as_deref(), Some("Main orders table"));
            assert_eq!(def.tables[0].synonyms, vec!["order_facts"]);
            // Joins
            assert_eq!(def.joins.len(), 1);
            assert_eq!(def.joins[0].table, "c");
            assert_eq!(def.joins[0].from_alias, "o");
            assert_eq!(def.joins[0].fk_columns, vec!["customer_id"]);
            assert_eq!(def.joins[0].ref_columns, vec!["id"]);
            assert_eq!(def.joins[0].name.as_deref(), Some("order_to_customer"));
            assert_eq!(def.joins[0].cardinality, Cardinality::ManyToOne);
            // Facts
            assert_eq!(def.facts.len(), 1);
            assert_eq!(def.facts[0].name, "unit_price");
            assert_eq!(def.facts[0].access, AccessModifier::Private);
            assert_eq!(def.facts[0].comment.as_deref(), Some("Price per unit"));
            assert_eq!(def.facts[0].synonyms, vec!["price_per_item"]);
            // Dimensions
            assert_eq!(def.dimensions.len(), 1);
            assert_eq!(def.dimensions[0].source_table.as_deref(), Some("o"));
            assert_eq!(def.dimensions[0].output_type.as_deref(), Some("VARCHAR"));
            assert_eq!(
                def.dimensions[0].comment.as_deref(),
                Some("Geographic region")
            );
            assert_eq!(def.dimensions[0].synonyms, vec!["area", "territory"]);
            // Metrics
            assert_eq!(def.metrics.len(), 3);
            assert_eq!(def.metrics[0].access, AccessModifier::Public);
            assert_eq!(
                def.metrics[0].using_relationships,
                vec!["order_to_customer"]
            );
            assert_eq!(def.metrics[0].comment.as_deref(), Some("Total revenue"));
            assert_eq!(def.metrics[0].synonyms, vec!["total_revenue"]);
            // Semi-additive metric
            assert_eq!(def.metrics[1].non_additive_by.len(), 1);
            assert_eq!(def.metrics[1].non_additive_by[0].dimension, "date_dim");
            assert_eq!(def.metrics[1].non_additive_by[0].order, SortOrder::Desc);
            assert_eq!(def.metrics[1].non_additive_by[0].nulls, NullsOrder::First);
            // Window metric
            let ws = def.metrics[2].window_spec.as_ref().unwrap();
            assert_eq!(ws.window_function, "AVG");
            assert_eq!(ws.inner_metric, "total_qty");
            assert_eq!(ws.excluding_dims, vec!["date_dim"]);
            assert_eq!(ws.order_by.len(), 1);
            assert_eq!(ws.order_by[0].expr, "date_dim");
            assert_eq!(ws.order_by[0].order, SortOrder::Asc);
            assert_eq!(ws.order_by[0].nulls, NullsOrder::Last);
            assert!(ws
                .frame_clause
                .as_deref()
                .unwrap()
                .contains("RANGE BETWEEN"));
            // View-level comment
            assert_eq!(def.comment.as_deref(), Some("Revenue analytics view"));
        }

        #[test]
        fn optional_fields_default_when_omitted() {
            let yaml = "base_table: t\ndimensions: []\nmetrics: []\n";
            let def = SemanticViewDefinition::from_yaml("test", yaml).unwrap();
            assert!(def.tables.is_empty());
            assert!(def.joins.is_empty());
            assert!(def.facts.is_empty());
            assert!(def.created_on.is_none());
            assert!(def.database_name.is_none());
            assert!(def.schema_name.is_none());
            assert!(def.comment.is_none());
        }

        #[test]
        fn enum_variants_roundtrip_yaml() {
            // AccessModifier::Private
            let yaml = "base_table: t\ndimensions: []\nmetrics:\n  - name: m\n    expr: SUM(x)\n    access: Private\n";
            let def = SemanticViewDefinition::from_yaml("test", yaml).unwrap();
            assert_eq!(def.metrics[0].access, AccessModifier::Private);

            // Cardinality::OneToOne
            let yaml2 = "base_table: t\ndimensions: []\nmetrics: []\njoins:\n  - table: c\n    cardinality: OneToOne\n";
            let def2 = SemanticViewDefinition::from_yaml("test", yaml2).unwrap();
            assert_eq!(def2.joins[0].cardinality, Cardinality::OneToOne);
        }

        #[test]
        fn yaml_json_produce_identical_structs() {
            let yaml = "base_table: orders\ndimensions:\n  - name: region\n    expr: region\nmetrics:\n  - name: revenue\n    expr: SUM(amount)\n";
            let json = r#"{"base_table":"orders","dimensions":[{"name":"region","expr":"region"}],"metrics":[{"name":"revenue","expr":"SUM(amount)"}]}"#;
            let from_yaml = SemanticViewDefinition::from_yaml("test", yaml).unwrap();
            let from_json = SemanticViewDefinition::from_json("test", json).unwrap();
            assert_eq!(from_yaml, from_json);
        }

        #[test]
        fn invalid_yaml_syntax_returns_error_with_name() {
            let result = SemanticViewDefinition::from_yaml("my_view", "{{invalid yaml");
            assert!(result.is_err());
            let err = result.unwrap_err();
            assert!(
                err.contains("my_view"),
                "error should contain view name: {err}"
            );
            assert!(
                err.contains("invalid YAML definition"),
                "error should contain prefix: {err}"
            );
        }

        #[test]
        fn size_cap_rejects_oversized_input() {
            let oversized = "a".repeat(1_048_577); // 1 byte over cap
            let result = SemanticViewDefinition::from_yaml_with_size_cap("big", &oversized);
            assert!(result.is_err());
            let err = result.unwrap_err();
            assert!(err.contains("exceeds size limit"), "error: {err}");
            assert!(
                err.contains("1048577 bytes"),
                "should contain actual size: {err}"
            );
            assert!(
                err.contains("1048576 byte cap"),
                "should contain cap: {err}"
            );
        }

        #[test]
        fn size_cap_accepts_exactly_1mb() {
            // Build a valid YAML string padded to exactly 1MB
            let prefix = "base_table: t\ntables:\n  - alias: t\n    table: t\ndimensions:\n  - name: d\n    expr: t.d\n    source_table: t\nmetrics: []\n# ";
            let pad_len = SemanticViewDefinition::YAML_SIZE_CAP - prefix.len();
            let padded = format!("{prefix}{}", "x".repeat(pad_len));
            assert_eq!(padded.len(), SemanticViewDefinition::YAML_SIZE_CAP);
            let result = SemanticViewDefinition::from_yaml_with_size_cap("test", &padded);
            assert!(
                result.is_ok(),
                "exactly 1MB should be accepted: {}",
                result.unwrap_err()
            );
        }

        #[test]
        fn unknown_fields_accepted_in_yaml() {
            let yaml = "base_table: t\ndimensions: []\nmetrics: []\nextra_field: surprise\n";
            assert!(
                SemanticViewDefinition::from_yaml("test", yaml).is_ok(),
                "unknown fields must not cause rejection (no deny_unknown_fields)"
            );
        }

        #[test]
        fn yaml_json_roundtrip_via_serialize() {
            // Build a struct, serialize to both formats, deserialize both, assert equal
            let def = SemanticViewDefinition {
                dimensions: vec![Dimension {
                    name: "region".to_string(),
                    expr: "region".to_string(),
                    ..Default::default()
                }],
                metrics: vec![Metric {
                    name: "revenue".to_string(),
                    expr: "SUM(amount)".to_string(),
                    access: AccessModifier::Private,
                    ..Default::default()
                }],
                facts: vec![Fact {
                    name: "unit_price".to_string(),
                    expr: "price / qty".to_string(),
                    access: AccessModifier::Private,
                    ..Default::default()
                }],
                comment: Some("test view".to_string()),
                ..Default::default()
            };
            let json_str = serde_json::to_string(&def).unwrap();
            let yaml_str = yaml_serde::to_string(&def).unwrap();

            let from_json = SemanticViewDefinition::from_json("test", &json_str).unwrap();
            let from_yaml = SemanticViewDefinition::from_yaml("test", &yaml_str).unwrap();
            assert_eq!(from_json, from_yaml);
        }
    }

    mod phase54_materialization_tests {
        use super::*;

        #[test]
        fn materialization_json_roundtrip() {
            let mat = Materialization {
                columns: Vec::new(),
                name: "daily_rev".to_string(),
                table: "daily_revenue_agg".to_string(),
                dimensions: vec!["region".to_string()],
                metrics: vec!["revenue".to_string(), "order_count".to_string()],
            };
            let json = serde_json::to_string(&mat).unwrap();
            let rt: Materialization = serde_json::from_str(&json).unwrap();
            assert_eq!(rt.name, "daily_rev");
            assert_eq!(rt.table, "daily_revenue_agg");
            assert_eq!(rt.dimensions, vec!["region"]);
            assert_eq!(rt.metrics, vec!["revenue", "order_count"]);
        }

        #[test]
        fn materialization_yaml_roundtrip() {
            let mat = Materialization {
                columns: Vec::new(),
                name: "daily_rev".to_string(),
                table: "catalog.schema.daily_revenue_agg".to_string(),
                dimensions: vec!["region".to_string()],
                metrics: vec!["revenue".to_string()],
            };
            let yaml_str = yaml_serde::to_string(&mat).unwrap();
            let rt: Materialization = yaml_serde::from_str(&yaml_str).unwrap();
            assert_eq!(rt.name, "daily_rev");
            assert_eq!(rt.table, "catalog.schema.daily_revenue_agg");
            assert_eq!(rt.dimensions, vec!["region"]);
            assert_eq!(rt.metrics, vec!["revenue"]);
        }

        #[test]
        fn definition_with_materializations_json_roundtrip() {
            let def = SemanticViewDefinition {
                dimensions: vec![Dimension {
                    name: "region".to_string(),
                    expr: "region".to_string(),
                    ..Default::default()
                }],
                metrics: vec![Metric {
                    name: "revenue".to_string(),
                    expr: "SUM(amount)".to_string(),
                    ..Default::default()
                }],
                materializations: vec![Materialization {
                    columns: Vec::new(),
                    name: "daily_rev".to_string(),
                    table: "daily_revenue_agg".to_string(),
                    dimensions: vec!["region".to_string()],
                    metrics: vec!["revenue".to_string()],
                }],
                ..Default::default()
            };
            let json = serde_json::to_string(&def).unwrap();
            assert!(
                json.contains("materializations"),
                "materializations should appear in JSON: {json}"
            );
            let rt = SemanticViewDefinition::from_json("test", &json).unwrap();
            assert_eq!(rt.materializations.len(), 1);
            assert_eq!(rt.materializations[0].name, "daily_rev");
            assert_eq!(rt.materializations[0].table, "daily_revenue_agg");
            assert_eq!(rt.materializations[0].dimensions, vec!["region"]);
            assert_eq!(rt.materializations[0].metrics, vec!["revenue"]);
        }

        #[test]
        fn old_json_without_materializations_deserializes_to_empty_vec() {
            // Backward compat: pre-v0.7.0 JSON without materializations field
            let json = r#"{"base_table":"orders","dimensions":[],"metrics":[]}"#;
            let def = SemanticViewDefinition::from_json("test", json).unwrap();
            assert!(
                def.materializations.is_empty(),
                "materializations should default to [] for old JSON"
            );
        }

        #[test]
        fn empty_materializations_omitted_from_json() {
            let def = SemanticViewDefinition {
                materializations: vec![],
                ..Default::default()
            };
            let json = serde_json::to_string(&def).unwrap();
            assert!(
                !json.contains("materializations"),
                "Empty materializations should be omitted from JSON: {json}"
            );
        }

        #[test]
        fn yaml_and_json_with_materializations_produce_identical_structs() {
            let yaml = r#"
base_table: orders
dimensions:
  - name: region
    expr: region
metrics:
  - name: revenue
    expr: SUM(amount)
materializations:
  - name: daily_rev
    table: daily_revenue_agg
    dimensions:
      - region
    metrics:
      - revenue
"#;
            let from_yaml = SemanticViewDefinition::from_yaml("test", yaml).unwrap();

            let json = serde_json::to_string(&from_yaml).unwrap();
            let from_json = SemanticViewDefinition::from_json("test", &json).unwrap();
            assert_eq!(from_yaml, from_json);
        }

        #[test]
        fn materialization_empty_dims_and_metrics_omitted_from_json() {
            let mat = Materialization {
                columns: Vec::new(),
                name: "test".to_string(),
                table: "t".to_string(),
                dimensions: vec![],
                metrics: vec![],
            };
            let json = serde_json::to_string(&mat).unwrap();
            assert!(
                !json.contains("dimensions"),
                "Empty dimensions should be omitted from Materialization JSON: {json}"
            );
            assert!(
                !json.contains("metrics"),
                "Empty metrics should be omitted from Materialization JSON: {json}"
            );
        }
    }
}
