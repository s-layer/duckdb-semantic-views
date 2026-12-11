//! Per-grain ("own-grain") metric aggregation — the Snowflake-parity path for
//! multi-grain queries (TECH-DEBT #35).
//!
//! # Why
//!
//! Every other aggregation strategy in this crate anchors the generated query
//! `FROM <base table>` and `LEFT JOIN`s outward, so every metric is computed
//! over one joined row set. A metric whose grain is *not* the base grain is
//! therefore aggregated over the multiplied join: a metric on a parent of the
//! base table is counted once per base row, and two metrics either side of a
//! fan-out edge inflate each other. v0.11.0 made those shapes **error**
//! (`RootGrainFanTrap` / `MetricFanTrap`) rather than silently inflate.
//!
//! Snowflake answers them instead, by computing each metric at its own grain.
//! This module does the same: each grain gets a CTE anchored at *its* table,
//! aggregating only that table's rows, and the pre-aggregated results are joined
//! on the queried dimensions.
//!
//! ```sql
//! WITH __sv_grain_0 AS (          -- the base-grain metrics
//!     SELECT o.status AS "__sv_d0", SUM(o.amount) AS "__sv_m0"
//!     FROM "orders" AS "o" GROUP BY 1
//! ), __sv_grain_1 AS (            -- the line-item-grain metrics
//!     SELECT o.status AS "__sv_d0", COUNT(*) AS "__sv_m0"
//!     FROM "line_items" AS "li"
//!     LEFT JOIN "orders" AS "o" ON "li"."order_id" = "o"."id" GROUP BY 1
//! )
//! SELECT COALESCE("__sv_grain_0"."__sv_d0", "__sv_grain_1"."__sv_d0") AS "status",
//!        "__sv_grain_0"."__sv_m0" AS "order_total",
//!        "__sv_grain_1"."__sv_m0" AS "item_count"
//! FROM __sv_grain_0
//! FULL OUTER JOIN __sv_grain_1
//!   ON "__sv_grain_0"."__sv_d0" IS NOT DISTINCT FROM "__sv_grain_1"."__sv_d0"
//! ```
//!
//! # Scope
//!
//! [`plan`] returns `None` — leaving the base-anchored path and its fan-trap
//! fence exactly as they were — unless the query BOTH needs per-grain treatment
//! (a base-anchored `FROM` would inflate it) AND is eligible for it. So
//! single-grain SQL is byte-identical to v0.11.0, and the shapes per-grain
//! cannot define keep their v0.11.0 error:
//!
//! - a dimension **below** a metric's grain (the metric's rows genuinely fan
//!   across the dimension's values) — `FanTrap`, raised by the fence;
//! - a query that reaches a **role-played** table without saying which role it
//!   means. Which of the several relationship instances a grain CTE should join
//!   is what `USING` answers, and a co-queried metric's `USING` is now honoured:
//!   the grain CTEs join the NAMED edge under its scoped alias (`a__dep`) and
//!   emit the dimension against it, matching the base-anchored path.
//!
//!   Without that context the query is still declined, and the rescue is
//!   deliberately narrow — it covers a queried DIMENSION's own table only. A
//!   `where_clause` member on a role-played table, a metric's own grain table, or
//!   a table reachable only *through* a role-played one are all still declined:
//!   only a dimension's expression is rewritten to the scoped alias, so nothing
//!   else can say which role it means without guessing.
//!
//!   Note the scope: this is asked of the QUERY, not the definition, so a
//!   definition that declares role-playing somewhere does not lose per-grain
//!   emission for queries that never reach it.
//!
//! Window metrics never reach the planner: `window::expand_over_result`
//! expands the query with each window replaced by its inner metric as an
//! ordinary query, which may be planned here, and runs the windows over its
//! rows.
//!
//! *Active* semi-additive metrics are no longer in that list. A single
//! grain re-points `__sv_snapshot` at the metric's own table via
//! [`snapshot_cte_anchor`], and is left to the base-anchored emitter. A query spanning several grains
//! emits the snapshot as ONE GROUP's CTE, nested as `SELECT <outer> FROM
//! (<inner>)` so its rows are ranked before that grain aggregates them, while
//! sibling groups aggregate normally (see [`render_snapshot_group`]).

use std::collections::{HashMap, HashSet};

use crate::model::{Dimension, Join, Metric, SemanticViewDefinition};

use super::fan_trap::{metric_grain, GrainGraph};
use super::join_resolver::{push_join_clauses, ResolvedJoin};
use super::resolution::{quote_ident, quote_stored_ident};
use super::select_spec::{
    push_from_anchor, push_group_by_ordinals, FromSource, GroupBy, SelectItem, SelectSpec,
};
use super::where_clause::ResolvedWhere;

/// The CTE name for grain group `i`. Bare (unquoted) by construction — the
/// index is the only variable part — matching `__sv_agg` / `__sv_snapshot`.
fn grain_cte(index: usize) -> String {
    format!("__sv_grain_{index}")
}

/// Reference to grain group `group`'s column `column`, qualified by its CTE.
fn column_ref(group: usize, column: &str) -> String {
    format!("{}.{}", quote_ident(&grain_cte(group)), quote_ident(column))
}

/// The internal alias of the `i`th queried dimension inside every grain CTE.
/// Positional rather than the dimension's own name so a declared name can never
/// collide with the join keys (or with a metric column) inside the CTE.
fn dim_column(index: usize) -> String {
    format!("__sv_d{index}")
}

/// The internal alias of the `i`th aggregate column within one grain CTE.
fn metric_column(index: usize) -> String {
    format!("__sv_m{index}")
}

/// What a FROM anchored anywhere but the base table must join for the fact
/// expressions its metrics and dimensions inline to bind (PAR-6), and for the
/// `where_clause` members' tables: the bare tables to walk out to, and the
/// `USING`-selected relationship instances to join under their scoped aliases.
pub(super) struct AnchorNeeds<'a> {
    /// Tables joined under their own alias, each once, in first-reached order.
    pub(super) bare: Vec<String>,
    /// Relationships joined under `<table>__<rel>` (TECH-DEBT #69 / #71).
    pub(super) scoped: Vec<&'a Join>,
}

/// Compute [`AnchorNeeds`] for `metrics` (the queried ones; every metric each
/// reaches is walked) and `resolved_dims`, plus the `where_clause` tables.
///
/// The one place every anchored emitter decides bare-or-scoped — the grain
/// CTEs, the window `__sv_agg` CTE and the semi-additive snapshot (reviewbot,
/// #250: each had grown its own copy, and they disagreed). The decision is
/// made per base metric and per fact table exactly as
/// `facts::rewrite_using_scoped_refs` makes it when it requalifies that
/// metric's inlined text: a table is scoped only when exactly one distinct
/// relationship of that metric's `USING` targets it and it is not the metric's
/// own table; otherwise the text still names the bare alias, so the bare table
/// is joined. One metric's scoped instance therefore never removes the bare
/// join another metric (or a dimension) in the same FROM still names.
///
/// The planner has already established the anchor is not fanned by the paths it
/// emits, and `check_referenced_fact_fan_traps` has already rejected a fact on
/// a table that fans its member — so nothing joined here multiplies the anchor.
pub(super) fn anchor_needs<'a>(
    def: &'a SemanticViewDefinition,
    metrics: &[&Metric],
    resolved_dims: &[&Dimension],
    where_tables: &[String],
) -> AnchorNeeds<'a> {
    let mut needs = AnchorNeeds {
        bare: Vec::new(),
        scoped: Vec::new(),
    };
    let push_bare = |t: &str, bare: &mut Vec<String>| {
        if !bare.iter().any(|b| b.eq_ignore_ascii_case(t)) {
            bare.push(t.to_string());
        }
    };
    for t in where_tables {
        push_bare(t, &mut needs.bare);
    }
    // Every metric each one reaches, not just its own expression: a derived
    // metric's expression names METRICS and a window metric's names its inner
    // metric, so the fact references live in the metrics inlined into them.
    // Scanning only `met.expr` reintroduced PAR-6 inside the grain CTE for a
    // derived metric over a cross-table fact (Copilot, #200).
    let mut reached: Vec<&Metric> = Vec::new();
    for met in metrics {
        for m in metrics_reached(def, met) {
            if !reached.iter().any(|r| std::ptr::eq(*r, m)) {
                reached.push(m);
            }
        }
    }
    for m in reached {
        let roles = using_roles_by_target(def, m);
        for t in super::facts::collect_referenced_fact_tables(&m.expr, &def.facts) {
            let key = crate::ident::normalize_ident_part(&t);
            match roles.iter().find(|(target, _)| *target == key) {
                Some((_, joins)) if joins.len() == 1 => {
                    if !needs.scoped.iter().any(|j| std::ptr::eq(*j, joins[0])) {
                        needs.scoped.push(joins[0]);
                    }
                }
                _ => push_bare(&t, &mut needs.bare),
            }
        }
    }
    // TECH-DEBT #54: a grain CTE projects the queried dimension expressions as
    // its group keys, and those are fact-inlined too -- so a fact a dimension
    // reaches on another table has to be joined inside this CTE (Copilot,
    // #200). A dimension's expression is never `USING`-scoped, so always bare.
    for dim in resolved_dims {
        for t in super::facts::collect_referenced_fact_tables(&dim.expr, &def.facts) {
            push_bare(&t, &mut needs.bare);
        }
    }
    needs
}

/// A base metric's `USING` relationships grouped by the (normalized) table they
/// target, distinct by edge and skipping the metric's own table — the grouping
/// `facts::rewrite_using_scoped_refs` rewrites by. Empty for a derived metric,
/// whose `USING` (if any) that rewrite never applies.
fn using_roles_by_target<'a>(
    def: &'a SemanticViewDefinition,
    met: &Metric,
) -> Vec<(String, Vec<&'a Join>)> {
    let mut by_target: Vec<(String, Vec<&'a Join>)> = Vec::new();
    let Some(own) = met.source_table.as_deref() else {
        return by_target;
    };
    let own = crate::ident::normalize_ident_part(own);
    for rel in &met.using_relationships {
        let Some(join) = crate::graph::find_relationship(&def.joins, rel) else {
            continue;
        };
        let target = crate::ident::normalize_ident_part(&join.table);
        if target == own {
            continue;
        }
        match by_target.iter_mut().find(|(t, _)| *t == target) {
            Some((_, joins)) => {
                if !joins.iter().any(|j| std::ptr::eq(*j, join)) {
                    joins.push(join);
                }
            }
            None => by_target.push((target, vec![join])),
        }
    }
    by_target
}

/// The metrics a grain group computes, resolved from its canonical names.
fn group_metrics<'a>(def: &'a SemanticViewDefinition, group: &Group) -> Vec<&'a Metric> {
    group
        .metric_names
        .iter()
        .filter_map(|name| {
            def.metrics
                .iter()
                .find(|m| crate::ident::normalize_ident_part(&m.name) == *name)
        })
        .collect()
}

/// One grain group: the table its CTE is anchored at, the role each
/// role-played dimension table plays for its metrics, and the aggregate columns
/// computed there.
///
/// Metrics at one grain that reach a role-played dimension table through
/// DIFFERENT relationships (`departures USING (dep)`, `arrivals USING (arr)`)
/// are separate groups: each groups the dimension through its own instance, and
/// the CTEs are outer-merged on the dimension values, as Snowflake merges
/// per-metric results (Phase 6.3).
struct Group {
    /// Lowercased table alias the CTE is anchored `FROM`.
    anchor: String,
    /// Lowercased role-played dimension table -> the relationship this group's
    /// metrics reach it by, as declared. Empty when no queried dimension is on a
    /// role-played table.
    roles: HashMap<String, String>,
    /// Lowercased table -> the path `[anchor, …, table]` this group's metrics
    /// reach it by, for each table the anchor reaches by several paths through
    /// different tables (a diamond) of which their `USING` picks one
    /// (`multi_path::pinned_route`). Empty
    /// when the query reaches no such table. Metrics that pick different
    /// paths are separate groups, outer-merged like different roles.
    paths: HashMap<String, Vec<String>>,
    /// The relationships this group's metrics' `USING` names for a hop on one
    /// of `paths` that the parent takes by several relationships (a role-played
    /// table on the way to a table past it that a second path reaches too, so
    /// `roles` holds no role for it): the hop is joined on that relationship
    /// ([`hop_using`]). Metrics naming different ones are separate groups.
    using: Vec<String>,
    /// Aggregate expressions, in emission order. The `i`th is aliased
    /// [`metric_column(i)`](metric_column).
    exprs: Vec<String>,
    /// Canonical names of the metrics contributing each expression, parallel to
    /// `exprs`. A snapshot group needs the metrics themselves — `USING`,
    /// `NON ADDITIVE BY`, and the aggregate to decompose — not the already-built
    /// expression, and storing names rather than `&Metric` keeps [`Plan`] free
    /// of a lifetime.
    metric_names: Vec<String>,
    /// Phase 7.3 and PR 4c: the anchor's key columns when a queried dimension
    /// or a `where_clause` member fans the anchor's rows out (across a
    /// many-to-many bridge or any other single path that
    /// [`super::fan_trap`]'s `fan_out_counts_once` accepts), `None` otherwise.
    /// The name is from 7.3, when only a bridge did. A bridged group counts
    /// each anchor row once per group by
    /// joining it to the `SELECT DISTINCT` of its (key, dimensions) pairs; see
    /// [`render_bridged_group`].
    bridge_key: Option<Vec<String>>,
}

/// How one requested metric's output column is produced from the grain CTEs.
enum Output {
    /// The whole metric is one grain column.
    Direct { group: usize, column: usize },
    /// A derived metric assembled from component columns spanning grains: its
    /// expression with every base-metric reference already replaced by the
    /// component's qualified CTE column reference.
    Derived { expr: String },
}

/// A per-grain execution plan: the grain groups to emit as CTEs, and how each
/// requested metric's output column is built from them.
pub(super) struct Plan {
    groups: Vec<Group>,
    /// One entry per requested metric, in request order.
    outputs: Vec<Output>,
}

impl Plan {
    /// Whether the plan is a single grain with no cross-grain assembly, in which
    /// case the query is emitted flat (anchored at that grain) instead of as a
    /// one-CTE wrapper.
    fn is_single_group(&self) -> bool {
        self.groups.len() == 1
    }

    /// Whether some group reaches a dimension or filter by fanning its anchor
    /// out. [`mark_bridged_groups`] bridges every such group or declines the
    /// plan, so this means every fanning group deduplicates, which tells the
    /// fan-trap fence to let those paths through.
    pub(super) fn crosses_bridge(&self) -> bool {
        self.groups.iter().any(|g| g.bridge_key.is_some())
    }
}

/// Working state while partitioning a query's metrics into grain groups.
struct Partition {
    groups: Vec<Group>,
    /// [`group_key`] of a group's anchor and roles -> index into `groups`.
    index: HashMap<String, usize>,
}

/// The key one grain group is found by: its anchor plus the scoped alias of each
/// role it plays, sorted. Built from the scoped alias rather than the declared
/// relationship name because `scoped_join_alias` normalizes the spelling, so
/// `dep` and `"Dep"` key one group.
fn group_key(
    anchor: &str,
    roles: &HashMap<String, String>,
    paths: &HashMap<String, Vec<String>>,
    using: &[String],
) -> String {
    let mut scoped: Vec<String> = roles
        .iter()
        .map(|(table, rel)| super::join_resolver::scoped_join_alias(table, rel))
        .chain(paths.values().map(|path| path.join("\u{1}")))
        .chain(using.iter().map(|rel| format!("\u{2}{rel}")))
        .collect();
    scoped.sort();
    let mut key = anchor.to_string();
    for alias in scoped {
        key.push('\0');
        key.push_str(&alias);
    }
    key
}

impl Partition {
    fn new() -> Self {
        Self {
            groups: Vec::new(),
            index: HashMap::new(),
        }
    }

    /// Add `expr` to the group for `anchor` and `roles` (creating it on first
    /// use) and return the (group, column) coordinates of the added column.
    fn push(
        &mut self,
        anchor: &str,
        roles: &HashMap<String, String>,
        paths: &HashMap<String, Vec<String>>,
        using: &[String],
        expr: String,
        metric_name: String,
    ) -> (usize, usize) {
        let group = *self
            .index
            .entry(group_key(anchor, roles, paths, using))
            .or_insert_with(|| {
                self.groups.push(Group {
                    anchor: anchor.to_string(),
                    roles: roles.clone(),
                    paths: paths.clone(),
                    using: using.to_vec(),
                    exprs: Vec::new(),
                    metric_names: Vec::new(),
                    bridge_key: None,
                });
                self.groups.len() - 1
            });
        self.groups[group].exprs.push(expr);
        self.groups[group].metric_names.push(metric_name);
        (group, self.groups[group].exprs.len() - 1)
    }
}

/// Partition the metrics into grains, decomposing a metric whose own grain
/// spans several tables into one component per referenced base metric.
/// `None` when a metric cannot be decomposed.
fn partition_metrics(
    def: &SemanticViewDefinition,
    resolved_mets: &[&Metric],
    resolved_exprs: &HashMap<String, String>,
    root: &str,
    role_dims: &[&Dimension],
    member_tables: &[(String, Option<String>)],
) -> Option<(Partition, Vec<Output>)> {
    let mut partition = Partition::new();
    let mut outputs: Vec<Output> = Vec::with_capacity(resolved_mets.len());
    for met in resolved_mets {
        // `anchored` supplies the root for any component that names no table —
        // both a metric with no source table at all and (EXP-11) a source-less
        // aggregate reached through a derived metric's dependency graph. The
        // latter is why this cannot read the table list directly: it would see
        // one grain for a metric that has two, and the fast path below would
        // anchor the root component at the other one.
        let grains = metric_grain(met, def).anchored(root);
        // A metric whose components reach a role-played dimension table through
        // different relationships has no one role, so it is decomposed like a
        // multi-grain metric: each component is grouped through its own.
        let roles = metric_roles(def, role_dims, met);
        // Likewise a derived metric whose components follow different paths
        // to a table reached several ways.
        let paths = metric_paths(def, met, root, member_tables);
        // And one whose components name different relationships for a hop
        // its path takes by several.
        let using = paths.as_ref().and_then(|p| hop_using(def, met, p));
        match (grains.len(), roles, paths, using) {
            (1, Some(roles), Some(paths), Some(using)) => {
                // A metric missing from the map is a planner bug: decline, and
                // the base-anchored path reports it
                // (`ExpandError::UnresolvedMetricExpression`).
                let expr = resolved_exprs
                    .get(&crate::ident::normalize_ident_part(&met.name))
                    .cloned()?;
                let (group, column) = partition.push(
                    &grains[0],
                    &roles,
                    &paths,
                    &using,
                    expr,
                    crate::ident::normalize_ident_part(&met.name),
                );
                outputs.push(Output::Direct { group, column });
            }
            _ => outputs.push(decompose(
                def,
                role_dims,
                member_tables,
                met,
                resolved_exprs,
                &mut partition,
            )?),
        }
    }
    Some((partition, outputs))
}

/// Decide whether this query must be computed per-grain, and how.
///
/// Returns `None` — meaning "leave the query on the base-anchored path, with the
/// full fan-trap fence" — when the query does not need per-grain treatment, or
/// when it needs it but is not eligible (see the module docs). A `Some` plan is
/// a commitment: the caller emits it via [`expand_per_grain`] and runs the fence
/// in its per-grain mode.
pub(super) fn plan(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    resolved_exprs: &HashMap<String, String>,
    where_tables: &[String],
    where_has_unqualified_member: bool,
    member_routes: Option<&[(String, Option<String>)]>,
) -> Option<Plan> {
    if def.joins.is_empty() || resolved_mets.is_empty() {
        return None; // Single-table view, or a dimensions-only query.
    }
    if !is_eligible(
        def,
        resolved_dims,
        resolved_mets,
        where_tables,
        where_has_unqualified_member,
    ) {
        return None;
    }
    let graph = GrainGraph::build(def)?;
    let root = graph.root().to_string();

    // Every queried dimension's table, in request order. Eligibility already
    // established that each carries a source table.
    let dim_tables: Vec<String> = resolved_dims
        .iter()
        .filter_map(|d| d.source_table.as_ref().map(|t| t.to_ascii_lowercase()))
        .collect();
    // Every table a grain CTE joins for a member: the dimensions', the facts
    // their expressions reach, and the `where_clause` members'. A metric's
    // path to each is pinned where the metric's `USING` picks one of several.
    // Each with the table it is read through, for a fact a member on another
    // table is written over (`multi_path::Member::via`).
    let member_tables: Vec<(String, Option<String>)> = member_routes.map_or_else(
        || {
            touched_tables(def, resolved_dims, &[], where_tables, false)
                .into_iter()
                .map(|t| (t, None))
                .collect()
        },
        <[_]>::to_vec,
    );
    // The queried dimensions, and a stand-in for each `where_clause` table a
    // metric reads on its role (TECH-DEBT #111): each group's roles are
    // resolved over both, so one filter beside two roles is read along each.
    let role_where = super::role_playing::where_role_dims(def, where_tables, resolved_mets);
    let role_dims: Vec<&Dimension> = resolved_dims
        .iter()
        .copied()
        .chain(role_where.iter())
        .collect();

    let (mut partition, outputs) = partition_metrics(
        def,
        resolved_mets,
        resolved_exprs,
        &root,
        &role_dims,
        &member_tables,
    )?;

    // Per-grain only helps when every queried dimension is reachable from every
    // anchor without fanning it, or (Phase 7.3, PR 4c) by a fan-out the group
    // then deduplicates. Where neither holds, the fence's
    // metric × dimension error is the right answer — decline and let it speak.
    mark_bridged_groups(
        def,
        &graph,
        &mut partition.groups,
        &dim_tables,
        where_tables,
    )?;

    // TECH-DEBT #71 (D1, settled against Snowflake): every metric is aggregated
    // from its OWN home table, so a query needs this path whenever any grain is
    // not the root. Only an all-root query is left to the base-anchored path —
    // there the base table IS every metric's home, so the two agree.
    //
    // This used to fire only where a base-anchored FROM would INFLATE a metric
    // (an anchor fanning relative to the root, or two anchors either side of a
    // fan-out edge), leaving a metric on a CHILD of the base table to the
    // base-anchored `FROM base LEFT JOIN child`. That join drops every child
    // row whose foreign key is NULL and manufactures a row for every childless
    // parent, so a child metric's number depended on whether a metric of
    // another grain happened to be co-queried (MM-3).
    //
    // Phase 6.3: an all-root query still needs this path when its metrics reach
    // a role-played dimension table through different relationships — the
    // base-anchored FROM can group the dimension through only one of them.
    // Phase 7.3, PR 4c: and when it fans out, which only a grain CTE dedups.
    let one_role_set = partition
        .groups
        .iter()
        .all(|g| g.roles == partition.groups[0].roles);
    let crosses_bridge = partition.groups.iter().any(|g| g.bridge_key.is_some());
    // Phase 7 (diamonds): and when a `USING` picks one of several paths to a
    // table, which the base-anchored join tree does not follow.
    let pins_a_path = partition.groups.iter().any(|g| !g.paths.is_empty());
    if partition.groups.iter().all(|g| g.anchor == root)
        && one_role_set
        && !crosses_bridge
        && !pins_a_path
    {
        return None;
    }

    // A query whose ONLY group is a snapshot group belongs to the base-anchored
    // semi-additive emitter, which `snapshot_cte_anchor` already re-points at the
    // metric's own grain (TECH-DEBT #36 increment 1). Declining here keeps that
    // verified single-CTE shape instead of re-routing it through a one-group
    // plan that would emit the same thing with an extra wrapper. Unless the
    // group follows a path a `USING` picks through a diamond: only a grain
    // CTE's joins follow it (TECH-DEBT #109).
    let queried_dim_keys: HashSet<String> = resolved_dims
        .iter()
        .map(|d| crate::ident::normalize_ident_part(&d.name))
        .collect();
    if partition.groups.len() == 1
        && partition.groups[0].paths.is_empty()
        && is_snapshot_group(def, &partition.groups[0], &queried_dim_keys)
    {
        return None;
    }
    // Phase 7.3: the snapshot CTE ranks the rows it is given before
    // aggregating, and a bridged group's rows are only deduplicated by the
    // key join this renderer adds, so an active semi-additive metric across a
    // fan-out is declined, and the fence refuses it as a fan trap.
    if partition
        .groups
        .iter()
        .any(|g| g.bridge_key.is_some() && is_snapshot_group(def, g, &queried_dim_keys))
    {
        return None;
    }

    Some(Plan {
        groups: partition.groups,
        outputs,
    })
}

/// Set each group's [`Group::bridge_key`] when a queried dimension or a
/// `where_clause` member fans its anchor out on a path that counts once per
/// group (`fan_out_counts_once`). `None` declines the plan: a dimension the
/// anchor cannot reach, or reaches only across an ASOF or range hop walked
/// backwards, or a bridged anchor with no key. A `where_clause` member on
/// such a temporal path is left to the `where_clause` fence, which refuses it.
fn mark_bridged_groups(
    def: &SemanticViewDefinition,
    graph: &GrainGraph,
    groups: &mut [Group],
    dim_tables: &[String],
    where_tables: &[String],
) -> Option<()> {
    for group in groups {
        let mut bridged = false;
        for dim_table in dim_tables {
            graph.path(&group.anchor, dim_table)?;
            if graph
                .fanning_relationship(&group.anchor, dim_table)
                .is_some()
            {
                if !graph.fan_out_counts_once(&group.anchor, dim_table) {
                    return None;
                }
                bridged = true;
            }
        }
        bridged |= where_tables.iter().any(|t| {
            let t = t.to_ascii_lowercase();
            graph.fanning_relationship(&group.anchor, &t).is_some()
                && graph.fan_out_counts_once(&group.anchor, &t)
        });
        if bridged {
            group.bridge_key = Some(anchor_key(def, &group.anchor)?);
        }
    }
    Some(())
}

/// Whether `group`'s metrics include an ACTIVE semi-additive one, in which case
/// its CTE is the nested snapshot shape rather than a flat aggregate.
fn is_snapshot_group(
    def: &SemanticViewDefinition,
    group: &Group,
    queried_dim_keys: &HashSet<String>,
) -> bool {
    group.metric_names.iter().any(|name| {
        def.metrics
            .iter()
            .find(|m| crate::ident::normalize_ident_part(&m.name) == *name)
            .is_some_and(|m| {
                super::semi_additive::is_active_semi_additive(def, m, queried_dim_keys)
            })
    })
}

/// Split a metric whose grain spans several tables into one component per
/// referenced base metric, each computed at its own grain, and rebuild the
/// metric's expression over those component columns.
///
/// `None` when the metric cannot be decomposed — a component that is itself
/// multi-grain, or a reference that resolves to no declared metric — in which
/// case the query stays on the base-anchored path and keeps its fence error.
fn decompose(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    member_tables: &[(String, Option<String>)],
    met: &Metric,
    resolved_exprs: &HashMap<String, String>,
    partition: &mut Partition,
) -> Option<Output> {
    // The base metrics this one transitively depends on: each is an aggregate
    // that must be computed at its own grain before the outer expression can
    // combine them.
    //
    // Walked in DECLARATION order, filtered by the dependency set, rather than
    // iterating the set itself: the set is a `HashSet`, and its order decides
    // which grain becomes `__sv_grain_0`. Iterating it directly made the
    // generated SQL vary between runs of the same query.
    let dependencies = super::facts::collect_transitive_metric_names(met, &def.metrics);
    let mut replacements: HashMap<String, String> = HashMap::new();
    for base in &def.metrics {
        let name = crate::ident::normalize_ident_part(&base.name);
        if !dependencies.contains(&name) {
            continue;
        }
        let Some(ref source) = base.source_table else {
            // EXP-11: a source-less dependency is normally an intermediate
            // DERIVED metric — no grain of its own, inlined by the reference
            // walk below. One that AGGREGATES is not: it reads columns at the
            // root grain (EXP-8), and inlining it would splice a raw aggregate
            // into the OUTER select over the grain CTEs, where its table is not
            // in scope. It needs a component CTE of its own, which nothing here
            // can build without a table to anchor it — decline, and let the
            // base-anchored path answer the query or the full fence reject it.
            if crate::graph::contains_aggregate_function(&base.expr).is_some() {
                return None;
            }
            continue;
        };
        if base.window_spec.is_some() || !base.non_additive_by.is_empty() {
            return None; // Component strategies that are base-anchored — not eligible.
        }
        let expr = resolved_exprs.get(&name).cloned()?;
        // Each component is grouped through its OWN role: a component with no
        // one role for a queried role-played table declines the whole query.
        let roles = metric_roles(def, resolved_dims, base)?;
        // And through its OWN path to a table reached several ways.
        let home = source.to_ascii_lowercase();
        let paths = super::multi_path::component_paths(def, base, &home, member_tables);
        // A component always has an empty `non_additive_by` (rejected above), so a
        // decomposed derived metric never lands in a snapshot group.
        let using = hop_using(def, base, &paths)?;
        let (group, column) = partition.push(&home, &roles, &paths, &using, expr, name.clone());
        let reference = column_ref(group, &metric_column(column));
        // A base metric may be referenced bare (`revenue`) or qualified by its
        // own source table (`o.revenue`) — the same two spellings
        // `collect_transitive_metric_names` matches. Both keys map to the
        // component column.
        replacements.insert(
            format!("{}.{}", source.to_ascii_lowercase(), name),
            reference.clone(),
        );
        replacements.insert(name, reference);
    }
    if replacements.is_empty() {
        return None;
    }
    Some(Output::Derived {
        expr: rebuild_expr(def, met, &replacements)?,
    })
}

/// How deep a chain of derived metrics [`rebuild_expr`] will follow before
/// giving up. Cycles are already rejected by `inline_derived_metrics`, which
/// runs first — this only keeps the recursion total if a malformed definition
/// ever reaches here, and mirrors the derivation-depth cap that path enforces.
const MAX_REBUILD_DEPTH: usize = 64;

/// Rebuild `met`'s expression with each base-metric reference replaced by its
/// per-grain column reference, inlining any intermediate *derived* metric it
/// references on the way (they carry no grain of their own, so there is no
/// column to read them from).
///
/// Resolution is on demand, per reference: every occurrence of an intermediate
/// metric is expanded wherever it appears, on each branch. Inlined text is
/// never rescanned — [`crate::expr_tokens::inline_references`] splices by byte
/// span — so an intermediate must arrive already fully resolved. Remembering
/// "this one was inlined earlier" across sibling branches is exactly what must
/// not happen: the second branch would then splice the metric's *raw* text,
/// leaking base-metric names into the SQL as non-existent columns.
///
/// `None` when the chain exceeds [`MAX_REBUILD_DEPTH`], leaving the query on
/// the base-anchored path with its fence error.
fn rebuild_expr(
    def: &SemanticViewDefinition,
    met: &Metric,
    replacements: &HashMap<String, String>,
) -> Option<String> {
    fn resolve(
        def: &SemanticViewDefinition,
        met: &Metric,
        replacements: &HashMap<String, String>,
        depth: usize,
    ) -> Option<String> {
        if depth > MAX_REBUILD_DEPTH {
            return None;
        }
        let mut owned: HashMap<String, String> = HashMap::new();
        for key in crate::expr_tokens::reference_keys(&met.expr) {
            if let Some(column) = replacements.get(&key) {
                owned.insert(key, column.clone());
            } else if let Some(inner) = def.metrics.iter().find(|m| {
                m.source_table.is_none() && crate::ident::normalize_ident_part(&m.name) == key
            }) {
                let inlined = resolve(def, inner, replacements, depth + 1)?;
                owned.insert(key, format!("({inlined})"));
            }
        }
        let borrowed: HashMap<String, &str> =
            owned.iter().map(|(k, v)| (k.clone(), v.as_str())).collect();
        Some(crate::expr_tokens::inline_references(&met.expr, &borrowed))
    }

    resolve(def, met, replacements, 0)
}

/// The role `dim`'s table plays for `mets`: `Ok(None)` when the table is not
/// role-played (or `dim` names no table), `Ok(Some((table, relationship)))`
/// when the metrics' `USING` names exactly one of its relationships, and `Err`
/// when the table is role-played and they name none or several.
///
/// A role is the relationship a metric's `USING` named for a role-played
/// table, as DECLARED (its stored spelling, quotes and all). Compare a
/// value with `graph::RelNameMatch`, never `==`: a `USING` entry may spell the
/// same identifier differently (`dep` / `"Dep"`). `scoped_join_alias`
/// normalizes it, so every spelling yields the same alias.
///
/// [`find_using_context`] is the base-anchored path's answer to the same
/// question, and reusing it is what keeps the two paths agreeing on which role a
/// dimension means — it returns the scoped alias (`a__dep`), from which the
/// relationship name is the suffix after `__`. Rather than re-split that string,
/// this asks the definition directly: the relationship whose target is the
/// dimension's table and whose scoped alias matches.
///
/// Only a dimension's table is resolved. A `where_clause` table read on the
/// one role every metric names reaches it as a stand-in dimension
/// ([`super::role_playing::where_role_dims`], TECH-DEBT #111); a role-played
/// table reached only as a metric's grain, or named by a `where_clause` member
/// beside metrics naming no single role, has no dimension for `USING` to scope
/// and stays ineligible — see [`role_playing_affects_query`].
fn dimension_role(
    def: &SemanticViewDefinition,
    dim: &Dimension,
    mets: &[&Metric],
) -> Result<Vec<(String, String)>, ()> {
    let Some(table) = dim.source_table.as_ref().map(|t| t.to_ascii_lowercase()) else {
        return Ok(Vec::new());
    };
    let Some(scoped) =
        super::role_playing::find_using_context("", def, dim, mets).map_err(|_| ())?
    else {
        return Ok(Vec::new());
    };
    // Phase 6.3b: a table reached only THROUGH the role-played one takes the
    // role-played table's relationship, and so does every table on the chain
    // between them, so `anchor_joins` joins the whole chain off that instance.
    // `role_playing_on_path` finds no role-played table above the view's root,
    // which can itself be role-played (reached back from two child tables).
    let starts = super::role_playing::query_starts(def, mets);
    let rp = super::role_playing::role_above("", def, &starts, &table)
        .map_err(|_| ())?
        .unwrap_or_else(|| table.clone());
    let rel = def.joins.iter().find_map(|j| {
        let name = j.name.as_ref()?;
        (j.table.to_ascii_lowercase() == rp
            && super::join_resolver::scoped_join_alias(&table, name) == scoped)
            .then(|| name.clone())
    });
    let rel = rel.ok_or(())?;
    let mut roles = vec![(rp.clone(), rel.clone())];
    if rp != table {
        let path = super::role_playing::role_path(def, &rp, &table).ok_or(())?;
        roles.extend(path.iter().map(|step| (step.joined(), rel.clone())));
    }
    Ok(roles)
}

/// The role each queried role-played dimension table plays for ONE metric (a
/// derived metric through all its components), or `None` when the metric has no
/// single role for one of them — it names none, or its components name several.
///
/// This is what lets metrics with different `USING` paths share a query
/// (Phase 6.3): each is grouped through its own role, where the base-anchored
/// path asks for one role across every metric at once.
fn metric_roles(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    met: &Metric,
) -> Option<HashMap<String, String>> {
    let mut roles: HashMap<String, String> = HashMap::new();
    for dim in resolved_dims {
        for (table, rel) in dimension_role(def, dim, &[met]).ok()? {
            roles.insert(table, rel);
        }
    }
    Some(roles)
}

/// The paths ONE metric follows to the tables in `member_tables` that its
/// table reaches several ways (see [`Group::paths`]), or `None` when its
/// components follow different ones, in which case it is decomposed and each
/// component grouped through its own.
fn metric_paths(
    def: &SemanticViewDefinition,
    met: &Metric,
    root: &str,
    member_tables: &[(String, Option<String>)],
) -> Option<HashMap<String, Vec<String>>> {
    let mut agreed: Option<HashMap<String, Vec<String>>> = None;
    for (component, home) in super::multi_path::base_components(def, met, root) {
        let paths = super::multi_path::component_paths(def, component, &home, member_tables);
        match &agreed {
            Some(seen) if *seen != paths => return None,
            Some(_) => {}
            None => agreed = Some(paths),
        }
    }
    Some(agreed.unwrap_or_default())
}

/// Whether every queried metric can be grouped through a single role per
/// queried role-played table: by itself, or (a derived metric) through each of
/// its base components separately, which is how [`plan`] then partitions it.
fn every_metric_has_roles(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
) -> bool {
    resolved_mets.iter().all(|met| {
        metric_roles(def, resolved_dims, met).is_some()
            || (met.source_table.is_none()
                && metrics_reached(def, met)
                    .iter()
                    .filter(|m| m.source_table.is_some())
                    .all(|m| metric_roles(def, resolved_dims, m).is_some()))
    })
}

/// Whether role-playing is relevant to **this query** — not merely present
/// somewhere in the definition.
///
/// Which role an anchored CTE should join is exactly the question `USING`
/// answers on the base-anchored path, and neither the per-grain grain CTEs nor
/// the anchored window CTE carries that context, so both still decline a query
/// that would have to answer it.
///
/// The question is asked per query rather than per definition. A definition-wide
/// test costs *every* query against a definition that declares role-playing
/// anywhere — including queries that never reach the role-played table, whose
/// grain CTEs join nothing ambiguous and need no role context at all. Two
/// unrelated grains lost per-grain emission because some third table happened to
/// be reachable by two relationships.
///
/// A table is ambiguous here if it *is* a role-playing target or is reachable
/// only *through* one, which is what [`role_playing_on_path`] walks. Checking
/// the tables the query touches also covers the joins between them: the walk
/// from the query's starts to a touched table visits every table on the path
/// to it, so a role-played table on the way between two touched tables is
/// found from the farther one.
///
/// [`role_playing_on_path`]: super::role_playing::role_playing_on_path
fn role_playing_affects_query(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    where_tables: &[String],
    allow_using_scoped: bool,
) -> bool {
    // The view name passed to `role_playing_on_path` below only decorates an
    // error discarded here: a definition too malformed to walk declines
    // per-grain, and the base-anchored path it falls back to reports the real
    // diagnostic.
    let starts = super::role_playing::query_starts(def, resolved_mets);
    // The table itself when it is role-played, or the role-played table it
    // is reached through or back across. None for the table every metric
    // reads its own rows from (TECH-DEBT #86): no role picks those.
    let ambiguity = |table: &String| {
        if super::role_playing::reads_own_rows(def, resolved_mets, table) {
            return None;
        }
        let found = super::role_playing::role_above("", def, &starts, table).and_then(|rp| {
            rp.map_or_else(
                || super::role_playing::role_playing_on_path("", def, &starts, table),
                |rp| Ok(Some(rp)),
            )
        });
        found.unwrap_or_else(|_| Some(table.clone())) // Unwalkable: treat as ambiguous, decline.
    };

    // Tables that CANNOT be rescued by `USING`, so any role-playing on their
    // path declines outright. Deduplicated: several metrics commonly share a
    // grain, and each walk can rebuild the relationship graph.
    //
    // A `where_clause` member's table is joined into every grain CTE exactly
    // like a dimension's — `anchor_joins` chains both into the sources it walks
    // — but only a DIMENSION's expression is rewritten to a scoped alias, so a
    // predicate naming a role-played member has no way to say which role it
    // means and stays ineligible. A metric's grain table is likewise strict:
    // `USING` scopes the dimension a metric is grouped BY, not the table a
    // metric is aggregated AT.
    //
    // TECH-DEBT #111: unless every metric reads it on one role, which the
    // predicate is then rewritten to name (`where_role_dims`): such a table is
    // rescued like a dimension's below.
    let role_where = super::role_playing::where_role_dims(def, where_tables, resolved_mets);
    let strict: HashSet<String> = where_tables
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| {
            !role_where
                .iter()
                .any(|d| d.source_table.as_deref() == Some(t.as_str()))
        })
        .collect();
    if strict.iter().any(|t| ambiguity(t).is_some()) {
        return true;
    }
    let role_dims: Vec<&Dimension> = resolved_dims
        .iter()
        .copied()
        .chain(role_where.iter())
        .collect();
    let resolved_dims: &[&Dimension] = &role_dims;
    // A metric's grain table is its group's anchor, so its own rows are read:
    // it is ambiguous only where the own-table check finds a role on the way
    // to it from another table the query reads (or it is role-played and the
    // query reads another table). A metric on a role-played table read alone
    // is answered over that table's rows, and must not fall to the
    // base-anchored FROM, which joins it to the base table and refuses it as a
    // fan trap. Named tables only: a root-grain component is the base table's,
    // which the own-table check exempts while the query stays on it.
    let read: Vec<String> = resolved_dims
        .iter()
        .filter_map(|d| d.source_table.as_ref().map(|t| t.to_ascii_lowercase()))
        .chain(strict.iter().cloned())
        .collect();
    for met in resolved_mets {
        // The dimensions a snapshot or a window joins to the metric's rows
        // are read beside them too.
        let named: Vec<String> = metrics_reached(def, met)
            .into_iter()
            .flat_map(|m| super::role_playing::named_dimension_tables(def, m))
            .collect();
        for grain in metric_grain(met, def).named_tables() {
            let mut others: Vec<String> = read.iter().chain(&named).cloned().collect();
            others.sort_unstable();
            others.dedup();
            match super::role_playing::role_on_the_way_to_own_table("", def, grain, &others) {
                Ok(None) => {}
                Ok(Some(_)) | Err(_) => return true,
            }
        }
    }

    // A queried dimension's table may be rescued when the ambiguous table is
    // the dimension's OWN table and every metric's `USING` named its role.
    // Phase 6.3b: so may a table reached only THROUGH the role-played one by a
    // single path (`role_path`); `find_using_context` scopes it to the
    // same role and `dimension_role` scopes every chain table with it.
    //
    // Phase 6.3: the role is resolved per metric, not across the query, so
    // metrics naming DIFFERENT relationships to the table are each rescued and
    // grouped through their own ([`metric_roles`]). Every metric needs one.
    //
    // The window path emits its own `__sv_agg` SELECT list and does not rewrite
    // dimension expressions to scoped aliases, so it cannot honour a role even
    // when `USING` names one. It stays strict.
    let rescued = allow_using_scoped && every_metric_has_roles(def, resolved_dims, resolved_mets);
    let dim_tables: HashSet<String> = resolved_dims
        .iter()
        .filter_map(|d| d.source_table.as_ref().map(|s| s.to_ascii_lowercase()))
        .collect();
    dim_tables.iter().any(|table| match ambiguity(table) {
        None => false,
        Some(ambiguous) => {
            !(rescued
                && (ambiguous == *table
                    || super::role_playing::role_path(def, &ambiguous, table).is_some()))
        }
    })
}

/// The table an active semi-additive metric's `__sv_snapshot` CTE should anchor
/// at, or `None` to leave it base-anchored.
///
/// It re-anchors a single base-anchored CTE, so it carries the restrictions
/// [`is_eligible`] does. Probed against Snowflake (TECH-DEBT #36): it computes the snapshot inside the
/// metric's own-grain aggregation and joins pre-aggregated results, rather than
/// ranking rows a base-anchored join has already multiplied.
///
/// `extra_tables` carries the NA dimensions' source tables and any
/// `where_clause` members'. The NA dims matter especially: an *active*
/// semi-additive metric is by definition one whose NA dim is NOT queried, so its
/// table never appears in `resolved_dims`, yet the snapshot's `ORDER BY` names
/// it. Snowflake accepts an NA dimension declared on another logical table when
/// the reference is qualified (probed), so this must be checked for
/// reachability rather than assumed to be the metric's own table.
pub(super) fn snapshot_cte_anchor(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    extra_tables: &[String],
    where_has_unqualified_member: bool,
) -> Option<String> {
    if def.joins.is_empty() || resolved_mets.is_empty() {
        return None;
    }
    // EXP-22: an unqualified `where_clause` member rebinds with the anchor.
    if where_has_unqualified_member {
        return None;
    }
    if resolved_dims.iter().any(|d| d.source_table.is_none())
        || role_playing_affects_query(def, resolved_dims, resolved_mets, extra_tables, false)
    {
        return None;
    }
    // A metric's `USING` scopes its joins on the base-anchored path; the
    // snapshot emitter does not thread that context, so decline rather than
    // silently re-anchor onto a different relationship instance — unless the
    // relationship targets a table this query never reaches, where it scopes
    // nothing (TECH-DEBT #71; the same test `is_eligible` applies).
    if using_scopes_a_touched_table(def, resolved_dims, resolved_mets, extra_tables) {
        return None;
    }

    let graph = GrainGraph::build(def)?;
    let root = graph.root().to_string();

    // Every metric in the query must sit at one shared grain — the snapshot is a
    // SINGLE CTE, so there is only one anchor to give it. A query mixing grains
    // is the multi-grain case, which belongs to the per-grain planner.
    let mut anchor: Option<String> = None;
    for met in resolved_mets {
        let grains = metric_grain(met, def).anchored(&root);
        let [only] = grains.as_slice() else {
            return None; // One metric spanning several grains.
        };
        match &anchor {
            None => anchor = Some(only.clone()),
            Some(existing) if existing == only => {}
            Some(_) => return None,
        }
    }
    let anchor = anchor?;
    if anchor == root {
        return None; // Already correct as-is.
    }
    // Re-anchor in EITHER direction (TECH-DEBT #71). For a metric on a parent
    // of the base this removes the inflation; for a metric on a CHILD it is
    // the home-table rule itself: `FROM child` counts the child rows whose
    // foreign key is NULL (under a NULL dimension value) and yields no group
    // for a childless parent — exactly what the same metric gets when the
    // per-grain planner computes it alongside a metric of another grain.
    // Everything the CTE must reference has to be reachable from the anchor, or
    // its FROM could not bind the column: the queried dimensions...
    for dim in resolved_dims {
        let table = dim.source_table.as_ref()?.to_ascii_lowercase();
        graph.path(&anchor, &table)?;
    }
    // ...and the NA dimensions / `where_clause` members.
    for table in extra_tables {
        graph.path(&anchor, &table.to_ascii_lowercase())?;
    }
    Some(anchor)
}

/// Whether the query's shape is one the per-grain emitter can express.
///
/// Deliberately conservative: anything outside the plain-aggregate,
/// qualified-dimension core keeps the v0.11.0 fan-trap error rather than being
/// routed through a strategy that was not designed for it.
fn is_eligible(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    where_tables: &[String],
    where_has_unqualified_member: bool,
) -> bool {
    // A dimension with no source table is an unqualified expression, resolved
    // against whatever the FROM happens to expose. That is well defined only
    // when the anchor is the base table (the case per-grain never rewrites), so
    // decline rather than re-anchor an expression whose binding would move.
    if resolved_dims.iter().any(|d| d.source_table.is_none()) {
        return false;
    }
    // EXP-22: and a `where_clause` member with no source table is the same
    // expression in a different slot. It is spliced into every grain CTE, so a
    // re-anchored FROM rebinds it — silently, whenever the anchor table happens
    // to carry a column of that name, and into two DIFFERENT tables at once in
    // a multi-grain plan.
    if where_has_unqualified_member {
        return false;
    }
    // A snapshot group cannot honour a role: `render_snapshot_group` builds its
    // `ResolvedDim`s with no scoped alias and gives `anchor_joins` an empty role
    // map, so it would join whichever instance is declared first while a sibling
    // PLAIN group in the same query joins the one `USING` named. The two grain
    // CTEs would then group by different instances of the same dimension and the
    // outer join would compare them — a silent wrong answer, not an error. So
    // the scoped-alias rescue is available only when no metric needs a snapshot.
    let queried_dim_keys: HashSet<String> = resolved_dims
        .iter()
        .map(|d| crate::ident::normalize_ident_part(&d.name))
        .collect();
    let any_active_semi_additive = resolved_mets
        .iter()
        .any(|m| super::semi_additive::is_active_semi_additive(def, m, &queried_dim_keys));
    if role_playing_affects_query(
        def,
        resolved_dims,
        resolved_mets,
        where_tables,
        !any_active_semi_additive,
    ) {
        return false;
    }

    // A metric's `USING` is honoured only in the one shape this emitter threads:
    // every relationship it names targets a role-played table whose role was
    // resolved for THAT metric ([`metric_roles`], the role its group is emitted
    // with) and is therefore emitted as a scoped join, or targets a table
    // reached by one relationship, which needs no role (see below).
    // TECH-DEBT #71: a `USING` relationship whose target table this query
    // never reaches scopes nothing — the base-anchored path emits its scoped
    // join, but no member names the scoped alias, so it only widens the FROM.
    // Such a relationship is not a reason to keep a child metric off its home
    // table. "Reaches" here is a queried dimension or a `where_clause` member:
    // a fact the metric itself inlines from the role-played table is joined
    // under the scoped alias its `USING` names (`anchor_needs`), so
    // that reach is threaded.
    let reached: Vec<&Metric> = resolved_mets
        .iter()
        .flat_map(|met| metrics_reached(def, met))
        .collect();
    if reached.iter().any(|m| m.is_window()) {
        return false;
    }
    // With no `USING` anywhere, every metric is vacuously threaded: skip
    // scanning every dimension's expression for facts (reviewbot, #250).
    if reached.iter().all(|m| m.using_relationships.is_empty()) {
        return true;
    }
    let touched = touched_tables(def, resolved_dims, resolved_mets, where_tables, false);
    // A relationship `rel` names is threaded when the role resolved for its
    // table is that same relationship, both matched by `graph::RelNameMatch`.
    // For a view stored before #249 with `dep` and `"dep"` to one table, both
    // share the scoped alias and `roles` holds the first-declared; a `USING`
    // naming the other one is not threaded, and the base-anchored path keeps it.
    // A relationship to a table reached by ONE relationship is threaded too:
    // it picks no role, the group joins that table bare for its dimensions
    // (and, in a diamond, along the path the `USING` starts, see
    // [`Group::paths`]), and `anchor_needs` joins its scoped instance for the
    // facts the metric inlines (TECH-DEBT #81).
    // A `where_clause` table read on one role is threaded like a dimension's.
    let role_where = super::role_playing::where_role_dims(def, where_tables, resolved_mets);
    let role_dims: Vec<&Dimension> = resolved_dims
        .iter()
        .copied()
        .chain(role_where.iter())
        .collect();
    let using_is_threaded = |m: &Metric| {
        let roles = metric_roles(def, &role_dims, m).unwrap_or_default();
        m.using_relationships.iter().all(|rel| {
            let named = crate::graph::RelNameMatch::new(&def.joins, rel);
            def.joins.iter().any(|j| {
                let target = j.table.to_ascii_lowercase();
                named.matches_join(j)
                    && (roles.get(&target).is_some_and(|role| named.matches(role))
                        || !touched.contains(&target)
                        || !super::role_playing::is_role_playing_target(def, &target))
            })
        })
    };
    reached.into_iter().all(using_is_threaded)
}

/// `met` and every metric it reaches, transitively — a derived metric's
/// components and a window metric's inner metric — each once, in the
/// definition's declaration order (so emitted SQL is stable).
///
/// The one dependency walk the per-grain planner and the two single-CTE
/// anchors share (reviewbot, #250: it had been copied three times, and the
/// window-inner `USING` gap was a copy that stopped one level short).
fn metrics_reached<'a>(def: &'a SemanticViewDefinition, met: &Metric) -> Vec<&'a Metric> {
    let names = super::facts::collect_transitive_metric_names(met, &def.metrics);
    def.metrics
        .iter()
        .filter(|m| names.contains(&crate::ident::normalize_ident_part(&m.name)))
        .collect()
}

/// Every table (lowercased) a grain CTE for this query could have to name: the
/// queried dimensions' tables and the facts their expressions reach, the
/// `where_clause` members' tables, and — with `include_metric_facts` — the facts
/// each queried metric, or a metric it depends on, inlines. A metric's own table
/// is not included: it is the CTE's anchor, never a joined table.
fn touched_tables(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    where_tables: &[String],
    include_metric_facts: bool,
) -> HashSet<String> {
    let mut out: HashSet<String> = where_tables
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let add_facts = |expr: &str, out: &mut HashSet<String>| {
        for alias in super::facts::collect_referenced_fact_tables(expr, &def.facts) {
            out.insert(alias.to_ascii_lowercase());
        }
    };
    for dim in resolved_dims {
        if let Some(st) = &dim.source_table {
            out.insert(st.to_ascii_lowercase());
        }
        add_facts(&dim.expr, &mut out);
    }
    for met in resolved_mets.iter().filter(|_| include_metric_facts) {
        for m in metrics_reached(def, met) {
            add_facts(&m.expr, &mut out);
        }
    }
    out
}

/// Whether any queried metric's `USING` names a relationship whose target table
/// this query reaches (see [`touched_tables`]) and is role-played. The
/// single-CTE anchors cannot honour a role, so for them such a relationship
/// declines the re-anchor; one whose target nothing reaches scopes nothing and
/// is no obstacle. Nor is one whose target is reached by one relationship from
/// each table (a convergent parent, or a plain one): it picks no role, so the
/// anchor joins it along the one relationship from the metric's table, as
/// [`is_eligible`] treats it, and `anchor_needs` joins the scoped instance for
/// the facts the metric inlines (Phase 7 PR 5b: a snapshot filtered on such a
/// parent, declared first, used to be anchored there and read its rows).
fn using_scopes_a_touched_table(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    extra_tables: &[String],
) -> bool {
    // Every metric the query reaches, not only the queried ones: a `USING` on a
    // derived metric's component or a window's (transitive) inner metric scopes
    // the fact that component inlines just the same (reviewbot, #250: a window
    // over a derived metric whose component carried the `USING` was
    // re-anchored with no scoped join, and failed to bind `ap__dep`).
    let mut reached: Vec<&Metric> = Vec::new();
    for met in resolved_mets {
        for m in metrics_reached(def, met) {
            if !reached.iter().any(|r| std::ptr::eq(*r, m)) {
                reached.push(m);
            }
        }
    }
    if reached.iter().all(|m| m.using_relationships.is_empty()) {
        return false;
    }
    let touched = touched_tables(def, resolved_dims, resolved_mets, extra_tables, true);
    // Resolved with the shared `graph::find_relationship` (#249), never
    // `ident_matches`: that folds the one-part `"x.y"` and the two-part `x.y`
    // together, which are different relationship names. A name that resolves
    // to nothing is treated as scoping a touched table (decline, unchanged).
    reached.iter().any(|m| {
        m.using_relationships.iter().any(|rel| {
            crate::graph::find_relationship(&def.joins, rel).is_none_or(|j| {
                let target = j.table.to_ascii_lowercase();
                touched.contains(&target)
                    && super::role_playing::is_role_playing_target(def, &target)
            })
        })
    })
}

/// Emit the SQL for a per-grain [`Plan`].
///
/// Single grain: a flat `SELECT` anchored at that grain (the base-anchored shape
/// with a different anchor). Several grains: one CTE per grain, combined with
/// `FULL OUTER JOIN` on the queried dimensions — NULL-safe, so a group present
/// at one grain and absent at another survives with a NULL metric — or
/// `CROSS JOIN` when the query has no dimensions and each grain yields one row.
#[allow(clippy::too_many_arguments)]
pub(super) fn expand_per_grain(
    view_name: &str,
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    resolved_exprs: &HashMap<String, String>,
    plan: &Plan,
    where_clause: Option<&ResolvedWhere>,
) -> Result<String, super::types::ExpandError> {
    // A cross-grain assembly always spans at least two groups, so a single-group
    // plan holds only `Direct` outputs — but check rather than assert: falling
    // through to the general emitter is correct for any plan, and a wrong
    // assumption here would panic inside DuckDB rather than mis-render.
    // A lone snapshot group (one following a `USING` path, TECH-DEBT #109)
    // ranks its rows first, which only the general emitter renders.
    let queried_dim_keys: HashSet<String> = resolved_dims
        .iter()
        .map(|d| crate::ident::normalize_ident_part(&d.name))
        .collect();
    if plan.is_single_group()
        && !is_snapshot_group(def, &plan.groups[0], &queried_dim_keys)
        && plan
            .outputs
            .iter()
            .all(|o| matches!(o, Output::Direct { .. }))
    {
        return Ok(render_single_grain(
            def,
            resolved_dims,
            resolved_mets,
            plan,
            where_clause,
        ));
    }
    render_multi_grain(
        view_name,
        def,
        resolved_dims,
        resolved_mets,
        resolved_exprs,
        plan,
        where_clause,
    )
}

/// Render one grain group's CTE body: the ordinary aggregation shape, anchored
/// at this grain's own table. The sibling of [`render_snapshot_group`], which
/// handles the group that must rank its rows first.
fn render_plain_group(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    group: &Group,
    where_clause: Option<&ResolvedWhere>,
    where_tables: &[String],
) -> String {
    if let Some(key) = &group.bridge_key {
        let dims: Vec<(Option<String>, String)> = resolved_dims
            .iter()
            .enumerate()
            .map(|(d, dim)| (dim.output_type.clone(), quote_ident(&dim_column(d))))
            .collect();
        let mets: Vec<SelectItem> = group
            .exprs
            .iter()
            .enumerate()
            .map(|(m, expr)| SelectItem::new(expr.clone(), None, quote_ident(&metric_column(m))))
            .collect();
        return render_bridged_group(
            def,
            resolved_dims,
            group,
            key,
            &dims,
            &mets,
            where_clause,
            where_tables,
            "    ",
        );
    }
    // The group's own roles, threaded into both the join and the dimension
    // expression so they cannot disagree about which role a table plays.
    let roles = &group.roles;
    let mut sql = String::with_capacity(256);
    sql.push_str("    SELECT\n");
    let mut items: Vec<String> = Vec::new();
    for (d, dim) in resolved_dims.iter().enumerate() {
        let item = SelectItem::new(
            dim_expr(dim, roles, def),
            dim.output_type.clone(),
            quote_ident(&dim_column(d)),
        );
        items.push(format!("        {}", item.render()));
    }
    for (m, expr) in group.exprs.iter().enumerate() {
        items.push(format!(
            "        {} AS {}",
            expr,
            quote_ident(&metric_column(m))
        ));
    }
    sql.push_str(&items.join(",\n"));
    push_from_anchor(&mut sql, def, &group.anchor, "\n    ");
    let needs = anchor_needs(def, &group_metrics(def, group), resolved_dims, where_tables);
    push_join_clauses(
        &mut sql,
        &anchor_joins(
            def,
            &group.anchor,
            resolved_dims,
            &needs.bare,
            roles,
            &group.paths,
            &needs.scoped,
            &group.using,
        ),
        def,
        "\n    LEFT JOIN ",
    );
    // Inside the CTE, before its GROUP BY: each grain must aggregate over only
    // the matching rows. On the outer query this would instead filter the
    // already-combined result — a post-aggregation filter.
    if let Some(w) = where_clause {
        sql.push_str("\n    WHERE ");
        sql.push_str(&group_predicate(w, roles));
    }
    push_group_by_ordinals(&mut sql, resolved_dims.len(), "\n    ", "        ");
    sql
}

/// Render one grain group's CTE body when that group carries an ACTIVE
/// semi-additive metric.
///
/// The rows must be ranked BEFORE this grain aggregates them, so the body is
/// `SELECT <outer> FROM (<inner>)` — the same two halves
/// [`super::semi_additive::build_snapshot_block`] gives the base-anchored
/// emitter, nested instead of split across a `WITH`. Sharing that builder is
/// what keeps the `RANK` tie semantics (SG-4), the decomposition rejection
/// (SG-5) and the NA-dimension joins identical on both paths.
///
/// `build_snapshot_block` indexes its `__sv_semi_{i}` / `__sv_reg_{i}` capture
/// columns by position within the metrics it is GIVEN, so passing only this
/// group's metrics gives each group its own column namespace — two snapshot
/// groups in one query cannot collide.
fn render_snapshot_group(
    view_name: &str,
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    group: &Group,
    resolved_exprs: &HashMap<String, String>,
    where_clause: Option<&ResolvedWhere>,
) -> Result<String, super::types::ExpandError> {
    // No dimension here carries a scoped alias, and none can: `is_eligible`
    // withholds the scoped-alias rescue from any query with an active
    // semi-additive metric, precisely BECAUSE this renderer cannot honour a role
    // while a sibling plain group can — see the guard test
    // `role_played_dimension_with_a_semi_additive_metric_stays_ineligible`.
    let rdims: Vec<super::types::ResolvedDim> = resolved_dims
        .iter()
        .map(|dim| super::types::ResolvedDim {
            dim,
            scoped_alias: None,
        })
        .collect();
    let dim_aliases: Vec<String> = (0..resolved_dims.len())
        .map(|d| quote_ident(&dim_column(d)))
        .collect();
    let mets = group_metrics(def, group);

    let block = super::semi_additive::build_snapshot_block(
        view_name,
        def,
        &rdims,
        &dim_aliases,
        &mets,
        resolved_exprs,
        where_clause,
        &super::semi_additive::SnapshotFrom::Grain {
            anchor: &group.anchor,
            paths: &group.paths,
            using: &group.using,
        },
    )?;

    let mut sql = String::with_capacity(256);
    sql.push_str("    SELECT\n");
    let mut items: Vec<String> = Vec::new();
    // The inner SELECT already aliased each dimension to its `__sv_d{i}`
    // column, so the outer one groups by that alias and re-exposes it.
    for d in 0..resolved_dims.len() {
        items.push(format!("        {}", quote_ident(&dim_column(d))));
    }
    for (m, expr) in block.outer_exprs.iter().enumerate() {
        items.push(format!(
            "        {} AS {}",
            expr,
            quote_ident(&metric_column(m))
        ));
    }
    sql.push_str(&items.join(",\n"));
    sql.push_str("\n    FROM (\n");
    sql.push_str(&block.inner_sql);
    sql.push_str("\n    )");
    push_group_by_ordinals(&mut sql, resolved_dims.len(), "\n    ", "        ");
    Ok(sql)
}

/// The one-grain case: the ordinary aggregation shape, anchored at the metrics'
/// own table instead of the base table.
fn render_single_grain(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    plan: &Plan,
    where_clause: Option<&ResolvedWhere>,
) -> String {
    let group = &plan.groups[0];
    let roles = &group.roles;
    let where_tables = where_clause.map_or_default(|w| w.source_tables.clone());
    if let Some(key) = &group.bridge_key {
        let dims: Vec<(Option<String>, String)> = resolved_dims
            .iter()
            .map(|dim| (dim.output_type.clone(), quote_stored_ident(&dim.name)))
            .collect();
        let mets: Vec<SelectItem> = resolved_mets
            .iter()
            .zip(&plan.outputs)
            .filter_map(|(met, output)| match output {
                Output::Direct { column, .. } => Some(SelectItem::new(
                    group.exprs[*column].clone(),
                    met.output_type.clone(),
                    quote_stored_ident(&met.name),
                )),
                Output::Derived { .. } => None, // Caller established every output is Direct.
            })
            .collect();
        return render_bridged_group(
            def,
            resolved_dims,
            group,
            key,
            &dims,
            &mets,
            where_clause,
            &where_tables,
            "",
        );
    }
    let mut items: Vec<SelectItem> = resolved_dims
        .iter()
        .map(|dim| {
            SelectItem::new(
                dim_expr(dim, roles, def),
                dim.output_type.clone(),
                quote_stored_ident(&dim.name),
            )
        })
        .collect();
    for (met, output) in resolved_mets.iter().zip(&plan.outputs) {
        let Output::Direct { column, .. } = output else {
            continue; // Caller established every output is Direct here.
        };
        items.push(SelectItem::new(
            group.exprs[*column].clone(),
            met.output_type.clone(),
            quote_stored_ident(&met.name),
        ));
    }
    let group_by = if resolved_dims.is_empty() {
        GroupBy::None
    } else {
        GroupBy::Ordinals(resolved_dims.len())
    };
    let needs = anchor_needs(
        def,
        &group_metrics(def, group),
        resolved_dims,
        &where_tables,
    );
    SelectSpec {
        // Filters the anchor's rows on their way into the aggregation, the same
        // position the base-anchored path uses.
        where_clause: where_clause.map(|w| group_predicate(w, roles)),
        distinct: false,
        items,
        from: FromSource::AnchorTable {
            def,
            anchor: group.anchor.clone(),
            joins: anchor_joins(
                def,
                &group.anchor,
                resolved_dims,
                &needs.bare,
                roles,
                &group.paths,
                &needs.scoped,
                &group.using,
            ),
            inner: false,
        },
        group_by,
    }
    .render()
}

/// The internal alias of the deduplicated (key, dimensions) derived table a
/// bridged group joins its anchor to.
const BRIDGE_ALIAS: &str = "__sv_bridge";

/// The internal alias of the `i`th anchor key column inside [`BRIDGE_ALIAS`].
fn key_column(index: usize) -> String {
    format!("__sv_k{index}")
}

/// The key a bridged group deduplicates its anchor rows by: the anchor's
/// PRIMARY KEY. `None` when it declares none, and the query is then declined
/// and refused by the fan-trap fence. A UNIQUE key can't stand in for it: it
/// may hold any number of NULLs, and anchor rows that share a NULL key would
/// each join every NULL-key pair of the deduplicated table.
fn anchor_key(def: &SemanticViewDefinition, anchor: &str) -> Option<Vec<String>> {
    let table = def
        .tables
        .iter()
        .find(|t| t.alias.eq_ignore_ascii_case(anchor))?;
    (!table.pk_columns.is_empty()).then(|| table.pk_columns.clone())
}

/// Render a grain whose dimensions or `where_clause` members fan its anchor's
/// rows out: across a many-to-many bridge (Phase 7.3), or along any other
/// single path that counts once per group (Phase 7 PR 4c). The example below
/// is a bridge; a plain child or a sibling after a hop up renders the same way.
///
/// Joining the fanning tables into the aggregation would count an anchor row
/// once per fanned row. Snowflake counts it once per GROUP instead (the 7.0
/// fixture's B1-B10, fixture 7's N1-N7), which is what this emits:
///
/// ```sql
/// SELECT "__sv_bridge"."__sv_d0" AS "country", SUM(pages) AS "total_pages"
/// FROM "books" AS "b"
/// JOIN (
///     SELECT DISTINCT "b"."book_id" AS "__sv_k0", country AS "__sv_d0"
///     FROM "books" AS "b"
///     LEFT JOIN "book_authors" AS "ba" ON "ba"."book_id" = "b"."book_id"
///     LEFT JOIN "authors" AS "a" ON "ba"."author_id" = "a"."author_id"
///     WHERE <where_clause>
/// ) AS "__sv_bridge" ON "b"."book_id" IS NOT DISTINCT FROM "__sv_bridge"."__sv_k0"
/// GROUP BY 1
/// ```
///
/// The inner query holds each (anchor row, group) pair once. An anchor row with
/// no bridge rows keeps one pair with NULL bridged dimensions, so it lands in
/// the NULL group and the total with no dimension is never inflated. The
/// `where_clause` is evaluated there, row by row over the joined rows, so a
/// filter across the bridge keeps an anchor row when ANY of its bridge rows
/// matches, and still counts it once. The outer query re-reads the anchor by its
/// key, so the aggregate sees each pair exactly once, and joins only what the
/// metrics' own facts need.
///
/// `dims` gives each dimension's output cast and alias and `mets` the metric
/// items, so the flat single-grain query and a multi-grain CTE body share this.
#[allow(clippy::too_many_arguments)]
fn render_bridged_group(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    group: &Group,
    key: &[String],
    dims: &[(Option<String>, String)],
    mets: &[SelectItem],
    where_clause: Option<&ResolvedWhere>,
    where_tables: &[String],
    indent: &str,
) -> String {
    let anchor_ref = quote_stored_ident(&stored_alias(def, &group.anchor));
    let bridge = quote_ident(BRIDGE_ALIAS);
    let mut sql = String::with_capacity(512);
    sql.push_str(indent);
    sql.push_str("SELECT\n");
    let mut items: Vec<String> = Vec::new();
    // The output casts are applied inside, before the DISTINCT (see
    // `bridged_pairs_query`), so they are not applied again here.
    for (d, (_, alias)) in dims.iter().enumerate() {
        let item = SelectItem::new(
            format!("{bridge}.{}", quote_ident(&dim_column(d))),
            None,
            alias.clone(),
        );
        items.push(format!("{indent}    {}", item.render()));
    }
    for item in mets {
        items.push(format!("{indent}    {}", item.render()));
    }
    sql.push_str(&items.join(",\n"));
    let lead = format!("\n{indent}");
    push_from_anchor(&mut sql, def, &group.anchor, &lead);
    sql.push_str(&lead);
    sql.push_str("JOIN (\n");
    sql.push_str(&bridged_pairs_query(
        def,
        resolved_dims,
        group,
        key,
        where_clause,
        where_tables,
        &format!("{indent}    "),
    ));
    sql.push_str(&lead);
    sql.push_str(") AS ");
    sql.push_str(&bridge);
    let on: Vec<String> = key
        .iter()
        .enumerate()
        .map(|(k, col)| {
            format!(
                "{anchor_ref}.{} IS NOT DISTINCT FROM {bridge}.{}",
                quote_stored_ident(col),
                quote_ident(&key_column(k))
            )
        })
        .collect();
    sql.push_str(" ON ");
    sql.push_str(&on.join(" AND "));
    // The metrics' own fact tables: never across a fan-out, which the
    // referenced-fact fence refuses, so these joins do not fan the anchor.
    let met_needs = anchor_needs(def, &group_metrics(def, group), &[], &[]);
    push_join_clauses(
        &mut sql,
        &anchor_joins(
            def,
            &group.anchor,
            &[],
            &met_needs.bare,
            &group.roles,
            &group.paths,
            &met_needs.scoped,
            &group.using,
        ),
        def,
        &format!("{lead}LEFT JOIN "),
    );
    push_group_by_ordinals(
        &mut sql,
        resolved_dims.len(),
        &lead,
        &format!("{indent}    "),
    );
    sql
}

/// The alias `anchor` (lowercased) was declared with.
fn stored_alias(def: &SemanticViewDefinition, anchor: &str) -> String {
    def.tables
        .iter()
        .find(|t| t.alias.eq_ignore_ascii_case(anchor))
        .map_or_else(|| anchor.to_string(), |t| t.alias.clone())
}

/// The inner query of [`render_bridged_group`]: each (anchor key, dimensions)
/// pair once, over the anchor joined to every queried dimension's and
/// `where_clause` member's table, with the predicate applied row by row. Each
/// dimension's output cast is applied here, before the DISTINCT: two raw values
/// that cast to one value are one group, and must count the anchor row once.
fn bridged_pairs_query(
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    group: &Group,
    key: &[String],
    where_clause: Option<&ResolvedWhere>,
    where_tables: &[String],
    indent: &str,
) -> String {
    let anchor_ref = quote_stored_ident(&stored_alias(def, &group.anchor));
    let mut items: Vec<String> = Vec::new();
    for (k, col) in key.iter().enumerate() {
        items.push(format!(
            "{indent}    {anchor_ref}.{} AS {}",
            quote_stored_ident(col),
            quote_ident(&key_column(k))
        ));
    }
    for (d, dim) in resolved_dims.iter().enumerate() {
        let item = SelectItem::new(
            dim_expr(dim, &group.roles, def),
            dim.output_type.clone(),
            quote_ident(&dim_column(d)),
        );
        items.push(format!("{indent}    {}", item.render()));
    }
    let mut sql = String::with_capacity(512);
    sql.push_str(indent);
    sql.push_str("SELECT DISTINCT\n");
    sql.push_str(&items.join(",\n"));
    let lead = format!("\n{indent}");
    push_from_anchor(&mut sql, def, &group.anchor, &lead);
    let needs = anchor_needs(def, &[], resolved_dims, where_tables);
    push_join_clauses(
        &mut sql,
        &anchor_joins(
            def,
            &group.anchor,
            resolved_dims,
            &needs.bare,
            &group.roles,
            &group.paths,
            &[],
            &[],
        ),
        def,
        &format!("{lead}LEFT JOIN "),
    );
    if let Some(w) = where_clause {
        sql.push_str(&lead);
        sql.push_str("WHERE ");
        sql.push_str(&group_predicate(w, &group.roles));
    }
    sql
}

/// The general case: one CTE per grain, joined on the queried dimensions.
#[allow(clippy::too_many_arguments)]
fn render_multi_grain(
    view_name: &str,
    def: &SemanticViewDefinition,
    resolved_dims: &[&Dimension],
    resolved_mets: &[&Metric],
    resolved_exprs: &HashMap<String, String>,
    plan: &Plan,
    where_clause: Option<&ResolvedWhere>,
) -> Result<String, super::types::ExpandError> {
    let mut sql = String::with_capacity(512);
    let where_tables = where_clause.map_or_default(|w| w.source_tables.clone());
    let queried_dim_keys: HashSet<String> = resolved_dims
        .iter()
        .map(|d| crate::ident::normalize_ident_part(&d.name))
        .collect();
    for (i, group) in plan.groups.iter().enumerate() {
        sql.push_str(if i == 0 { "WITH " } else { ",\n" });
        sql.push_str(&grain_cte(i));
        sql.push_str(" AS (\n");
        if is_snapshot_group(def, group, &queried_dim_keys) {
            sql.push_str(&render_snapshot_group(
                view_name,
                def,
                resolved_dims,
                group,
                resolved_exprs,
                where_clause,
            )?);
            sql.push_str("\n)");
            continue;
        }
        sql.push_str(&render_plain_group(
            def,
            resolved_dims,
            group,
            where_clause,
            &where_tables,
        ));
        sql.push_str("\n)");
    }
    sql.push('\n');

    // Outer SELECT: dimensions coalesced across the grains that carry them,
    // then each metric read back from its grain column(s).
    let mut items: Vec<SelectItem> = Vec::new();
    for (d, dim) in resolved_dims.iter().enumerate() {
        items.push(SelectItem::new(
            coalesced_key(plan.groups.len(), d),
            None,
            quote_stored_ident(&dim.name),
        ));
    }
    for (met, output) in resolved_mets.iter().zip(&plan.outputs) {
        let expr = match output {
            Output::Direct { group, column } => column_ref(*group, &metric_column(*column)),
            Output::Derived { expr } => expr.clone(),
        };
        items.push(SelectItem::new(
            expr,
            met.output_type.clone(),
            quote_stored_ident(&met.name),
        ));
    }
    let rendered: Vec<String> = items
        .iter()
        .map(|item| format!("    {}", item.render()))
        .collect();
    sql.push_str("SELECT\n");
    sql.push_str(&rendered.join(",\n"));
    sql.push_str("\nFROM ");
    sql.push_str(&grain_cte(0));
    for g in 1..plan.groups.len() {
        if resolved_dims.is_empty() {
            // One row per grain: the combination is a plain product.
            sql.push_str("\nCROSS JOIN ");
            sql.push_str(&grain_cte(g));
        } else {
            sql.push_str("\nFULL OUTER JOIN ");
            sql.push_str(&grain_cte(g));
            let conditions: Vec<String> = (0..resolved_dims.len())
                .map(|d| {
                    format!(
                        "{} IS NOT DISTINCT FROM {}",
                        coalesced_key(g, d),
                        column_ref(g, &dim_column(d))
                    )
                })
                .collect();
            sql.push_str("\n    ON ");
            sql.push_str(&conditions.join("\n    AND "));
        }
    }
    Ok(sql)
}

/// The join key for dimension `d` over the first `groups` grain CTEs: a plain
/// column reference for one, `COALESCE(...)` beyond that.
///
/// `FULL OUTER JOIN` leaves the key NULL on whichever side has no matching
/// group, so each successive join — and the output column — must read the key
/// from whichever grain supplied it.
fn coalesced_key(groups: usize, d: usize) -> String {
    let refs: Vec<String> = (0..groups).map(|g| column_ref(g, &dim_column(d))).collect();
    if refs.len() == 1 {
        refs.into_iter().next().unwrap_or_default()
    } else {
        format!("COALESCE({})", refs.join(", "))
    }
}

/// The `LEFT JOIN`s a grain CTE anchored at `anchor` needs to reach every
/// queried dimension's table, plus any table named in `extra_tables`.
///
/// Each hop on the tree path from the anchor to a dimension's table is emitted
/// once, in path order, so every ON clause references only the table it
/// introduces and one already in scope. In a group that is not bridged the
/// planner has already established that none of these paths fans the anchor,
/// so the anchor's row count, and therefore its aggregate, is unaffected by
/// them. A bridged group's paths may fan it, but they are joined only inside
/// [`render_bridged_group`]'s `SELECT DISTINCT` of (key, dimensions) pairs.
#[allow(clippy::too_many_lines)]
#[allow(clippy::too_many_arguments)]
pub(super) fn anchor_joins<'a>(
    def: &'a SemanticViewDefinition,
    anchor: &str,
    resolved_dims: &[&Dimension],
    extra_tables: &[String],
    roles: &HashMap<String, String>,
    paths: &HashMap<String, Vec<String>>,
    scoped_facts: &[&'a Join],
    using: &[String],
) -> Vec<ResolvedJoin<'a>> {
    let Some(graph) = GrainGraph::build(def) else {
        return Vec::new();
    };
    let mut joins: Vec<ResolvedJoin<'a>> = Vec::new();
    let mut emitted: HashSet<String> = HashSet::new();
    emitted.insert(anchor.to_string());
    // `extra_tables` carries the tables this CTE must reach for reasons other
    // than a queried dimension, and they are all the same reason underneath:
    // something inside this SELECT names an alias, so the alias has to be in
    // this FROM. Two contribute today — a `where_clause` member's table, since
    // the predicate is injected into every grain CTE, and (PAR-6) the table of
    // a fact a grain's metric references, since the fact's expression is
    // inlined into the aggregate this CTE computes.
    let dim_sources = resolved_dims.iter().filter_map(|d| d.source_table.clone());
    let sources: Vec<String> = dim_sources.chain(extra_tables.iter().cloned()).collect();
    for source in &sources {
        let source = source.to_ascii_lowercase();
        // A table reached several ways is joined along the path the group's
        // `USING` picked ([`Group::paths`]); the planner refused the query if
        // none was picked. Any other table has one path up from the anchor,
        // which the walk finds.
        let pinned = paths
            .get(&source)
            .filter(|p| p.first().is_some_and(|f| f == anchor))
            .cloned();
        let Some(path) = pinned.or_else(|| graph.path(anchor, &source)) else {
            continue;
        };
        for pair in path.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            // A role-played hop is emitted under its scoped alias, joined on the
            // relationship `USING` NAMED. `edge_between` cannot be used here: it
            // returns whichever of the several edges is declared first, which is
            // the declaration-order mis-binding the eligibility gate exists to
            // keep out of this emitter.
            if let Some(rel) = roles.get(to) {
                let scoped = super::join_resolver::scoped_join_alias(to, rel);
                if !emitted.insert(scoped.clone()) {
                    continue;
                }
                match crate::graph::find_relationship(&def.joins, rel) {
                    Some(join) if join.table.eq_ignore_ascii_case(to) => {
                        joins.push(ResolvedJoin {
                            emit_alias: scoped,
                            bare_alias: to.clone(),
                            join,
                            scoped: true,
                            from_emit: None,
                        });
                    }
                    // Phase 6.3b: a table past the role-played one, joined off
                    // the role's instance of its parent (`r__dep` on `a__dep`).
                    Some(_) => {
                        if let Some(edge) = edge_between(def, from, to) {
                            joins.push(ResolvedJoin {
                                emit_alias: scoped,
                                bare_alias: to.clone(),
                                join: edge,
                                scoped: true,
                                from_emit: Some(super::join_resolver::scoped_join_alias(from, rel)),
                            });
                        }
                    }
                    None => {}
                }
                continue;
            }
            if !emitted.insert(to.clone()) {
                continue;
            }
            // A bare hop to a table its parent references several ways (a
            // role-played table on the way to a table past it that another
            // path reaches too, so no role was resolved for it) is joined on
            // the relationship the `USING` names, not the first-declared one.
            if let Some(join) = using_edge_between(def, from, to, using) {
                joins.push(ResolvedJoin {
                    emit_alias: to.clone(),
                    bare_alias: to.clone(),
                    join,
                    scoped: false,
                    from_emit: None,
                });
            }
        }
    }
    // TECH-DEBT #71: the role-played instances a metric's `USING` selects for a
    // fact it inlines (see [`anchor_needs`]). Each is joined under its
    // scoped alias straight off the relationship's own source table — the
    // relationship NAMES the edge, so nothing is picked by declaration order —
    // after making sure that source table is itself in scope. Two roles of one
    // table are two joins, as on the base-anchored path.
    for join in scoped_facts {
        let from = join.from_alias.to_ascii_lowercase();
        if let Some(path) = graph.path(anchor, &from) {
            for pair in path.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                // A role-played hop here is unreachable: the #69 fence rejects
                // a fact on a table reached only THROUGH a role-played table
                // (no `USING` can pick that role), so a scoped fact's source
                // table is never behind one. Skipped rather than joined bare
                // all the same, so this can never bind declaration order.
                if roles.contains_key(b) || !emitted.insert(b.clone()) {
                    continue;
                }
                if let Some(edge) = edge_between(def, a, b) {
                    joins.push(ResolvedJoin {
                        emit_alias: b.clone(),
                        bare_alias: b.clone(),
                        join: edge,
                        scoped: false,
                        from_emit: None,
                    });
                }
            }
        }
        let table = join.table.to_ascii_lowercase();
        let scoped = super::join_resolver::scoped_join_alias(
            &table,
            join.name.as_deref().unwrap_or_default(),
        );
        if emitted.insert(scoped.clone()) {
            joins.push(ResolvedJoin {
                emit_alias: scoped,
                bare_alias: table,
                join,
                scoped: true,
                from_emit: None,
            });
        }
    }
    joins
}

/// The predicate as a group's CTE evaluates it: each `where_clause` table the
/// group reads on a role (TECH-DEBT #111, [`super::role_playing::where_role_dims`])
/// named by that role's scoped alias, as [`dim_expr`] names a dimension's.
fn group_predicate(w: &ResolvedWhere, roles: &HashMap<String, String>) -> String {
    let mut sql = w.sql.clone();
    for table in &w.source_tables {
        let table = table.to_ascii_lowercase();
        if let Some(rel) = roles.get(&table) {
            sql = super::join_resolver::rewrite_to_scoped_alias(
                &sql,
                &table,
                &super::join_resolver::scoped_join_alias(&table, rel),
            );
        }
    }
    sql
}

/// A queried dimension's expression as the grain CTEs must emit it: qualified by
/// its role's scoped alias when `USING` named one, and unchanged otherwise.
///
/// Mirrors what the base-anchored path does with [`ResolvedDim::scoped_alias`],
/// so both paths emit `a__dep.city` for the same query.
fn dim_expr(
    dim: &Dimension,
    roles: &HashMap<String, String>,
    def: &SemanticViewDefinition,
) -> String {
    // TECH-DEBT #54: facts first, then the role-playing qualifier rewrite, so a
    // fact's own qualifier is rewritten along with the rest of the expression.
    let expr = super::facts::inline_dimension_facts(&dim.expr, &def.facts);
    let Some(table) = dim.source_table.as_ref().map(|t| t.to_ascii_lowercase()) else {
        return expr;
    };
    match roles.get(&table) {
        Some(rel) => super::join_resolver::rewrite_to_scoped_alias(
            &expr,
            &table,
            &super::join_resolver::scoped_join_alias(&table, rel),
        ),
        None => expr,
    }
}

/// [`edge_between`], but where `from` references `to` by several
/// relationships and `using` names exactly one of them, that one.
fn using_edge_between<'a>(
    def: &'a SemanticViewDefinition,
    from: &str,
    to: &str,
    using: &[String],
) -> Option<&'a Join> {
    let named: Vec<&'a Join> = def
        .joins
        .iter()
        .filter(|j| {
            !j.fk_columns.is_empty()
                && j.from_alias.eq_ignore_ascii_case(from)
                && j.table.eq_ignore_ascii_case(to)
                && using
                    .iter()
                    .any(|rel| crate::graph::RelNameMatch::new(&def.joins, rel).matches_join(j))
        })
        .collect();
    match named.as_slice() {
        [one] => Some(*one),
        _ => edge_between(def, from, to),
    }
}

/// The relationships `met`'s `USING` (through every metric it is computed
/// from) names for the hops on `paths` that the parent takes by several
/// relationships, normalized and sorted: what [`anchor_joins`] joins those
/// hops on. `None` when it names more than one for one hop, so no one join
/// serves all its components.
fn hop_using(
    def: &SemanticViewDefinition,
    met: &Metric,
    paths: &HashMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    let reached = metrics_reached(def, met);
    let mut out: Vec<String> = Vec::new();
    for path in paths.values() {
        for pair in path.windows(2) {
            let parallel: Vec<&Join> = def
                .joins
                .iter()
                .filter(|j| {
                    !j.fk_columns.is_empty()
                        && j.from_alias.eq_ignore_ascii_case(&pair[0])
                        && j.table.eq_ignore_ascii_case(&pair[1])
                })
                .collect();
            if parallel.len() < 2 {
                continue;
            }
            let mut named: Vec<&Join> = Vec::new();
            for m in &reached {
                for rel in &m.using_relationships {
                    let matcher = crate::graph::RelNameMatch::new(&def.joins, rel);
                    for j in &parallel {
                        if matcher.matches_join(j) && !named.iter().any(|n| std::ptr::eq(*n, *j)) {
                            named.push(j);
                        }
                    }
                }
            }
            match named.as_slice() {
                [] => {}
                [one] => {
                    let name = crate::ident::normalize_ident_part(one.name.as_deref()?);
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
                _ => return None,
            }
        }
    }
    out.sort();
    Some(out)
}

/// The relationship edge connecting two adjacent tables, in either direction.
///
/// Direction does not matter for emission: [`synthesize_on_clause`] names both
/// sides explicitly, and the caller emits hops in path order so the other side
/// is always already in scope.
fn edge_between<'a>(def: &'a SemanticViewDefinition, a: &str, b: &str) -> Option<&'a Join> {
    def.joins.iter().find(|j| {
        !j.fk_columns.is_empty() && {
            let (from, to) = (
                j.from_alias.to_ascii_lowercase(),
                j.table.to_ascii_lowercase(),
            );
            (from == a && to == b) || (from == b && to == a)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expand::join_resolver::synthesize_on_clause;

    /// The ON clause is synthesized from the edge regardless of which direction
    /// the path walks it — the property `anchor_joins` relies on when a grain
    /// CTE joins *up* an FK edge its anchor sits below.
    #[test]
    fn edge_between_finds_either_direction() {
        let def = crate::expand::test_helpers::minimal_def("o", "d", "d", "m", "count(*)");
        let def = crate::expand::test_helpers::TestFixtureExt::with_pkfk_join(
            crate::expand::test_helpers::TestFixtureExt::with_table(def, "c", "customers", &["id"]),
            "o_to_c",
            "o",
            "c",
            &["customer_id"],
            &["id"],
        );
        let forward = edge_between(&def, "o", "c").expect("edge o -> c");
        let reverse = edge_between(&def, "c", "o").expect("same edge, walked backwards");
        assert_eq!(forward.name, reverse.name);
        assert_eq!(
            synthesize_on_clause(forward, &def.tables),
            r#""o"."customer_id" = "c"."id""#
        );
    }

    #[test]
    fn coalesced_key_is_bare_for_one_grain_and_coalesced_beyond() {
        assert_eq!(coalesced_key(1, 0), r#""__sv_grain_0"."__sv_d0""#);
        assert_eq!(
            coalesced_key(2, 1),
            r#"COALESCE("__sv_grain_0"."__sv_d1", "__sv_grain_1"."__sv_d1")"#
        );
    }

    /// A metric missing from the resolved-expression map is a planner bug. The
    /// partition must decline rather than carry the metric's raw stored
    /// expression into a grain CTE, where it would lose fact inlining, the SG-8
    /// `COUNT(*)` rewrite and the phantom-row guard (EXP-6, EXP-24). Declining
    /// hands the query to the base-anchored path, which reports the miss.
    #[test]
    fn partition_metrics_declines_metric_missing_from_resolved_map() {
        let def = crate::expand::test_helpers::minimal_def("o", "d", "d", "m", "SUM(x)");
        let mets: Vec<&Metric> = def.metrics.iter().collect();
        assert!(
            partition_metrics(&def, &mets, &HashMap::new(), "o", &[], &[]).is_none(),
            "a metric with no resolved expression must not be partitioned on its raw text"
        );
    }
}
