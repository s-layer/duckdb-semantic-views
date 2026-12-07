//! Read-side member type probing for `SHOW` / `DESCRIBE` (TECH-DEBT #51).
//!
//! `SHOW SEMANTIC {DIMENSIONS,METRICS,FACTS}`, `SHOW COLUMNS IN SEMANTIC VIEW`,
//! `SHOW SEMANTIC DIMENSIONS FOR METRIC` and `DESCRIBE SEMANTIC VIEW` report a
//! `data_type` per member. Snowflake reports the member's actual type there.
//! Nothing at CREATE records one (v0.10.0 removed CREATE-time inference, and
//! no DDL clause can declare a type — see TECH-DEBT #68), so the type is
//! computed here, at the SHOW / DESCRIBE bind: expand a request for the
//! member, bind the expanded SQL in the caller's context
//! (`read_ffi::caller_describe`, TECH-DEBT #19), and read the column type back.
//!
//! # What is reported
//!
//! The type `semantic_view()` *returns* for that member — what `typeof()` of
//! its column says. `semantic_view()` plans the expanded SQL inside the
//! caller's query (TECH-DEBT #42), so that is the expanded SQL's own type in
//! `DuckDB`'s spelling: `SUM` over an integer column is a HUGEINT.
//!
//! Probing on the read side means the type never goes stale: a source column
//! whose type changes after CREATE is reported with its new type.
//!
//! # Cost: one probe per member kind, not per member
//!
//! A view's dimensions are probed together in one dimensions-only request, its
//! facts in one facts request, and its non-window metrics in one metrics-only
//! request; each kind is probed only when the caller needs it. A batch that
//! does not expand or does not bind — a fan trap between two members, a
//! semi-additive metric that cannot share a query with a derived one, a
//! dropped source table — falls back to probing that kind's members one at a
//! time, so one bad member cannot hide the others' types. A window metric is
//! always probed on its own, together with the dimensions its `PARTITION BY` /
//! `ORDER BY` requires, because it has no shape it can be queried in alone.
//!
//! So the common case is at most three binds per view, and the worst case
//! is one per member. `SHOW SEMANTIC … ` without `IN` probes every view, so it
//! is linear in the total member count.
//!
//! # When a member cannot be typed
//!
//! A member whose probe fails even on its own — typically because a source
//! table or column was dropped or renamed after CREATE — reports an empty
//! `data_type` (or the declared `output_type` of a legacy pre-#68 definition,
//! if it carries one). SHOW / DESCRIBE never fail because a member cannot be
//! typed; querying that member still reports the binder error.
//!
//! # Cancellation
//!
//! The one failure that is not swallowed. The caller's state is passed in
//! (`cancelled`) and consulted before every probe, and a probe the engine
//! reports as interrupted ([`ProbeError::Interrupted`]) is a cancellation, not
//! an untypable member. Either way typing stops at once with [`Interrupted`] —
//! no fallback probes, no further views — and the C++ bind helpers raise the
//! caller's INTERRUPT. The extension binds each probe in the caller's own
//! context, so `DuckDB`'s interrupt checks inside the bind stop a probe that
//! is already binding.
//!
//! # PRIVATE members
//!
//! A PRIVATE fact or metric cannot be requested, but it still has a type, and
//! SHOW / DESCRIBE list it. The probe expands against a copy of the definition
//! in which every member is PUBLIC; the copy is never stored or queried.
//!
//! # Role-played members
//!
//! A member on (or reached only through) a table that several relationships
//! from one source point at cannot be queried without a role, so its own
//! probe is rejected as ambiguous. Its type does not depend on the role, so
//! such a member is retried against a copy of the definition that keeps only
//! the first-declared relationship of each such pair. The copy is used for
//! typing only; the ambiguity check still applies to every real query.

use std::collections::HashMap;

use libduckdb_sys as ffi;

use crate::expand::{expand, DimensionName, FactName, MetricName, QueryRequest};
use crate::model::{AccessModifier, SemanticViewDefinition};

/// Which member kinds a caller needs typed. A SHOW over one kind probes only
/// that kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    pub dimensions: bool,
    pub metrics: bool,
    pub facts: bool,
}

impl Wanted {
    /// Every member kind (DESCRIBE, SHOW COLUMNS).
    pub const ALL: Self = Self {
        dimensions: true,
        metrics: true,
        facts: true,
    };
    /// Dimensions only.
    pub const DIMENSIONS: Self = Self {
        dimensions: true,
        metrics: false,
        facts: false,
    };
    /// Metrics only.
    pub const METRICS: Self = Self {
        dimensions: false,
        metrics: true,
        facts: false,
    };
    /// Facts only.
    pub const FACTS: Self = Self {
        dimensions: false,
        metrics: false,
        facts: true,
    };
}

/// One output column of a probed statement: its name and the type
/// `semantic_view()` would declare for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbedColumn {
    pub name: String,
    pub data_type: String,
}

/// Why a probe yielded no columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// The caller cancelled the command. Typing stops and the cancellation is
    /// reported, never mistaken for an untypable member.
    Interrupted,
    /// Anything else: the members it was probing stay untyped.
    Failed(String),
}

/// Typing stopped because the caller cancelled the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interrupted;

impl From<Interrupted> for String {
    /// `DuckDB`'s own interrupt text. The C++ bind helpers raise a bare
    /// `InterruptException` for a cancelled caller ahead of this message, so
    /// it is a fallback that does not normally reach the user.
    fn from(_: Interrupted) -> Self {
        "Interrupted!".to_string()
    }
}

/// The probed type of each member of one view, keyed by the member's stored
/// name. A member that could not be typed is absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberTypes {
    dimensions: HashMap<String, String>,
    metrics: HashMap<String, String>,
    facts: HashMap<String, String>,
    /// A member whose name another table's member shares is typed under its
    /// internal name (`expand::lower_shared_names`): (table key, name key)
    /// -> that name.
    renamed: HashMap<(String, String), String>,
    /// The first table's alias, the table of a member declared without one.
    first_table: Option<String>,
}

impl MemberTypes {
    /// The name `table`'s member `name` was typed under.
    fn typed_name<'a>(&'a self, table: Option<&str>, name: &'a str) -> &'a str {
        if self.renamed.is_empty() {
            return name;
        }
        let Some(table) = table.or(self.first_table.as_deref()) else {
            return name;
        };
        let key = (
            crate::ident::normalize_ident_part(table),
            crate::ident::normalize_ident_part(name),
        );
        self.renamed.get(&key).map_or(name, String::as_str)
    }

    /// The reported type of `table`'s dimension `name` (`table` as its
    /// `source_table` holds it): the probed type, else the declared
    /// `output_type`, else empty.
    #[must_use]
    pub fn dimension(&self, table: Option<&str>, name: &str, declared: Option<&String>) -> String {
        pick(self.dimensions.get(self.typed_name(table, name)), declared)
    }

    /// The reported type of `table`'s metric `name` (see [`Self::dimension`]).
    #[must_use]
    pub fn metric(&self, table: Option<&str>, name: &str, declared: Option<&String>) -> String {
        pick(self.metrics.get(self.typed_name(table, name)), declared)
    }

    /// The reported type of `table`'s fact `name` (see [`Self::dimension`]).
    #[must_use]
    pub fn fact(&self, table: Option<&str>, name: &str, declared: Option<&String>) -> String {
        pick(self.facts.get(self.typed_name(table, name)), declared)
    }
}

fn pick(probed: Option<&String>, declared: Option<&String>) -> String {
    probed.or(declared).cloned().unwrap_or_default()
}

/// Type every member of the `wanted` kinds of `def` by expanding requests for
/// them and handing the expanded SQL to `probe`, which returns the declared
/// output columns of a statement (see [`probe_output_types`]).
///
/// A member whose type cannot be established is left out of the result; that
/// is never an error. The one error is cancellation: `cancelled` is consulted
/// before every probe, and a probe that reports [`ProbeError::Interrupted`]
/// stops typing too, so a cancelled caller gets `Err(Interrupted)` promptly
/// instead of every remaining probe running. See the module docs for the
/// batching strategy and its cost.
///
/// # Errors
///
/// [`Interrupted`] when the caller cancelled while typing was in progress.
pub fn infer_member_types(
    view_name: &str,
    def: &SemanticViewDefinition,
    wanted: Wanted,
    cancelled: &dyn Fn() -> bool,
    probe: &mut dyn FnMut(&str) -> Result<Vec<ProbedColumn>, ProbeError>,
) -> Result<MemberTypes, Interrupted> {
    // A member whose name another table's member shares is probed under its
    // internal name, which a request can name alone (`expand::shared_names`).
    let shared = crate::expand::SharedNames::of(def);
    let lowered = crate::expand::lower_shared_names(def).ok();
    let def = lowered.as_deref().unwrap_or(def);
    // PRIVATE members are typed too: probe a copy in which nothing is private.
    let def = public_copy(def);
    // A member on (or below) a role-playing table cannot be queried without a
    // role, so its own probe is rejected as ambiguous. Its type does not
    // depend on the role, so such members are retried on a copy that keeps
    // one relationship per role-played pair.
    let one_role = single_role_copy(&def);
    let mut prober = Prober {
        view_name,
        cancelled,
        probe,
        last_failure: None,
    };
    let mut out = MemberTypes {
        renamed: shared
            .iter()
            .flat_map(crate::expand::SharedNames::renames)
            .map(|(key, internal)| (key, internal.to_string()))
            .collect(),
        first_table: shared
            .as_ref()
            .and(def.tables.first())
            .map(|t| t.alias.clone()),
        ..MemberTypes::default()
    };

    if wanted.dimensions {
        let names: Vec<String> = def.dimensions.iter().map(|d| d.name.clone()).collect();
        let build = |n: &[String]| Request {
            dimensions: n.to_vec(),
            ..Request::default()
        };
        out.dimensions = prober.batch_then_each(&def, &names, build)?;
        prober.retry_missing(one_role.as_ref(), &names, &mut out.dimensions, build)?;
    }
    if wanted.facts {
        let names: Vec<String> = def.facts.iter().map(|f| f.name.clone()).collect();
        let build = |n: &[String]| Request {
            facts: n.to_vec(),
            ..Request::default()
        };
        out.facts = prober.batch_then_each(&def, &names, build)?;
        prober.retry_missing(one_role.as_ref(), &names, &mut out.facts, build)?;
        // A query can't name an INCLUDE or EXCLUDE fact in FACTS (010969),
        // so it is typed on the LOD-lowered copy, where it is a column of its
        // hidden table, and on the lowered one-role copy when it plays roles
        // (v0.20.0 review F2).
        let lod_names: Vec<String> = def
            .facts
            .iter()
            .filter(|f| crate::graph::lod::is_lod_fact(f))
            .map(|f| f.name.clone())
            .collect();
        if !lod_names.is_empty() {
            for copy in lod_lowered_copies(&def, one_role.as_ref()) {
                prober.retry_missing(Some(&copy), &lod_names, &mut out.facts, build)?;
            }
        }
    }
    if wanted.metrics {
        let (window, plain): (Vec<_>, Vec<_>) =
            def.metrics.iter().partition(|m| m.window_spec.is_some());
        let names: Vec<String> = plain.iter().map(|m| m.name.clone()).collect();
        let build = |n: &[String]| Request {
            metrics: n.to_vec(),
            ..Request::default()
        };
        out.metrics = prober.batch_then_each(&def, &names, build)?;
        prober.retry_missing(one_role.as_ref(), &names, &mut out.metrics, build)?;
        // A window metric needs the dimensions its spec names; it has no
        // shape it can be queried in alone, so it is always probed singly.
        for m in window {
            for d in std::iter::once(&def).chain(one_role.as_ref()) {
                let req = Request {
                    dimensions: crate::expand::window_required_dimensions(d, m),
                    metrics: vec![m.name.clone()],
                    facts: Vec::new(),
                };
                if let Some(t) = prober.run(d, &req)?.and_then(|mut t| t.pop()) {
                    out.metrics.insert(m.name.clone(), t);
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// A member of a definition that `DuckDB` cannot bind, with the bind's error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnboundMember {
    /// `dimension`, `fact`, `metric` or `table`.
    pub kind: &'static str,
    /// The member's name as declared, or the table's alias.
    pub name: String,
    /// `DuckDB`'s error for the member's own probe.
    pub error: String,
}

/// The first member of `def` (dimensions, then facts, then metrics, each in
/// declaration order) that does not bind, else the first table that does not
/// resolve, or `None` when every member binds and every table resolves.
/// CREATE refuses such a view, as Snowflake compiles each member expression
/// and resolves each logical table at CREATE.
///
/// Members are probed as [`infer_member_types`] types them, so a member binds
/// when it can be typed. One that cannot is probed again on its own, on the
/// definition and on its single-role copy, and is reported only when every
/// probe of it expanded and failed to bind: a member whose request does not
/// expand, or whose columns do not line up, is left to the checks that own
/// those rules.
///
/// # Errors
///
/// [`Interrupted`] when the caller cancelled while probing.
pub fn first_unbound_member(
    view_name: &str,
    def: &SemanticViewDefinition,
    cancelled: &dyn Fn() -> bool,
    probe: &mut dyn FnMut(&str) -> Result<Vec<ProbedColumn>, ProbeError>,
) -> Result<Option<UnboundMember>, Interrupted> {
    let typed = infer_member_types(view_name, def, Wanted::ALL, cancelled, probe)?;
    // Probed as `infer_member_types` probes them: a shared name under its
    // internal name, reported as `table.name`.
    let shared = crate::expand::SharedNames::of(def);
    let shared_lowered = crate::expand::lower_shared_names(def).ok();
    let def = shared_lowered.as_deref().unwrap_or(def);
    let def = public_copy(def);
    let one_role = single_role_copy(&def);
    let lowered = lod_lowered_copies(&def, one_role.as_ref());
    let mut prober = Prober {
        view_name,
        cancelled,
        probe,
        last_failure: None,
    };
    // A table defined by a query binds on its own first, so a query that does
    // not bind is reported as that table, not as the first member reading it.
    if let Some(unbound) = first_unbound_table(&def, &mut prober, |t| t.definition.is_some())? {
        return Ok(Some(unbound));
    }
    let mut missing: Vec<(&'static str, &str)> = Vec::new();
    missing.extend(
        def.dimensions
            .iter()
            .filter(|d| !typed.dimensions.contains_key(&d.name))
            .map(|d| ("dimension", d.name.as_str())),
    );
    missing.extend(
        def.facts
            .iter()
            .filter(|f| !typed.facts.contains_key(&f.name))
            .map(|f| ("fact", f.name.as_str())),
    );
    missing.extend(
        def.metrics
            .iter()
            .filter(|m| !typed.metrics.contains_key(&m.name))
            .map(|m| ("metric", m.name.as_str())),
    );
    for (kind, name) in missing {
        let mut first_error = None;
        let mut binds = false;
        for d in std::iter::once(&def)
            .chain(one_role.as_ref())
            .chain(lowered.iter().filter(|_| kind == "fact"))
        {
            let req = member_request(d, kind, name);
            prober.last_failure = None;
            if prober.run(d, &req)?.is_some() {
                binds = true;
                break;
            }
            if first_error.is_none() {
                first_error = prober.last_failure.take();
            }
        }
        if let (false, Some(error)) = (binds, first_error) {
            let name = shared
                .as_ref()
                .and_then(|s| s.written(name))
                .unwrap_or_else(|| name.to_string());
            return Ok(Some(UnboundMember { kind, name, error }));
        }
    }
    // Every physical table is resolved too, as Snowflake resolves each logical
    // table, also one that no member reads and that no query would join.
    first_unbound_table(&def, &mut prober, |t| t.definition.is_none())
}

/// The first of `def`'s tables `which` selects that does not bind on its own.
///
/// Variables are not substituted into a table's query (Phase 6.5), so when
/// the column `DuckDB` cannot find is one of the view's variables the error
/// says so, ahead of `DuckDB`'s own (v0.18.0 review O2).
fn first_unbound_table(
    def: &SemanticViewDefinition,
    prober: &mut Prober<'_, '_>,
    which: impl Fn(&crate::model::TableRef) -> bool,
) -> Result<Option<UnboundMember>, Interrupted> {
    for table in def.tables.iter().filter(|t| which(t)) {
        if (prober.cancelled)() {
            return Err(Interrupted);
        }
        let sql = format!(
            "SELECT * FROM {} LIMIT 0",
            crate::expand::table_source(table, def)
        );
        match (prober.probe)(&sql) {
            Ok(_) => {}
            Err(ProbeError::Interrupted) => return Err(Interrupted),
            Err(ProbeError::Failed(error)) => {
                let lowered = error.to_ascii_lowercase();
                let variable = def.variables.iter().find(|v| {
                    lowered.contains(&format!(
                        "referenced column \"{}\" not found",
                        crate::ident::normalize_ident_part(&v.name)
                    ))
                });
                let error = match variable {
                    Some(v) => format!(
                        "variables are not read inside a table's query, and it names \
                         variable '{}': {error}",
                        v.name
                    ),
                    None => error,
                };
                return Ok(Some(UnboundMember {
                    kind: "table",
                    name: table.alias.clone(),
                    error,
                }));
            }
        }
    }
    Ok(None)
}

/// A request for member `name` of `kind` on its own: a window metric with the
/// dimensions its spec requires, as [`infer_member_types`] probes it.
fn member_request(def: &SemanticViewDefinition, kind: &str, name: &str) -> Request {
    match kind {
        "dimension" => Request {
            dimensions: vec![name.to_string()],
            ..Request::default()
        },
        "fact" => Request {
            facts: vec![name.to_string()],
            ..Request::default()
        },
        _ => Request {
            dimensions: def
                .metrics
                .iter()
                .find(|m| m.name == name && m.window_spec.is_some())
                .map_or_default(|m| crate::expand::window_required_dimensions(def, m)),
            metrics: vec![name.to_string()],
            facts: Vec::new(),
        },
    }
}

/// A copy of `def` in which no member is PRIVATE, so every member can be
/// requested by a probe. It is never stored or queried.
fn public_copy(def: &SemanticViewDefinition) -> SemanticViewDefinition {
    // A member that uses a variable is typed with the variable's default, or
    // a NULL of the variable's type when it has none (Phase 6.5): its type
    // does not depend on the value.
    let mut def = crate::variables::for_probe(def);
    for m in &mut def.metrics {
        m.access = AccessModifier::Public;
    }
    for f in &mut def.facts {
        f.access = AccessModifier::Public;
    }
    def
}

/// The LOD-lowered copies of `def` and of its one-role copy, empty when it
/// has no LOD expression (`expand::lod_lowered_for_probe`). Used only to type
/// and bind an `INCLUDE` or `EXCLUDE` fact, which no query can name in
/// `FACTS`.
fn lod_lowered_copies(
    def: &SemanticViewDefinition,
    one_role: Option<&SemanticViewDefinition>,
) -> Vec<SemanticViewDefinition> {
    std::iter::once(def)
        .chain(one_role)
        .filter_map(crate::expand::lod_lowered_for_probe)
        .collect()
}

/// A copy of `def` keeping only the first-declared relationship between each
/// (source, target) table pair, or `None` when no pair has more than one — the
/// definition plays no roles. Used only to type members the role-playing
/// ambiguity checks reject on their own; it is never stored or queried.
fn single_role_copy(def: &SemanticViewDefinition) -> Option<SemanticViewDefinition> {
    let mut seen = std::collections::HashSet::new();
    let joins: Vec<_> = def
        .joins
        .iter()
        .filter(|j| {
            seen.insert((
                crate::ident::normalize_ident_part(&j.from_alias),
                crate::ident::normalize_ident_part(&j.table),
            ))
        })
        .cloned()
        .collect();
    if joins.len() == def.joins.len() {
        return None;
    }
    let mut copy = def.clone();
    copy.joins = joins;
    Some(copy)
}

/// A probe request by member name. The members whose types are wanted are the
/// metrics or facts when there are any, else the dimensions.
#[derive(Default)]
struct Request {
    dimensions: Vec<String>,
    metrics: Vec<String>,
    facts: Vec<String>,
}

struct Prober<'a, 'p> {
    view_name: &'a str,
    cancelled: &'p dyn Fn() -> bool,
    probe: &'p mut dyn FnMut(&str) -> Result<Vec<ProbedColumn>, ProbeError>,
    /// The error of the last probe that expanded and failed to bind.
    last_failure: Option<String>,
}

impl Prober<'_, '_> {
    /// Probe all of `names` in one request built by `build`; if that request
    /// fails, probe each name in a request of its own.
    fn batch_then_each(
        &mut self,
        def: &SemanticViewDefinition,
        names: &[String],
        build: impl Fn(&[String]) -> Request,
    ) -> Result<HashMap<String, String>, Interrupted> {
        let mut out = HashMap::new();
        if names.is_empty() {
            return Ok(out);
        }
        if let Some(types) = self.run(def, &build(names))? {
            out.extend(names.iter().cloned().zip(types));
            return Ok(out);
        }
        if names.len() == 1 {
            return Ok(out);
        }
        for n in names {
            if let Some(t) = self
                .run(def, &build(std::slice::from_ref(n)))?
                .and_then(|mut t| t.pop())
            {
                out.insert(n.clone(), t);
            }
        }
        Ok(out)
    }

    /// Probe each of `names` still missing from `out` on its own against
    /// `def` (the single-role copy), when there is one.
    fn retry_missing(
        &mut self,
        def: Option<&SemanticViewDefinition>,
        names: &[String],
        out: &mut HashMap<String, String>,
        build: impl Fn(&[String]) -> Request,
    ) -> Result<(), Interrupted> {
        let Some(def) = def else {
            return Ok(());
        };
        for n in names {
            if out.contains_key(n) {
                continue;
            }
            if let Some(t) = self
                .run(def, &build(std::slice::from_ref(n)))?
                .and_then(|mut t| t.pop())
            {
                out.insert(n.clone(), t);
            }
        }
        Ok(())
    }

    /// Expand and probe `req`; return the types of its wanted members (the
    /// trailing metrics / facts, or all dimensions when there are neither), in
    /// request order. `Ok(None)` when the request does not expand, does not
    /// bind, or returns columns that do not line up with the request;
    /// `Err(Interrupted)` when the caller has cancelled.
    fn run(
        &mut self,
        def: &SemanticViewDefinition,
        req: &Request,
    ) -> Result<Option<Vec<String>>, Interrupted> {
        if (self.cancelled)() {
            return Err(Interrupted);
        }
        let query = QueryRequest {
            dimensions: req
                .dimensions
                .iter()
                .map(|n| DimensionName::new(n.clone()))
                .collect(),
            metrics: req
                .metrics
                .iter()
                .map(|n| MetricName::new(n.clone()))
                .collect(),
            facts: req.facts.iter().map(|n| FactName::new(n.clone())).collect(),
            where_clause: None,
        };
        let Ok(sql) = expand(self.view_name, def, &query) else {
            return Ok(None);
        };
        let cols = match (self.probe)(&format!("{sql} LIMIT 0")) {
            Ok(cols) => cols,
            Err(ProbeError::Interrupted) => return Err(Interrupted),
            Err(ProbeError::Failed(e)) => {
                self.last_failure = Some(e);
                return Ok(None);
            }
        };
        // Output order is the request order: dimensions, then metrics or facts.
        let expected: Vec<&String> = req
            .dimensions
            .iter()
            .chain(req.metrics.iter())
            .chain(req.facts.iter())
            .collect();
        if cols.len() != expected.len()
            || !cols
                .iter()
                .zip(&expected)
                // A column's name is one identifier, dots and all, as a
                // name stored quoted (`"o.region"`) is.
                .all(|(c, n)| crate::ident::ident_matches(n, &crate::expand::quote_ident(&c.name)))
        {
            return Ok(None);
        }
        let wanted = if req.metrics.is_empty() && req.facts.is_empty() {
            0
        } else {
            req.dimensions.len()
        };
        Ok(Some(
            cols.into_iter().skip(wanted).map(|c| c.data_type).collect(),
        ))
    }
}

/// Probe the output columns of `expanded_sql` on `conn`: their names and
/// types, as `semantic_view()` returns them, via `DESCRIBE`.
///
/// # Safety
///
/// `conn` must be a valid, non-null `duckdb_connection` handle.
pub unsafe fn probe_output_types(
    conn: ffi::duckdb_connection,
    expanded_sql: &str,
) -> Result<Vec<ProbedColumn>, ProbeError> {
    let described = crate::query::raw_sql::describe_columns(conn, expanded_sql).map_err(|e| {
        if e.interrupted {
            ProbeError::Interrupted
        } else {
            ProbeError::Failed(e.message)
        }
    })?;
    Ok(described
        .into_iter()
        .map(|(name, data_type)| ProbedColumn { name, data_type })
        .collect())
}

/// [`infer_member_types`] probing on `conn` via [`probe_output_types`].
/// `cancelled` reports whether the command's caller has been cancelled.
///
/// The extension types members in the caller's own context instead
/// (`read_ffi::member_types_for_bind`); this runs the same rules on a
/// connection, so `cargo test` can drive them against the bundled `DuckDB`.
///
/// # Safety
///
/// `conn` must be a valid, non-null `duckdb_connection` handle for the whole
/// call.
///
/// # Errors
///
/// [`Interrupted`] when the caller cancelled while typing was in progress.
pub unsafe fn infer_member_types_on(
    conn: ffi::duckdb_connection,
    view_name: &str,
    def: &SemanticViewDefinition,
    wanted: Wanted,
    cancelled: &dyn Fn() -> bool,
) -> Result<MemberTypes, Interrupted> {
    infer_member_types(view_name, def, wanted, cancelled, &mut |sql| unsafe {
        probe_output_types(conn, sql)
    })
}

#[cfg(all(test, not(feature = "extension")))]
mod tests {
    use super::*;
    use crate::test_helpers::RawDb;

    /// Build a definition from a `CREATE SEMANTIC VIEW` body the way the
    /// CREATE front door does (parse + cardinality inference).
    fn def_from(body: &str) -> SemanticViewDefinition {
        let mut kb = crate::body_parser::parse_keyword_body(body, 0)
            .unwrap_or_else(|e| panic!("body must parse: {}", e.message));
        crate::graph::infer_cardinality(&kb.tables, &mut kb.relationships)
            .unwrap_or_else(|e| panic!("cardinality: {}", e.message));
        SemanticViewDefinition {
            variables: Vec::new(),
            tables: kb.tables,
            dimensions: kb.dimensions,
            metrics: kb.metrics,
            joins: kb.relationships,
            facts: kb.facts,
            materializations: kb.materializations,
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
        }
    }

    fn db(setup: &[&str]) -> RawDb {
        let db = RawDb::open_in_memory();
        for s in setup {
            unsafe { db.exec(s) };
        }
        db
    }

    fn types_on(db: &RawDb, def: &SemanticViewDefinition, wanted: Wanted) -> MemberTypes {
        unsafe { infer_member_types_on(db.conn, "v", def, wanted, &|| false) }
            .expect("nothing cancels this call")
    }

    /// [`infer_member_types`] for a caller that is never cancelled.
    fn infer(
        def: &SemanticViewDefinition,
        wanted: Wanted,
        probe: &mut dyn FnMut(&str) -> Result<Vec<ProbedColumn>, ProbeError>,
    ) -> MemberTypes {
        infer_member_types("v", def, wanted, &|| false, probe).expect("nothing cancels this call")
    }

    const ORDERS: &[&str] = &[
        "CREATE TABLE customers (id INTEGER PRIMARY KEY, \"Name\" VARCHAR, tier SMALLINT)",
        "CREATE TABLE orders (id INTEGER PRIMARY KEY, cust_id INTEGER, amount DECIMAL(10,2), \
         qty INTEGER, region VARCHAR, placed DATE, score DOUBLE, tags VARCHAR[])",
        "INSERT INTO customers VALUES (1, 'Ann', 1)",
        "INSERT INTO orders VALUES (1, 1, 10.50, 2, 'EU', '2024-01-01', 1.5, ['a'])",
    ];

    const ORDERS_VIEW: &str = "AS
        TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id))
        RELATIONSHIPS (oc AS o(cust_id) REFERENCES c)
        FACTS (o.line_total AS o.amount * o.qty, PRIVATE o.raw_score AS o.score)
        DIMENSIONS (
            o.region AS o.region,
            o.placed AS o.placed,
            o.tags AS o.tags,
            c.\"Customer Name\" AS c.\"Name\",
            c.tier AS c.tier
        )
        METRICS (
            o.order_count AS COUNT(o.id),
            o.avg_qty AS AVG(o.qty),
            o.total_qty AS SUM(o.qty),
            o.total_amount AS SUM(o.amount),
            PRIVATE o.score_sum AS SUM(o.raw_score),
            avg_order AS total_amount / order_count,
            o.qty_lag AS LAG(total_qty, 1) OVER (ORDER BY placed),
            o.closing_amount NON ADDITIVE BY (placed) AS SUM(o.amount)
        )";

    /// A member's reported type is what `typeof()` says of its column, in
    /// `DuckDB`'s own spelling, for every type: `semantic_view()` returns the
    /// expanded SQL's own types (TECH-DEBT #42), so nothing is narrowed.
    #[test]
    fn reported_types_are_typeof() {
        let db = db(&[]);
        // (expression, its type as DuckDB spells it)
        let cases: &[(&str, &str)] = &[
            ("TRUE", "BOOLEAN"),
            ("1::TINYINT", "TINYINT"),
            ("1::INTEGER", "INTEGER"),
            ("1::BIGINT", "BIGINT"),
            ("1::HUGEINT", "HUGEINT"),
            ("1::UHUGEINT", "UHUGEINT"),
            ("1::UBIGINT", "UBIGINT"),
            ("1::DOUBLE", "DOUBLE"),
            ("TIMESTAMP '2024-01-01'", "TIMESTAMP"),
            ("DATE '2024-01-01'", "DATE"),
            ("INTERVAL 1 DAY", "INTERVAL"),
            ("'a'", "VARCHAR"),
            ("'2024-01-01'::TIMESTAMPTZ", "TIMESTAMP WITH TIME ZONE"),
            ("gen_random_uuid()", "UUID"),
            ("1.5::DECIMAL(10,3)", "DECIMAL(10,3)"),
            ("[1, 2]", "INTEGER[]"),
            ("[1::HUGEINT]", "HUGEINT[]"),
            ("1::SMALLINT", "SMALLINT"),
            ("1::UTINYINT", "UTINYINT"),
            ("1::USMALLINT", "USMALLINT"),
            ("1::UINTEGER", "UINTEGER"),
            ("1::FLOAT", "FLOAT"),
            ("TIME '01:02:03'", "TIME"),
            ("'a'::BLOB", "BLOB"),
            ("'2024-01-01'::TIMESTAMP_S", "TIMESTAMP_S"),
            ("'2024-01-01'::TIMESTAMP_MS", "TIMESTAMP_MS"),
            ("'2024-01-01'::TIMESTAMP_NS", "TIMESTAMP_NS"),
            ("'01:02:03+00'::TIMETZ", "TIME WITH TIME ZONE"),
            ("'101'::BIT", "BIT"),
            ("[1, 2]::INTEGER[2]", "INTEGER[2]"),
            ("'x'::ENUM('x', 'y')", "ENUM('x', 'y')"),
            ("{'a': 1}", "STRUCT(a INTEGER)"),
            ("MAP {'a': 1}", "MAP(VARCHAR, INTEGER)"),
        ];
        for (expr, want) in cases {
            let got = unsafe { probe_output_types(db.conn, &format!("SELECT {expr} AS c")) }
                .unwrap_or_else(|e| panic!("probe of {expr} failed: {e:?}"));
            assert_eq!(
                got,
                vec![ProbedColumn {
                    name: "c".to_string(),
                    data_type: (*want).to_string()
                }],
                "reported type of {expr}"
            );
            let t = unsafe { probe_typeof(&db, &format!("SELECT typeof({expr}) AS t")) };
            assert_eq!(&t, want, "typeof({expr})");
        }
    }

    /// Read the single VARCHAR cell of `sql`.
    unsafe fn probe_typeof(db: &RawDb, sql: &str) -> String {
        let mut result = crate::query::raw_sql::execute_sql_checked(db.conn, sql).expect("typeof");
        let chunk = ffi::duckdb_result_get_chunk(result, 0);
        let v = crate::query::raw_sql::read_varchar_from_vector(chunk, 0, 0);
        ffi::duckdb_destroy_data_chunk(&mut { chunk });
        ffi::duckdb_destroy_result(&raw mut result);
        v
    }

    #[test]
    fn dimensions_report_their_column_types() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::DIMENSIONS);
        assert_eq!(t.dimension(None, "region", None), "VARCHAR");
        assert_eq!(t.dimension(None, "placed", None), "DATE");
        assert_eq!(t.dimension(None, "tags", None), "VARCHAR[]");
    }

    /// Two tables' members of one name are each typed as their own table's
    /// (`expand::shared_names`).
    #[test]
    fn members_of_a_name_two_tables_share_are_typed_by_table() {
        let db = db(ORDERS);
        let def = def_from(
            "AS
            TABLES (o AS orders PRIMARY KEY (id), c AS customers PRIMARY KEY (id))
            RELATIONSHIPS (oc AS o(cust_id) REFERENCES c)
            FACTS (o.size AS o.qty, c.size AS c.tier)
            DIMENSIONS (o.region AS o.region, c.region AS c.tier)
            METRICS (o.total AS SUM(size), c.total AS MAX(size))",
        );
        let t = types_on(&db, &def, Wanted::ALL);
        assert_eq!(t.dimension(Some("o"), "region", None), "VARCHAR");
        assert_eq!(t.dimension(Some("c"), "region", None), "SMALLINT");
        assert_eq!(t.fact(Some("o"), "size", None), "INTEGER");
        assert_eq!(t.fact(Some("c"), "size", None), "SMALLINT");
        assert_eq!(t.metric(Some("o"), "total", None), "HUGEINT");
        assert_eq!(t.metric(Some("c"), "total", None), "SMALLINT");
    }

    /// A name stored quoted with a dot in it (`"o.size"`) is one identifier,
    /// and so is its output column's name.
    #[test]
    fn a_member_declared_with_a_quoted_dotted_name_is_typed() {
        let db = db(ORDERS);
        let def = def_from(
            "AS
            TABLES (o AS orders PRIMARY KEY (id))
            FACTS (o.\"o.size\" AS o.qty)
            DIMENSIONS (o.\"o.region\" AS o.region)",
        );
        let t = types_on(&db, &def, Wanted::ALL);
        assert_eq!(t.dimension(Some("o"), "\"o.region\"", None), "VARCHAR");
        assert_eq!(t.fact(Some("o"), "\"o.size\"", None), "INTEGER");
    }

    #[test]
    fn quoted_mixed_case_dimension_on_a_joined_table_is_typed() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::DIMENSIONS);
        assert_eq!(t.dimension(None, "\"Customer Name\"", None), "VARCHAR");
        assert_eq!(t.dimension(None, "tier", None), "SMALLINT");
    }

    /// Aggregates whose type differs from their input's.
    #[test]
    fn aggregate_metrics_report_the_aggregate_type() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::METRICS);
        assert_eq!(t.metric(None, "order_count", None), "BIGINT");
        assert_eq!(t.metric(None, "avg_qty", None), "DOUBLE");
        // SUM over an integer column is a HUGEINT, and is reported as one.
        assert_eq!(t.metric(None, "total_qty", None), "HUGEINT");
        assert_eq!(t.metric(None, "total_amount", None), "DECIMAL(38,2)");
    }

    #[test]
    fn derived_metric_is_typed() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::METRICS);
        assert_eq!(t.metric(None, "avg_order", None), "DOUBLE");
    }

    #[test]
    fn window_metric_is_typed_with_its_required_dimensions() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::METRICS);
        assert_eq!(t.metric(None, "qty_lag", None), "HUGEINT");
    }

    /// The semi-additive metric cannot share a query with the derived one
    /// (`SemiAdditiveUnsupportedExpression`), so the metrics batch fails and
    /// every metric is typed by the per-member fallback.
    #[test]
    fn semi_additive_metric_is_typed_when_the_batch_cannot_expand() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::METRICS);
        assert_eq!(t.metric(None, "closing_amount", None), "DECIMAL(38,2)");
        assert_eq!(t.metric(None, "order_count", None), "BIGINT");
    }

    #[test]
    fn private_members_are_typed() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::ALL);
        assert_eq!(t.metric(None, "score_sum", None), "DOUBLE");
        assert_eq!(t.fact(None, "raw_score", None), "DOUBLE");
    }

    #[test]
    fn facts_report_their_row_level_type() {
        let db = db(ORDERS);
        let t = types_on(&db, &def_from(ORDERS_VIEW), Wanted::FACTS);
        assert_eq!(t.fact(None, "line_total", None), "DECIMAL(18,2)");
    }

    /// A dropped source table empties only its own members' types.
    #[test]
    fn dropped_table_leaves_only_its_members_untyped() {
        let db = db(&[
            "CREATE TABLE keep (id INTEGER PRIMARY KEY, k VARCHAR, n BIGINT)",
            "CREATE TABLE gone (id INTEGER PRIMARY KEY, keep_id INTEGER, g DOUBLE)",
        ]);
        let def = def_from(
            "AS TABLES (k AS keep PRIMARY KEY (id), g AS gone PRIMARY KEY (id))
             RELATIONSHIPS (gk AS g(keep_id) REFERENCES k)
             DIMENSIONS (k.k AS k.k, g.g_dim AS g.g)
             METRICS (k.n_total AS SUM(k.n), g.g_total AS SUM(g.g))",
        );
        unsafe { db.exec("DROP TABLE gone") };
        let t = types_on(&db, &def, Wanted::ALL);
        assert_eq!(t.dimension(None, "k", None), "VARCHAR");
        assert_eq!(t.dimension(None, "g_dim", None), "");
        assert_eq!(t.metric(None, "n_total", None), "HUGEINT");
        assert_eq!(t.metric(None, "g_total", None), "");
    }

    /// A legacy definition's declared `output_type` is the fallback when the
    /// probe cannot type the member.
    #[test]
    fn declared_output_type_is_the_fallback_for_an_untypable_member() {
        let db = db(&[]);
        let mut def = def_from("AS TABLES (t AS missing PRIMARY KEY (id)) DIMENSIONS (t.d AS t.d)");
        def.dimensions[0].output_type = Some("VARCHAR(10)".to_string());
        let t = types_on(&db, &def, Wanted::DIMENSIONS);
        assert_eq!(
            t.dimension(None, "d", def.dimensions[0].output_type.as_ref()),
            "VARCHAR(10)"
        );
        assert_eq!(t.dimension(None, "d", None), "");
    }

    /// Cost guard: a view whose members can share a query costs one probe per
    /// member kind, however many members it has — and only the kinds asked for.
    #[test]
    fn members_are_probed_in_one_batch_per_kind() {
        let db = db(ORDERS);
        let def = def_from(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             FACTS (o.f1 AS o.qty, o.f2 AS o.amount, o.f3 AS o.score)
             DIMENSIONS (o.d1 AS o.region, o.d2 AS o.placed, o.d3 AS o.qty, o.d4 AS o.score)
             METRICS (o.m1 AS SUM(o.qty), o.m2 AS COUNT(*), o.m3 AS AVG(o.score))",
        );
        let mut calls = 0usize;
        let t = infer(&def, Wanted::ALL, &mut |sql| {
            calls += 1;
            unsafe { probe_output_types(db.conn, sql) }
        });
        assert_eq!(calls, 3, "one probe per member kind");
        assert_eq!(t.dimension(None, "d4", None), "DOUBLE");
        assert_eq!(t.metric(None, "m2", None), "BIGINT");
        assert_eq!(t.fact(None, "f2", None), "DECIMAL(10,2)");

        let mut calls = 0usize;
        let _ = infer(&def, Wanted::DIMENSIONS, &mut |sql| {
            calls += 1;
            unsafe { probe_output_types(db.conn, sql) }
        });
        assert_eq!(calls, 1, "only the wanted kind is probed");
    }

    /// When a batch fails, every member of that kind is retried on its own —
    /// and no more than that.
    #[test]
    fn a_failed_batch_falls_back_to_one_probe_per_member() {
        let db = db(ORDERS);
        let def = def_from(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             DIMENSIONS (o.d1 AS o.region, o.d2 AS o.nope, o.d3 AS o.qty)",
        );
        let mut calls = 0usize;
        let t = infer(&def, Wanted::DIMENSIONS, &mut |sql| {
            calls += 1;
            unsafe { probe_output_types(db.conn, sql) }
        });
        assert_eq!(calls, 1 + 3, "one batch, then one probe per dimension");
        assert_eq!(t.dimension(None, "d1", None), "VARCHAR");
        assert_eq!(t.dimension(None, "d2", None), "");
        assert_eq!(t.dimension(None, "d3", None), "INTEGER");
    }

    /// A probe column that does not line up with the requested member (a
    /// mis-mapped batch) must not be attributed to it.
    #[test]
    fn a_misaligned_probe_result_is_not_attributed() {
        let def = def_from(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             DIMENSIONS (o.d1 AS o.region, o.d2 AS o.qty)",
        );
        let t = infer(&def, Wanted::DIMENSIONS, &mut |_sql| {
            Ok(vec![ProbedColumn {
                name: "something_else".to_string(),
                data_type: "INTEGER".to_string(),
            }])
        });
        assert_eq!(t, MemberTypes::default());
    }

    const FLIGHTS: &[&str] = &[
        "CREATE TABLE airports (code VARCHAR, city VARCHAR, elevation INTEGER)",
        "CREATE TABLE flights (id INTEGER, dep VARCHAR, arr VARCHAR, carrier VARCHAR, \
         dist DOUBLE)",
    ];

    /// Two relationships to `airports`: its members are ambiguous when
    /// queried without a role, so their own probes are rejected and they are
    /// typed on the single-role copy. Members that resolve without a role, or
    /// carry their own `USING`, keep their direct probe.
    const FLIGHTS_VIEW: &str = "AS
        TABLES (f AS flights PRIMARY KEY (id), a AS airports PRIMARY KEY (code))
        RELATIONSHIPS (dep_ap AS f(dep) REFERENCES a, arr_ap AS f(arr) REFERENCES a)
        FACTS (a.elev_m AS a.elevation * 0.3048, f.dist_km AS f.dist * 1.609)
        DIMENSIONS (a.city AS a.city, f.carrier AS f.carrier)
        METRICS (
            f.departures USING (dep_ap) AS COUNT(*),
            f.arrivals USING (arr_ap) AS COUNT(*),
            a.max_elevation AS MAX(a.elevation),
            f.total_dist AS SUM(f.dist)
        )";

    #[test]
    fn role_played_dimension_is_typed() {
        let db = db(FLIGHTS);
        let t = types_on(&db, &def_from(FLIGHTS_VIEW), Wanted::DIMENSIONS);
        assert_eq!(t.dimension(None, "city", None), "VARCHAR");
        assert_eq!(t.dimension(None, "carrier", None), "VARCHAR");
    }

    #[test]
    fn role_played_fact_is_typed() {
        let db = db(FLIGHTS);
        let t = types_on(&db, &def_from(FLIGHTS_VIEW), Wanted::FACTS);
        assert_eq!(t.fact(None, "elev_m", None), "DECIMAL(15,4)");
        assert_eq!(t.fact(None, "dist_km", None), "DOUBLE");
    }

    #[test]
    fn role_played_metric_is_typed() {
        let db = db(FLIGHTS);
        let t = types_on(&db, &def_from(FLIGHTS_VIEW), Wanted::METRICS);
        assert_eq!(t.metric(None, "max_elevation", None), "INTEGER");
        assert_eq!(t.metric(None, "departures", None), "BIGINT");
        assert_eq!(t.metric(None, "arrivals", None), "BIGINT");
        assert_eq!(t.metric(None, "total_dist", None), "DOUBLE");
    }

    // ---- Cancellation (PR #248 review) --------------------------------------
    //
    // A probe's own interrupt checks may not see the caller's cancellation
    // (under `cargo test` it runs on a connection of its own, whose flag
    // nothing sets when the *caller* is cancelled). Typing must therefore stop
    // on the caller's word, and a probe the engine itself reports as
    // interrupted must stop it too — never be filed as "type unknown" and
    // followed by every remaining fallback probe.

    const CANCEL_VIEW: &str = "AS TABLES (o AS orders PRIMARY KEY (id))
         FACTS (o.f1 AS o.qty)
         DIMENSIONS (o.d1 AS o.region, o.d2 AS o.nope, o.d3 AS o.qty)
         METRICS (o.m1 AS SUM(o.qty))";

    /// A probe reporting an interrupt ends typing with `Interrupted`, after
    /// that one probe: no per-member fallback, no further member kinds.
    #[test]
    fn an_interrupted_probe_stops_typing_and_is_reported() {
        let def = def_from(CANCEL_VIEW);
        let mut calls = 0usize;
        let got = infer_member_types("v", &def, Wanted::ALL, &|| false, &mut |_sql| {
            calls += 1;
            Err(ProbeError::Interrupted)
        });
        assert_eq!(got, Err(Interrupted));
        assert_eq!(calls, 1, "nothing is probed after the interrupt");
    }

    /// The caller's cancellation is consulted before every probe, so a cancel
    /// that lands between probes stops the next one from running.
    #[test]
    fn a_cancelled_caller_stops_typing_before_the_next_probe() {
        let db = db(ORDERS);
        let def = def_from(CANCEL_VIEW);
        let calls = std::cell::Cell::new(0usize);
        // Cancelled as soon as the first probe has run (the dimension batch,
        // which fails on `o.nope` and would otherwise fall back per member).
        let cancelled = || calls.get() >= 1;
        let got = infer_member_types("v", &def, Wanted::ALL, &cancelled, &mut |sql| {
            calls.set(calls.get() + 1);
            unsafe { probe_output_types(db.conn, sql) }
        });
        assert_eq!(got, Err(Interrupted));
        assert_eq!(calls.get(), 1, "the cancel is seen before the second probe");

        let calls = std::cell::Cell::new(0usize);
        let got = infer_member_types("v", &def, Wanted::ALL, &|| true, &mut |_sql| {
            calls.set(calls.get() + 1);
            Ok(Vec::new())
        });
        assert_eq!(got, Err(Interrupted));
        assert_eq!(calls.get(), 0, "an already-cancelled caller probes nothing");
    }

    /// Ordinary probe failures are still per-member and never end typing,
    /// however many there are.
    #[test]
    fn ordinary_probe_failures_do_not_end_typing() {
        let def = def_from(CANCEL_VIEW);
        let mut calls = 0usize;
        let got = infer_member_types("v", &def, Wanted::ALL, &|| false, &mut |_sql| {
            calls += 1;
            Err(ProbeError::Failed("Binder Error: nope".to_string()))
        });
        assert_eq!(got, Ok(MemberTypes::default()));
        // dims: batch + 3 singles; facts: 1; metrics: 1.
        assert_eq!(calls, 4 + 1 + 1, "every fallback probe still runs");
    }

    /// A probe the engine interrupts is classified as `Interrupted`, not as an
    /// ordinary failure. The probe DESCRIBEs its statement, which binds it
    /// without running it, so a probe is over in about a millisecond and an
    /// interrupt fired from another thread lands inside one only some of the
    /// time (a statement resets the connection's flag when it starts). So the
    /// test probes until one is interrupted, and every probe the interrupt hit
    /// must say so.
    #[test]
    fn an_engine_interrupt_is_classified_as_interrupted() {
        struct SendConn(ffi::duckdb_connection);
        // SAFETY: `duckdb_interrupt` is the C API's cross-thread cancel entry
        // point; the handle outlives the interrupter (joined below).
        unsafe impl Send for SendConn {}

        let db = db(&[]);
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let conn = SendConn(db.conn);
        let stop = std::sync::Arc::clone(&done);
        let interrupter = std::thread::spawn(move || {
            let conn = conn;
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                unsafe { ffi::duckdb_interrupt(conn.0) };
                std::thread::yield_now();
            }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut interrupted = false;
        while !interrupted && std::time::Instant::now() < deadline {
            match unsafe {
                probe_output_types(db.conn, "SELECT sum(i) AS s FROM range(1000000000000) t(i)")
            } {
                Err(ProbeError::Interrupted) => interrupted = true,
                Ok(_) => {}
                Err(other) => panic!("an interrupted probe was not classified: {other:?}"),
            }
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        interrupter.join().expect("interrupter thread");
        assert!(interrupted, "no probe was interrupted within the deadline");
    }

    /// [`first_unbound_member`] probing on `db`, for a caller that is never
    /// cancelled.
    fn unbound_on(db: &RawDb, def: &SemanticViewDefinition) -> Option<UnboundMember> {
        first_unbound_member("v", def, &|| false, &mut |sql| unsafe {
            probe_output_types(db.conn, sql)
        })
        .expect("nothing cancels this call")
    }

    /// Every member of a sound view binds: PRIVATE members, a derived metric,
    /// a window metric and a semi-additive one included.
    #[test]
    fn every_member_of_a_sound_view_binds() {
        let db = db(ORDERS);
        assert_eq!(unbound_on(&db, &def_from(ORDERS_VIEW)), None);
    }

    /// Role-played members bind through the single-role copy, so a view over a
    /// role-playing table is not refused.
    #[test]
    fn role_played_members_bind() {
        let db = db(FLIGHTS);
        assert_eq!(unbound_on(&db, &def_from(FLIGHTS_VIEW)), None);
    }

    fn assert_unbound(body: &str, kind: &str, name: &str, error: &str) {
        let db = db(ORDERS);
        let u = unbound_on(&db, &def_from(body)).unwrap_or_else(|| panic!("{name} must not bind"));
        assert_eq!((u.kind, u.name.as_str()), (kind, name));
        assert!(u.error.contains(error), "{}", u.error);
    }

    /// A table no member reads is still bound: a missing one refuses the
    /// CREATE, as Snowflake resolves every logical table.
    #[test]
    fn a_table_no_member_reads_must_exist() {
        assert_unbound(
            "AS TABLES (o AS orders PRIMARY KEY (id), x AS no_such_table PRIMARY KEY (id))
             RELATIONSHIPS (ox AS o(cust_id) REFERENCES x)
             METRICS (o.n AS COUNT(*))",
            "table",
            "x",
            "no_such_table",
        );
    }

    #[test]
    fn an_invalid_date_part_does_not_bind() {
        assert_unbound(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             DIMENSIONS (o.region AS o.region, o.fn AS date_trunc('fortnight', o.placed))",
            "dimension",
            "fn",
            "extract specifier \"fortnight\" not recognized",
        );
    }

    #[test]
    fn an_unknown_column_in_a_fact_does_not_bind() {
        assert_unbound(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             FACTS (PRIVATE o.f AS o.nosuch)
             METRICS (o.n AS COUNT(*))",
            "fact",
            "f",
            "nosuch",
        );
    }

    #[test]
    fn an_unknown_function_in_a_metric_does_not_bind() {
        assert_unbound(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             METRICS (o.n AS COUNT(*), o.m AS SUM(nosuch_fn(o.qty)))",
            "metric",
            "m",
            "nosuch_fn",
        );
    }

    /// A window metric is probed with the dimensions its spec requires, so
    /// it binds; one over a metric that does not bind is reported after it.
    #[test]
    fn a_window_metric_is_probed_with_its_required_dimensions() {
        assert_unbound(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             DIMENSIONS (o.placed AS o.placed)
             METRICS (o.bad AS SUM(o.nosuch), o.lagged AS LAG(bad, 1) OVER (ORDER BY placed))",
            "metric",
            "bad",
            "nosuch",
        );
    }

    /// A probe that does not line up with its request is not an error to
    /// report: only a member whose probe expanded and failed to bind is.
    #[test]
    fn a_misaligned_probe_is_not_reported() {
        let def = def_from(
            "AS TABLES (o AS orders PRIMARY KEY (id))
             DIMENSIONS (o.d1 AS o.region)",
        );
        let u = first_unbound_member("v", &def, &|| false, &mut |_sql| {
            Ok(vec![ProbedColumn {
                name: "something_else".to_string(),
                data_type: "INTEGER".to_string(),
            }])
        })
        .expect("nothing cancels this call");
        assert_eq!(u, None);
    }
}
