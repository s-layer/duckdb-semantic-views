.. meta::
   :description: Feature-by-feature comparison with Snowflake semantic views SQL DDL, covering syntax alignment, key differences, and unsupported features

.. _explanation-snowflake:

======================
Snowflake Comparison
======================

DuckDB Semantic Views is modeled on Snowflake's ``CREATE SEMANTIC VIEW`` SQL DDL interface. If you have used Snowflake semantic views, much of the syntax and concept model will be familiar. This page maps the key concepts and calls out the differences.

.. note::

   Snowflake has two interfaces for semantic views: the SQL DDL (``CREATE SEMANTIC VIEW``)
   and a YAML spec, read by the ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML`` procedure and written by
   ``SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW``, which grew out of Cortex Analyst's semantic models.
   All comparisons on this page target the SQL DDL interface. The YAML spec has a few concepts the
   DDL writes another way, such as ``time_dimensions``; Cortex Analyst's ``custom_instructions``
   and ``sample_values`` have DDL forms too (``AI_SQL_GENERATION`` and
   ``SAMPLE_VALUES`` on a member), and this extension accepts them. See :ref:`explanation-sf-yaml`.


.. _explanation-sf-concepts:

Concept Mapping
===============

.. list-table::
   :header-rows: 1
   :widths: 30 35 35

   * - Concept
     - Snowflake SQL DDL
     - DuckDB Semantic Views
   * - Define a semantic view
     - ``CREATE SEMANTIC VIEW``
     - ``CREATE SEMANTIC VIEW``
   * - Expression checking
     - Each expression is compiled at ``CREATE``
     - Each dimension, fact and metric is bound at ``CREATE``, and one that does not bind refuses the statement (see :ref:`ref-err-member-bind`)
   * - Table declarations
     - ``TABLES`` clause with aliases
     - ``TABLES`` clause with aliases and optional ``PRIMARY KEY``
   * - Logical tables defined by a query
     - ``<alias> AS ( <query> )`` in ``TABLES``
     - The same form (see :ref:`howto-query-tables`)
   * - Relationships
     - ``RELATIONSHIPS`` clause with FK REFERENCES; the ``<name> AS`` is optional
     - The same clause, with the name optional too. An unnamed relationship's generated ``SYS_RELATIONSHIP_<id>`` name is the same each time the view is created, where Snowflake draws a random one
   * - Point-in-time and period joins
     - ``ASOF`` on a referenced column; ``REFERENCES t (BETWEEN start AND end EXCLUSIVE)`` with a ``DISTINCT RANGE`` constraint
     - The same forms (see :ref:`howto-asof-range`)
   * - Many-to-many relationships
     - A bridge table that references both sides, or a relationship to columns that are not a key
     - The same, each row counted once per group (see :ref:`howto-many-to-many` and :ref:`direct many-to-many relationships <ref-create-direct-many-to-many>`)
   * - Dimensions
     - ``DIMENSIONS`` clause
     - ``DIMENSIONS`` clause
   * - A dimension, fact or metric written over another table's dimension
     - ``customer.d_region AS region.d_region_name``, in the DDL only
     - The same form, in the DDL and in YAML (see :ref:`dimension references <ref-create-dimension-references>`)
   * - A member expression naming a dimension of its own table
     - Reads the dimension, not the column of that name
     - The same (see :ref:`own-table dimensions <ref-create-own-dimensions>`)
   * - Metrics (measures)
     - ``METRICS`` clause
     - ``METRICS`` clause
   * - View variables
     - ``VARIABLES`` clause, set per query with ``VARIABLES name = value`` in ``SEMANTIC_VIEW(...)``
     - The same ``VARIABLES`` clause and query clause, plus ``variables := {...}`` in ``semantic_view()`` (see :ref:`ref-create-variables`)
   * - Reusable row-level expressions
     - ``FACTS`` clause
     - ``FACTS`` clause (queryable with ``FACTS`` in ``SEMANTIC_VIEW(...)``)
   * - Metric composition
     - Derived metrics (metric referencing other metrics)
     - Derived metrics (same pattern)
   * - Semi-additive metrics
     - ``SEMI ADDITIVE`` / ``NON ADDITIVE BY``
     - ``NON ADDITIVE BY`` (see :ref:`howto-semi-additive`)
   * - Window function metrics
     - ``OVER`` clause with ``PARTITION BY EXCLUDING``
     - ``OVER`` clause with ``PARTITION BY EXCLUDING`` (see :ref:`howto-window-metrics`)
   * - Metadata annotations
     - ``COMMENT``, ``WITH SYNONYMS``, ``WITH TAG``
     - ``COMMENT``, ``WITH SYNONYMS``, ``WITH TAG`` (see :ref:`howto-metadata-annotations`)
   * - Access modifiers
     - ``PRIVATE`` / ``PUBLIC`` on metrics and facts; `"You cannot mark a dimension as private. Dimensions are always public." <https://docs.snowflake.com/en/sql-reference/sql/create-semantic-view>`_
     - Same rule: ``PRIVATE`` / ``PUBLIC`` on metrics and facts, ``PRIVATE`` rejected on dimensions. ``PUBLIC`` is accepted on a dimension as an explicit no-op, since it asserts what is already true
   * - Materializations / pre-aggregation
     - `Materializations <https://docs.snowflake.com/en/user-guide/views-semantic/materializations>`_ (preview), added with ``ALTER SEMANTIC VIEW ... ADD MATERIALIZATION``. Snowflake builds and refreshes them and rewrites covered queries onto them, rolling additive metrics up
     - ``MATERIALIZATIONS`` clause in ``CREATE`` routing an exact dimension and metric match to a table you build and refresh (see :ref:`howto-materializations`)
   * - Query interface
     - ``SEMANTIC_VIEW(...)`` construct, and direct SQL with semantic resolution
     - The same :ref:`SEMANTIC_VIEW(...) <ref-sv-construct>` construct, :ref:`standard SQL <howto-standard-sql>` with ``AGG``, and the :ref:`semantic_view() <ref-semantic-view-function>` table function
   * - Wildcard selection
     - ``alias.*`` in query parameters
     - ``alias.*`` in ``DIMENSIONS``, ``METRICS``, ``FACTS`` (see :ref:`howto-wildcard-selection`)
   * - View inspection
     - ``DESCRIBE`` / ``DESC SEMANTIC VIEW``
     - :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` (``DESC`` abbreviation also accepted)
   * - List views
     - ``SHOW SEMANTIC VIEWS``, with ``LIMIT <rows> FROM '<name>'`` to page through the list
     - :ref:`SHOW SEMANTIC VIEWS <ref-show-semantic-views>`, ``LIMIT ... FROM`` included
   * - Terse view listing
     - ``SHOW TERSE SEMANTIC VIEWS``
     - :ref:`SHOW TERSE SEMANTIC VIEWS <ref-show-semantic-views>`
   * - Column listing
     - ``SHOW COLUMNS IN SEMANTIC VIEW``
     - :ref:`SHOW COLUMNS IN SEMANTIC VIEW <ref-show-columns>`
   * - Filter by scope
     - ``IN SCHEMA`` / ``IN DATABASE``
     - ``IN SCHEMA`` / ``IN DATABASE`` on SHOW commands
   * - Retrieve DDL text
     - ``GET_DDL('SEMANTIC_VIEW', ...)`` or ``GET_DDL('SEMANTIC VIEW', ...)``
     - :ref:`GET_DDL <ref-get-ddl>`, with either spelling of the object type
   * - Create or alter in place
     - ``CREATE OR ALTER SEMANTIC VIEW``
     - :ref:`CREATE OR ALTER SEMANTIC VIEW <ref-create-or-alter>`, keeping the creation time, tags and still-valid materializations
   * - Check YAML without creating
     - ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML`` with ``verify_only`` set to ``TRUE``
     - :ref:`verify_semantic_view_yaml() <ref-create-verify-yaml>`
   * - Export as Ossie
     - ``SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW``, Ossie 0.1.1 only
     - :ref:`READ_OSSIE_YAML_FROM_SEMANTIC_VIEW <ref-read-ossie-yaml>`: 0.1.1 by default, the 0.3.0 draft on request. Snowflake writes its own features in a ``SNOWFLAKE`` extension and drops ASOF columns, range relationships, ``NON ADDITIVE BY`` and ``USING``; this export writes table metrics and synonyms as plain Ossie and keeps everything else in a ``COMMON`` extension entry
   * - Import Ossie
     - ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML``, Ossie 0.1.1 only
     - :ref:`CREATE SEMANTIC VIEW ... FROM OSSIE YAML <ref-create-from-ossie-yaml>`: 0.1.1 and the 0.3.0 draft. Reads this extension's export back as the view it came from, and the ``SNOWFLAKE`` extension entries of Snowflake's export (table metrics, synonyms, tags), which Snowflake's own import ignores
   * - Alter a view
     - ``ALTER SEMANTIC VIEW``
     - :ref:`ALTER SEMANTIC VIEW <ref-alter-semantic-view>` (RENAME TO, SET and UNSET of COMMENT and MAX_STALENESS, SET TAG, UNSET TAG)
   * - Drop a view
     - ``DROP SEMANTIC VIEW``
     - :ref:`DROP SEMANTIC VIEW <ref-drop-semantic-view>`


.. _explanation-sf-syntax:

Syntax Alignment
================

The DDL syntax is intentionally close to Snowflake's. The clause order (``TABLES``, ``RELATIONSHIPS``, ``VARIABLES``, ``FACTS``, ``DIMENSIONS``, ``METRICS``) matches Snowflake, and the entry syntax within each clause follows the same pattern.

.. note::

   **Syntax conveniences for porting.**

   .. versionadded:: 0.11.0

   Several Snowflake spellings are accepted to reduce friction when porting DDL: the
   table alias in ``TABLES`` is optional (``TABLES (orders PRIMARY KEY (id))``, matching
   Snowflake's ``[alias AS] table``); a view-level ``COMMENT = '...'`` may appear in the
   trailing position after the last clause; ``PUBLIC`` is accepted on dimensions;
   ``WITH SYNONYMS (...)`` is accepted without the ``=``; and ``DESC SEMANTIC VIEW`` is
   accepted as an abbreviation of ``DESCRIBE SEMANTIC VIEW``. See
   :ref:`ref-create-semantic-view`.

   .. versionadded:: 0.18.0

   Snowflake DDL now pastes as written: ``AS`` before ``TABLES`` is optional;
   ``LABELS = (FILTER)`` may sit between a member's name and its ``AS``
   (``o.is_large LABELS = (FILTER) AS o.amount > 100``), where Snowflake puts it;
   and ``GET_DDL`` takes ``'SEMANTIC VIEW'`` as well as ``'SEMANTIC_VIEW'``.

.. tab-set::
   :sync-group: platform

   .. tab-item:: Snowflake
      :sync: snowflake

      .. code-block:: sql

         -- Snowflake writes no AS keyword before the body clauses.
         CREATE SEMANTIC VIEW analytics
         TABLES (
             o AS orders,
             c AS customers PRIMARY KEY (id)
         )
         RELATIONSHIPS (
             order_customer AS o(customer_id) REFERENCES c
         )
         DIMENSIONS (
             c.customer_name AS c.name,
             o.region AS o.region
         )
         METRICS (
             o.revenue AS SUM(o.amount)
         );

   .. tab-item:: DuckDB Semantic Views
      :sync: duckdb

      .. code-block:: sql

         -- AS is optional: the Snowflake form above also works.
         CREATE SEMANTIC VIEW analytics AS
         TABLES (
             o AS orders    PRIMARY KEY (id),
             c AS customers PRIMARY KEY (id)
         )
         RELATIONSHIPS (
             order_customer AS o(customer_id) REFERENCES c
         )
         DIMENSIONS (
             c.customer_name AS c.name,
             o.region AS o.region
         )
         METRICS (
             o.revenue AS SUM(o.amount)
         );


.. _explanation-sf-differences:

Key Differences
===============

Primary Key Declarations
------------------------

.. note::

   ``PRIMARY KEY`` declarations in the ``TABLES`` clause are optional at the syntax
   level, but any table used as the target of a ``RELATIONSHIPS`` entry must declare
   a ``PRIMARY KEY`` or ``UNIQUE`` key in its own ``TABLES`` entry. An explicit column
   list on the referencing side (``REFERENCES c(id)``) does not replace that
   declaration: it has to name columns the target already declares as its
   ``PRIMARY KEY`` or as one of its ``UNIQUE`` keys.

Both systems take the key from the semantic view definition rather than from the
physical table. Snowflake's ``CREATE SEMANTIC VIEW`` reference describes a
referenced column as `"a column identified with the PRIMARY KEY or UNIQUE
constraint in the logical table definition"
<https://docs.snowflake.com/en/sql-reference/sql/create-semantic-view>`_, and
DuckDB Semantic Views applies the same rule. In both, a ``PRIMARY KEY`` in a
semantic view is a **logical assertion you make** about the data, not a physical
constraint imported from the catalog.

.. versionchanged:: 0.10.0

   Automatic PK inference from DuckDB's ``duckdb_constraints()`` catalog was **removed**
   (breaking). Earlier releases imported a native table's physical ``PRIMARY KEY`` at
   ``CREATE`` time when the ``TABLES`` entry declared none; this fallback is gone. You
   must now declare the key explicitly, whether the table is a native DuckDB table or an
   external source. Migration: add a ``PRIMARY KEY (...)`` (or ``UNIQUE (...)``) clause to
   any ``TABLES`` entry that previously relied on the auto-fallback.

.. tip::

   This uniform rule is convenient for data engineers using DuckDB with Iceberg,
   Parquet, CSV, or Postgres sources: those catalogs never surfaced PK/FK metadata
   through ``duckdb_constraints()`` anyway, so declaring keys in the ``TABLES`` clause was
   always required for them. Now native DuckDB tables follow the same explicit-declaration
   rule, so there is one consistent model regardless of data source.

.. code-block:: sql

   -- Every table used as a join target declares its key explicitly,
   -- regardless of whether it is a native DuckDB table or an external source.
   CREATE SEMANTIC VIEW analytics AS
   TABLES (
       o AS orders    PRIMARY KEY (id),
       c AS customers PRIMARY KEY (id)
   )
   RELATIONSHIPS (
       order_customer AS o(customer_id) REFERENCES c
   )
   DIMENSIONS (c.name AS c.name)
   METRICS (o.revenue AS SUM(o.amount));

If a relationship's target table declares neither key and the ``REFERENCES`` side
lists no columns, the extension rejects the definition at ``CREATE`` time. With
``c AS customers`` declared without a key and ``REFERENCES c`` in the example
above, the error is:

.. code-block:: text

   Parser Error: Table 'c' has no PRIMARY KEY declared but is referenced by FK in 'o'.
   Add PRIMARY KEY (cols) or UNIQUE (cols) to the TABLES clause for c. (v0.10.0:
   physical-catalog PK auto-inference removed -- see CHANGELOG.)

This prevents the extension from synthesizing an incorrect JOIN ON clause. A
``REFERENCES`` list naming columns that are no key of the target, which then needs
no key at all, makes the relationship many-to-many, as in Snowflake (see
:ref:`direct many-to-many relationships <ref-create-direct-many-to-many>`).


Query Interface
---------------

Both systems query a semantic view in three ways: by name with standard SQL, passing each metric to ``AGG``; with the ``SEMANTIC_VIEW(...)`` construct; and, in DuckDB only, with the :ref:`semantic_view() <ref-semantic-view-function>` table function the construct turns into.

.. code-block:: sql

   -- Both: standard SQL over the view by name, with AGG around each metric
   SELECT region, AGG(revenue)
   FROM analytics
   GROUP BY region;

   -- Both: the SEMANTIC_VIEW construct. The view name and the dimension /
   -- metric references are bare identifiers (not string literals), and there
   -- is no comma between the view name and the DIMENSIONS / METRICS keywords.
   SELECT * FROM SEMANTIC_VIEW(
       analytics
       DIMENSIONS orders.region
       METRICS orders.revenue
   );

   -- DuckDB: the same query as a table function with named lists
   SELECT * FROM semantic_view('analytics',
       dimensions := ['orders.region'],
       metrics := ['orders.revenue']
   );

The standard-SQL form follows Snowflake's rules: ``GROUP BY`` expressions are the dimensions, a metric is passed to ``AGG`` (``MIN``, ``MAX`` and ``ANY_VALUE`` of a metric mean the same), other aggregates are ad-hoc metrics, ``WHERE`` refers to dimensions and facts, ``HAVING`` to aggregated metrics, and the block that reads the view has no joins, window functions, ``QUALIFY``, ``PIVOT`` or qualified correlated references. See :ref:`howto-standard-sql`. Two differences come from DuckDB rather than from semantic views: a name that is also a table, a view or a CTE in scope reads that, not the semantic view; and ``SELECT *`` is refused, where the construct's ``SELECT * FROM SEMANTIC_VIEW(...)`` is not.


Cardinality Inference
---------------------

Both systems infer cardinality from constraints. In DuckDB Semantic Views, cardinality is inferred from ``PRIMARY KEY`` and ``UNIQUE`` declarations in the ``TABLES`` clause:

- If the FK columns on the "from" side match a PK or UNIQUE constraint, the relationship is one-to-one.
- Otherwise, the relationship is many-to-one (the default).

The extension uses inferred cardinality for :ref:`fan trap detection <howto-fan-traps>`.


.. _explanation-sf-expression-scope:

What an Expression May Reference
--------------------------------

Both systems scope a member expression to its **own** logical table. Snowflake's
validation rules state that `expressions can refer to base table columns or
other expressions on the same logical table
<https://docs.snowflake.com/en/user-guide/views-semantic/validation-rules>`_,
and that they "cannot refer to base table columns from other tables". To reach
another table you declare a relationship, define a fact on the source table, and
refer to *that fact* from the connected table. The rule here is the same.

A **named fact on another table** -- Snowflake's supported cross-table form --
is at parity: the fact's expression is inlined at its reference site and its
table is joined, so ``o.net_total AS SUM(o.amount - c.cust_discount)`` computes
over the joined relation. One safety rule is added on top of Snowflake's, for a
hazard its single-grain model does not face here: if the fact's table *fans* the
referencing member's -- a fact on a child table, reached across a one-to-many
edge -- joining it would multiply the member's rows, so the query is rejected
with a fan trap error rather than answered with an inflated aggregate. See
:ref:`howto-facts-cross-table`.

A **raw column of another table** (``o.margin AS o.amount - c.discount``) is
rejected at ``CREATE`` in both systems, with an error naming the rule and
pointing at the fact-based alternative. A qualifier that names no declared table
at all is left to DuckDB, which is the right place for a struct path, a bound
parameter, or a typo to be resolved.

.. versionchanged:: 0.12.0
   Before, the definition was accepted and the reference surfaced at query time
   as a DuckDB unknown-alias error -- the same rule, enforced later.

An **unqualified column** is the member's own table's column in both systems:
``ap.airport_count AS COUNT(code)`` counts the airports' ``code`` even in a query
that also joins another table with a ``code`` column. ``CREATE`` records each
table's columns so the expansion can tell, and refuses an unqualified column
that only another table has, as Snowflake does. Here an unqualified name that
is a variable, a fact (unless the fact is on another table and the member's
own table has a column of that name) or, in a metric outside an aggregate
call, another metric on the same table means that member; a member's own name in its own
expression (``li.qty AS qty``) is its column.

.. versionchanged:: 0.19.0
   Before, an unqualified column was resolved against every table the query
   joined, so a name two of them shared raised DuckDB's ``Ambiguous reference
   to column name``. A view created earlier keeps that behaviour until it is
   created again.

Derived metrics are unaffected: a metric that references metrics on other tables
(``m AS t1.metric_1 + t2.metric_2``) is supported in both systems, and is
computed per grain -- see :ref:`explanation-sf-metric-grain` below.


.. _explanation-sf-data-types:

Reported Data Types
-------------------

Snowflake populates the ``data_type`` column of
:ref:`SHOW SEMANTIC DIMENSIONS <ref-show-semantic-dimensions>` /
:ref:`METRICS <ref-show-semantic-metrics>` / :ref:`FACTS <ref-show-semantic-facts>`
(and the ``DATA_TYPE`` rows of :ref:`DESCRIBE <ref-describe-semantic-view>`) with the
member's actual data type.

.. versionchanged:: 0.14.0

   ``data_type`` is populated again. It had been empty for every view created
   since v0.10.0; views created in that window report their types too, with no
   need to re-create them.

The same holds here. The type is not stored at ``CREATE``; it is worked out
when the ``SHOW`` / ``DESCRIBE`` command runs, by preparing the query
:ref:`semantic_view() <ref-semantic-view-function>` would run for the member and
reading its column type. So ``data_type`` follows the current source columns, and it
is always the type a query returns for that member:

- **DuckDB type names.** Types are spelled the way DuckDB spells them
  (``VARCHAR``, ``BIGINT``, ``DECIMAL(38,2)``, ``VARCHAR[]``), not as Snowflake would
  (``TEXT``, ``NUMBER(38,0)``).
- **DuckDB's own types.** ``SUM`` over an integer column is a ``HUGEINT``, and
  ``ENUM`` / ``STRUCT`` / ``MAP`` columns keep their types, both in what
  ``semantic_view()`` returns and in ``data_type``.
- **When a member cannot be typed** -- its source table or column was dropped or
  renamed after ``CREATE`` -- ``data_type`` is empty for that member, and the command
  still succeeds for the rest. Querying the member reports the underlying error.
  The same goes for a metric that cannot be queried on its own because it would
  aggregate across a fan-out (see :ref:`howto-fan-traps`): its ``data_type`` is
  empty, and querying it reports the fan trap.
- **Over a temporary table, or a table changed in your open transaction,** members
  are typed as ``semantic_view()`` reads them there: the command runs in your
  session and transaction.
- **PRIVATE members** are typed too, though they cannot be queried directly.
- **Members that read a variable** are typed with the variable taken as its default, or as a ``NULL`` of its type when it has no default, so no value is needed. ``SUM(amount * multiplier)`` with a ``DOUBLE`` multiplier is ``DOUBLE``. See :ref:`ref-create-variables`.
- **Role-played members** -- on a table that several relationships point at -- are
  typed too, although querying one needs a metric whose ``USING`` names the role. The
  type is the same whichever role is used.

The cross-view forms (``SHOW SEMANTIC METRICS`` without ``IN``, or with
``IN SCHEMA``) type the members of every view, so they take longer as the catalog
grows: roughly a millisecond or two per view.


.. _explanation-sf-metric-grain:

Metric Grain
------------

.. versionchanged:: 0.12.0

Like Snowflake, each metric is computed **at the grain of its own logical
table**. When a query's metrics sit at different grains -- a metric on a parent
table alongside one on the base table, two metrics on different child tables, or
a single derived metric fusing two grains -- each is aggregated separately over
its own table and the results are joined on the queried dimensions. A metric on
a parent table is therefore not multiplied by the number of child rows, and a
parent row with no children is not dropped.

Before v0.12.0 the generated SQL was always anchored ``FROM <base table>``, so
these queries were rejected with a fan trap error rather than silently inflated.

.. versionchanged:: 0.14.0

   This now holds for a query with a single grain too. A metric on a child of
   the base table, queried on its own, is aggregated from the child table and
   joined out to the dimensions, as in Snowflake -- it used to be computed over
   ``FROM <base table> LEFT JOIN <child>``. So a child row whose foreign key is
   NULL is counted under a ``NULL`` dimension value, a parent with no children
   has no row (or a ``NULL`` child metric when a parent-table metric brings its
   row in), and a metric's value never depends on what else is queried. See
   :ref:`explanation-grain-orphans`. Only a query whose metrics all live on the
   base table is still a single base-anchored ``SELECT``; there the base table
   is every metric's own table, so the two coincide.

Four boundaries apply:

- A **dimension below a metric's grain** (``SUM(customers.balance)`` grouped by
  an order-grain dimension) is answered in both systems by counting each row of
  the metric's table once in every group it reaches, along any one-to-many path:
  straight down, to a sibling after a hop up, or through several fan-outs.
  Snowflake's documentation states that `the logical table for the dimension
  must be related to the logical table for the metric
  <https://docs.snowflake.com/en/user-guide/views-semantic/querying>`_ and must
  have "an equal or lower level of granularity than the logical table for the
  metric", but probed directly it answers these queries this way; it refuses
  them only when the metric's table has no primary key, and so does the
  extension (``fan trap detected``). Until v0.19.0 the extension refused them
  all. An active semi-additive metric whose ``NON ADDITIVE BY`` dimension is not
  queried, and a fan-out across an ``ASOF`` or range relationship, are still
  refused in both. A window metric is answered, over its inner metric's
  once-per-group numbers.
  :ref:`SHOW SEMANTIC DIMENSIONS ... FOR METRIC <ref-show-dims-for-metric>`
  lists the dimensions a metric can be grouped by, those below its grain
  included, in both.
  See :ref:`explanation-grain-below`.
- A **window metric** is computed over the result of the query without it, with
  its inner metric added, so the inner metric is aggregated at its own grain and
  is neither inflated nor thinned by a join. Window metrics whose inner metrics
  sit at *different* grains can be queried together, and beside aggregate
  metrics, since 0.19.0; they used to be refused (see
  :ref:`howto-window-relationships`).
- An **active semi-additive metric** snapshots at its own grain, whether it is
  the query's only grain or one of several: the ``RANK()`` runs over the metric's
  own table rather than a base-anchored join, so the winning snapshot row is not
  added once per base-table row. A ``NON ADDITIVE BY`` dimension declared on
  another logical table is joined in so its ordering still binds. This matches
  Snowflake: probed directly, it returns each metric at its own grain, with
  the snapshot selection happening inside the semi-additive metric's own-grain
  aggregation rather than over the joined row set. Snowflake also accepts a
  ``NON ADDITIVE BY`` dimension declared on *another* logical table, provided the
  reference is qualified (``NON ADDITIVE BY (s.report_date)``); the bare form
  resolves only within the metric's own table. Both forms are accepted here too.
- Multi-grain queries **reaching a role-played table** are computed when
  every metric's ``USING`` names a role: each grain CTE joins its metrics'
  relationship under its scoped alias and groups by the dimension bound to it,
  as the single-grain path already did. A metric without ``USING`` makes the
  query ambiguous, as in Snowflake, since a grain CTE would otherwise choose
  among the relationship instances by declaration order. A
  :ref:`WHERE <ref-sv-pre-agg-filtering>` member on a role-played table, or on
  a table reached through one, is read along each grain's own role too.
  A definition that merely *declares* role-playing does not lose per-grain
  emission: the test is what the query reaches, so unrelated grains in the same
  view are computed normally. An active semi-additive metric with ``USING`` is
  grouped along its role too, and its snapshot follows that role. The one pairing
  that still declines is metrics naming *different* roles beside an active
  semi-additive metric, since such a query is not split into one aggregate per
  role (see :ref:`explanation-grain-refused`).


USING RELATIONSHIPS
-------------------

Both systems support ``USING`` on metrics to select which relationship path a metric traverses. The syntax is identical:

.. code-block:: sql

   METRICS (
       f.departures USING (dep_airport) AS COUNT(*)
   )

.. versionadded:: 0.18.0

   Snowflake's multi-path behavior: metrics with different ``USING`` paths to
   one table can be queried together with a dimension on it. Each metric is
   grouped through its own path and the results are merged on the queried
   dimensions, so a group one path never reaches shows ``NULL`` for that
   path's metrics. A derived metric over such metrics is computed from the
   merged components. Snowflake's documented form,
   ``f.departures USING (dep_airport) AS f.flight_count`` over a plain
   ``f.flight_count AS COUNT(*)``, works too: a metric can name other metrics
   on its own table.

Both systems refuse a dimension on a role-played table when a metric in the
query names no path to it. Both also accept a dimension *beyond* the
role-played table (``regions`` reached from ``airports``), taking the path
from the metric's ``USING`` and following the single relationship onward.
Both follow the role back down, too: a dimension on a table that
*references* the role-played one (``airport_details``, one row per airport)
is read for the airport the metric's ``USING`` names, so ``arrivals`` by
terminal gives the arriving airport's terminal and ``departures`` the
departing one's. A ``WHERE`` on the airports or their details is read along
each metric's own role, a semi-additive metric's snapshot included, so
``arrivals, departures`` filtered on a city count the flights arriving there
and the flights departing it. Both refuse the filter beside a metric naming no
role; beside a semi-additive metric and a metric on another role it is refused
here. A metric on the airports themselves reads each airport once, by its own
dimensions or its details'. Both ask a role only of a metric whose own way to
the airports crosses the two relationships: lounges, which reference the
airports once, by city, and regions above the airports by city, gate or
terminal, need none, and the regions count once per group.

.. versionchanged:: 0.19.0

   A dimension on ``airport_details`` beside a role-naming metric, a ``WHERE``
   on the role-played table (beside one role or two), and a lounge or region
   metric by an airport dimension used to be refused.

``USING`` also picks a path through a diamond, where a table is reached
along two chains of relationships through different tables (orders reach
regions through their customer and through their store): ``USING (o_store)``
names the first relationship of the store path, and the metric follows it.
Both systems refuse a query that would have to pick one of the paths itself,
whether a metric with no ``USING``, a filter, or a query with no metrics
(Snowflake's ``Multi-path relationship ... is not supported``). Both create
such a view in any ``TABLES`` order.

.. versionchanged:: 0.19.0

   A query on such a view used to follow the path declared first, and our
   ``CREATE`` accepted the view only when the shared table was declared first.

Facts Query Mode
----------------

.. versionadded:: 0.6.0

Both systems allow facts to be queried directly as row-level columns. In Snowflake, facts appear in the ``SEMANTIC_VIEW()`` query function. In DuckDB Semantic Views, use the ``facts`` parameter:

.. code-block:: sql

   -- DuckDB: query facts as row-level columns
   SELECT * FROM SEMANTIC_VIEW(analytics
       FACTS region, net_price
   );

.. warning::

   In both systems, facts and metrics cannot be combined in the same query. Use ``FACTS`` or ``METRICS``, not both.

.. versionchanged:: 0.18.0
   Both systems now read a member in the clause it is listed in, following Snowflake's ``2026_07`` behavior change. A dimension listed in ``FACTS`` is read row by row, a fact listed in ``DIMENSIONS`` is grouped on, and ``FACTS`` with ``DIMENSIONS`` in one query is refused (see :ref:`ref-err-facts-dimensions`).


Semi-Additive and Window Metrics
---------------------------------

.. versionadded:: 0.6.0

Both systems support semi-additive metrics (``NON ADDITIVE BY``) and window function metrics (``OVER`` with ``PARTITION BY EXCLUDING``). The syntax is aligned:

.. code-block:: sql

   -- Semi-additive: last balance per account, summed across customers
   METRICS (
       a.balance NON ADDITIVE BY (date_dim) AS SUM(a.amount)
   )

   -- Window: rolling average excluding region from partition
   METRICS (
       o.avg_qty AS AVG(total_qty) OVER (PARTITION BY EXCLUDING region ORDER BY month)
   )

Like Snowflake, the default (ascending) direction selects the **latest** snapshot and ``DESC`` selects the earliest (see :ref:`howto-semi-additive`).

Like Snowflake, a window with no ``PARTITION BY`` runs over every row of the result: ``SUM(total_qty) OVER (ORDER BY month)`` is one running total, whatever other dimensions the query requests (since 0.19.0; it used to be partitioned by every queried dimension).

Since 0.19.0, ``CREATE`` refuses the window metrics Snowflake refuses:

- a window over a metric with ``USING`` (Snowflake's 010905: only a derived metric may refer to one);
- a window frame with no ``ORDER BY`` (002305), and ``LAG``, ``LEAD``, ``FIRST_VALUE``, ``ROW_NUMBER`` and the other order-sensitive functions with no ``ORDER BY`` (002061);
- a bare name in the window clause for a dimension of another table (000904). A bare name names a dimension of the metric's own table, and a parent table's dimension is written qualified, as in ``OVER (PARTITION BY r.region ORDER BY o.day)``;
- a dimension of a finer table (010262, or 010259 for ``PARTITION BY EXCLUDING``), of a table reached more than one way (010227), or of an unrelated table (010211).

A view created by 0.18.0 with one of these windows keeps loading and answering as before; only a new ``CREATE``, ``CREATE OR ALTER`` or YAML import is checked. Its ``GET_DDL`` and YAML export still show the window as written, so rewrite the window before running that DDL again.

The behavioral differences are:

- ``NON ADDITIVE BY`` dimensions must be declared in the view's ``DIMENSIONS`` clause. Snowflake validates against its own catalog.
- Window metrics and ``NON ADDITIVE BY`` cannot be combined on the same metric (mutually exclusive).
- NULL keys in a non-additive dimension: the default NULLS placement follows the direction (``ASC`` → ``NULLS LAST``, ``DESC`` → ``NULLS FIRST``), matching DuckDB/Snowflake. Under ``NULLS LAST`` a NULL key never wins (the latest/earliest *real* snapshot is selected); under ``NULLS FIRST`` a NULL key wins. Add an explicit ``NULLS LAST`` to exclude NULL keys regardless of direction.
- A window metric over another window metric is refused at ``CREATE``.


Materializations
-----------------

.. versionadded:: 0.7.0

This extension's materializations predate Snowflake's, and they work differently.

Snowflake now has `semantic view materializations <https://docs.snowflake.com/en/user-guide/views-semantic/materializations>`_, in preview. They are added with ``ALTER SEMANTIC VIEW ... ADD MATERIALIZATION``, not declared in ``CREATE SEMANTIC VIEW``. Snowflake builds each one on a warehouse, refreshes it to meet the view's ``MAX_STALENESS``, and rewrites a query onto the lowest-cost one that covers it, re-aggregating additive metrics when the materialization has more dimensions than the query asks for.

DuckDB Semantic Views declares them in the ``MATERIALIZATIONS`` clause of ``CREATE SEMANTIC VIEW``, as mappings from tables you build and refresh yourself to the dimensions and metrics they cover. A query is routed to one only on an exact match of its dimensions and metrics, with no rollup. See :ref:`howto-materializations` for details.

Both keep materializations across ``CREATE OR ALTER`` unless the change reaches what they cover. Snowflake suspends an affected materialization; this extension drops it, since it has no suspended state (see :ref:`ref-create-or-alter`).


Transactional DDL
-----------------

.. versionadded:: 0.8.0

This is a divergence. In Snowflake, `each DDL statement executes as a separate transaction <https://docs.snowflake.com/en/sql-reference/transactions#ddl>`_: a DDL statement issued inside an open transaction implicitly commits that transaction first, then runs and commits on its own. A ``CREATE``, ``ALTER`` or ``DROP SEMANTIC VIEW`` therefore cannot be rolled back there.

DuckDB Semantic Views runs these statements inside the caller's transaction, the way DuckDB runs its own DDL. ``BEGIN ... ROLLBACK`` discards an uncommitted ``CREATE``, ``ALTER`` or ``DROP SEMANTIC VIEW``, and a ``COMMIT`` publishes the DDL together with any data changes in the same transaction.

Some DuckDB-specific details to know before you build on it:

- Reads inside an open transaction, ``DESCRIBE SEMANTIC VIEW`` and the ``SHOW SEMANTIC ...`` family included, see that transaction's uncommitted ``CREATE``, ``ALTER`` and ``DROP``. Other connections see them once you commit.
- ``CREATE SEMANTIC VIEW IF NOT EXISTS`` cannot fully absorb a race between two connections both running it against the same database at the same moment -- one will succeed and the other will see a constraint or commit-conflict error. On a single connection, ``IF NOT EXISTS`` is reliable.
- The non-``IF EXISTS`` ``DROP`` and ``ALTER`` forms raise ``semantic view '<name>' does not exist`` when the view is absent at check time, instead of silently no-opping. The existence check and the write are atomic only inside an explicit transaction; under autocommit a drop committed by another writer in the window between them is not detected. Wrap the DDL in ``BEGIN ... COMMIT`` when you need the check to be reliable under concurrency.

See :ref:`explanation-transactional-ddl` for the full mechanism and worked examples.


Schema Scoping and Name Resolution
----------------------------------

Both systems scope a semantic view to a schema, so ``analytics.sales`` and ``staging.sales`` are two different views and a ``<schema>.`` qualifier on ``CREATE`` / ``DROP`` / ``ALTER`` decides which one a statement means.

Where they differ is how an **unqualified** reference is resolved. Snowflake uses the session's current database and schema; DuckDB Semantic Views uses DuckDB's own rule, the session ``search_path`` -- the first schema on it holding a view of that name wins, so ``SET search_path = 'staging'`` makes a bare ``sales`` mean ``staging.sales``. A view that is the only one of its name resolves whether or not its schema is on the path.

A name that exists only in schemas *off* the path is a miss. The error names the schemas it does live in and the path that was searched, rather than reporting a bare "does not exist" for a view ``SHOW SEMANTIC VIEWS`` plainly lists.

Two DuckDB-specific consequences:

- **Identifiers are case-insensitive on both sides of the dot**, quoted or not, following DuckDB rather than Snowflake -- ``analytics.sales``, ``ANALYTICS.SALES`` and ``"Analytics"."Sales"`` all name the same view. Snowflake would treat the quoted spellings as case-sensitive. See :ref:`ref-create-semantic-view` for the full identifier rule.
- **One catalog per database.** A ``<database>.`` prefix that names a database other than the session's is rejected: the extension manages a single catalog, in the database it was loaded into.


.. _explanation-sf-not-supported:

Feature Parity Notes
====================

Snowflake ``CREATE SEMANTIC VIEW`` features that are commonly asked about, and where each one stands. Rows marked **Supported** have since landed; the rest are unimplemented, out of scope, or not planned, with the reason given:

.. list-table::
   :header-rows: 1
   :widths: 40 60

   * - Snowflake Feature
     - Status
   * - Standard SQL over the view by name -- ``SELECT region, AGG(revenue) FROM v GROUP BY region``, with each metric passed to ``AGG``
     - **Supported**, with Snowflake's rules: ``GROUP BY`` expressions are the dimensions, ``MIN`` / ``MAX`` / ``ANY_VALUE`` of a metric mean ``AGG``, other aggregates are ad-hoc metrics, ``WHERE`` filters before aggregation and ``HAVING`` after it, and ``SELECT *``, joins, window functions, ``QUALIFY`` and qualified correlated references in the block that reads the view are refused. The query turns into the ``SEMANTIC_VIEW(...)`` construct, so its results and checks are the construct's. A name that is also a table, a view or a CTE in scope reads that, following DuckDB's name resolution. See :ref:`howto-standard-sql`.
   * - Pre-aggregation ``WHERE`` -- ``SEMANTIC_VIEW( v METRICS ... DIMENSIONS ... WHERE <predicate> )``, where the predicate `may refer only to dimensions, facts, and expressions over them <https://docs.snowflake.com/en/sql-reference/constructs/semantic_view>`_ and "is applied before the metrics are computed"
     - **Supported**, written the same way in the :ref:`SEMANTIC_VIEW(...) construct <ref-sv-construct>`, and as the :ref:`where_clause <ref-sv-pre-agg-filtering>` named parameter of ``semantic_view()`` (``where`` is a reserved word in DuckDB's named-parameter position, so the parameter cannot be spelled ``where :=``). A prepared-statement parameter in the construct's ``WHERE`` is one of the statement's parameters. The predicate names declared dimensions and facts, is substituted to their expressions, and is applied before aggregation on every emission path -- before the ``GROUP BY`` when the query is a single ``SELECT`` (one grain, dimensions only, or facts), inside *each* per-grain aggregate for multi-grain queries, inside the snapshot selection before the ``RANK`` for semi-additive metrics, and inside the inner aggregation before the window function. So "revenue for orders shipped after X" recomputes each group over the matching rows. Referencing a metric is rejected, matching Snowflake, and members the predicate names participate in the same reachability and fan-out checks as queried dimensions.
   * - Query-time scalar expressions -- ``SEMANTIC_VIEW( v DIMENSIONS DATE_PART('year', orders.order_date) AS year )``, where a ``DIMENSIONS`` / ``FACTS`` item `may be a scalar expression over dimensions or facts of the same logical table <https://docs.snowflake.com/en/sql-reference/constructs/semantic_view>`_, a ``METRICS`` item may be an expression over metrics, and any item may take ``AS <alias>``
     - **Supported.** An item may be an expression, in the construct and in a ``semantic_view()`` list (``'DATE_PART(''year'', o.order_date) AS year'``), with Snowflake's rules: a ``DIMENSIONS`` or ``FACTS`` expression uses dimensions and facts of one table, and a ``METRICS`` expression uses metrics and aggregates of the dimensions and facts of one table. An expression item is planned as a member of its table, so ``COUNT(DISTINCT ...)``, ratios and per-grain metrics come out right, and the fan-trap checks apply to it. Any item may take ``AS <alias>`` (optional in the construct, as in Snowflake). See :ref:`ref-sv-expression-items`.
   * - Named filters -- ``LABELS = (FILTER)`` on a fact or dimension resolving to ``BOOLEAN``, referenced bare in a query's ``WHERE`` (`Snowflake GA May 2026 <https://docs.snowflake.com/en/user-guide/views-semantic/filters>`_)
     - **Supported.** ``LABELS = (FILTER)`` is accepted on a fact or dimension entry, between the name and ``AS`` as Snowflake writes it, or after the expression in any order among ``COMMENT`` / ``WITH SYNONYMS``. It survives ``GET_DDL`` (written before ``AS``), YAML export, and ``DESCRIBE`` (as a ``LABELS`` property row valued ``["FILTER"]``), and shows in the ``labels`` column of ``SHOW SEMANTIC DIMENSIONS`` / ``FACTS``, as in Snowflake. Referencing the member bare in the query's ``WHERE`` works via the pre-aggregation predicate above -- a filter is an ordinary boolean member, so the label declares *intent* and drives introspection rather than gating resolution. The ``BOOLEAN`` requirement is enforced by DuckDB's binder at query time, not at ``CREATE``: ``CREATE`` binds the member but does not check its type, so a non-boolean filter raises DuckDB's own type error when queried. Labels other than ``FILTER`` are rejected rather than silently dropped.
   * - Tags -- ``[WITH] TAG (<tag_name> = '<value>', ...)`` on the view, a logical table, a fact, a dimension or a metric
     - **Supported**, with Snowflake's placement and syntax. Tags are stored with the view and shown as a ``TAGS`` row (a JSON object) in ``DESCRIBE``; they survive ``GET_DDL`` and YAML export, and ``SHOW`` commands omit them, as Snowflake's do. ``ALTER SEMANTIC VIEW ... SET TAG`` / ``UNSET TAG`` change the view's own tags, at view level only, as in Snowflake. Snowflake requires each tag to exist as a ``CREATE TAG`` object; DuckDB has no tag objects, so the name (up to ``database.schema.tag``) is stored as written. Values are limited to 256 characters, as in Snowflake. See :ref:`Tags <ref-create-tags>`.
   * - Cortex Analyst metadata -- ``SAMPLE_VALUES`` and ``WITH CORTEX SEARCH SERVICE`` on members, ``IS_ENUM`` on dimensions, and ``MAX_STALENESS``, ``AI_SQL_GENERATION``, ``AI_QUESTION_CATEGORIZATION``, ``AI_VERIFIED_QUERIES`` and ``COPY GRANTS`` on the view
     - **Accepted and stored**, with Snowflake's syntax, so Snowflake DDL pastes as written. None of it changes a query: there is no Cortex Analyst to read it, no search service to call, and no automatic refresh for ``MAX_STALENESS`` to bound. The clauses show in ``DESCRIBE`` with Snowflake's ``CUSTOM_INSTRUCTIONS`` and ``AI_VERIFIED_QUERY`` rows and survive ``GET_DDL`` and YAML export. ``MAX_STALENESS`` takes whole seconds, as Snowflake's ``CREATE`` reference writes it, and also the ``'1 hour'`` form its materializations guide uses; ``ALTER ... SET`` / ``UNSET MAX_STALENESS`` work. ``COPY GRANTS`` is accepted and ignored, as DuckDB has no grants on these views. Snowflake's ``GET_DDL`` can write sample values set outside the DDL as a trailing ``WITH EXTENSION (CA = '<json>')`` clause. That clause is not part of Snowflake's ``CREATE`` syntax and its JSON is undocumented, so it is not planned: it is refused with an error that names it, and the values can be restated as ``SAMPLE_VALUES``. See :ref:`Cortex Analyst metadata <ref-create-cortex-metadata>`.
   * - View variables -- ``VARIABLES (min_amount INTEGER DEFAULT 1000, ...)`` in ``CREATE``, read by bare name in member expressions, and set per query with ``VARIABLES min_amount = 2000`` as the last clause of ``SEMANTIC_VIEW(...)``
     - **Supported**, with Snowflake's rules: an entry is ``name [type] [{DEFAULT | :=} <expr>] [COMMENT '...']``, an unqualified name is the variable and a qualified one the column, a default is evaluated by each query, and a variable with no default must be set by every query of the view. Members, the query's ``WHERE`` and expression items read variables, and a window frame bound cannot. ``semantic_view()`` takes the values as ``variables := {'min_amount': 2000}``, and a value can be a prepared-statement parameter. DuckDB names the refused types differently: a variable cannot be a list, array, ``STRUCT``, ``MAP``, ``UNION``, ``VARIANT`` or ``JSON``, the counterparts of Snowflake's ``VARIANT``, ``OBJECT`` and ``ARRAY``. A standard-SQL query over the view cannot set variables, so defaults apply. A materialization covering a member that reads a variable is not used for routing. ``DESCRIBE`` shows ``VARIABLE`` rows, and ``GET_DDL`` and the YAML export write the variables back. See :ref:`ref-create-variables` and :ref:`ref-sv-variables`.
   * - Logical tables defined by a query -- ``customer_info AS (SELECT * FROM customer JOIN customer_address ON ...) PRIMARY KEY (c_cust_id)`` in ``TABLES``
     - **Supported**, written the same way. The alias is required, and keys, relationships, comments, synonyms and tags work as on a physical table. Every query of the view reads the table through its query, which may join, filter or aggregate. The query is bound at ``CREATE``, and its table names resolve in the schema the view was created in, as in a DuckDB view body, rather than through Snowflake's name resolution. It cannot hold a ``;`` or a prepared-statement parameter, and SQL comments in it are not kept. ``DESCRIBE`` shows it in a ``DEFINITION`` row in place of the ``BASE_TABLE_*`` rows, and ``GET_DDL`` and the YAML export (``definition:``) write it back. A release of the extension older than 0.18.0 cannot read a view that has such a table. See :ref:`howto-query-tables`.
   * - ``CREATE OR ALTER SEMANTIC VIEW``, and the ``create_or_alter`` and ``verify_only`` options of ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML``
     - **Supported.** The statement creates a missing view and otherwise alters it to match: a clause, property or member it leaves out is unset or removed. It keeps the creation time and the tags of the view and of each table, fact, dimension and metric it keeps by name, and, as in Snowflake, it takes no tags, ``IF NOT EXISTS`` or ``COPY GRANTS``. A materialization whose covered members the change reaches is dropped, where Snowflake suspends it, since this extension has no suspended state to resume; a ``MATERIALIZATIONS`` clause in the statement replaces the view's materializations. ``create_or_alter`` is ``CREATE OR ALTER SEMANTIC VIEW ... FROM YAML``, and ``verify_only`` is the ``verify_semantic_view_yaml(view_name, yaml)`` table function, which runs the ``CREATE``'s checks and returns Snowflake's message. See :ref:`howto-create-or-alter`.
   * - Multi-path ``USING`` -- metrics with different ``USING`` relationships to one role-played table, queried together with a dimension on it (``DIMENSIONS city METRICS departures, arrivals``)
     - **Supported.** Each metric is grouped through its own relationship and the results are merged on the queried dimensions, so a group that one path never reaches has ``NULL`` for that path's metrics. A derived metric over such metrics is computed from the merged parts, a dimension on a table reached through the role-played one (``regions`` from ``airports``) follows each metric's path, and a metric can be written over another metric on its own table (``f.departures USING (dep_airport) AS f.flight_count``), as Snowflake documents it. A metric with no ``USING`` grouped by a role-played dimension is refused, as in Snowflake. A window over a metric with ``USING`` is refused at ``CREATE``, as in Snowflake, where only a derived metric may refer to one; in a view created by 0.18.0, such a window follows its inner metric's path. Metrics on different paths beside a semi-additive metric whose ``NON ADDITIVE BY`` dimension is not queried are refused with advice to query them separately. See :ref:`howto-role-playing`.
   * - ``ASOF`` relationships -- ``o(cust_id, order_date) REFERENCES a(cust_id, ASOF start_date)``
     - **Supported**, written the same way, with the answers Snowflake gives: each row takes the latest target row whose ``ASOF`` value is at or before its own (``>=``), a row with no match keeps its ``NULL``-extended row, a metric on the target is computed over the target's own rows, and the target is the "one" side for fan traps. One ``ASOF`` column per relationship, numeric or temporal, as in Snowflake. When two target rows tie, which breaks the declared key, the answer is not defined: a join from the referencing table takes one of them, as Snowflake does, and a join from the referenced table can give the row to both. ``DESCRIBE`` writes Snowflake's ``REF_KEY`` object; ``GET_DDL`` writes ``ASOF`` in upper case where Snowflake writes ``asof``. See :ref:`ref-create-relationships`.
   * - Range relationships -- ``e(event_ts) REFERENCES p(BETWEEN start_ts AND end_ts EXCLUSIVE)``, with ``CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE`` on the target
     - **Supported**, written the same way, with the answers Snowflake gives: a row takes the period that includes its value at the start and excludes it at the end, a ``NULL`` bound leaves its side open, a row with no period or a ``NULL`` value keeps its ``NULL``-extended row, and the target is the "one" side for fan traps. The target must declare the matching ``DISTINCT RANGE`` constraint, and, as in Snowflake, overlapping periods are not checked: a row in two periods counts under each. Only ``EXCLUSIVE`` ranges, as in Snowflake. ``DESCRIBE`` writes Snowflake's ``REF_KEY`` object and ``CONSTRAINT`` rows; ``GET_DDL`` writes the keywords in upper case. See :ref:`Range relationships <ref-create-range-relationships>`.
   * - Many-to-many relationships through a bridge table -- ``ba(author_id) REFERENCES a`` and ``ba(book_id) REFERENCES b``, with a metric on ``b`` grouped by a dimension on ``a``
     - **Supported**, with the answers Snowflake gives: each row of the metric's table counts once per group, a row with no bridge row counts in the ``NULL`` group, and the total with no dimension is not inflated. A dimension on the bridge itself, or past the far table, and a filter across the bridge work too, and a fact table that references both sides is a bridge as well. A dimension on a plain child of the metric's table counts the same way, once per group, as in Snowflake. ``USING`` cannot pick between two bridges: both systems create a view with two bridges between the same pair of tables, and refuse a query that crosses from one side to the other (Snowflake's 000002 ``Multi-path in many-to-many relationship``). Both refuse the same way any member a metric reaches by no chain of relationships and by a second path, such as a customer count by store when customers and stores also share regions. A metric whose table reaches the bridge by a hop up (a review count by author country, with reviews referencing books) counts each review once per group, as in Snowflake. A window metric across a bridge is computed over its inner metric's once-per-group result, as in Snowflake, and its window clause can name only dimensions of tables related to the metric's own (Snowflake's 010211). Active semi-additive metrics can't be grouped across a bridge. A query with only dimensions on the two sides lists the pairs the bridge holds, as in Snowflake. See :ref:`Many-to-many relationships through a bridge <ref-create-bridge-relationships>`.
   * - Direct many-to-many relationships -- ``orders(promo_code) REFERENCES promotions(promo_code)``, where ``promo_code`` is not a key of ``promotions``
     - **Supported**, with the answers Snowflake gives: a metric grouped or filtered across it counts each row of its table once per value it matches, a row that matches nothing, or has a ``NULL``, counts in the ``NULL`` group, a query with only dimensions lists the combinations that occur together, and a ``FACTS`` query returns one row per matching combination, or one per row of its table when the other side is only in the filter, every join inner. The metric's table needs a ``PRIMARY KEY`` (Snowflake's 010933), a query across two such relationships between the same tables is refused (000002), and ``CREATE`` refuses a dimension reference or a window across it (010227). See :ref:`direct many-to-many relationships <ref-create-direct-many-to-many>`.
   * - Level-of-detail (LOD) expressions with ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS`` -- ``orders_per_customer AS COUNT(orders.order_id) FIXED DIMENSIONS (customers.customer_id)``, as a fact, a dimension, or inline in a metric
     - **Supported**, ``FIXED``, ``INCLUDE`` and ``EXCLUDE DIMENSIONS``, written the same way, with the answers Snowflake gives: a ``FIXED`` value is computed at its dimensions over every row, before the query's filter, an ``INCLUDE`` or ``EXCLUDE`` value at the query's dimensions plus or minus its own, over the rows the filter keeps, and a metric over one counts each value once per group. The rules ``CREATE`` applies are Snowflake's: no table prefix on an LOD member or a metric that reads one, one aggregate over facts and dimensions, only dimensions and facts in the dimensions list, no LOD expression inside another. So are the query-time refusals of an ``INCLUDE`` or ``EXCLUDE`` expression read outside a metric's aggregate, or beside an expression item or an LOD dimension (010969, 010970). A query grouped or filtered by a table below the aggregated one computes the value over that table's rows, and beside a plain metric on the aggregated table over that metric's rows, each once per group, as Snowflake does (see :ref:`howto-lod-child`). Across a diamond, where a plain metric is refused (010246), the value follows the path Snowflake's relationship names pick (see :ref:`howto-lod-diamond`); Snowflake names an unnamed relationship at random on each ``CREATE``, the extension after its position, tables and columns (so a relationship added before it renames it), so name the relationships to choose the path. A query that reads one across a direct many-to-many relationship is refused (010959), and a materialization can't cover one. One difference: a ``NULL`` fixed-dimension value, such as the customer of an order with no customer, is one value here, as ``GROUP BY`` makes it, where Snowflake reads the LOD value as ``NULL`` in ``FACTS`` and beside a plain aggregate (see :ref:`howto-lod-nulls`). See :ref:`howto-lod`.
   * - Dimensions-only queries over several tables -- ``SEMANTIC_VIEW( v DIMENSIONS customers.name, orders.status )``
     - **Supported**, with the rows Snowflake lists: the query reads the one table every queried dimension and filtered member is reached from, and joins up from it, whatever the order of ``TABLES``. A parent and a child dimension list the child's rows, a dimension alone lists its table's own values, and the two sides of a bridge list the pairs it holds. A role-played table queried on its own, or from a table above it, lists its own rows. When no single table reaches every member, such as dimensions on two children of one parent, the query is answered when the table where their paths meet, or a table above it that reaches every member through it, has a metric, with the distinct member tuples the meeting table reaches, and refused otherwise, as in Snowflake. A ``FACTS`` query reads the same table and lists every row of it. See :ref:`Dimensions only <ref-sv-modes>`.
   * - Column-level security
     - Out of scope; DuckDB handles access control

   * - ``LABELS`` values other than ``FILTER``, and the ``COPILOT`` clauses
     - Not planned; these are Snowflake-catalog or Cortex-specific and have no DuckDB equivalent


.. _explanation-sf-yaml:

A Note on Snowflake's YAML Spec
================================

Snowflake's `YAML-based semantic view definition <https://docs.snowflake.com/en/user-guide/views-semantic/semantic-view-yaml-spec>`_ (read by the ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML`` procedure, written by ``SYSTEM$READ_YAML_FROM_SEMANTIC_VIEW``) is a separate interface that grew out of Cortex Analyst, Snowflake's AI SQL generation layer. The YAML spec includes concepts that do not exist in the SQL DDL:

- ``time_dimensions`` with granularity controls (the SQL DDL uses regular dimensions with ``date_trunc()``)

DuckDB Semantic Views supports YAML definition import (``FROM YAML``) and export (:ref:`READ_YAML_FROM_SEMANTIC_VIEW() <ref-read-yaml>`), but these use the extension's own YAML schema -- not Snowflake's Cortex Analyst YAML spec. Where the SQL DDL carries Cortex Analyst metadata, the YAML uses Snowflake's field names for it (``sample_values``, ``is_enum``, ``cortex_search_service``, ``max_staleness``, ``module_custom_instructions``, ``verified_queries``); see :ref:`ref-yaml-format`. The DuckDB YAML format is a serialization of the same model used by the SQL DDL (tables, relationships, variables, facts, dimensions, metrics, materializations). It is designed for version control, migration, and sharing -- not for AI prompt tuning. Comparisons against Snowflake YAML-spec-only features remain not applicable.

See :ref:`howto-yaml-definitions` for the DuckDB YAML workflow.
