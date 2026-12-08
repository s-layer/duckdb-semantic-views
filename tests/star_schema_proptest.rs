//! Differential proptest for the two-table star join / fan-trap fence
//! (code-review 2026-07-18 PBT-1 / "Top-3 new property #1").
//!
//! The single-table [`differential_proptest`] never exercises a join, so the
//! fan-trap safety fence (`expand::fan_trap::check_fan_traps`) — the code that
//! decides *which* metric/dimension combinations may be computed at the
//! root-anchored grain and which must be rejected — had no randomized coverage.
//! Its three leak-throughs (EXP-1/2/3) were exactly there.
//!
//! Shape: a `ManyToOne` star. The ROOT (base) table `t` is the FK/"many" side
//! (`t.fk REFERENCES u.id`); `u` is the parent/"one" side. Generated data
//! includes dangling and NULL foreign keys and NULL group keys / values. `u.id`
//! is generated distinct so the declared PRIMARY KEY holds in the data and the
//! LEFT JOIN never fans `t`.
//!
//! Two invariants are checked per case:
//!
//! 1. **Parent-table metric + child dimension ⇒ counted once per group.**
//!    `SUM(u.w)` grouped by `t.d` asks for a parent-grain aggregate at a grain
//!    below it. Until Phase 7.3 that was refused as a fan trap (the root-anchored
//!    path had silently inflated it: EXP-1). But `t` references a second table,
//!    the role-played `p`, so it is a many-to-many BRIDGE between `u` and `p`,
//!    and Snowflake answers a dimension on the bridge itself (fixture B7, B10):
//!    each parent row is counted once for every distinct group its child rows
//!    reach, and a parent with no child row lands in the NULL group. The
//!    oracle states that directly ([`parent_grain_sql`]), so the old inflation
//!    (each parent row once per child row) is still a numeric failure here.
//! 2. **Accepted query ⇒ numerically correct.** For every query `expand`
//!    accepts, the result must equal an independently hand-written oracle,
//!    compared as a multiset inside DuckDB via a symmetric `EXCEPT ALL`
//!    difference (the same type-agnostic, order-independent comparator the
//!    single-table harness uses). Since v0.12.0 that set includes queries
//!    carrying the parent metric `SUM(u.w)`: they are computed **at the parent's
//!    own grain** (`FROM u`, never through the join) and joined back to the
//!    child-grain aggregate, so the oracle is a per-grain one. This pins both
//!    halves — no inflation, and no over-rejection of safe queries.
//!
//! Phase 6.3 adds a ROLE-PLAYED table `p`, reached from `t` by two
//! relationships (`t.p1` and `t.p2`), and three metrics that name their path
//! with `USING`: `ct_p1` (`count(*)` through `p1`), `sv_p2` (Snowflake's
//! metric-over-metric form, `t.sv` through `p2`) and the derived `dp` over
//! both. Grouping by `pcat` on `p` is accepted only when every metric names a
//! path, and is then oracled as one aggregate per path, outer-merged on the
//! queried dimensions (a third invariant: otherwise it is refused as
//! ambiguous).
//!
//! Phase 6.3b adds `q`, reached only THROUGH `p` (`p.qid -> q.id`), with the
//! dimension `qcat`. Snowflake's transitive hop: grouping by `qcat` follows the
//! path each metric names to `p` and then the single relationship onward, so it
//! is accepted and refused exactly as `pcat` is, and oracled by extending each
//! path's join with `LEFT JOIN q ON p.qid = q.id`. A second hop, `s` under `q`
//! (`q.sid -> s.id`, dimension `scat`), puts a chain edge whose left side is
//! itself a chain table under the same check.
//!
//! Phase 8.1 (the v0.19.0 review's coverage gap 2) writes every member
//! expression bare in about half the cases (`sum(v)`, `pcat`; [`bare_twin`]),
//! with the tables' columns recorded as CREATE records them, and gives every
//! table a decoy column of each member column it lacks. The bare-column pass
//! (TECH-DEBT #83) must read each column from its member's own table, under a
//! role's scoped alias for `p` and at each grain; reading a decoy shows in
//! the numbers, and before #83 the shared names were ambiguous.
//!
//! TECH-DEBT #116 (Snowflake fixture `refs`) has about half the cases read
//! dimensions by name inside member expressions ([`dimref_twin`]): `t` gains a
//! dimension `w` over `t.v` and `u` a dimension `v` over `u.w`, each named
//! after a decoy column of its table, and every member reads them (and `td`)
//! instead of the columns, bare or qualified; `svf` reads `u`'s dimension from
//! `t`. Reading the decoy column a dimension shares its name with shows in the
//! numbers.
//!
//! Phase 6.4 reads any of the five tables through an INLINE QUERY
//! (`alias AS (<query>)`) instead of by name, chosen per case. The query reads
//! `<x>_src`, which holds every row of `<x>` twice, once marked as noise, and
//! keeps the unmarked copy: `SELECT * EXCLUDE (noise) FROM <x>_src WHERE NOT
//! noise`. The table itself is renamed `<x>_oracle`, which only the oracle
//! reads (through a CTE named `<x>`), so an expansion that reads the table any
//! other way either fails to bind or, reading the noise, disagrees with it.

use proptest::prelude::*;
use semantic_views::expand::{
    expand, lower_shared_names, output_column_names, DimensionName, MetricName, QueryRequest,
    SharedNames,
};
use semantic_views::model::{
    AccessModifier, Cardinality, Dimension, Fact, Join, Metric, SemanticViewDefinition, TableRef,
};
use semantic_views::query::expr_items::lower_expression_items;
use semantic_views::query::items::{lower_shared_items, RequestItems};

/// A generated star-schema instance: `n_u` parent rows and a list of child
/// rows. Parent row `i` has id `i` (distinct, so the declared PK holds),
/// category `ucat`, and value `w`. Child rows carry a foreign key `fk` (a valid
/// parent id, `None` = NULL, or a dangling id), a dimension `d`, and a value
/// `v`. `None` is a SQL NULL throughout.
#[derive(Debug, Clone)]
struct Instance {
    /// Parent rows: `(ucat, w)` for ids `0..n_u`.
    u_rows: Vec<(Option<i64>, Option<i64>)>,
    /// Child rows: `(fk, d, v)`.
    t_rows: Vec<(Option<i64>, Option<i64>, Option<i64>)>,
    /// Phase 6.3: the role-played table's rows, `(pcat, qid)` for ids
    /// `0..n_p`; `qid` (6.3b) references `q` (valid, NULL or dangling).
    p_rows: Vec<(Option<i64>, Option<i64>)>,
    /// Phase 6.3b: `q`'s rows, `(qcat, sid)` for ids `0..n_q`; `sid`
    /// references `s`, a second hop (valid, NULL or dangling).
    q_rows: Vec<(Option<i64>, Option<i64>)>,
    /// Phase 6.3b: `s`'s rows, `scat` for ids `0..n_s`.
    s_rows: Vec<Option<i64>>,
    /// Phase 6.3: each child row's two references to `p`, `(p1, p2)`, in the
    /// order of `t_rows` (a valid id, NULL, or dangling).
    t_roles: Vec<(Option<i64>, Option<i64>)>,
}

/// The queryable objects, referenced by these stable names in every case.
/// `uwd` (TECH-DEBT #54) is a PARENT-side dimension whose expression is the
/// fact `uw1` rather than a raw column: `u.uw1`, inlining to `u.w + 1`.
/// Dimensions were the one member kind facts were never inlined into, so this
/// grouped by an unbindable `u.uw1` before the fix. Grouping by it also puts
/// the inlined expression in a GROUP BY key rather than only a SELECT item,
/// which is where a mis-splice changes which rows collapse together.
///
/// `etd` and `eucat` (TECH-DEBT #76) are EXPRESSION items rather than declared
/// members ([`item_text`]): `td * 2 + 1` on the child, and
/// `coalesce(ucat, -1) + uw1` on the parent, which mixes a dimension and a fact
/// of one table. Each becomes a dimension of the query's own copy of the
/// definition, so it has to group, merge across grains and meet the fan-trap
/// fence exactly as a declared dimension on its table does.
///
/// `uw1` and `tv1` are FACTS named in `DIMENSIONS`, which Snowflake groups on
/// since its 2026_07 behaviour change: the parent fact `u.w + 1` and the child
/// fact `t.v + 1`. Each is lowered to a dimension on its fact's table, so it
/// has to group and merge across grains like `uwd` and `td`.
///
/// `pcat` (Phase 6.3) is on the role-played table `p`, and `qcat` (6.3b) on
/// `q`, reached only through `p`; `scat` is on `s`, one hop further.
///
/// `sqtd` and `squcat` (Phase 8.2b) are expression items holding an
/// uncorrelated subquery over `sq_keys` (0, 2 and a NULL), on the child and
/// the parent: an `IN` list without the NULL, so that `t.d` of 1 gives
/// `false` beside `true` and a NULL group, and a scalar `max`, which skips it.
///
/// `wtd` and `wucat` (Phase 8.3) are declared dimensions holding a window
/// function, on the child (`DENSE_RANK() OVER (ORDER BY t.d)`) and the parent
/// (`COUNT(*) OVER (PARTITION BY u.ucat)`). Each is computed over every row of
/// its table, before the predicate and the joins, which the oracle writes as a
/// correlated count over the whole table ([`WTD_ORACLE`], [`WUCAT_ORACLE`]).
///
/// `wtu` (Phase 8.3) is a window dimension on the child that reads the parent:
/// `COUNT(*) OVER (PARTITION BY u.ucat)`, the child rows sharing the row's
/// parent category. Its table is read as `t LEFT JOIN u` inside the derived
/// table, before the query's own joins and predicate ([`WTU_ORACLE`]).
const DIMS: [&str; 15] = [
    "td", "ucat", "uwd", "etd", "eucat", "uw1", "tv1", "pcat", "qcat", "scat", "sqtd", "squcat",
    "wtd", "wucat", "wtu",
];

/// `wtd`, written out independently: one more than the number of distinct
/// `d` below the row's, over the whole of `t`; a NULL `d` sorts last. A parent
/// that no child row references (`u LEFT JOIN t` across the bridge, where a
/// matched row's `fk` is the parent's id) has none.
const WTD_ORACLE: &str = "(CASE WHEN t.fk IS NULL AND u.id IS NOT NULL THEN NULL \
     WHEN t.d IS NULL THEN (SELECT count(DISTINCT t2.d) FROM t t2) + 1 \
     ELSE (SELECT count(DISTINCT t2.d) FROM t t2 WHERE t2.d < t.d) + 1 END)";

/// `wucat`, written out independently: the number of rows of `u` with the
/// row's `ucat`, NULL for a child row that reaches no parent.
const WUCAT_ORACLE: &str = "(CASE WHEN u.id IS NULL THEN NULL ELSE \
     (SELECT count(*) FROM u u2 WHERE u2.ucat IS NOT DISTINCT FROM u.ucat) END)";

/// `wtu`, written out independently: the number of rows of `t LEFT JOIN u`
/// whose parent category is the row's (a child reaching no parent has a NULL
/// one), NULL for a parent that no child row references.
const WTU_ORACLE: &str = "(CASE WHEN t.fk IS NULL AND u.id IS NOT NULL THEN NULL ELSE \
     (SELECT count(*) FROM t t2 LEFT JOIN u u2 ON t2.fk = u2.id \
     WHERE u2.ucat IS NOT DISTINCT FROM u.ucat) END)";

/// Whether a dimension is on `p` or reached only through it, so its path comes
/// from the metrics' `USING`.
fn is_role_dim(name: &str) -> bool {
    matches!(name, "pcat" | "qcat" | "scat")
}
/// `svf` (PAR-6) is a CHILD-grain metric whose expression reaches a fact
/// declared on the PARENT: `sum(t.v - u.uw1)` where `uw1 = u.w + 1` lives on
/// `u`. Before PAR-6 the fact was inlined but `u` was never joined, so this
/// metric could not be generated at all — the emitted SQL did not bind. The
/// fact expression is deliberately compound so a splice that loses its
/// parentheses (`t.v - u.w + 1`) computes a different number than the oracle's
/// `t.v - (u.w + 1)`.
/// `dsv` (EXP-24) is a DERIVED metric whose expression references the base
/// metric `sv` by its OWN-QUALIFIED name — `t.sv * 2`. The derived-metric
/// replacement map was keyed by bare canonical names only, while every
/// detection site matched the qualified spelling too, so the reference
/// contributed `t` to grain/join resolution and was then emitted verbatim as a
/// raw, unaggregated column. `graph/member_refs.rs` documents the qualified
/// cross-table form as legal, so this spelling has to work.
///
/// `esv`, `esw` and `edsv` (TECH-DEBT #76) are EXPRESSION items: `esv` is two
/// aggregates of a child fact and a child dimension under one derived metric,
/// `esw` an aggregate of a parent fact (so a parent-grain metric, like `sw`),
/// `edsv` an expression over the declared metrics `sv` and `ct`, and `esvf`
/// an aggregate with a `FILTER` clause, which belongs to its aggregate.
///
/// `ct_p1`, `sv_p2` and `dp` (Phase 6.3) name their path to `p` ([`USING_METS`]).
///
/// `swv` (Phase 8.3) aggregates the window fact `wv` (`SUM(t.v) OVER
/// (PARTITION BY t.d)`), each row's partition total over the whole of `t`.
const METS: [&str; 13] = [
    "sv", "ct", "sw", "svf", "dsv", "esv", "esw", "edsv", "esvf", "ct_p1", "sv_p2", "dp", "swv",
];

/// The metrics that name a path to the role-played `p`: `ct_p1` through `p1`,
/// `sv_p2` (written over the metric `t.sv`) through `p2`, and `dp`, derived
/// over both.
const USING_METS: [&str; 3] = ["ct_p1", "sv_p2", "dp"];

/// Whether `name` names a path to `p` (directly or, for `dp`, through every
/// component).
fn names_p_path(name: &str) -> bool {
    USING_METS.contains(&name)
}

/// The item each pool name is queried with: a declared member's name, or for
/// the TECH-DEBT #76 entries an expression item named with `AS`.
fn item_text(name: &str) -> String {
    match name {
        "etd" => "td * 2 + 1 AS etd",
        "eucat" => "coalesce(ucat, -1) + uw1 AS eucat",
        "esv" => "sum(tv1) - count(td) AS esv",
        "esw" => "max(uw1) AS esw",
        "edsv" => "sv + ct AS edsv",
        "esvf" => "sum(tv1) FILTER (WHERE td > 0) AS esvf",
        "sqtd" => "td IN (SELECT k FROM sq_keys WHERE k IS NOT NULL) AS sqtd",
        "squcat" => "ucat + (SELECT max(k) FROM sq_keys) AS squcat",
        other => other,
    }
    .to_string()
}

/// Whether a metric is aggregated at the PARENT grain (`u`).
fn is_parent_metric(name: &str) -> bool {
    matches!(name, "sw" | "esw")
}

/// Whether a dimension lives on the CHILD (`t`), below the parent's grain.
fn is_child_dim(name: &str) -> bool {
    matches!(name, "td" | "etd" | "tv1" | "sqtd" | "wtd" | "wtu")
}

/// Members a generated `where_clause` may name (PBT-6), and which side of the
/// join each lives on. `ftd` / `fucat` are `LABELS = (FILTER)` members whose
/// expressions are compound `OR`s, so a splice that drops the parentheses
/// changes the answer — the same substitution surface the single-table harness
/// exercises, here across a join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WMember {
    /// `t.d` — the CHILD side.
    Td,
    /// `u.ucat` — the PARENT side.
    Ucat,
    /// Filter member on the child: `t.d = 0 OR t.d = 2`.
    Ftd,
    /// Filter member on the parent: `u.ucat = 0 OR u.ucat = 2`.
    Fucat,
    /// EXP-27: a filter member declared on the **parent** whose expression
    /// reaches a fact declared on the **child** — `fchain AS tv1 > 0` over
    /// `t.tv1 AS t.v + 1`. Its declared table does not fan, but resolving it
    /// splices in the child's columns, so the query has to join the child
    /// anyway. That join is what #207 started emitting and what no fence
    /// looked at: `check_where_clause_fan_traps` walked only the member's
    /// declared table (`u`, safe) and `check_referenced_fact_fan_traps` is
    /// handed the queried members, never the predicate's.
    Fchain,
    /// Phase 8.3: the child's window dimension `wtd`, computed over all of
    /// `t` before the predicate filters it.
    Wtd,
}

impl WMember {
    /// The member's declared name, as written in a `where_clause`.
    fn name(self) -> &'static str {
        match self {
            WMember::Td => "td",
            WMember::Ucat => "ucat",
            WMember::Ftd => "ftd",
            WMember::Fucat => "fucat",
            WMember::Fchain => "fchain",
            WMember::Wtd => "wtd",
        }
    }

    /// The raw SQL the member's expression stands for, for the oracle.
    fn raw(self) -> &'static str {
        match self {
            WMember::Td => "t.d",
            WMember::Ucat => "u.ucat",
            WMember::Ftd => "(t.d = 0 OR t.d = 2)",
            WMember::Fucat => "(u.ucat = 0 OR u.ucat = 2)",
            // The fact written out independently, parenthesized at the
            // reference site exactly as the splice must parenthesize it.
            WMember::Fchain => "((t.v + 1) > 0)",
            WMember::Wtd => WTD_ORACLE,
        }
    }

    /// Whether resolving the member forces the CHILD table into the query. A
    /// predicate touching the child cannot be evaluated inside the parent-grain
    /// CTE without joining `t` into it, which fans `u`. Since Phase 7.3 `t` is
    /// a bridge, so the parent grain is deduplicated across it rather than
    /// refused ([`parent_grain_sql`]).
    ///
    /// EXP-27: `Fchain` counts here even though it is *declared* on the parent.
    /// What matters is which tables the resolved predicate names, not where the
    /// member's name was written down — that mismatch is the whole bug.
    fn is_child_side(self) -> bool {
        matches!(
            self,
            WMember::Td | WMember::Ftd | WMember::Fchain | WMember::Wtd
        )
    }

    /// Whether the member is a bare column reference (so it can carry a
    /// comparison operator) as opposed to a self-contained boolean filter.
    fn is_comparable(self) -> bool {
        matches!(self, WMember::Td | WMember::Ucat | WMember::Wtd)
    }

    /// Whether the member reaches its tables through a FACT reference (EXP-27)
    /// rather than naming them itself — the generator-coverage guard for the
    /// new arm.
    fn is_fact_chain(self) -> bool {
        matches!(self, WMember::Fchain)
    }
}

/// A generated pre-aggregation predicate over the star's members (PBT-6).
#[derive(Debug, Clone)]
enum Pred {
    /// `<member> <op> <literal>` for a comparable member.
    Cmp(WMember, &'static str, i64),
    /// A bare filter member — the substitution/precedence surface.
    Filter(WMember),
    And(Box<Pred>, Box<Pred>),
    Or(Box<Pred>, Box<Pred>),
    Not(Box<Pred>),
}

impl Pred {
    /// The `where_clause` text: member NAMES, composites parenthesized so the
    /// SQL parse matches this AST, filter members left BARE.
    fn to_member_sql(&self) -> String {
        match self {
            Pred::Cmp(m, op, k) => format!("{} {op} {k}", m.name()),
            Pred::Filter(m) => m.name().to_string(),
            Pred::And(a, b) => format!("({} AND {})", a.to_member_sql(), b.to_member_sql()),
            Pred::Or(a, b) => format!("({} OR {})", a.to_member_sql(), b.to_member_sql()),
            Pred::Not(a) => format!("(NOT {})", a.to_member_sql()),
        }
    }

    /// The oracle's independent rendering: raw physical columns, filter members
    /// expanded, every operand explicitly parenthesized.
    fn to_raw_sql(&self) -> String {
        match self {
            Pred::Cmp(m, op, k) => format!("({} {op} {k})", m.raw()),
            Pred::Filter(m) => format!("({})", m.raw()),
            Pred::And(a, b) => format!("({} AND {})", a.to_raw_sql(), b.to_raw_sql()),
            Pred::Or(a, b) => format!("({} OR {})", a.to_raw_sql(), b.to_raw_sql()),
            Pred::Not(a) => format!("(NOT {})", a.to_raw_sql()),
        }
    }

    /// Whether any named member lives on the child table.
    fn touches_child(&self) -> bool {
        match self {
            Pred::Cmp(m, _, _) | Pred::Filter(m) => m.is_child_side(),
            Pred::And(a, b) | Pred::Or(a, b) => a.touches_child() || b.touches_child(),
            Pred::Not(a) => a.touches_child(),
        }
    }

    /// Whether any named member is a filter member (generator-coverage guard).
    fn references_filter(&self) -> bool {
        match self {
            Pred::Cmp(m, _, _) | Pred::Filter(m) => !m.is_comparable(),
            Pred::And(a, b) | Pred::Or(a, b) => a.references_filter() || b.references_filter(),
            Pred::Not(a) => a.references_filter(),
        }
    }

    /// Whether the predicate names `member` (generator-coverage guard).
    fn mentions(&self, member: WMember) -> bool {
        match self {
            Pred::Cmp(m, _, _) | Pred::Filter(m) => *m == member,
            Pred::And(a, b) | Pred::Or(a, b) => a.mentions(member) || b.mentions(member),
            Pred::Not(a) => a.mentions(member),
        }
    }

    /// Whether any named member reaches its table through a fact chain
    /// (EXP-27) — the generator-coverage guard for the `Fchain` arm.
    fn references_fact_chain(&self) -> bool {
        match self {
            Pred::Cmp(m, _, _) | Pred::Filter(m) => m.is_fact_chain(),
            Pred::And(a, b) | Pred::Or(a, b) => {
                a.references_fact_chain() || b.references_fact_chain()
            }
            Pred::Not(a) => a.references_fact_chain(),
        }
    }
}

fn arb_pred() -> impl Strategy<Value = Pred> {
    let leaf = prop_oneof![
        3 => (
            prop_oneof![Just(WMember::Td), Just(WMember::Ucat), Just(WMember::Wtd)],
            prop_oneof![Just("<"), Just("<="), Just("="), Just("<>"), Just(">="), Just(">")],
            -1i64..=3,
        ).prop_map(|(m, op, k)| Pred::Cmp(m, op, k)),
        2 => prop_oneof![Just(WMember::Ftd), Just(WMember::Fucat)].prop_map(Pred::Filter),
        // EXP-27: the fact-chain member gets its own weight so it appears in a
        // healthy share of predicates rather than only inside deep compounds.
        1 => Just(Pred::Filter(WMember::Fchain)),
    ];
    leaf.prop_recursive(3, 8, 2, |inner| {
        prop_oneof![
            (inner.clone(), inner.clone()).prop_map(|(a, b)| Pred::And(Box::new(a), Box::new(b))),
            (inner.clone(), inner.clone()).prop_map(|(a, b)| Pred::Or(Box::new(a), Box::new(b))),
            inner.prop_map(|a| Pred::Not(Box::new(a))),
        ]
    })
}

/// A full case: an instance plus the non-empty subset of dims + metrics to
/// query (indices into `DIMS` / `METS`), and the optional pre-aggregation
/// predicate (PBT-6).
#[derive(Debug, Clone)]
struct Case {
    inst: Instance,
    sel_dims: Vec<usize>,
    sel_metrics: Vec<usize>,
    where_pred: Option<Pred>,
    /// Phase 6.4: which of [`TABLES`] the definition reads through an inline
    /// query, by position.
    inline: Vec<bool>,
    /// Phase 8.1: every member expression written bare, with the tables'
    /// columns recorded ([`bare_twin`]).
    bare: bool,
    /// Shared member names: every member of a table gets a decoy of its name
    /// on `s`, and the query names each member with its table
    /// ([`shared_twin`]).
    shared: bool,
    /// TECH-DEBT #116: member expressions read their own table's dimensions
    /// by name, and one reads another table's ([`dimref_twin`]).
    dimref: bool,
}

/// The definition a case queries: [`build_def`], written bare when the case
/// is ([`bare_twin`]), with the tables it marks read inline.
fn def_for(case: &Case) -> SemanticViewDefinition {
    let def = build_def();
    let def = if case.bare { bare_twin(def) } else { def };
    let def = if case.dimref {
        dimref_twin(def, case.bare)
    } else {
        def
    };
    let def = if case.shared { shared_twin(def) } else { def };
    with_inline_tables(def, &case.inline)
}

/// Each table's own columns, as [`make_db`] creates them before the decoys.
const SCHEMA: [(&str, &[&str]); 5] = [
    ("t", &["fk", "d", "v", "p1", "p2"]),
    ("u", &["id", "ucat", "w"]),
    ("p", &["id", "pcat", "qid"]),
    ("q", &["id", "qcat", "sid"]),
    ("s", &["id", "scat"]),
];

/// The physical columns the member expressions read.
const MEMBER_COLUMNS: [&str; 7] = ["d", "v", "w", "ucat", "pcat", "qcat", "scat"];

/// The value of every decoy column, far from any generated value.
const DECOY: i64 = 1000;

/// The member columns a table lacks, each of which it gets as a decoy.
fn decoys(own: &[&str]) -> Vec<&'static str> {
    MEMBER_COLUMNS
        .into_iter()
        .filter(|c| !own.contains(c))
        .collect()
}

/// `text` with each `<table>.` qualifier of [`TABLES`] removed.
fn strip_qualifiers(text: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let starts_word = i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        let qualifier = starts_word
            && i + 1 < chars.len()
            && chars[i + 1] == '.'
            && TABLES
                .iter()
                .any(|t| t.starts_with(chars[i]) && t.len() == 1);
        if qualifier {
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Phase 8.1 (the v0.19.0 review's coverage gap 2): `def` with every member
/// expression written bare (`sum(v)`, not `sum(t.v)`; `pcat`, not `p.pcat`)
/// and each table's columns recorded as CREATE records them, decoys
/// included: every table has a column, holding [`DECOY`], of each member
/// column it lacks. The bare-column pass (TECH-DEBT #83) must then read each
/// column from its member's own table, under a role's scoped alias for `p`
/// and in each grain of the per-grain plan.
///
/// `wtu` keeps its `u.` qualifier: it reads another table, and a bare `ucat`
/// in a member of `t` is `t`'s own column (its decoy), as it should be.
fn bare_twin(mut def: SemanticViewDefinition) -> SemanticViewDefinition {
    for d in def.dimensions.iter_mut().filter(|d| d.name != "wtu") {
        d.expr = strip_qualifiers(&d.expr);
    }
    for m in &mut def.metrics {
        m.expr = strip_qualifiers(&m.expr);
    }
    for f in &mut def.facts {
        f.expr = strip_qualifiers(&f.expr);
    }
    def.table_columns = SCHEMA
        .iter()
        .map(|(t, own)| {
            let all = own.iter().copied().chain(decoys(own));
            ((*t).to_string(), all.map(str::to_string).collect())
        })
        .collect();
    def
}

/// `text` with each word `map` lists written as its replacement where it is
/// bare or qualified with `table` (`v` and `t.v`, not `u.v`).
fn rename_reads(text: &str, table: &str, map: &[(&str, &str)]) -> String {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if word(bytes[i]) && (i == 0 || !word(bytes[i - 1])) {
            let end = (i..bytes.len())
                .find(|&j| !word(bytes[j]))
                .unwrap_or(bytes.len());
            let w = &text[i..end];
            let ours = if i > 0 && bytes[i - 1] == b'.' {
                // Qualified: by `table` alone, itself not after a dot.
                (i - 1).checked_sub(table.len()).is_some_and(|q| {
                    text.get(q..i - 1) == Some(table)
                        && (q == 0 || !(word(bytes[q - 1]) || bytes[q - 1] == b'.'))
                })
            } else {
                bytes.get(end) != Some(&b'.')
            };
            match map.iter().find(|(from, _)| *from == w) {
                Some((_, to)) if ours => out.push_str(to),
                _ => out.push_str(w),
            }
            i = end;
        } else {
            out.push(char::from(bytes[i]));
            i += 1;
        }
    }
    out
}

/// TECH-DEBT #116 (Snowflake fixture `refs`): a name of a table's own
/// dimension in any of its member expressions reads the dimension, not a
/// column of that name. `def` gains a dimension on `t` named `w` reading
/// `t.v`, and one on `u` named `v` reading `u.w`: each is named after a
/// decoy column of its table ([`DECOY`]). Every member of `t` then reads
/// `w` (and the dimension `td`) where it read the column `v` (and `d`), every
/// member of `u` reads `v` where it read `w`, and `svf` reads `u`'s dimension
/// `v` from `t` (fixture X1) where it read the fact `uw1`. The numbers are
/// unchanged, so the oracles stand; reading the decoy column instead of the
/// dimension shows in them. Written bare or qualified as `bare` says.
fn dimref_twin(mut def: SemanticViewDefinition, bare: bool) -> SemanticViewDefinition {
    let read = |table: &str, column: &str| {
        if bare {
            column.to_string()
        } else {
            format!("{table}.{column}")
        }
    };
    let t_map: &[(&str, &str)] = &[("v", "w"), ("d", "td")];
    let u_map: &[(&str, &str)] = &[("w", "v")];
    let rename = |expr: &str, table: Option<&str>, name: &str| match table {
        Some("t") if name != "td" => rename_reads(expr, "t", t_map),
        Some("u") => rename_reads(expr, "u", u_map),
        _ => expr.to_string(),
    };
    for d in &mut def.dimensions {
        d.expr = rename(&d.expr, d.source_table.as_deref(), &d.name);
    }
    for f in &mut def.facts {
        f.expr = rename(&f.expr, f.source_table.as_deref(), &f.name);
    }
    for m in &mut def.metrics {
        m.expr = rename(&m.expr, m.source_table.as_deref(), &m.name);
        if m.name == "svf" {
            m.expr = m.expr.replace("u.uw1", "(u.v + 1)");
        }
    }
    def.dimensions.push(Dimension {
        name: "w".to_string(),
        expr: read("t", "v"),
        source_table: Some("t".to_string()),
        ..Default::default()
    });
    def.dimensions.push(Dimension {
        name: "v".to_string(),
        expr: read("u", "w"),
        source_table: Some("u".to_string()),
        ..Default::default()
    });
    def
}

/// The value every decoy member of [`shared_twin`] adds, far from any
/// generated value.
const SHARED_DECOY: i64 = 7000;

/// Each member of [`build_def`] that belongs to a table other than `s`, as
/// `(name, table)`: the names [`shared_twin`] gives a decoy.
fn shared_owners() -> Vec<(String, String)> {
    let def = build_def();
    let first = def.tables[0].alias.clone();
    let dims = def.dimensions.iter().map(|d| {
        (
            d.name.clone(),
            Some(d.source_table.clone().unwrap_or_else(|| first.clone())),
        )
    });
    let facts = def
        .facts
        .iter()
        .map(|f| (f.name.clone(), f.source_table.clone()));
    let metrics = def
        .metrics
        .iter()
        .map(|m| (m.name.clone(), m.source_table.clone()));
    dims.chain(facts)
        .chain(metrics)
        .filter_map(|(name, table)| table.filter(|t| t != "s").map(|t| (name, t)))
        .collect()
}

/// `text` with each bare reference to a member [`shared_owners`] lists
/// written with its table, unless `own` (the table of the member `text`
/// belongs to; `None` for a derived metric or a query) holds it: a table's
/// own expressions read a bare name as its own member, anything else must
/// name a shared member with its table.
fn qualify_shared(text: &str, owners: &[(String, String)], own: Option<&str>) -> String {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if word(bytes[i]) && (i == 0 || !(word(bytes[i - 1]) || bytes[i - 1] == b'.')) {
            let end = (i..bytes.len())
                .find(|&j| !word(bytes[j]))
                .unwrap_or(bytes.len());
            let w = &text[i..end];
            let qualifier = bytes.get(end) == Some(&b'.');
            match owners.iter().find(|(name, _)| name == w) {
                Some((_, table)) if !qualifier && own != Some(table.as_str()) => {
                    out.push_str(&format!("{table}.{w}"));
                }
                _ => out.push_str(w),
            }
            i = end;
        } else {
            out.push(char::from(bytes[i]));
            i += 1;
        }
    }
    out
}

/// Shared member names (Snowflake parity): `def` with a decoy on `s` of
/// every member [`shared_owners`] lists, of the same name and kind, adding
/// [`SHARED_DECOY`] (a metric counts `s`'s rows). Every name is then on two
/// tables, so each member expression that names another table's member names
/// it with its table ([`qualify_shared`]), as the query does. An expansion
/// that reads a decoy for its namesake shows in the numbers. Each shared
/// dimension also holds a subquery that names another shared member of its
/// table, which is the subquery's own column and must be left alone.
fn shared_twin(mut def: SemanticViewDefinition) -> SemanticViewDefinition {
    let owners = shared_owners();
    let first = def.tables[0].alias.clone();
    for d in &mut def.dimensions {
        let own = d.source_table.clone().unwrap_or_else(|| first.clone());
        d.expr = qualify_shared(&d.expr, &owners, Some(&own));
        // A subquery's names are its own (release review F3): one naming a
        // shared name of another member of the dimension's table (which a
        // bare name in the table's own expressions would read; its own name
        // is its column anyway) reads the subquery's column, so the value is
        // unchanged. Read as the member, it names no column of `sub_names`.
        let other = owners
            .iter()
            .find(|(name, table)| *table == own && *name != d.name)
            .map(|(name, _)| name);
        if let (true, Some(n)) = (owners.iter().any(|(name, _)| *name == d.name), other) {
            d.expr = format!(
                "CASE WHEN EXISTS (SELECT {n} FROM sub_names WHERE {n} = 1) THEN ({e}) END",
                e = d.expr
            );
        }
    }
    for f in &mut def.facts {
        f.expr = qualify_shared(&f.expr, &owners, f.source_table.as_deref());
    }
    for m in &mut def.metrics {
        m.expr = qualify_shared(&m.expr, &owners, m.source_table.as_deref());
    }
    let decoy = format!("s.scat + {SHARED_DECOY}");
    let kind_of = |name: &str| {
        if build_def().dimensions.iter().any(|d| d.name == name) {
            0
        } else if build_def().facts.iter().any(|f| f.name == name) {
            1
        } else {
            2
        }
    };
    for (name, _) in &owners {
        match kind_of(name) {
            0 => def.dimensions.push(Dimension {
                name: name.clone(),
                expr: decoy.clone(),
                source_table: Some("s".to_string()),
                ..Default::default()
            }),
            1 => def.facts.push(Fact {
                name: name.clone(),
                expr: decoy.clone(),
                source_table: Some("s".to_string()),
                ..Default::default()
            }),
            _ => def.metrics.push(Metric {
                name: name.clone(),
                expr: format!("count(*) + {SHARED_DECOY}"),
                source_table: Some("s".to_string()),
                ..Default::default()
            }),
        }
    }
    def
}

/// The definition's tables, in declaration order.
const TABLES: [&str; 5] = ["t", "u", "p", "q", "s"];

/// The inline query a table read that way is defined by (Phase 6.4).
fn inline_query(table: &str) -> String {
    format!("SELECT * EXCLUDE (noise) FROM {table}_src WHERE NOT noise")
}

/// The oracle over the tables `inline` renamed: a CTE gives each its old name.
fn oracle_over(oracle: String, inline: &[bool]) -> String {
    let ctes: Vec<String> = TABLES
        .iter()
        .zip(inline)
        .filter(|(_, &is_inline)| is_inline)
        .map(|(table, _)| format!("{table} AS (SELECT * FROM {table}_oracle)"))
        .collect();
    if ctes.is_empty() {
        oracle
    } else {
        format!("WITH {} {oracle}", ctes.join(", "))
    }
}

/// Read each table `inline` marks through its inline query.
fn with_inline_tables(mut def: SemanticViewDefinition, inline: &[bool]) -> SemanticViewDefinition {
    for ((t, &is_inline), name) in def.tables.iter_mut().zip(inline).zip(TABLES) {
        assert_eq!(t.alias, name, "TABLES follows build_def's order");
        if is_inline {
            t.definition = Some(inline_query(&t.table));
            t.table = String::new();
        }
    }
    def
}

fn arb_instance() -> impl Strategy<Value = Instance> {
    // Small signed value domain + NULL, mirroring the single-table harness.
    let val_cell = prop_oneof![
        1 => Just(None),
        3 => (-5i64..=5).prop_map(Some),
    ];
    let cat_cell = prop_oneof![
        1 => Just(None),
        4 => (0i64..3).prop_map(Some),
    ];
    (1usize..=4).prop_flat_map(move |n_u| {
        let u_row = (cat_cell.clone(), val_cell.clone());
        let u_rows = prop::collection::vec(u_row, n_u);
        // fk: NULL, a valid parent id (0..n_u), or a dangling id (n_u, which is
        // never a generated parent id since ids are 0..n_u).
        let fk_cell = prop_oneof![
            1 => Just(None),
            4 => (0i64..n_u as i64).prop_map(Some),
            1 => Just(Some(n_u as i64)),
        ];
        let t_row = (fk_cell, cat_cell.clone(), val_cell.clone()).prop_map(|(fk, d, v)| (fk, d, v));
        let t_rows = prop::collection::vec(t_row, 0..=20);
        (u_rows, t_rows, 1usize..=3, 1usize..=2, 1usize..=2).prop_flat_map(
            move |(u_rows, t_rows, n_p, n_q, n_s)| {
                // Phase 6.3b: `p.qid` is NULL, a valid `q` id or a dangling one.
                let q_ref = prop_oneof![
                    1 => Just(None),
                    4 => (0i64..n_q as i64).prop_map(Some),
                    1 => Just(Some(n_q as i64)),
                ];
                let p_rows = prop::collection::vec((cat_cell_for_p(), q_ref), n_p);
                let s_ref = prop_oneof![
                    1 => Just(None),
                    4 => (0i64..n_s as i64).prop_map(Some),
                    1 => Just(Some(n_s as i64)),
                ];
                let q_rows = prop::collection::vec((cat_cell_for_p(), s_ref), n_q);
                let s_rows = prop::collection::vec(cat_cell_for_p(), n_s);
                let p_ref = prop_oneof![
                    1 => Just(None),
                    4 => (0i64..n_p as i64).prop_map(Some),
                    1 => Just(Some(n_p as i64)),
                ];
                let t_roles = prop::collection::vec((p_ref.clone(), p_ref), t_rows.len());
                (Just(u_rows), Just(t_rows), p_rows, q_rows, s_rows, t_roles).prop_map(
                    |(u_rows, t_rows, p_rows, q_rows, s_rows, t_roles)| Instance {
                        u_rows,
                        t_rows,
                        p_rows,
                        q_rows,
                        s_rows,
                        t_roles,
                    },
                )
            },
        )
    })
}

/// `p`'s category: NULL or one of three values, so a path can reach a NULL
/// group key as well as a dangling one.
fn cat_cell_for_p() -> impl Strategy<Value = Option<i64>> {
    prop_oneof![
        1 => Just(None),
        4 => (0i64..3).prop_map(Some),
    ]
}

fn arb_case() -> impl Strategy<Value = Case> {
    arb_instance().prop_flat_map(|inst| {
        let dim_sel =
            prop::sample::subsequence((0..DIMS.len()).collect::<Vec<_>>(), 0..=DIMS.len());
        // Phase 6.3: one case in four picks its metrics from the USING metrics
        // alone, the only selection a `pcat` grouping is accepted with; drawn
        // from the whole pool that would almost never happen.
        let using_idx: Vec<usize> = (0..METS.len()).filter(|&i| names_p_path(METS[i])).collect();
        let met_sel = prop_oneof![
            3 => prop::sample::subsequence((0..METS.len()).collect::<Vec<_>>(), 0..=METS.len()),
            1 => prop::sample::subsequence(using_idx.clone(), 1..=using_idx.len()),
        ];
        // PBT-6: one case in four keeps the original no-predicate coverage.
        let where_pred = prop_oneof![
            1 => Just(None),
            3 => arb_pred().prop_map(Some),
        ];
        // Phase 6.4: each table is read through its inline query in about
        // one case in three, independently, so every mix occurs.
        let inline = prop::collection::vec(prop::bool::weighted(0.35), TABLES.len());
        (
            Just(inst),
            dim_sel,
            met_sel,
            where_pred,
            inline,
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_filter(
                "at least one of dimensions/metrics must be selected",
                |(_, sel_dims, sel_metrics, _, _, _, _, _)| {
                    !sel_dims.is_empty() || !sel_metrics.is_empty()
                },
            )
            .prop_map(
                |(inst, sel_dims, sel_metrics, where_pred, inline, bare, shared, dimref)| Case {
                    inst,
                    sel_dims,
                    sel_metrics,
                    where_pred,
                    inline,
                    bare,
                    shared,
                    dimref,
                },
            )
    })
}

/// Build the semantic-view definition: root/child table `t` with `t.fk
/// REFERENCES u.id` (ManyToOne), a dimension + metric on each side, and a
/// `count(*)` base metric at the root grain.
fn build_def() -> SemanticViewDefinition {
    let tables = vec![
        TableRef {
            alias: "t".to_string(),
            table: "t".to_string(),
            definition: None,
            pk_columns: vec![],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        },
        TableRef {
            alias: "u".to_string(),
            table: "u".to_string(),
            definition: None,
            pk_columns: vec!["id".to_string()],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        },
        // Phase 6.3: the role-played table, reached from `t` twice.
        TableRef {
            alias: "p".to_string(),
            table: "p".to_string(),
            definition: None,
            pk_columns: vec!["id".to_string()],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        },
        // Phase 6.3b: reached only through `p`.
        TableRef {
            alias: "q".to_string(),
            table: "q".to_string(),
            definition: None,
            pk_columns: vec!["id".to_string()],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        },
        // Phase 6.3b: reached only through `q`, two hops past `p`.
        TableRef {
            alias: "s".to_string(),
            table: "s".to_string(),
            definition: None,
            pk_columns: vec!["id".to_string()],
            unique_constraints: vec![],
            comment: None,
            synonyms: vec![],
            tags: Vec::new(),
            distinct_ranges: vec![],
        },
    ];
    let dimensions = vec![
        Dimension {
            name: "td".to_string(),
            expr: "t.d".to_string(),
            source_table: Some("t".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        Dimension {
            name: "ucat".to_string(),
            expr: "u.ucat".to_string(),
            source_table: Some("u".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // TECH-DEBT #54: a dimension whose expression names a FACT on its own
        // table, the form Snowflake's validation rules explicitly permit.
        Dimension {
            name: "uwd".to_string(),
            expr: "u.uw1".to_string(),
            source_table: Some("u".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // PBT-6 filter members: never selected as output, named only by a
        // generated `where_clause`. Compound expressions, so a splice that
        // loses its parentheses changes the answer.
        Dimension {
            name: "ftd".to_string(),
            expr: "t.d = 0 OR t.d = 2".to_string(),
            source_table: Some("t".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: true,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        Dimension {
            name: "fucat".to_string(),
            expr: "u.ucat = 0 OR u.ucat = 2".to_string(),
            source_table: Some("u".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: true,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // EXP-27: declared on the PARENT, but its expression names a fact on
        // the CHILD. Resolving it joins `t`, which fans `u`, so alongside the
        // parent-grain metric it has to be taken across the bridge (Phase 7.3)
        // even though nothing about the member's own table says so.
        Dimension {
            name: "fchain".to_string(),
            expr: "tv1 > 0".to_string(),
            source_table: Some("u".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: true,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // Phase 6.3: on the role-played table, so its path comes from the
        // metrics' USING.
        Dimension {
            name: "pcat".to_string(),
            expr: "p.pcat".to_string(),
            source_table: Some("p".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // Phase 6.3b: one relationship past the role-played table.
        Dimension {
            name: "qcat".to_string(),
            expr: "q.qcat".to_string(),
            source_table: Some("q".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // Phase 6.3b: two relationships past the role-played table.
        Dimension {
            name: "scat".to_string(),
            expr: "s.scat".to_string(),
            source_table: Some("s".to_string()),
            output_type: None,
            comment: None,
            synonyms: vec![],
            is_filter: false,
            tags: Vec::new(),
            cortex_search_service: None,
            is_enum: false,
            sample_values: Vec::new(),
        },
        // Phase 8.3: window dimensions on the child and the parent.
        Dimension {
            name: "wtd".to_string(),
            expr: "DENSE_RANK() OVER (ORDER BY t.d)".to_string(),
            source_table: Some("t".to_string()),
            ..Default::default()
        },
        Dimension {
            name: "wucat".to_string(),
            expr: "COUNT(*) OVER (PARTITION BY u.ucat)".to_string(),
            source_table: Some("u".to_string()),
            ..Default::default()
        },
        // Phase 8.3: a window dimension on the child reading the parent.
        Dimension {
            name: "wtu".to_string(),
            expr: "COUNT(*) OVER (PARTITION BY u.ucat)".to_string(),
            source_table: Some("t".to_string()),
            ..Default::default()
        },
    ];
    let using_metric = |name: &str, expr: &str, source: Option<&str>, using: &[&str]| Metric {
        name: name.to_string(),
        expr: expr.to_string(),
        source_table: source.map(str::to_string),
        output_type: None,
        using_relationships: using.iter().map(|r| (*r).to_string()).collect(),
        comment: None,
        synonyms: vec![],
        access: AccessModifier::Public,
        non_additive_by: vec![],
        window_spec: None,
        tags: Vec::new(),
    };
    let base_metric =
        |name: &str, expr: &str, source: Option<&str>| using_metric(name, expr, source, &[]);
    let metrics = vec![
        base_metric("sv", "sum(t.v)", Some("t")),
        base_metric("ct", "count(*)", None),
        base_metric("sw", "sum(u.w)", Some("u")),
        // PAR-6: a child-grain metric reaching a fact on the parent table. The
        // parent is the "one" side, so the join does not fan `t` and the
        // aggregate stays at the child grain.
        base_metric("svf", "sum(t.v - u.uw1)", Some("t")),
        // EXP-24: derived (no source_table), referencing `sv` OWN-QUALIFIED.
        base_metric("dsv", "t.sv * 2", None),
        // Phase 6.3: each names its path to the role-played `p`. `sv_p2` is
        // written over the metric `t.sv` (Snowflake's documented form), and
        // `dp` is derived over both, so its components take different paths.
        using_metric("ct_p1", "count(*)", Some("t"), &["t_p1"]),
        using_metric("sv_p2", "t.sv", Some("t"), &["t_p2"]),
        base_metric("dp", "ct_p1 + sv_p2", None),
        // Phase 8.3: over the window fact `wv`.
        base_metric("swv", "sum(t.wv)", Some("t")),
    ];
    let role = |name: &str, fk: &str| Join {
        from_alias: "t".to_string(),
        table: "p".to_string(),
        fk_columns: vec![fk.to_string()],
        ref_columns: vec!["id".to_string()],
        name: Some(name.to_string()),
        cardinality: Cardinality::ManyToOne,
        asof: None,
        range_end: None,
        generated_name: false,
    };
    let joins = vec![
        Join {
            from_alias: "t".to_string(),
            table: "u".to_string(),
            fk_columns: vec!["fk".to_string()],
            ref_columns: vec!["id".to_string()],
            name: Some("t_u".to_string()),
            cardinality: Cardinality::ManyToOne,
            asof: None,
            range_end: None,
            generated_name: false,
        },
        role("t_p1", "p1"),
        role("t_p2", "p2"),
        Join {
            from_alias: "p".to_string(),
            table: "q".to_string(),
            fk_columns: vec!["qid".to_string()],
            ref_columns: vec!["id".to_string()],
            name: Some("p_q".to_string()),
            cardinality: Cardinality::ManyToOne,
            asof: None,
            range_end: None,
            generated_name: false,
        },
        Join {
            from_alias: "q".to_string(),
            table: "s".to_string(),
            fk_columns: vec!["sid".to_string()],
            ref_columns: vec!["id".to_string()],
            name: Some("q_s".to_string()),
            cardinality: Cardinality::ManyToOne,
            asof: None,
            range_end: None,
            generated_name: false,
        },
    ];
    SemanticViewDefinition {
        variables: Vec::new(),
        tables,
        dimensions,
        metrics,
        joins,
        facts: vec![
            Fact {
                name: "uw1".to_string(),
                expr: "u.w + 1".to_string(),
                source_table: Some("u".to_string()),
                output_type: None,
                comment: None,
                synonyms: vec![],
                is_filter: false,
                access: AccessModifier::Public,
                tags: Vec::new(),
                sample_values: Vec::new(),
            },
            // EXP-27: the CHILD-side fact the parent-declared `fchain` member
            // reaches. Compound, so a splice that loses the parentheses
            // (`t.v + 1 > 0` vs `(t.v + 1) > 0`) would show up as a diff too.
            Fact {
                name: "tv1".to_string(),
                expr: "t.v + 1".to_string(),
                source_table: Some("t".to_string()),
                output_type: None,
                comment: None,
                synonyms: vec![],
                is_filter: false,
                access: AccessModifier::Public,
                tags: Vec::new(),
                sample_values: Vec::new(),
            },
            // Phase 8.3: a window fact, each row's total over its `d`.
            Fact {
                name: "wv".to_string(),
                expr: "SUM(t.v) OVER (PARTITION BY t.d)".to_string(),
                source_table: Some("t".to_string()),
                ..Default::default()
            },
        ],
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
    }
}

/// Create the physical tables and insert the generated rows; then give each
/// table `inline` marks its inline query's source and move it out of the way.
fn make_db(inst: &Instance, inline: &[bool]) -> duckdb::Connection {
    let conn = duckdb::Connection::open_in_memory().expect("in-memory DuckDB");
    conn.execute_batch(
        "CREATE TABLE u (id INTEGER, ucat INTEGER, w INTEGER); \
         CREATE TABLE p (id INTEGER, pcat INTEGER, qid INTEGER); \
         CREATE TABLE q (id INTEGER, qcat INTEGER, sid INTEGER); \
         CREATE TABLE s (id INTEGER, scat INTEGER); \
         CREATE TABLE t (fk INTEGER, d INTEGER, v INTEGER, p1 INTEGER, p2 INTEGER); \
         CREATE TABLE sq_keys AS SELECT * FROM (VALUES (0), (2), (NULL)) v(k);",
    )
    .expect("create tables");

    let cell = |c: &Option<i64>| c.map_or_else(|| "NULL".to_string(), |v| v.to_string());

    if !inst.u_rows.is_empty() {
        let values: Vec<String> = inst
            .u_rows
            .iter()
            .enumerate()
            .map(|(i, (ucat, w))| format!("({i},{},{})", cell(ucat), cell(w)))
            .collect();
        conn.execute_batch(&format!("INSERT INTO u VALUES {};", values.join(",")))
            .expect("insert u rows");
    }
    if !inst.t_rows.is_empty() {
        let values: Vec<String> = inst
            .t_rows
            .iter()
            .zip(&inst.t_roles)
            .map(|((fk, d, v), (p1, p2))| {
                format!(
                    "({},{},{},{},{})",
                    cell(fk),
                    cell(d),
                    cell(v),
                    cell(p1),
                    cell(p2)
                )
            })
            .collect();
        conn.execute_batch(&format!("INSERT INTO t VALUES {};", values.join(",")))
            .expect("insert t rows");
    }
    let values: Vec<String> = inst
        .p_rows
        .iter()
        .enumerate()
        .map(|(i, (pcat, qid))| format!("({i},{},{})", cell(pcat), cell(qid)))
        .collect();
    conn.execute_batch(&format!("INSERT INTO p VALUES {};", values.join(",")))
        .expect("insert p rows");
    let values: Vec<String> = inst
        .q_rows
        .iter()
        .enumerate()
        .map(|(i, (qcat, sid))| format!("({i},{},{})", cell(qcat), cell(sid)))
        .collect();
    conn.execute_batch(&format!("INSERT INTO q VALUES {};", values.join(",")))
        .expect("insert q rows");
    let values: Vec<String> = inst
        .s_rows
        .iter()
        .enumerate()
        .map(|(i, scat)| format!("({i},{})", cell(scat)))
        .collect();
    conn.execute_batch(&format!("INSERT INTO s VALUES {};", values.join(",")))
        .expect("insert s rows");
    // Phase 8.1: the decoys, after the rows, so every row holds `DECOY` in
    // them; an inline table's source copies them.
    for (table, own) in SCHEMA {
        for d in decoys(own) {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {d} INTEGER DEFAULT {DECOY};"
            ))
            .expect("add a decoy column");
        }
    }
    // What the subqueries of [`shared_twin`]'s dimensions read: a column of
    // each shared name, holding 1.
    let columns: Vec<String> = shared_owners()
        .into_iter()
        .map(|(name, _)| format!("1 AS {name}"))
        .collect();
    conn.execute_batch(&format!(
        "CREATE TABLE sub_names AS SELECT {};",
        columns.join(", ")
    ))
    .expect("create sub_names");
    // Phase 6.4: what an inline-query table reads, every row twice, the
    // second copy marked as noise for the query to drop. The table itself is
    // the oracle's alone.
    for (table, _) in TABLES
        .iter()
        .zip(inline)
        .filter(|(_, &is_inline)| is_inline)
    {
        conn.execute_batch(&format!(
            "CREATE TABLE {table}_src AS SELECT *, false AS noise FROM {table}; \
             INSERT INTO {table}_src SELECT *, true FROM {table}; \
             ALTER TABLE {table} RENAME TO {table}_oracle;"
        ))
        .expect("create the inline-query sources");
    }
    conn
}

/// A queried dimension written out independently over `t LEFT JOIN u` (and,
/// for `pcat`, `LEFT JOIN p` through the path the grain takes).
fn child_dim_item(name: &str) -> String {
    match name {
        "td" => "t.d AS td".to_string(),
        "ucat" => "u.ucat AS ucat".to_string(),
        // TECH-DEBT #54: the fact written out independently. A dangling or
        // NULL `fk` leaves `u.w` NULL, so the key is NULL -- which the
        // NULL-safe grouping below has to keep as its own group.
        "uwd" => "u.w + 1 AS uwd".to_string(),
        // TECH-DEBT #76: the expression items, written out independently.
        "etd" => "t.d * 2 + 1 AS etd".to_string(),
        "eucat" => "coalesce(u.ucat, -1) + (u.w + 1) AS eucat".to_string(),
        // Phase 8.2b: the subqueries, written out in place.
        "sqtd" => "t.d IN (SELECT k FROM sq_keys WHERE k IS NOT NULL) AS sqtd".to_string(),
        "squcat" => "u.ucat + (SELECT max(k) FROM sq_keys) AS squcat".to_string(),
        // Phase 8.3: the windows, over the whole tables.
        "wtd" => format!("{WTD_ORACLE} AS wtd"),
        "wucat" => format!("{WUCAT_ORACLE} AS wucat"),
        "wtu" => format!("{WTU_ORACLE} AS wtu"),
        // Facts grouped on in DIMENSIONS, written out independently.
        "uw1" => "u.w + 1 AS uw1".to_string(),
        "tv1" => "t.v + 1 AS tv1".to_string(),
        // Phase 6.3: only in a per-path grain, which joins `p`.
        "pcat" => "p.pcat AS pcat".to_string(),
        // Phase 6.3b: past `p`, through the same path's `p`.
        "qcat" => "q.qcat AS qcat".to_string(),
        "scat" => "s.scat AS scat".to_string(),
        other => unreachable!("unexpected dim {other}"),
    }
}

/// The child-grain (`t`) half of the oracle: the metrics computed over `t`,
/// grouped by the selected dimensions. The FROM is always `t LEFT JOIN u`:
/// because `u.id` is unique, joining `u` never changes `t`'s multiset for
/// `count(*)` / `sum(t.v)`, and grouping by a parent dimension is a plain group
/// key. Metrics-only ⇒ global aggregate (no GROUP BY); anything with dimensions
/// ⇒ GROUP BY the projected dimension ordinals (multiset-equal to the
/// expansion's SELECT DISTINCT for the dims-only case).
fn child_grain_sql(case: &Case) -> String {
    let dim_items: Vec<String> = case
        .sel_dims
        .iter()
        .map(|&i| child_dim_item(DIMS[i]))
        .collect();
    let met_items: Vec<String> = case
        .sel_metrics
        .iter()
        .filter(|&&i| !is_parent_metric(METS[i]))
        .map(|&i| match METS[i] {
            "sv" => "sum(t.v) AS sv".to_string(),
            "ct" => "count(*) AS ct".to_string(),
            // PAR-6: the cross-table fact reference, written out independently
            // — the fact's own expression `u.w + 1`, parenthesized at the
            // reference site, aggregated at the child grain through the same
            // LEFT JOIN. A NULL or dangling `fk` makes `u.w + 1` NULL, which
            // `sum` skips, exactly as it does in the expansion.
            "svf" => "sum(t.v - (u.w + 1)) AS svf".to_string(),
            // EXP-24: the oracle writes the derived metric out independently —
            // the base aggregate, doubled. The expansion must inline `t.sv`
            // to the same thing rather than leaving the reference in the SQL.
            "dsv" => "sum(t.v) * 2 AS dsv".to_string(),
            // TECH-DEBT #76: the expression items' aggregates and arithmetic.
            "esv" => "sum(t.v + 1) - count(t.d) AS esv".to_string(),
            "edsv" => "sum(t.v) + count(*) AS edsv".to_string(),
            "esvf" => "sum(t.v + 1) FILTER (WHERE t.d > 0) AS esvf".to_string(),
            // Phase 6.3: without `pcat` the path to `p` changes nothing (`p.id`
            // is unique, so neither LEFT JOIN fans `t`): plain child-grain
            // aggregates, `sv_p2` being `sv`'s own `sum(t.v)`.
            "ct_p1" => "count(*) AS ct_p1".to_string(),
            "sv_p2" => "sum(t.v) AS sv_p2".to_string(),
            "dp" => "count(*) + sum(t.v) AS dp".to_string(),
            // Phase 8.3: each row's partition total over the whole of `t`.
            "swv" => "sum((SELECT sum(t2.v) FROM t t2 WHERE t2.d IS NOT DISTINCT FROM t.d)) AS swv"
                .to_string(),
            other => unreachable!("unexpected child-grain metric {other}"),
        })
        .collect();
    let select_items = dim_items
        .iter()
        .chain(met_items.iter())
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let from = "FROM t LEFT JOIN u ON t.fk = u.id";
    // PBT-6: the predicate filters the rows feeding this grain's aggregate,
    // BEFORE the grouping. A parent-side member filters through the LEFT JOIN
    // here, exactly as the expansion's own child-grain CTE does.
    let where_sql = case
        .where_pred
        .as_ref()
        .map_or_else(String::new, |p| format!(" WHERE {}", p.to_raw_sql()));
    if case.sel_dims.is_empty() {
        format!("SELECT {select_items} {from}{where_sql}")
    } else {
        let group_by = (1..=case.sel_dims.len())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("SELECT {select_items} {from}{where_sql} GROUP BY {group_by}")
    }
}

/// The parent-grain (`u`) half of the oracle: `sum(u.w)` over the parent table
/// **on its own**, never through the join — that is the whole point of
/// computing a metric at its own grain, and the independent statement of what
/// the root-anchored `FROM t LEFT JOIN u` got wrong (each parent row counted
/// once per child row, childless parents dropped entirely).
///
/// PBT-6: the predicate is applied inside THIS grain too, before its
/// aggregate.
///
/// Phase 7.3: a child dimension or a predicate touching the child reaches `t`
/// across the bridge (see the module docs). Then the parent row is paired with
/// each distinct group its child rows reach, the predicate deciding row by row
/// which child rows count, and each (parent row, group) pair is aggregated
/// once: `SELECT DISTINCT u.id, ...` over `u LEFT JOIN t`, then grouped. A
/// parent with no child row keeps one pair with NULL child columns, which the
/// predicate then judges like any other.
fn parent_grain_sql(case: &Case) -> String {
    let where_sql = case
        .where_pred
        .as_ref()
        .map_or_else(String::new, |p| format!(" WHERE {}", p.to_raw_sql()));
    let metric = |w: &str| {
        parent_metric_names(case)
            .iter()
            .map(|m| match *m {
                "sw" => format!("sum({w}) AS sw"),
                // TECH-DEBT #76: `max(uw1)`, the fact written out.
                "esw" => format!("max({w} + 1) AS esw"),
                other => unreachable!("unexpected parent-grain metric {other}"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if crosses_bridge(case) {
        let dims: Vec<&str> = case.sel_dims.iter().map(|&i| DIMS[i]).collect();
        let pairs = std::iter::once("u.id AS __id".to_string())
            .chain(std::iter::once("u.w AS __w".to_string()))
            .chain(dims.iter().map(|d| child_dim_item(d)))
            .collect::<Vec<_>>()
            .join(", ");
        let inner = format!("SELECT DISTINCT {pairs} FROM u LEFT JOIN t ON t.fk = u.id{where_sql}");
        let metrics = metric("b.__w");
        if dims.is_empty() {
            return format!("SELECT {metrics} FROM ({inner}) b");
        }
        let group_by = (1..=dims.len())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let keys = dims
            .iter()
            .map(|d| format!("b.{d} AS {d}"))
            .collect::<Vec<_>>()
            .join(", ");
        return format!("SELECT {keys}, {metrics} FROM ({inner}) b GROUP BY {group_by}");
    }
    let keys = parent_dim_items(case);
    let metrics = metric("u.w");
    if keys.is_empty() {
        format!("SELECT {metrics} FROM u{where_sql}")
    } else {
        let group_by = (1..=keys.len())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "SELECT {}, {metrics} FROM u{where_sql} GROUP BY {group_by}",
            keys.join(", ")
        )
    }
}

/// The queried dimensions that live on the PARENT, written against `u` alone —
/// the projection the parent-grain aggregate groups by. `uwd` is the #54 case:
/// the fact `uw1` written out independently as `u.w + 1`.
fn parent_dim_items(case: &Case) -> Vec<String> {
    case.sel_dims
        .iter()
        .filter_map(|&i| match DIMS[i] {
            "ucat" => Some("u.ucat AS ucat".to_string()),
            "uwd" => Some("u.w + 1 AS uwd".to_string()),
            "eucat" => Some("coalesce(u.ucat, -1) + (u.w + 1) AS eucat".to_string()),
            "uw1" => Some("u.w + 1 AS uw1".to_string()),
            "squcat" => Some("u.ucat + (SELECT max(k) FROM sq_keys) AS squcat".to_string()),
            "wucat" => Some(format!("{WUCAT_ORACLE} AS wucat")),
            _ => None,
        })
        .collect()
}

/// Phase 7.3: whether the parent-grain half reaches `t` across the bridge, a
/// child dimension or a predicate naming the child.
fn crosses_bridge(case: &Case) -> bool {
    case.sel_dims.iter().any(|&i| is_child_dim(DIMS[i]))
        || case.where_pred.as_ref().is_some_and(Pred::touches_child)
}

/// The selected parent-grain metrics, in request order.
fn parent_metric_names(case: &Case) -> Vec<&'static str> {
    case.sel_metrics
        .iter()
        .map(|&i| METS[i])
        .filter(|m| is_parent_metric(m))
        .collect()
}

/// Independent oracle SQL for a query `expand` should accept.
///
/// Without the parent metric this is the plain child-grain aggregation. With it
/// the two grains are computed separately and combined — `CROSS JOIN` for the
/// dimensionless case (one row each), `FULL OUTER JOIN` on the NULL-safe
/// dimension key otherwise, so a `ucat` present at only one grain survives.
fn oracle_sql(case: &Case) -> String {
    if case.sel_metrics.is_empty() && !crosses_bridge(case) {
        return parent_rows_sql(case);
    }
    let parent_metrics = parent_metric_names(case);
    if parent_metrics.is_empty() {
        return child_grain_sql(case);
    }
    let child_metrics: Vec<&str> = case
        .sel_metrics
        .iter()
        .map(|&i| METS[i])
        .filter(|&m| !is_parent_metric(m))
        .collect();
    let parent = parent_grain_sql(case);
    if child_metrics.is_empty() {
        // Only the parent metric: one grain, nothing to join it to.
        return parent;
    }
    let mut items: Vec<String> = Vec::new();
    if case.sel_dims.is_empty() {
        for m in &child_metrics {
            items.push(format!("a.{m}"));
        }
        items.extend(parent_metrics.iter().map(|m| format!("b.{m}")));
        let child = child_grain_sql(case);
        return format!(
            "SELECT {} FROM ({child}) a CROSS JOIN ({parent}) b",
            items.join(", ")
        );
    }
    // Every queried dimension is a combine key: the parent-side ones, and since
    // Phase 7.3 the child-side ones the parent grain reaches across the bridge.
    // A group present at only one grain must survive, so the keys are
    // COALESCEd and matched NULL-safely.
    let keys: Vec<&str> = case.sel_dims.iter().map(|&i| DIMS[i]).collect();
    for k in &keys {
        items.push(format!("COALESCE(a.{k}, b.{k}) AS {k}"));
    }
    for m in &child_metrics {
        items.push(format!("a.{m}"));
    }
    items.extend(parent_metrics.iter().map(|m| format!("b.{m}")));
    let child = child_grain_sql(case);
    let on = keys
        .iter()
        .map(|k| format!("a.{k} IS NOT DISTINCT FROM b.{k}"))
        .collect::<Vec<_>>()
        .join(" AND ");
    format!(
        "SELECT {} FROM ({child}) a FULL OUTER JOIN ({parent}) b ON {on}",
        items.join(", ")
    )
}

/// Phase 6.3: the oracle for a query grouped by `pcat`, accepted only when
/// every metric names its path to `p` (`ct_p1` through `p1`, `sv_p2` through
/// `p2`, `dp` through both). Each path is its own aggregate over `t LEFT JOIN
/// u LEFT JOIN p ON t.<path> = p.id`, filtered by the predicate first; two
/// paths are combined by a FULL OUTER JOIN on every queried dimension,
/// NULL-safely, so a group one path never reaches survives with NULL for that
/// path's metrics, and `dp` is the sum of its two components (NULL when either
/// is).
fn role_oracle_sql(case: &Case) -> String {
    let dims: Vec<&str> = case.sel_dims.iter().map(|&i| DIMS[i]).collect();
    let mets: Vec<&str> = case.sel_metrics.iter().map(|&i| METS[i]).collect();
    let dim_items = dims
        .iter()
        .map(|d| child_dim_item(d))
        .collect::<Vec<_>>()
        .join(", ");
    let where_sql = case
        .where_pred
        .as_ref()
        .map_or_else(String::new, |p| format!(" WHERE {}", p.to_raw_sql()));
    let group_by = (1..=dims.len())
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let path = |col: &str, agg: &str| {
        format!(
            "SELECT {dim_items}, {agg} AS m FROM t LEFT JOIN u ON t.fk = u.id \
             LEFT JOIN p ON t.{col} = p.id LEFT JOIN q ON p.qid = q.id \
             LEFT JOIN s ON q.sid = s.id{where_sql} \
             GROUP BY {group_by}"
        )
    };
    let p1 = mets.iter().any(|m| matches!(*m, "ct_p1" | "dp"));
    let p2 = mets.iter().any(|m| matches!(*m, "sv_p2" | "dp"));
    let value = |m: &str| match m {
        "ct_p1" => "a.m",
        "sv_p2" => "b.m",
        "dp" => "a.m + b.m",
        other => unreachable!("not a USING metric: {other}"),
    };
    let met_items = mets.iter().map(|m| format!("{} AS {m}", value(m)));
    let (keys, from): (Vec<String>, String) = match (p1, p2) {
        (true, true) => {
            let on = dims
                .iter()
                .map(|d| format!("a.{d} IS NOT DISTINCT FROM b.{d}"))
                .collect::<Vec<_>>()
                .join(" AND ");
            (
                dims.iter()
                    .map(|d| format!("COALESCE(a.{d}, b.{d}) AS {d}"))
                    .collect(),
                format!(
                    "({}) a FULL OUTER JOIN ({}) b ON {on}",
                    path("p1", "count(*)"),
                    path("p2", "sum(t.v)")
                ),
            )
        }
        (true, false) => (
            dims.iter().map(|d| format!("a.{d}")).collect(),
            format!("({}) a", path("p1", "count(*)")),
        ),
        (false, true) => (
            dims.iter().map(|d| format!("b.{d}")).collect(),
            format!("({}) b", path("p2", "sum(t.v)")),
        ),
        (false, false) => unreachable!("a pcat query is oracled only with a USING metric"),
    };
    let items = keys
        .into_iter()
        .chain(met_items)
        .collect::<Vec<_>>()
        .join(", ");
    format!("SELECT {items} FROM {from}")
}

/// A query with no metrics whose members all live on `u`, filter included,
/// lists `u`'s own rows: a query with no metrics reads the table under its
/// members (Snowflake, 2026-11-09 dims-only fixture), so a `u` row no `t` row
/// references is listed, and a `t` row with a NULL or dangling `fk` adds no
/// NULL group. [`child_grain_sql`] reads `t LEFT JOIN u`, which is right
/// only once a member or a metric is on `t`.
fn parent_rows_sql(case: &Case) -> String {
    let where_sql = case
        .where_pred
        .as_ref()
        .map_or_else(String::new, |p| format!(" WHERE {}", p.to_raw_sql()));
    format!(
        "SELECT DISTINCT {} FROM u{where_sql}",
        parent_dim_items(case).join(", ")
    )
}

/// A query of dimensions on `p`, `q` and `s` alone: no metric, no filter.
fn is_role_only(case: &Case) -> bool {
    case.sel_metrics.is_empty()
        && case.where_pred.is_none()
        && !case.sel_dims.is_empty()
        && case.sel_dims.iter().all(|&i| is_role_dim(DIMS[i]))
}

/// The rows of the lowest of `p`, `q` and `s` a role-only query names, joined
/// up to the others: a query with no metrics reads the table under its
/// members (Snowflake, 2026-11-09 second dims-only fixture, R1-R3).
fn role_only_oracle_sql(case: &Case) -> String {
    let dims: Vec<&str> = case.sel_dims.iter().map(|&i| DIMS[i]).collect();
    let from = if dims.contains(&"pcat") {
        "p LEFT JOIN q ON p.qid = q.id LEFT JOIN s ON q.sid = s.id"
    } else if dims.contains(&"qcat") {
        "q LEFT JOIN s ON q.sid = s.id"
    } else {
        "s"
    };
    let items: Vec<String> = dims
        .iter()
        .map(|d| format!("{}.{d} AS {d}", &d[..1]))
        .collect();
    format!("SELECT DISTINCT {} FROM {from}", items.join(", "))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Dimensions on the role-played `p`, or past it on `q` and `s`, queried
    /// alone list the rows of the lowest of them, a `p` row no `t` row
    /// references included. No relationship from `t` is crossed, so no path is
    /// needed.
    #[test]
    fn role_played_tables_alone_list_their_own_rows(
        inst in arb_instance(),
        sel_dims in prop::sample::subsequence(vec![7usize, 8, 9], 1..=3),
        inline in prop::collection::vec(prop::bool::weighted(0.35), TABLES.len()),
        bare in any::<bool>(),
        dimref in any::<bool>(),
    ) {
        // PIN: shared names are varied by `star_join_fence_and_aggregation`, which names each member with its table.
        let case = Case { inst, sel_dims, sel_metrics: vec![], where_pred: None, inline, bare, shared: false, dimref };
        prop_assert!(is_role_only(&case));
        let def = def_for(&case);
        let req = QueryRequest {
            // PIN: every filterable member is on `t` or `u`, below `p`, so a filter would make the query cross one of `t`'s two relationships to `p` (refused as ambiguous, Snowflake's R7); `star_join_fence_and_aggregation` varies the filter.
            where_clause: None,
            dimensions: case.sel_dims.iter().map(|&i| DimensionName::new(DIMS[i])).collect(),
            metrics: vec![],
            // PIN: FACTS is oracled by child_grain_proptest; this property checks which rows a dimensions-only query reads.
            facts: vec![],
        };
        let expanded = expand("star", &def, &req)
            .map_err(|e| TestCaseError::fail(format!("refused: {e}")))?;
        let oracle = oracle_over(role_only_oracle_sql(&case), &case.inline);
        let proj = case.sel_dims.iter().map(|&i| DIMS[i]).collect::<Vec<_>>().join(", ");
        let cmp = format!(
            "SELECT \
               (SELECT count(*) FROM (SELECT {proj} FROM ({expanded}) qa EXCEPT ALL \
                                      SELECT {proj} FROM ({oracle}) qb) e1) \
             + (SELECT count(*) FROM (SELECT {proj} FROM ({oracle}) qc EXCEPT ALL \
                                      SELECT {proj} FROM ({expanded}) qd) e2)"
        );
        let conn = make_db(&case.inst, &case.inline);
        let diff: i64 = conn.query_row(&cmp, [], |r| r.get(0)).unwrap_or_else(|e| {
            panic!("comparison failed: {e}\n--- expanded:\n{expanded}\n--- oracle:\n{oracle}")
        });
        prop_assert_eq!(diff, 0, "--- expanded:\n{}\n--- oracle:\n{}", expanded, oracle);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Dimensions on `u` queried with no metric, unfiltered or filtered on `u`,
    /// list `u`'s own rows ([`parent_rows_sql`]). `arb_case` draws no metric
    /// once in about a thousand cases, so `star_join_fence_and_aggregation`
    /// reaches this shape too rarely to cover it.
    #[test]
    fn parent_dimensions_alone_list_their_own_rows(
        inst in arb_instance(),
        sel_dims in prop::sample::subsequence(vec![1usize, 2, 4, 5, 11], 1..=5),
        where_pred in prop_oneof![
            1 => Just(None),
            2 => arb_pred().prop_filter("a filter on u", |p| !p.touches_child()).prop_map(Some),
        ],
        inline in prop::collection::vec(prop::bool::weighted(0.35), TABLES.len()),
        bare in any::<bool>(),
        dimref in any::<bool>(),
    ) {
        // PIN: shared names are varied by `star_join_fence_and_aggregation`, which names each member with its table.
        let case = Case { inst, sel_dims, sel_metrics: vec![], where_pred, inline, bare, shared: false, dimref };
        let items = RequestItems::parse(
            &case.sel_dims.iter().map(|&i| item_text(DIMS[i])).collect::<Vec<_>>(),
            &[],
            &[],
            &[],
        )
        .expect("the pool's items parse");
        let stored = def_for(&case);
        let lowered = lower_expression_items("star", &stored, items, &Default::default())
            .unwrap_or_else(|e| panic!("the pool's expression items lower: {e:?}"));
        let def = lowered.def.clone().unwrap_or(stored);
        let req = QueryRequest {
            where_clause: case.where_pred.as_ref().map(Pred::to_member_sql),
            dimensions: lowered
                .items
                .dimensions
                .iter()
                .map(|it| DimensionName::new(it.member.clone()))
                .collect(),
            metrics: vec![],
            // PIN: FACTS is oracled by child_grain_proptest; this property checks which rows a dimensions-only query reads.
            facts: vec![],
        };
        let expanded = expand("star", &def, &req)
            .map(|sql| lowered.with_ctes(&sql))
            .map_err(|e| TestCaseError::fail(format!("refused: {e}")))?;
        let renamed = lowered
            .items
            .dimensions
            .iter()
            .map(|it| {
                let member = it.member.trim_matches('"');
                let name = it.alias.as_deref().unwrap_or(member);
                format!("\"{member}\" AS {name}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let expanded = format!("SELECT {renamed} FROM ({expanded}) ex");
        let oracle = oracle_over(parent_rows_sql(&case), &case.inline);
        let proj = case.sel_dims.iter().map(|&i| DIMS[i]).collect::<Vec<_>>().join(", ");
        let cmp = format!(
            "SELECT \
               (SELECT count(*) FROM (SELECT {proj} FROM ({expanded}) qa EXCEPT ALL \
                                      SELECT {proj} FROM ({oracle}) qb) e1) \
             + (SELECT count(*) FROM (SELECT {proj} FROM ({oracle}) qc EXCEPT ALL \
                                      SELECT {proj} FROM ({expanded}) qd) e2)"
        );
        let conn = make_db(&case.inst, &case.inline);
        let diff: i64 = conn.query_row(&cmp, [], |r| r.get(0)).unwrap_or_else(|e| {
            panic!("comparison failed: {e}\n--- expanded:\n{expanded}\n--- oracle:\n{oracle}")
        });
        prop_assert_eq!(diff, 0, "--- expanded:\n{}\n--- oracle:\n{}", expanded, oracle);
    }

    #[test]
    fn star_join_fence_and_aggregation(case in arb_case()) {
        // TECH-DEBT #76: the items go through the same lowering
        // `semantic_view()` gives them, so an expression item is planned as the
        // member it becomes.
        // Shared names: each member is named with its table, as a query over
        // a view whose tables share names must.
        let owners = shared_owners();
        let written = |text: String| -> String {
            if case.shared {
                qualify_shared(&text, &owners, None)
            } else {
                text
            }
        };
        let texts = |sel: &[usize], pool: &[&str]| -> Vec<String> {
            sel.iter().map(|&i| written(item_text(pool[i]))).collect()
        };
        let items = RequestItems::parse(
            &texts(&case.sel_dims, &DIMS),
            &texts(&case.sel_metrics, &METS),
            &[],
            &[],
        )
        .expect("the pool's items parse");
        let where_clause = case.where_pred.as_ref().map(|p| written(p.to_member_sql()));
        let stored = def_for(&case);
        // As `semantic_view()` does: a view whose tables share names is
        // lowered first, and the request with it (`expand::shared_names`).
        let shared = SharedNames::of(&stored);
        prop_assert_eq!(shared.is_some(), case.shared);
        let (stored, items, where_clause) = match &shared {
            Some(shared) => {
                let stored = lower_shared_names(&stored)
                    .unwrap_or_else(|e| panic!("the shared twin lowers: {e}"))
                    .into_owned();
                let items = lower_shared_items(shared, &stored, items)
                    .unwrap_or_else(|e| panic!("every item names its table: {e}"));
                let where_clause = where_clause.map(|w| {
                    shared
                        .lower_query_text(&w)
                        .unwrap_or_else(|e| panic!("the predicate names its tables: {e}"))
                });
                (stored, items, where_clause)
            }
            None => (stored, items, where_clause),
        };
        let lowered = lower_expression_items("star", &stored, items, &Default::default())
            .unwrap_or_else(|e| panic!("the pool's expression items lower: {e:?}"));
        let def = lowered.def.clone().unwrap_or(stored);
        let req = QueryRequest {
            where_clause,
            dimensions: lowered
                .items
                .dimensions
                .iter()
                .map(|it| DimensionName::new(it.member.clone()))
                .collect(),
            metrics: lowered
                .items
                .metrics
                .iter()
                .map(|it| MetricName::new(it.member.clone()))
                .collect(),
            // PIN: FACTS is oracled by child_grain_proptest and metamorphic_proptest; this harness oracles the fan-trap fence and per-grain math. TECH-DEBT #66
            facts: vec![],
        };

        let selects_pcat = case.sel_dims.iter().any(|&i| is_role_dim(DIMS[i]));
        let every_metric_names_p = !case.sel_metrics.is_empty()
            && case.sel_metrics.iter().all(|&i| names_p_path(METS[i]));
        let result = expand("star", &def, &req).map(|sql| lowered.with_ctes(&sql));
        // Dimensions on `p` and above alone are answered from `p`'s rows and
        // need no path: `role_played_tables_alone_list_their_own_rows`.
        if is_role_only(&case) {
            return Ok(());
        }

        if selects_pcat && !every_metric_names_p {
            // Phase 6.3 (Snowflake parity): `p` is reached two ways, so a
            // grouping by `pcat` needs every metric to say which way. A metric
            // without a path (or no metric at all) leaves it ambiguous; a
            // fan-trap error is as right when the query also fans.
            match result {
                Err(e) => {
                    let msg = e.to_string();
                    prop_assert!(
                        !msg.contains("ambiguous name '"),
                        "a member named with its table is not ambiguous: {msg}"
                    );
                    prop_assert!(
                        msg.contains("ambiguous") || msg.contains("fan trap"),
                        "pcat without a path for every metric rejected, but not as \
                         ambiguous: {msg}"
                    );
                }
                Ok(sql) => prop_assert!(
                    false,
                    "pcat with a metric that names no path to p must be refused, got SQL:\n{sql}"
                ),
            }
            return Ok(());
        }

        // Accepted-query branch: must expand and match the independent oracle.
        let expanded = match result {
            Ok(sql) => sql,
            Err(e) => {
                prop_assert!(false, "safe query unexpectedly rejected: {e}");
                unreachable!()
            }
        };
        // The expansion names an expression item's column by its member, and
        // a shared member's by its internal name; name each column as the pool
        // does, as `semantic_view()`'s alias and display name would.
        let columns = output_column_names("star", &def, &req)
            .unwrap_or_else(|e| panic!("an expanded request has columns: {e}"));
        let renamed = lowered
            .items
            .dimensions
            .iter()
            .chain(&lowered.items.metrics)
            .zip(&columns)
            .map(|(it, column)| {
                let shown = shared.as_ref().and_then(|s| s.display(column));
                let name = it.alias.as_deref().or(shown).unwrap_or(column);
                format!("\"{column}\" AS {name}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let expanded = format!("SELECT {renamed} FROM ({expanded}) ex");
        let oracle = oracle_over(
            if selects_pcat {
                role_oracle_sql(&case)
            } else {
                oracle_sql(&case)
            },
            &case.inline,
        );

        // Canonical projection (output columns sorted by name) so a column-order
        // difference between the two formulations is not a false diff.
        let mut proj_cols: Vec<String> = case
            .sel_dims
            .iter()
            .map(|&i| DIMS[i].to_string())
            .chain(case.sel_metrics.iter().map(|&i| METS[i].to_string()))
            .collect();
        proj_cols.sort();
        let proj = proj_cols.join(", ");

        let cmp = format!(
            "SELECT \
               (SELECT count(*) FROM (SELECT {proj} FROM ({expanded}) qa \
                                      EXCEPT ALL \
                                      SELECT {proj} FROM ({oracle}) qb) e1) \
             + (SELECT count(*) FROM (SELECT {proj} FROM ({oracle}) qc \
                                      EXCEPT ALL \
                                      SELECT {proj} FROM ({expanded}) qd) e2) AS diff"
        );

        let conn = make_db(&case.inst, &case.inline);
        let diff: i64 = conn.query_row(&cmp, [], |r| r.get(0)).unwrap_or_else(|e| {
            panic!("differential comparison query failed: {e}\n--- expanded:\n{expanded}\n--- oracle:\n{oracle}")
        });

        prop_assert_eq!(
            diff, 0,
            "star-join expansion disagrees with hand-written LEFT JOIN aggregation \
             (symmetric multiset diff = {})\n--- expanded:\n{}\n--- oracle:\n{}",
            diff, expanded, oracle
        );
    }
}

/// PBT-6 guard: prove the generated cases actually reach the branches the
/// property distinguishes, rather than the suite passing because a branch is
/// never generated. A `prop_assert!` inside an unreachable branch is exactly as
/// green as a correct one, so the branch counts are asserted directly.
///
/// Also pins that the predicate itself varies (CLAUDE.md: the field being
/// present in a struct literal is not coverage — the generator has to vary it).
#[test]
fn generator_reaches_both_where_clause_branches() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    use std::collections::HashSet;

    let mut runner = TestRunner::deterministic();
    let mut with_pred = 0usize;
    let mut without_pred = 0usize;
    let mut with_filter = 0usize;
    let mut with_fact_chain = 0usize;
    // The two shapes the parent grain takes under a predicate: across the
    // bridge when it names the child (Phase 7.3), on `u` alone otherwise.
    let mut parent_metric_child_pred = 0usize;
    let mut parent_metric_parent_only_pred = 0usize;
    // EXP-27 specifically: the fact-chain member alongside the parent metric.
    // It was refused as a fan trap until Phase 7.3; now it reaches `t` across
    // the bridge, and resolving the member to the child's columns is what puts
    // `t` in the deduplicated pairs, so it has to be oracled.
    let mut parent_metric_fact_chain_pred = 0usize;
    let mut accepted_fact_chain_pred = 0usize;
    // PBT-15 (code-review 2026-08-08): the two metrics this harness added for
    // specific past defects. Nothing asserted they are ever SELECTED, let alone
    // that they reach the numeric comparison — the counts below were all about
    // the predicate. `differential_proptest` pins its equivalent
    // (`references_chained_fact`); this file's own doctrine is to assert reach,
    // not assume it.
    //   `svf` — PAR-6: a child-grain metric whose expression reaches a fact on
    //           the parent, with a compound fact expression that catches a
    //           paren-losing splice.
    //   `dsv` — EXP-24: a derived metric referencing its base by the
    //           own-qualified spelling `t.sv`.
    // Both are only worth anything on the ORACLED path, so each is counted
    // twice: selected at all, and selected in a case the property actually
    // compares against the oracle.
    let mut svf_selected = 0usize;
    let mut svf_oracled = 0usize;
    let mut dsv_selected = 0usize;
    let mut dsv_oracled = 0usize;
    let mut svf_and_dsv_oracled = 0usize;
    // `uw1` / `tv1`: facts grouped on in DIMENSIONS, lowered like the
    // expression items.
    const EXPRESSION_ITEMS: [&str; 10] = [
        "etd", "eucat", "esv", "esw", "edsv", "esvf", "uw1", "tv1", "sqtd", "squcat",
    ];
    let mut expression_oracled = [0usize; 10];
    // Phase 8.3: each window member oracled, and oracled under a predicate,
    // which the window must not see; and the window dimension in a predicate.
    const WINDOW_MEMBERS: [&str; 4] = ["wtd", "wucat", "swv", "wtu"];
    let mut window_oracled = [0usize; 4];
    let mut window_pred_oracled = [0usize; 4];
    let mut wtd_in_pred_oracled = 0usize;
    let mut expression_bridged = 0usize;
    // Phase 6.3: `pcat` both refused and oracled, the oracled cases including
    // both paths at once and the metric-over-metric `sv_p2`.
    let mut pcat_refused = 0usize;
    let mut pcat_oracled = 0usize;
    let mut pcat_both_paths_oracled = 0usize;
    // Phase 8.1: bare-column cases compared with the oracle, those grouping
    // by `pcat` along a role, and those carrying the parent metric (its own
    // grain).
    let (mut bare_oracled, mut bare_pcat_oracled, mut bare_parent_oracled) = (0usize, 0, 0);
    // Shared names: oracled overall, with a predicate, with an expression
    // item, and together with bare member expressions.
    let (mut shared_oracled, mut shared_pred_oracled, mut shared_expr_oracled) = (0usize, 0, 0);
    let mut shared_bare_oracled = 0usize;
    // TECH-DEBT #116: own-table dimension reads, qualified and bare.
    let mut dimref_oracled = [0usize; 2];
    let mut dimref_svf_oracled = 0usize;
    let mut pcat_sv_p2_oracled = 0usize;
    let mut using_without_pcat_oracled = 0usize;
    // Phase 6.3b: `qcat`, past the role-played table, refused and oracled, the
    // oracled cases including both paths at once.
    let mut qcat_refused = 0usize;
    let mut qcat_both_paths_oracled = 0usize;
    let mut scat_refused = 0usize;
    let mut scat_both_paths_oracled = 0usize;
    // Phase 6.4: each table read through its inline query in an oracled case
    // that reads the table (a member on it, or for `t` a child dimension).
    let mut inline_read_oracled = [0usize; 5];
    let mut distinct: HashSet<String> = HashSet::new();

    // 600 draws since Phase 8.2b's two subquery dimensions widened the pool,
    // which spreads the same draws over more dimension sets, and 700 since
    // Phase 8.3's window members widened it again.
    for _ in 0..700 {
        let case = arb_case()
            .new_tree(&mut runner)
            .expect("strategy must produce a value")
            .current();
        let selects_parent_metric = case.sel_metrics.iter().any(|&i| is_parent_metric(METS[i]));
        let selects_child_dim = case.sel_dims.iter().any(|&i| is_child_dim(DIMS[i]));

        // The rejection branch of the property, mirrored: everything else
        // falls through to the differential comparison.
        let selects_pcat = case.sel_dims.iter().any(|&i| is_role_dim(DIMS[i]));
        let every_metric_names_p =
            !case.sel_metrics.is_empty() && case.sel_metrics.iter().all(|&i| names_p_path(METS[i]));
        let pcat_refused_here = selects_pcat && !every_metric_names_p && !is_role_only(&case);
        let oracled = !pcat_refused_here;
        let has = |name: &str| case.sel_metrics.iter().any(|&i| METS[i] == name);
        let selects_qcat = case.sel_dims.iter().any(|&i| DIMS[i] == "qcat");
        let selects_scat = case.sel_dims.iter().any(|&i| DIMS[i] == "scat");
        if pcat_refused_here {
            pcat_refused += 1;
            if selects_qcat {
                qcat_refused += 1;
            }
            if selects_scat {
                scat_refused += 1;
            }
        }
        let both_paths = has("dp") || (has("ct_p1") && has("sv_p2"));
        if selects_qcat && oracled && both_paths {
            qcat_both_paths_oracled += 1;
        }
        if selects_scat && oracled && both_paths {
            scat_both_paths_oracled += 1;
        }
        if case.shared && oracled {
            shared_oracled += 1;
            shared_pred_oracled += usize::from(case.where_pred.is_some());
            shared_expr_oracled += usize::from(
                case.sel_dims
                    .iter()
                    .map(|&i| DIMS[i])
                    .chain(case.sel_metrics.iter().map(|&i| METS[i]))
                    .any(|n| EXPRESSION_ITEMS.contains(&n)),
            );
            shared_bare_oracled += usize::from(case.bare);
        }
        if case.dimref && oracled {
            // `svf` reads another table's dimension; any other selection
            // reads its own table's (`dimref_twin`).
            dimref_oracled[usize::from(case.bare)] += 1;
            dimref_svf_oracled += usize::from(has("svf"));
        }
        if case.bare && oracled {
            bare_oracled += 1;
            bare_pcat_oracled += usize::from(selects_pcat);
            bare_parent_oracled += usize::from(selects_parent_metric);
        }
        if selects_pcat && oracled {
            pcat_oracled += 1;
            if has("dp") || (has("ct_p1") && has("sv_p2")) {
                pcat_both_paths_oracled += 1;
            }
            if has("sv_p2") {
                pcat_sv_p2_oracled += 1;
            }
        }
        let reads = [
            selects_child_dim,
            selects_parent_metric,
            selects_pcat,
            selects_qcat,
            selects_scat,
        ];
        for (k, read) in reads.into_iter().enumerate() {
            if oracled && read && case.inline[k] {
                inline_read_oracled[k] += 1;
            }
        }
        if !selects_pcat && oracled && USING_METS.iter().any(|m| has(m)) {
            using_without_pcat_oracled += 1;
        }
        if has("svf") {
            svf_selected += 1;
            if oracled {
                svf_oracled += 1;
            }
        }
        if has("dsv") {
            dsv_selected += 1;
            if oracled {
                dsv_oracled += 1;
            }
        }
        if oracled && has("svf") && has("dsv") {
            svf_and_dsv_oracled += 1;
        }
        // TECH-DEBT #76: each expression item must reach the oracle, and the
        // parent-grain one must also be taken across the bridge.
        for (k, name) in EXPRESSION_ITEMS.iter().enumerate() {
            let picked = case.sel_dims.iter().any(|&i| DIMS[i] == *name) || has(name);
            if picked && oracled {
                expression_oracled[k] += 1;
            }
        }
        if oracled && has("esw") && selects_child_dim {
            expression_bridged += 1;
        }
        for (k, name) in WINDOW_MEMBERS.iter().enumerate() {
            let picked = case.sel_dims.iter().any(|&i| DIMS[i] == *name) || has(name);
            if picked && oracled {
                window_oracled[k] += 1;
                if case.where_pred.is_some() {
                    window_pred_oracled[k] += 1;
                }
            }
        }
        if oracled
            && case
                .where_pred
                .as_ref()
                .is_some_and(|p| p.mentions(WMember::Wtd))
        {
            wtd_in_pred_oracled += 1;
        }
        match &case.where_pred {
            None => without_pred += 1,
            Some(p) => {
                with_pred += 1;
                if p.references_filter() {
                    with_filter += 1;
                }
                if p.references_fact_chain() {
                    with_fact_chain += 1;
                    if oracled && !selects_parent_metric {
                        accepted_fact_chain_pred += 1;
                    }
                }
                distinct.insert(p.to_member_sql());
                // Phase 7.3: the parent metric under a predicate, oracled
                // across the bridge when it names the child. Only cases the
                // property compares count, and a child dimension is left out so
                // the predicate alone takes the parent grain across.
                if oracled && selects_parent_metric && !selects_child_dim {
                    if p.touches_child() {
                        parent_metric_child_pred += 1;
                    } else {
                        parent_metric_parent_only_pred += 1;
                    }
                    if p.references_fact_chain() {
                        parent_metric_fact_chain_pred += 1;
                    }
                }
            }
        }
    }

    for (k, table) in TABLES.iter().enumerate() {
        assert!(
            inline_read_oracled[k] > 0,
            "no oracled case read table '{table}' through its inline query \
             (Phase 6.4); counts: {inline_read_oracled:?}"
        );
    }
    assert!(
        with_pred > 0 && without_pred > 0,
        "where_clause must be both present and absent across cases \
         (present={with_pred}, absent={without_pred})"
    );
    assert!(
        with_filter > 0,
        "generator never referenced a filter member -- the cross-table \
         member-substitution surface is untested"
    );
    assert!(
        parent_metric_child_pred > 0,
        "no oracled case paired the parent metric with a child-side predicate; \
         the where_clause across the bridge has no randomized coverage"
    );
    assert!(
        parent_metric_parent_only_pred > 0,
        "no case reached the parent-metric + parent-only-predicate branch; the \
         per-grain predicate oracle is never compared"
    );
    assert!(
        with_fact_chain > 0,
        "generator never referenced the EXP-27 fact-chain member -- a \
         where_clause member reaching another table THROUGH a fact has no \
         randomized coverage"
    );
    assert!(
        parent_metric_fact_chain_pred > 0,
        "no oracled case paired the fact-chain member with the parent metric; \
         EXP-27's member reaching the child through a fact is never taken \
         across the bridge (present={with_fact_chain})"
    );
    assert!(
        accepted_fact_chain_pred > 0,
        "the fact-chain member was never oracled without the parent metric, so \
         the child-grain half -- that resolving it still produces the right \
         number -- is never compared"
    );
    // PBT-15: the metric-selection half of the same guard.
    assert!(
        svf_selected > 0 && svf_oracled > 0,
        "the PAR-6 cross-table metric `svf` never reached the numeric \
         comparison (selected={svf_selected}, oracled={svf_oracled}); its \
         parent-fact splice has no randomized coverage here"
    );
    assert!(
        dsv_selected > 0 && dsv_oracled > 0,
        "the EXP-24 derived metric `dsv` never reached the numeric comparison \
         (selected={dsv_selected}, oracled={dsv_oracled}); the own-qualified \
         derived-metric reference has no randomized coverage here"
    );
    assert!(
        svf_and_dsv_oracled > 0,
        "`svf` and `dsv` were never oracled in the SAME query, so the \
         cross-table fact splice and the derived-metric substitution are never \
         exercised against each other"
    );
    for (name, n) in EXPRESSION_ITEMS.iter().zip(expression_oracled) {
        assert!(
            n > 0,
            "the expression item `{name}` never reached the numeric comparison; \
             TECH-DEBT #76 has no randomized coverage for it"
        );
    }
    for (k, name) in WINDOW_MEMBERS.iter().enumerate() {
        assert!(
            window_oracled[k] > 0 && window_pred_oracled[k] > 0,
            "the window member `{name}` was oracled {} times, {} of them under a \
             predicate; Phase 8.3 has no randomized coverage for it",
            window_oracled[k],
            window_pred_oracled[k]
        );
    }
    assert!(
        wtd_in_pred_oracled > 0,
        "the window dimension `wtd` never reached the oracle inside a predicate"
    );
    assert!(
        expression_bridged > 0,
        "the parent-grain expression metric `esw` was never oracled with a child \
         dimension, so an expression item is never taken across the bridge"
    );
    assert!(
        bare_oracled >= 100 && bare_pcat_oracled >= 10 && bare_parent_oracled >= 30,
        "bare-column cases oracled {bare_oracled}, by pcat {bare_pcat_oracled}, with the \
         parent metric {bare_parent_oracled}"
    );
    assert!(
        shared_oracled >= 100
            && shared_pred_oracled >= 30
            && shared_expr_oracled >= 30
            && shared_bare_oracled >= 30,
        "shared-name cases oracled {shared_oracled}, with a predicate \
         {shared_pred_oracled}, with an expression item {shared_expr_oracled}, with \
         bare member expressions {shared_bare_oracled}"
    );
    assert!(
        dimref_oracled.iter().all(|&n| n >= 50) && dimref_svf_oracled >= 20,
        "dimension-reference cases oracled {dimref_oracled:?} (qualified, bare), \
         with `svf` reading another table's dimension {dimref_svf_oracled}"
    );
    assert!(
        pcat_refused > 0 && pcat_oracled > 0,
        "the role-played `pcat` must be both refused and oracled \
         (refused={pcat_refused}, oracled={pcat_oracled})"
    );
    assert!(
        pcat_both_paths_oracled > 0 && pcat_sv_p2_oracled > 0,
        "no oracled pcat query took both paths ({pcat_both_paths_oracled}) or the \
         metric-over-metric `sv_p2` ({pcat_sv_p2_oracled}); the per-path outer \
         merge has no randomized coverage"
    );
    assert!(
        qcat_refused > 0 && qcat_both_paths_oracled > 0,
        "`qcat`, one relationship past the role-played table, must be both refused \
         and oracled through both paths (refused={qcat_refused}, \
         both paths={qcat_both_paths_oracled})"
    );
    assert!(
        scat_refused > 0 && scat_both_paths_oracled > 0,
        "`scat`, two relationships past the role-played table, must be both refused \
         and oracled through both paths (refused={scat_refused}, \
         both paths={scat_both_paths_oracled})"
    );
    assert!(
        using_without_pcat_oracled > 0,
        "the USING metrics never reached the oracle without pcat, so that their \
         path changes nothing there is never checked"
    );
    assert!(
        distinct.len() > 50,
        "generator produced only {} distinct predicates; search space collapsed",
        distinct.len()
    );
}
