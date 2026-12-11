//! Members of different tables that share a name (Snowflake parity).
//!
//! Snowflake scopes a dimension, fact or metric name to its logical table:
//! `o.region` and `c.region` can both be declared, and a query, a `WHERE`
//! predicate or a derived metric that names `region` bare is refused as
//! ambiguous (Snowflake's 010242 and 000904), while `o.region` picks one. A
//! table's own expressions read a bare name as that table's member, and a
//! name the table does not hold as its column.
//!
//! The rest of the extension keys members by name, one name per view. So
//! rather than teach every lookup a second key, this module lowers a view
//! whose members share names into one where they do not: each member whose
//! name is on more than one table takes the internal name `"<table>.<name>"`
//! (one quoted identifier; with a `~2` suffix should a member already be
//! declared under that quoted name), and every reference to it is
//! rewritten to that name: `o.region` anywhere becomes `o."o.region"`, and a
//! bare `region` in one of `o`'s own expressions becomes `"o.region"`. The
//! references keep their shape (qualified or bare), so every later step reads
//! them as it read them before.
//!
//! The query paths lower the stored definition, and the request with
//! [`SharedNames::lower_query_text`], before anything else reads them; the
//! stored definition keeps the names as declared, so `SHOW`, `DESCRIBE` and
//! `GET_DDL` show them as written. [`SharedNames::display`] gives a query's
//! output column its declared name back.
//!
//! A view with no shared name is returned unchanged, so this pass costs
//! nothing for one.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::expr_tokens::IdentRef;
use crate::ident::normalize_ident_part;
use crate::model::SemanticViewDefinition;

use super::resolution::quote_ident;
use super::types::{DimensionName, FactName, MetricName, QueryRequest};

/// The logical value of a one-part identifier as stored (`"Region"` ->
/// `Region`, `region` -> `region`); the text itself when it is not one part.
fn logical(raw: &str) -> String {
    match crate::ident::parse_qualified_identifier(raw.trim()) {
        Ok(mut parts) if parts.len() == 1 => parts.pop().unwrap_or_default(),
        _ => raw.trim().to_string(),
    }
}

/// The table a member belongs to, as declared (`o`): its `source_table`, or
/// the first table for a dimension or fact declared without one. `None` for
/// a member of no table: a view-level (derived) metric, or an LOD fact or
/// dimension declared without a table (Phase 8.5).
fn owner<'a>(
    def: &'a SemanticViewDefinition,
    source: Option<&'a str>,
    tableless: bool,
) -> Option<&'a str> {
    match source {
        Some(table) => Some(table),
        None if tableless => None,
        None => def.tables.first().map(|t| t.alias.as_str()),
    }
}

/// Which list of the definition a member is declared in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemberKind {
    Dimension,
    Fact,
    Metric,
}

impl std::fmt::Display for MemberKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Dimension => "dimension",
            Self::Fact => "fact",
            Self::Metric => "metric",
        })
    }
}

/// Each member as `(name, table, kind)`, its table as [`owner`] gives it:
/// the dimensions, then the facts, then the metrics, each in declared order.
pub(crate) fn members(def: &SemanticViewDefinition) -> Vec<(&str, Option<&str>, MemberKind)> {
    let dims = def.dimensions.iter().map(|d| {
        let lod = crate::graph::lod::is_lod_dimension(d);
        (
            d.name.as_str(),
            owner(def, d.source_table.as_deref(), lod),
            MemberKind::Dimension,
        )
    });
    let facts = def.facts.iter().map(|f| {
        let lod = crate::graph::lod::is_lod_fact(f);
        (
            f.name.as_str(),
            owner(def, f.source_table.as_deref(), lod),
            MemberKind::Fact,
        )
    });
    let metrics = def.metrics.iter().map(|m| {
        (
            m.name.as_str(),
            owner(def, m.source_table.as_deref(), true),
            MemberKind::Metric,
        )
    });
    dims.chain(facts).chain(metrics).collect()
}

/// One table's member of a shared name.
#[derive(Debug, Clone)]
struct Holder {
    /// The table, as declared.
    table: String,
    /// The member's internal name, quoted: `"o.region"`.
    internal: String,
    kind: MemberKind,
}

/// What reads an expression, which decides which names in it are members.
/// A name read as a column keeps its text, so it still names the column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// A query, a list of member names, or a member of no table: every name
    /// of a member is that member.
    Members,
    /// A dimension's or a fact's expression: a fact or a dimension, of its
    /// own table or, named with its table, of another (`graph::dim_refs`,
    /// Snowflake fixture `refs`). Its own name is its column.
    Dimension,
    /// A table metric's expression: any member (fixture `refs` M1, X1).
    Metric,
}

impl Reader {
    /// Whether this reader reads a reference to a member of `kind` as that
    /// member.
    fn reads(self, kind: MemberKind) -> bool {
        match self {
            Self::Members | Self::Metric => true,
            Self::Dimension => kind != MemberKind::Metric,
        }
    }
}

/// How a reference reads once the view is lowered.
enum Lowered {
    /// As written: it names no shared member.
    Keep,
    /// This text in place of the reference, which names a member of `kind`.
    To { text: String, kind: MemberKind },
    /// A bare shared name the reader cannot place (its name key).
    Ambiguous(String),
    /// A member's internal name written as one identifier (as written),
    /// which names no member.
    Internal(String),
}

/// A reference [`SharedNames::lower_refs`] cannot place.
enum Unplaced {
    /// A bare shared name (its name key).
    Ambiguous(String),
    /// An internal name written as one identifier (as written).
    Internal(String),
}

/// The members whose names are on more than one table.
#[derive(Debug, Default)]
pub struct SharedNames {
    /// Name key -> table key -> that table's member.
    by_name: HashMap<String, BTreeMap<String, Holder>>,
    /// The key of each internal name -> the member's table as declared and
    /// its declared name, logical (`"o.region"` -> (`o`, `region`)).
    display: HashMap<String, (String, String)>,
    /// Every table alias, as a key.
    tables: HashSet<String>,
}

impl SharedNames {
    /// The shared names of `def`, or `None` when no name is on two tables.
    #[must_use]
    pub fn of(def: &SemanticViewDefinition) -> Option<Self> {
        let mut by_name: HashMap<String, BTreeMap<String, (String, String, MemberKind)>> =
            HashMap::new();
        for (name, table, kind) in members(def) {
            let Some(table) = table else { continue };
            by_name
                .entry(normalize_ident_part(name))
                .or_default()
                .entry(normalize_ident_part(table))
                .or_insert_with(|| (table.to_string(), name.to_string(), kind));
        }
        by_name.retain(|_, on| on.len() > 1);
        if by_name.is_empty() {
            return None;
        }
        // An internal name must be no member's name: a table may also hold a
        // member declared `"o.region"` (quoted, one identifier). Nor any
        // column's, so that the one-identifier spelling, which names no
        // member, never names a column either (`Lowered::Internal`).
        let mut taken: HashSet<String> = members(def)
            .into_iter()
            .map(|(name, _, _)| normalize_ident_part(name))
            .chain(
                def.table_columns
                    .values()
                    .flatten()
                    .map(|c| normalize_ident_part(&quote_ident(c))),
            )
            .collect();
        let mut fresh = |table: &str, name: &str| -> String {
            let base = format!("{}.{}", logical(table), logical(name));
            let mut internal = quote_ident(&base);
            let mut n = 2;
            while !taken.insert(normalize_ident_part(&internal)) {
                internal = quote_ident(&format!("{base}~{n}"));
                n += 1;
            }
            internal
        };
        // In a fixed order, so the internal names do not depend on hashing.
        let mut by_name: Vec<_> = by_name.into_iter().collect();
        by_name.sort_by(|a, b| a.0.cmp(&b.0));
        let mut display = HashMap::new();
        let by_name = by_name
            .into_iter()
            .map(|(key, on)| {
                let on = on
                    .into_iter()
                    .map(|(table_key, (table, name, kind))| {
                        let internal = fresh(&table, &name);
                        display.insert(
                            normalize_ident_part(&internal),
                            (table.clone(), logical(&name)),
                        );
                        (
                            table_key,
                            Holder {
                                table,
                                internal,
                                kind,
                            },
                        )
                    })
                    .collect();
                (key, on)
            })
            .collect();
        Some(Self {
            by_name,
            display,
            tables: def
                .tables
                .iter()
                .map(|t| normalize_ident_part(&t.alias))
                .collect(),
        })
    }

    /// The internal name of table `table_key`'s member named `name_key`.
    fn internal(&self, table_key: &str, name_key: &str) -> Option<&str> {
        self.holder(table_key, name_key)
            .map(|h| h.internal.as_str())
    }

    /// Table `table_key`'s member named `name_key`.
    fn holder(&self, table_key: &str, name_key: &str) -> Option<&Holder> {
        self.by_name.get(name_key)?.get(table_key)
    }

    /// The name key of `name` when it is a bare shared name that `table`
    /// holds no member of, which a name list of a member of `table` cannot
    /// place.
    fn foreign_bare_name(&self, name: &str, table: Option<&str>) -> Option<String> {
        let parts = crate::ident::parse_qualified_identifier_with_quoting(name).ok()?;
        let [(part, quoted)] = parts.as_slice() else {
            return None;
        };
        let key = part_key(part, *quoted);
        let on = self.by_name.get(&key)?;
        let own = table.map(normalize_ident_part);
        (!own.is_some_and(|t| on.contains_key(&t))).then_some(key)
    }

    /// Each shared member as `((table key, name key), internal name)`.
    pub fn renames(&self) -> impl Iterator<Item = ((String, String), &str)> + '_ {
        self.by_name.iter().flat_map(|(name_key, on)| {
            on.iter().map(move |(table_key, h)| {
                ((table_key.clone(), name_key.clone()), h.internal.as_str())
            })
        })
    }

    /// The tables, as declared, that hold a member named `key`.
    fn tables_of(&self, key: &str) -> Vec<String> {
        self.by_name.get(key).map_or_else(Vec::new, |on| {
            on.values().map(|h| h.table.clone()).collect()
        })
    }

    /// The declared name of the member an expansion column `column` (an
    /// internal name, unquoted: `o.region`) stands for, or `None` when
    /// `column` is no shared member's.
    #[must_use]
    pub fn display(&self, column: &str) -> Option<&str> {
        self.display
            .get(&normalize_ident_part(&quote_ident(column)))
            .map(|(_, name)| name.as_str())
    }

    /// The declared name of the member stored as `stored` (an internal
    /// name, `"o.region"`), or `None` when `stored` is no internal name.
    #[must_use]
    pub fn declared(&self, stored: &str) -> Option<&str> {
        self.display
            .get(&normalize_ident_part(stored))
            .map(|(_, name)| name.as_str())
    }

    /// A message naming the first two members of one declared name that a
    /// materialization of `lowered` (the view with its shared names lowered)
    /// lists (`o.region`, `c.region`): its table holds one column per
    /// declared name, so no table could serve both. `None` when there is none.
    #[must_use]
    pub fn materialization_column_clash(&self, lowered: &SemanticViewDefinition) -> Option<String> {
        for mat in &lowered.materializations {
            let mut seen: Vec<(String, &str)> = Vec::new();
            for stored in mat.dimensions.iter().chain(&mat.metrics) {
                let Some(declared) = self.declared(stored) else {
                    continue;
                };
                let key = normalize_ident_part(declared);
                let first = seen.iter().find(|(k, s)| {
                    *k == key && normalize_ident_part(s) != normalize_ident_part(stored)
                });
                if let Some((_, first)) = first {
                    let written = |s: &str| self.written(s).unwrap_or_else(|| s.to_string());
                    return Some(format!(
                        "materialization '{}' names {} and {}, which its table would hold in one \
                         column '{declared}'; list them in separate materializations",
                        mat.name,
                        written(first),
                        written(stored),
                    ));
                }
                seen.push((key, stored));
            }
        }
        None
    }

    /// The stored name, in the lowered view, of the member `reference` (a
    /// name as a statement writes it, `o.region`) names: its internal name
    /// for a shared member named with its table, `reference` itself for any
    /// other.
    ///
    /// # Errors
    ///
    /// `reference` is a shared name written bare, or a member's internal
    /// name as one identifier.
    pub fn stored_name(&self, reference: &str) -> Result<String, NameError> {
        let lowered = self.lower_query_text(reference)?;
        if lowered == reference {
            return Ok(lowered);
        }
        match crate::ident::parse_qualified_identifier(&lowered) {
            Ok(parts) if parts.len() == 2 => Ok(quote_ident(&parts[1])),
            _ => Ok(lowered),
        }
    }

    /// A reference to a shared member as the lowered view names it (its
    /// stored name `"o.region"`, or `o."o.region"`) as a person writes it
    /// (`o.region`), or `None` when it names no shared member.
    #[must_use]
    pub fn written(&self, lowered: &str) -> Option<String> {
        let last = crate::ident::parse_qualified_identifier(lowered.trim())
            .ok()?
            .pop()?;
        self.display
            .get(&normalize_ident_part(&quote_ident(&last)))
            .map(|(table, name)| {
                format!("{table}.{}", super::resolution::quote_ident_if_needed(name))
            })
    }

    /// `text` (a reference up to its member part: `region`, `o.region`,
    /// `"O"."Region"`) as the lowered view reads it, from `table`'s point of
    /// view (`None` for a view-level member or a query).
    fn lower_ref(&self, text: &str, table: Option<&str>) -> Lowered {
        let Ok(parts) = crate::ident::parse_qualified_identifier_with_quoting(text) else {
            return Lowered::Keep;
        };
        match parts.as_slice() {
            [(name, quoted)] => {
                let key = part_key(name, *quoted);
                if self.display.contains_key(&key) {
                    return Lowered::Internal(text.to_string());
                }
                if !self.by_name.contains_key(&key) {
                    return Lowered::Keep;
                }
                match table {
                    Some(t) => {
                        self.holder(&normalize_ident_part(t), &key)
                            .map_or(Lowered::Keep, |h| Lowered::To {
                                text: h.internal.clone(),
                                kind: h.kind,
                            })
                    }
                    None => Lowered::Ambiguous(key),
                }
            }
            [(qualifier, qq), (name, nq)] => {
                let Some(dot) = crate::ident::first_unquoted_dot(text) else {
                    return Lowered::Keep;
                };
                let qualifier = part_key(qualifier, *qq);
                self.holder(&qualifier, &part_key(name, *nq))
                    .map_or(Lowered::Keep, |h| Lowered::To {
                        text: format!("{}.{}", &text[..dot], h.internal),
                        kind: h.kind,
                    })
            }
            _ => Lowered::Keep,
        }
    }

    /// `expr` with each reference in `refs` to a shared member written as
    /// the lowered view names it, from `table`'s point of view. `this` is the
    /// internal name of the member `expr` belongs to: a reference to itself
    /// reads its column, as before. A reference `reader` reads as a column
    /// keeps its text.
    ///
    /// A chain that starts with a table's alias names `alias.member`, and its
    /// further parts are a field path of that member; any other chain's first
    /// part is the member (`addr.city` reads the field `city` of `addr`).
    ///
    /// # Errors
    ///
    /// A bare shared name that `table` (`None`) cannot place, or an internal
    /// name written as one identifier.
    fn lower_refs(
        &self,
        expr: &str,
        refs: &[IdentRef<'_>],
        table: Option<&str>,
        this: Option<&str>,
        reader: Reader,
    ) -> Result<String, Unplaced> {
        let mut out = String::with_capacity(expr.len());
        let mut copied = 0;
        for r in refs {
            let ends = r.part_ends();
            let member_end = if ends.len() >= 2 && self.tables.contains(&r.first_part_key()) {
                ends[1]
            } else {
                ends[0]
            };
            let replacement = match self.lower_ref(&r.raw[..member_end], table) {
                Lowered::Keep => continue,
                Lowered::Ambiguous(key) => return Err(Unplaced::Ambiguous(key)),
                Lowered::Internal(written) => return Err(Unplaced::Internal(written)),
                Lowered::To { kind, .. } if !reader.reads(kind) => continue,
                Lowered::To { text, .. } => text,
            };
            let names_itself = this.is_some_and(|me| {
                let last = crate::ident::last_part_key(&replacement);
                last == normalize_ident_part(me)
            });
            if names_itself {
                continue;
            }
            out.push_str(&expr[copied..r.start]);
            out.push_str(&replacement);
            copied = r.start + member_end;
        }
        out.push_str(&expr[copied..]);
        Ok(out)
    }

    /// `text` (a query item, a name or a `WHERE` predicate) with each
    /// reference to a shared member written as the lowered view names it.
    /// Names inside a subquery, and a lambda's parameters, are its own, and
    /// are left alone, as in a member expression.
    ///
    /// # Errors
    ///
    /// `text` names a shared name bare (Snowflake's 010242), or a member's
    /// internal name as one identifier.
    pub fn lower_query_text(&self, text: &str) -> Result<String, NameError> {
        if text.trim_end().ends_with('*') {
            return Ok(text.to_string());
        }
        // A comment holds no names; blanking keeps every offset.
        let blanked = crate::util::blank_sql_comments(text);
        let refs = crate::query::expr_items::member_expression_references(&blanked);
        self.lower_refs(text, &refs, None, None, Reader::Members)
            .map_err(|u| self.unplaced(u, None))
    }

    /// The [`NameError`] for `u`, read in `context`.
    fn unplaced(&self, u: Unplaced, context: Option<String>) -> NameError {
        match u {
            Unplaced::Ambiguous(key) => NameError::Ambiguous(self.ambiguous(&key, context)),
            Unplaced::Internal(written) => NameError::Internal(InternalName {
                member: self.written(&written).unwrap_or_else(|| written.clone()),
                written,
                context,
            }),
        }
    }

    /// `message` with each internal name in it (`"o.region"`, or lowered
    /// with its table, `o."o.region"`) written as a statement names the
    /// member (`o.region`): an error about the lowered view, about the view
    /// as declared.
    #[must_use]
    pub fn relabel(&self, message: &str) -> String {
        let mut internals: Vec<&str> = self
            .by_name
            .values()
            .flat_map(BTreeMap::values)
            .map(|h| h.internal.as_str())
            .collect();
        // `"o.region~2"` before `"o.region"`, which it does not contain, but
        // longest first keeps any such overlap honest.
        internals.sort_by_key(|i| std::cmp::Reverse(i.len()));
        let mut out = message.to_string();
        for internal in internals {
            let Some(written) = self.written(internal) else {
                continue;
            };
            let mut next = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(at) = rest.find(internal) {
                let (before, after) = rest.split_at(at);
                next.push_str(strip_qualifier(before));
                next.push_str(&written);
                rest = &after[internal.len()..];
            }
            next.push_str(rest);
            out = next;
        }
        out
    }

    /// An [`AmbiguousName`] for the name key `key`, read in `context`.
    fn ambiguous(&self, key: &str, context: Option<String>) -> AmbiguousName {
        let tables = self.tables_of(key);
        let name = self
            .by_name
            .get(key)
            .and_then(|on| on.values().next())
            .and_then(|h| self.display.get(&normalize_ident_part(&h.internal)))
            .map_or_else(|| logical(key), |(_, name)| name.clone());
        AmbiguousName {
            name,
            tables,
            context,
        }
    }
}

/// The match key of one already-split identifier part, as
/// [`normalize_ident_part`] writes it inside a whole name's key.
fn part_key(part: &str, quoted: bool) -> String {
    if quoted || part.contains('.') {
        normalize_ident_part(&quote_ident(part))
    } else {
        normalize_ident_part(part)
    }
}

/// `before` without the qualifier it ends with (`reads o.` -> `reads `),
/// when it ends with one: the text in front of an internal name, which
/// [`SharedNames::written`] writes with its table.
fn strip_qualifier(before: &str) -> &str {
    let Some(head) = before.strip_suffix('.') else {
        return before;
    };
    let start = if let Some(quoted) = head.strip_suffix('"') {
        // A quoted qualifier: back to its opening quote.
        quoted.rfind('"').unwrap_or(0)
    } else {
        head.char_indices()
            .rev()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
            .map_or(0, |(i, c)| i + c.len_utf8())
    };
    if start == head.len() {
        before // A dot after no name (`... "o.region"` after a full stop).
    } else {
        &before[..start]
    }
}

/// A name a statement writes that a reader cannot place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    /// A bare name that more than one table holds.
    Ambiguous(AmbiguousName),
    /// A member's internal name written as one identifier.
    Internal(InternalName),
}

impl NameError {
    /// This error, about a name read in `context`
    /// (`materialization 'm'`).
    #[must_use]
    pub fn in_context(mut self, context: String) -> Self {
        match &mut self {
            Self::Ambiguous(a) => a.context = Some(context),
            Self::Internal(i) => i.context = Some(context),
        }
        self
    }
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ambiguous(a) => a.fmt(f),
            Self::Internal(i) => i.fmt(f),
        }
    }
}

impl From<AmbiguousName> for NameError {
    fn from(a: AmbiguousName) -> Self {
        Self::Ambiguous(a)
    }
}

/// A member's internal name (`"o.region"`, which the lowered view stores
/// the member under) written as one identifier. It names no member: a
/// statement names a table's member with its table, as two parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalName {
    /// The name, as written.
    pub written: String,
    /// The member it is the internal name of, named with its table:
    /// `o.region`.
    pub member: String,
    /// What names it, for a definition's member; `None` for a query.
    pub context: Option<String>,
}

impl std::fmt::Display for InternalName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(context) = &self.context {
            write!(f, "{context} names ")?;
        }
        write!(
            f,
            "'{}', which names no member; name the member with its table: {}",
            self.written, self.member
        )
    }
}

/// A bare name that more than one table holds, where the reader cannot tell
/// which table's member it means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousName {
    /// The name, as declared on the first table.
    pub name: String,
    /// The tables, as declared, holding a member of that name.
    pub tables: Vec<String>,
    /// What names it, for a definition's member (`derived metric 'ratio'`);
    /// `None` for a query.
    pub context: Option<String>,
}

impl AmbiguousName {
    /// `o.region or c.region`, for a message.
    #[must_use]
    pub fn choices(&self) -> String {
        let quoted = super::resolution::quote_ident_if_needed;
        let name = quoted(&self.name);
        self.tables
            .iter()
            .map(|t| format!("{}.{name}", quoted(t)))
            .collect::<Vec<_>>()
            .join(" or ")
    }

    /// The tables, for a message: `o and c`, `o, c and l`.
    #[must_use]
    pub fn table_list(&self) -> String {
        match self.tables.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            Some((last, _)) => last.clone(),
            None => String::new(),
        }
    }
}

impl std::fmt::Display for AmbiguousName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(context) = &self.context {
            write!(f, "{context} names ")?;
        }
        write!(
            f,
            "'{}', which is a member of more than one table ({}); name it with its table: {}",
            self.name,
            self.table_list(),
            self.choices()
        )
    }
}

/// `def` with every member whose name is on more than one table renamed to
/// its internal name, and every reference to one rewritten to it. `def`
/// itself when no name is shared.
///
/// # Errors
///
/// A view-level metric or a materialization names a shared name bare
/// (Snowflake's 000904 for a derived metric).
pub fn lower_shared_names(
    def: &SemanticViewDefinition,
) -> Result<Cow<'_, SemanticViewDefinition>, NameError> {
    Ok(with_bare_inner_metrics(lower_shared(def)?))
}

/// `def` with a window metric's inner metric written with its table
/// (`SUM(o.total) OVER (...)`, as Snowflake writes it) named by the metric's
/// stored name, which is how the expansion looks it up. Every other window
/// slot names a dimension, which the lookups take with its table already.
fn with_bare_inner_metrics(
    def: Cow<'_, SemanticViewDefinition>,
) -> Cow<'_, SemanticViewDefinition> {
    let stored = |inner: &str| -> Option<String> {
        // A metric stored under the whole text is that metric.
        if def
            .metrics
            .iter()
            .any(|m| crate::ident::ident_matches(&m.name, inner))
        {
            return None;
        }
        // Lowered, a shared metric reads `o."o.total"`: its part keeps its
        // quotes, so it is not the two-part name `o.total`.
        let parts = crate::ident::parse_qualified_identifier_with_quoting(inner).ok()?;
        let [(table, _), (name, quoted)] = parts.as_slice() else {
            return None;
        };
        let key = part_key(name, *quoted);
        def.metrics
            .iter()
            .find(|m| {
                m.source_table
                    .as_deref()
                    .is_some_and(|t| crate::ident::ident_matches(t, table))
                    && normalize_ident_part(&m.name) == key
            })
            .map(|m| m.name.clone())
    };
    let renames: Vec<(usize, String)> = def
        .metrics
        .iter()
        .enumerate()
        .filter_map(|(i, m)| Some((i, stored(&m.window_spec.as_ref()?.inner_metric)?)))
        .collect();
    if renames.is_empty() {
        return def;
    }
    let mut out = def.into_owned();
    for (i, name) in renames {
        if let Some(ws) = &mut out.metrics[i].window_spec {
            ws.inner_metric = name;
        }
    }
    Cow::Owned(out)
}

fn lower_shared(
    def: &SemanticViewDefinition,
) -> Result<Cow<'_, SemanticViewDefinition>, NameError> {
    let Some(shared) = SharedNames::of(def) else {
        return Ok(Cow::Borrowed(def));
    };
    let mut out = def.clone();
    let expr = |e: &str,
                table: Option<&str>,
                this: Option<&str>,
                reader: Reader,
                what: &dyn Fn() -> String| {
        // A member of no table reads every name as a member.
        let reader = if table.is_none() {
            Reader::Members
        } else {
            reader
        };
        let blanked = crate::util::blank_sql_comments(e);
        let refs = crate::query::expr_items::member_expression_references(&blanked);
        shared
            .lower_refs(e, &refs, table, this, reader)
            .map_err(|u| shared.unplaced(u, Some(what())))
    };
    let internal_of = |name: &str, table: Option<&str>| -> Option<String> {
        table
            .and_then(|t| shared.internal(&normalize_ident_part(t), &normalize_ident_part(name)))
            .map(str::to_string)
    };
    let tables: Vec<Option<String>> = members(def)
        .into_iter()
        .map(|(_, t, _)| t.map(str::to_string))
        .collect();
    let (dim_tables, rest) = tables.split_at(def.dimensions.len());
    let (fact_tables, metric_tables) = rest.split_at(def.facts.len());

    for (d, table) in out.dimensions.iter_mut().zip(dim_tables) {
        let t = table.as_deref();
        let this = internal_of(&d.name, t);
        let what = || format!("dimension '{}'", d.name);
        d.expr = expr(&d.expr, t, this.as_deref(), Reader::Dimension, &what)?;
        if let Some(internal) = this {
            d.name = internal;
        }
    }
    for (f, table) in out.facts.iter_mut().zip(fact_tables) {
        let t = table.as_deref();
        let this = internal_of(&f.name, t);
        let what = || format!("fact '{}'", f.name);
        f.expr = expr(&f.expr, t, this.as_deref(), Reader::Dimension, &what)?;
        if let Some(internal) = this {
            f.name = internal;
        }
    }
    for (m, table) in out.metrics.iter_mut().zip(metric_tables) {
        let t = table.as_deref();
        let this = internal_of(&m.name, t);
        let declared = m.name.clone();
        let what = || {
            if t.is_some() {
                format!("metric '{declared}'")
            } else {
                format!("derived metric '{declared}'")
            }
        };
        m.expr = expr(&m.expr, t, this.as_deref(), Reader::Metric, &what)?;
        // A name list names members: a bare shared name is the metric's own
        // table's member, and one its table does not hold is ambiguous.
        let name = |n: &str| {
            if let Some(key) = shared.foreign_bare_name(n, t) {
                return Err(shared.ambiguous(&key, Some(what())).into());
            }
            expr(n, t, None, Reader::Members, &what)
        };
        for nad in &mut m.non_additive_by {
            nad.dimension = name(&nad.dimension)?;
        }
        if let Some(ws) = &mut m.window_spec {
            lower_window_spec(ws, &name)?;
        }
        if let Some(internal) = this {
            m.name = internal;
        }
    }
    // A materialization names a shared member with its table (a bare shared
    // name is refused): the entry becomes the member's internal name, and its
    // table's column for the member is the declared name
    // (`materialization::build_materialized_sql`).
    for mat in &mut out.materializations {
        let what = || format!("materialization '{}'", mat.name);
        let mut columns = Vec::new();
        for n in mat.dimensions.iter_mut().chain(mat.metrics.iter_mut()) {
            let stored = shared.stored_name(n).map_err(|e| e.in_context(what()))?;
            if let Some(declared) = shared.declared(&stored) {
                columns.push((normalize_ident_part(&stored), declared.to_string()));
            }
            *n = stored;
        }
        mat.columns = columns;
    }
    Ok(Cow::Owned(out))
}

/// A window metric's spec with each name in it lowered by `name`: its inner
/// metric, the dimensions it excludes or partitions by, and its `ORDER BY`
/// and further arguments, which name members too.
fn lower_window_spec(
    ws: &mut crate::model::WindowSpec,
    name: &dyn Fn(&str) -> Result<String, NameError>,
) -> Result<(), NameError> {
    ws.inner_metric = name(&ws.inner_metric)?;
    for d in ws
        .excluding_dims
        .iter_mut()
        .chain(ws.partition_dims.iter_mut())
    {
        *d = name(d)?;
    }
    for o in &mut ws.order_by {
        o.expr = name(&o.expr)?;
    }
    for a in &mut ws.extra_args {
        *a = name(a)?;
    }
    Ok(())
}

/// `req` with each member it names written as [`lower_shared_names`] names
/// it: a qualified shared member as its internal name.
///
/// # Errors
///
/// The request names a shared name bare, in a list or in its `WHERE`
/// predicate (Snowflake's 010242).
pub fn lower_request<'a>(
    def: &SemanticViewDefinition,
    req: &'a QueryRequest,
) -> Result<Cow<'a, QueryRequest>, NameError> {
    let Some(shared) = SharedNames::of(def) else {
        return Ok(Cow::Borrowed(req));
    };
    let mut out = req.clone();
    for d in &mut out.dimensions {
        *d = DimensionName::new(shared.lower_query_text(d.as_ref())?);
    }
    for m in &mut out.metrics {
        *m = MetricName::new(shared.lower_query_text(m.as_ref())?);
    }
    for f in &mut out.facts {
        *f = FactName::new(shared.lower_query_text(f.as_ref())?);
    }
    if let Some(w) = &req.where_clause {
        out.where_clause = Some(shared.lower_query_text(w)?);
    }
    Ok(Cow::Owned(out))
}
