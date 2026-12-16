.. meta::
   :description: Full syntax and parameter reference for CREATE SEMANTIC VIEW, covering TABLES, RELATIONSHIPS, VARIABLES, FACTS, DIMENSIONS, METRICS, and MATERIALIZATIONS clauses, plus FROM YAML, FROM YAML FILE, FROM OSSIE YAML and FROM OSSIE YAML FILE variants

.. _ref-create-semantic-view:

======================
CREATE SEMANTIC VIEW
======================

Creates a semantic view definition, registering dimensions, metrics, relationships, variables, facts, and materializations for on-demand query expansion.


.. _ref-create-syntax:

Syntax
======

**Keyword body:**

.. code-block:: sqlgrammar

   CREATE [ OR REPLACE ] SEMANTIC VIEW [ IF NOT EXISTS ] <name>
       [ COMMENT = '<text>' ]
   [ AS ]
   TABLES (
       { [ <alias> AS ] <table_name> | <alias> AS ( <query> ) }
           [ PRIMARY KEY ( <column> [, <column> ...] ) ]
           [ UNIQUE ( <column> [, <column> ...] ) ]
           [ CONSTRAINT <constraint_name> DISTINCT RANGE BETWEEN <start_column> AND <end_column> EXCLUSIVE ]
           [ COMMENT = '<text>' ]
           [ WITH SYNONYMS = ( '<synonym>' [, '<synonym>' ...] ) ]
           [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ]
       [, ... ]
   )
   [ RELATIONSHIPS (
       [ <rel_name> AS ] <from_alias>( <fk_column> [, <fk_column> ...] )
           REFERENCES <to_alias> [( [ ASOF ] <ref_column> [, [ ASOF ] <ref_column> ...] )]
     | [ <rel_name> AS ] <from_alias>( <fk_column> )
           REFERENCES <to_alias>( BETWEEN <start_column> AND <end_column> EXCLUSIVE )
       [, ... ]
   ) ]
   [ VARIABLES (
       <var_name> [ <data_type> ] [ { DEFAULT | := } <default_expression> ]
           [ COMMENT [ = ] '<text>' ]
       [, ... ]
   ) ]
   [ FACTS (
       [ PRIVATE ] <alias>.<fact_name> [ LABELS = ( FILTER ) ] AS <row_level_expression>
           [ COMMENT = '<text>' ]
           [ WITH SYNONYMS = ( '<synonym>' [, '<synonym>' ...] ) ]
           [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ]
           [ SAMPLE_VALUES ( '<value>' [, '<value>' ...] ) ]
       [, ... ]
   ) ]
   [ DIMENSIONS (
       [ PUBLIC ] <alias>.<dim_name> [ LABELS = ( FILTER ) ] AS <expression>
           [ COMMENT = '<text>' ]
           [ WITH SYNONYMS = ( '<synonym>' [, '<synonym>' ...] ) ]
           [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ]
           [ SAMPLE_VALUES ( '<value>' [, '<value>' ...] ) ]
           [ IS_ENUM ]
           [ WITH CORTEX SEARCH SERVICE <service_name> [ USING <column> ] ]
       [, ... ]
   ) ]
   [ METRICS (
       [ PRIVATE ] <alias>.<metric_name>
           [ USING ( <rel_name> [, <rel_name> ...] ) ]
           [ NON ADDITIVE BY ( <dim_name> [ ASC | DESC ] [ NULLS FIRST | NULLS LAST ]
               [, <dim_name> ... ] ) ]
           AS <aggregate_expression>
           [ COMMENT = '<text>' ]
           [ WITH SYNONYMS = ( '<synonym>' [, '<synonym>' ...] ) ]
           [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ]
       [, [ PRIVATE ] <metric_name> AS <derived_expression> ... ]
       [, [ PRIVATE ] <alias>.<metric_name> AS
           <window_func>( <inner_metric> [, <extra_arg> ...] )
               OVER ( [ PARTITION BY EXCLUDING <dim_name> [, <dim_name> ...] ]
                      | [ PARTITION BY <dim_name> [, <dim_name> ...] ]
                      [ ORDER BY <dim_name> [ ASC | DESC ] [ NULLS FIRST | NULLS LAST ]
                          [, <dim_name> ...] ]
                      [ <frame_clause> ] )
           [ COMMENT = '<text>' ]
           [ WITH SYNONYMS = ( '<synonym>' [, '<synonym>' ...] ) ]
           [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ] ]
   ) ]
   [ MATERIALIZATIONS (
       <mat_name> AS (
           TABLE <table_name>,
           [ DIMENSIONS ( <dim_name> [, <dim_name> ...] ) , ]
           [ METRICS ( <metric_name> [, <metric_name> ...] ) ]
       )
       [, ... ]
   ) ]
   [ COMMENT = '<text>' ]
   [ MAX_STALENESS = { <seconds> | '<interval>' } ]
   [ AI_SQL_GENERATION '<instructions>' ]
   [ AI_QUESTION_CATEGORIZATION '<instructions>' ]
   [ AI_VERIFIED_QUERIES ( <verified_query> [, ...] ) ]
   [ [ WITH ] TAG ( <tag_name> = '<value>' [, ...] ) ]
   [ COPY GRANTS ]

   -- where <verified_query> is
   <name> AS (
       QUESTION '<question>'
       [ VERIFIED_AT <epoch_seconds> ]
       [ ONBOARDING_QUESTION { TRUE | FALSE } ]
       [ VERIFIED_BY '<verifier>' ]
       SQL '<sql>'
   )

.. note::

   **Snowflake syntax conveniences.**

   .. versionadded:: 0.11.0

   To make porting Snowflake DDL easier, several Snowflake spellings are now
   accepted in addition to the canonical forms above:

   - The table alias in ``TABLES`` is **optional** -- ``TABLES (orders PRIMARY
     KEY (id))`` defaults the alias to the table name, matching Snowflake's
     ``[alias AS] table``.
   - A view-level ``COMMENT = '<text>'`` may be written in Snowflake's
     **trailing** position (after the last clause) as well as between the name
     and ``AS``. Specifying it in both positions is rejected.
   - An explicit ``PUBLIC`` modifier is accepted on a dimension (a no-op, since
     public is the default). ``PRIVATE`` on a dimension is still rejected rather
     than silently downgraded.
   - ``WITH SYNONYMS (...)`` is accepted **without** the ``=``.
   - ``LABELS (...)`` is likewise accepted **without** the ``=``.

   .. versionadded:: 0.18.0

   - ``AS`` before ``TABLES`` is **optional**. Snowflake writes none, so
     ``CREATE SEMANTIC VIEW sales TABLES (...)`` works as pasted. This holds with
     ``OR REPLACE``, ``IF NOT EXISTS`` and a view ``COMMENT`` before ``TABLES``.
   - ``LABELS = (FILTER)`` goes between a fact or dimension's name and its
     ``AS``, where Snowflake writes it (``o.is_large LABELS = (FILTER) AS
     o.amount > 100``). It is also accepted after the expression, among the
     other annotations, but not in both places on one entry. Only ``LABELS``
     may come before ``AS``: ``COMMENT``, ``WITH SYNONYMS`` and ``TAG`` there
     are rejected. ``GET_DDL`` writes ``LABELS`` before ``AS``.

.. note::

   **Annotation order.** ``COMMENT``, ``WITH SYNONYMS``, ``LABELS``,
   ``[WITH] TAG`` and the :ref:`Cortex Analyst <ref-create-cortex-metadata>`
   member clauses may appear in any order after an entry's expression; the grammar above shows one
   canonical spelling, not a required sequence. What *is* required is that the
   annotations be contiguous and complete: once the first annotation keyword is
   seen, the remainder of the entry must consist only of valid annotation
   clauses separated by whitespace. Trailing junk or a repeated clause is a
   parse error rather than being silently ignored.

   ``LABELS`` is accepted only on a ``FACTS`` or ``DIMENSIONS`` entry -- those
   are the entries that carry the flag. On a ``TABLES`` or ``METRICS`` entry, or
   in the trailing view-level annotation position, it is rejected rather than
   parsed and discarded.

.. _ref-create-tags:

.. note::

   **Tags.**

   .. versionadded:: 0.17.0

   ``[WITH] TAG (<tag_name> = '<value>', ...)`` attaches Snowflake-style
   name/value tags to a logical table, fact, dimension or metric entry, or to
   the view itself (written after the last clause, after any trailing
   ``COMMENT``). Tags are metadata: they never change what a query returns.

   - ``<tag_name>`` is a tag name with up to three dot-separated parts --
     ``tag``, ``schema.tag`` or ``database.schema.tag`` -- each part an
     identifier or a double-quoted identifier. No ``CREATE TAG`` object is
     needed or looked up: the name is stored as written.
   - ``<value>`` is a single-quoted string of at most 256 characters.
   - After a member's expression, a bare ``TAG (`` begins the clause only
     when a tag name and ``=`` follow, so a call to a macro or function named
     ``tag``, such as ``tag(o.x)``, stays part of the expression. A call whose
     first argument is ``<name> = ...``, such as ``tag(o.region = 'East')``,
     reads as a tag clause, as in Snowflake. ``WITH TAG`` always begins the
     clause.
   - A tag name may appear once per object (compared case-insensitively, quoted
     or not), and an object takes one ``TAG`` clause.
   - Tags appear as a ``TAGS`` row in :ref:`DESCRIBE SEMANTIC VIEW
     <ref-describe-semantic-view>` and are written back by ``GET_DDL`` and the
     YAML export. ``SHOW SEMANTIC ...`` output does not include them, matching
     Snowflake.

   .. code-block:: sql

      CREATE SEMANTIC VIEW sales AS
        TABLES (o AS orders PRIMARY KEY (id) WITH TAG (governance.pii = 'none'))
        DIMENSIONS (
          o.region AS o.region
            WITH TAG (S_LAYER_KIND = 'dimension', S_LAYER_LABEL = 'Sales region')
        )
        METRICS (o.revenue AS SUM(o.amount) TAG (S_LAYER_KIND = 'metric'))
        COMMENT = 'Sales by region'
        WITH TAG (owner = 'analytics');

.. _ref-create-cortex-metadata:

.. note::

   **Cortex Analyst metadata.**

   .. versionadded:: 0.18.0

   Snowflake's semantic views carry metadata for Cortex Analyst, its
   natural-language query service. This extension accepts and stores the same
   clauses, so Snowflake DDL can be pasted as written and an exported view keeps
   them. Like tags, they never change what a query returns: nothing here runs a
   verified query, searches a service or enforces staleness.

   - ``SAMPLE_VALUES ('<value>', ...)`` on a fact or dimension lists example
     values, each a single-quoted string. The ``=`` is optional.
   - ``IS_ENUM`` on a dimension marks its sample values as the complete set of
     values. It is accepted on dimensions only, as in Snowflake.
   - ``WITH CORTEX SEARCH SERVICE <service_name> [USING <column>]`` on a
     dimension names a Cortex Search service for the dimension's values. The
     name has up to three dot-separated parts (``service``,
     ``schema.service`` or ``database.schema.service``); ``USING`` names the
     service column that holds the values. Nothing is looked up.
   - ``MAX_STALENESS`` on the view takes whole seconds (``MAX_STALENESS =
     3600``) or a single-quoted interval (``MAX_STALENESS = '1 hour'``) in
     seconds, minutes, hours or days. Either way it must be at least 120
     seconds. This extension refreshes nothing automatically, so the value is
     stored for export and shown by ``DESCRIBE``.
   - ``AI_SQL_GENERATION '<instructions>'`` and ``AI_QUESTION_CATEGORIZATION
     '<instructions>'`` hold Cortex Analyst's custom instructions for writing
     SQL and for sorting questions.
   - ``AI_VERIFIED_QUERIES (...)`` lists questions with the SQL that answers
     them. Each entry needs ``QUESTION`` and ``SQL``; ``VERIFIED_AT`` (seconds
     since the Unix epoch), ``ONBOARDING_QUESTION`` and ``VERIFIED_BY`` are
     optional, and the sub-clauses may come in any order. An entry name is one
     identifier (double-quote a name with other characters, or the name
     ``AS``) and must be unique, compared case-insensitively whether quoted or
     not. The SQL is stored as text and not checked.
   - ``COPY GRANTS`` is accepted and ignored: this extension has no grants to
     copy. It is not stored, so ``GET_DDL`` does not write it.

   The view-level clauses go after the last clause, in any order, each at most
   once. The member clauses go among a member's other annotations, in any order.
   A clause written on the wrong kind of object, such as ``IS_ENUM`` on a fact or
   ``MAX_STALENESS`` on a dimension, is an error. ``GET_DDL`` writes the clauses
   in Snowflake's order, and :ref:`DESCRIBE SEMANTIC VIEW
   <ref-describe-semantic-view>` and the YAML export show them all.

   .. code-block:: sql

      CREATE SEMANTIC VIEW sales
        TABLES (o AS orders PRIMARY KEY (id))
        FACTS (o.amt AS o.amount SAMPLE_VALUES ('100', '250'))
        DIMENSIONS (
          o.region AS o.region COMMENT = 'Sales region'
            SAMPLE_VALUES ('East', 'West', 'North', 'South') IS_ENUM,
          o.warehouse AS o.warehouse
            WITH CORTEX SEARCH SERVICE sales_db.search.warehouses USING warehouse_name
        )
        METRICS (o.revenue AS SUM(o.amount))
        MAX_STALENESS = '1 hour'
        AI_SQL_GENERATION 'Round all numeric columns to 2 decimal places.'
        AI_VERIFIED_QUERIES (
          revenue_by_region AS (
            QUESTION 'What is the revenue for each region?'
            ONBOARDING_QUESTION TRUE
            SQL 'SELECT region, revenue FROM SEMANTIC_VIEW(sales DIMENSIONS region METRICS revenue)'
          )
        )
        COPY GRANTS;

**YAML body (FROM YAML):**

.. versionadded:: 0.7.0

.. code-block:: sqlgrammar

   CREATE [ OR REPLACE ] SEMANTIC VIEW [ IF NOT EXISTS ] <name>
       FROM YAML $$ <yaml_content> $$

   CREATE [ OR REPLACE ] SEMANTIC VIEW [ IF NOT EXISTS ] <name>
       FROM YAML FILE '<file_path>'

Each form can be written ``CREATE OR ALTER SEMANTIC VIEW <name> ...`` instead, with no ``IF NOT EXISTS``: see :ref:`ref-create-or-alter`.

The ``FROM YAML`` variant accepts a YAML definition in a dollar-quoted string (``$$...$$`` or ``$tag$...$tag$``). The ``FROM YAML FILE`` variant reads the YAML definition from a file at the given path.

**Ossie body (FROM OSSIE YAML):**

.. versionadded:: 0.22.0

.. code-block:: sqlgrammar

   CREATE [ OR REPLACE ] SEMANTIC VIEW [ IF NOT EXISTS ] <name>
       FROM OSSIE YAML $$ <ossie_document> $$

   CREATE [ OR REPLACE ] SEMANTIC VIEW [ IF NOT EXISTS ] <name>
       FROM OSSIE YAML FILE '<file_path>'

The same two forms, reading an `Apache Ossie <https://github.com/apache/ossie>`_ document instead of the native YAML format. See :ref:`ref-create-from-ossie-yaml`.

.. _ref-create-verify-yaml:

**Checking YAML without creating a view:**

.. versionadded:: 0.18.0

.. code-block:: sqlgrammar

   SELECT * FROM verify_semantic_view_yaml( '<name>', '<yaml_content>' )

``verify_semantic_view_yaml`` runs every check ``CREATE SEMANTIC VIEW <name> FROM YAML`` runs, including binding each member against its tables, and creates nothing. It is this extension's form of the ``verify_only`` argument of Snowflake's ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_YAML``, and on success returns one row with Snowflake's message:

.. code-block:: duckdb-sql

   SELECT * FROM verify_semantic_view_yaml('order_metrics', $$
   tables:
     - alias: o
       table: orders
       pk_columns: [id]
   dimensions:
     - name: region
       expr: o.region
       source_table: o
   metrics:
     - name: revenue
       expr: SUM(o.amount)
       source_table: o
   $$);

.. code-block:: text

   ┌──────────────────────────────────────────────────────────────────────────────────┐
   │                                      status                                      │
   ├──────────────────────────────────────────────────────────────────────────────────┤
   │ YAML file is valid for creating a semantic view. No object has been created yet. │
   └──────────────────────────────────────────────────────────────────────────────────┘

A definition the ``CREATE`` would refuse fails with the error the ``CREATE`` would raise. The name may be schema-qualified, and the schema must exist. Whether a view of that name already exists is not checked. Snowflake's other argument, ``create_or_alter``, is :ref:`CREATE OR ALTER SEMANTIC VIEW <ref-create-or-alter>` ``... FROM YAML``.


.. _ref-create-variants:

Statement Variants
==================

``CREATE SEMANTIC VIEW <name> [AS] TABLES ...``
   Creates a new semantic view. Returns an error if a view with the same name already exists.

``CREATE OR REPLACE SEMANTIC VIEW <name> [AS] TABLES ...``
   Creates or replaces an existing semantic view with the same name. If the view does not exist, creates it. If it does, replaces the definition.

``CREATE SEMANTIC VIEW IF NOT EXISTS <name> [AS] TABLES ...``
   Creates a new semantic view only if no view with the same name exists. If a view with the name already exists, the statement succeeds silently without modifying it.

``CREATE OR ALTER SEMANTIC VIEW <name> [AS] TABLES ...``
   Creates the view if it does not exist. If it does, alters it in place to match the statement, keeping its creation time, its tags and the materializations the change leaves valid. See :ref:`ref-create-or-alter`.

All four variants work with both the keyword body (with or without ``AS``) and the ``FROM YAML`` / ``FROM YAML FILE`` body.

.. _ref-create-or-alter:

CREATE OR ALTER
---------------

.. versionadded:: 0.18.0

As in Snowflake, ``CREATE OR ALTER SEMANTIC VIEW`` makes an existing view match the statement. Run the same statement again and nothing changes, so a deployment script can hold the view's whole definition and run it every time.

A clause or property the statement leaves out is unset. With no ``COMMENT``, the view loses its comment. A table, fact, dimension or metric the statement no longer lists is removed, and a renamed one is removed and added under its new name.

What the statement can't state is kept:

- **The creation time.** ``created_on`` in :ref:`SHOW SEMANTIC VIEWS <ref-show-semantic-views>` stays the original one.
- **Tags.** The view's own tags, and the tags of each table, fact, dimension and metric the statement keeps by name, carry over. A member whose name is on more than one table, in the view or in the statement, is matched by its table and its name (see :ref:`member names <ref-create-member-names>`). Change them with :ref:`ALTER SEMANTIC VIEW ... SET TAG <ref-alter-semantic-view>`, or give every tag anew with ``CREATE OR REPLACE``.
- **Materializations**, when the statement has no ``MATERIALIZATIONS`` clause. A materialization is kept while the change leaves the query it answers the same, and dropped when it changes a member the materialization covers, or anything such a member reads (a fact, a table, a variable's default). A query never reads a table whose numbers the change made stale. A ``MATERIALIZATIONS`` clause in the statement replaces the view's materializations with the ones it lists.

Snowflake's ``CREATE OR ALTER`` grammar has no ``IF NOT EXISTS``, ``COPY GRANTS`` or tags, so all three are refused here:

.. code-block:: sql

   CREATE OR ALTER SEMANTIC VIEW sales
     TABLES (o AS orders PRIMARY KEY (id))
     DIMENSIONS (o.region AS o.region WITH TAG (owner = 'ops'))
     METRICS (o.revenue AS SUM(o.amount));
   -- Parser Error: CREATE OR ALTER SEMANTIC VIEW can't set tags, as in Snowflake,
   -- and dimension 'region' has one: an altered view keeps its existing tags. ...

The statement's members are bound as ``CREATE OR REPLACE`` binds them, and a refused ``CREATE OR ALTER`` leaves the view as it was. A materialization is also dropped when its table would resolve elsewhere: when the statement is run from another schema or database than the view was created from, a table name without a schema means another table. A materialization over a temporary table keeps reading that temporary table. A view in another schema is a different view: ``CREATE OR ALTER SEMANTIC VIEW staging.sales`` takes nothing from ``main.sales``.

.. note::

   **View name case.** A ``<name>`` is folded to lowercase before it is stored, whether written quoted or not, and every later reference -- ``DROP`` / ``DESCRIBE`` / ``ALTER`` / ``SHOW COLUMNS`` statements, the view name in :ref:`SEMANTIC_VIEW(...) <ref-sv-construct>` and the :ref:`semantic_view() <ref-semantic-view-function>` lookup argument -- folds the same way, so ``CREATE SEMANTIC VIEW Sales``, ``DROP SEMANTIC VIEW SALES``, and ``DROP SEMANTIC VIEW "sales"`` all refer to the same view. This follows DuckDB's identifier semantics, where double-quoted identifiers are case-insensitive too; quoting a name only lets it contain whitespace or other special characters, it does not make it case-sensitive.

   *Migration:* lookups fold the requested name to lowercase and match the stored catalog name exactly, so a view is only reachable if its **stored** name is lowercase. Unquoted ``CREATE`` always stored a lowercase name, so those views are unaffected. Only a view created before v0.11 via a *quoted* mixed-case identifier (e.g. ``CREATE SEMANTIC VIEW "Sales"``) kept its original casing in the catalog, and it is no longer reachable by any spelling -- ``sales``, ``Sales``, and ``"Sales"`` all fold to ``sales``, which does not match the stored ``Sales``. Drop and recreate it, or rename its catalog row to lowercase, to make it reachable again.

.. note::

   **Semantic views live in a schema.** ``<name>`` may carry a ``<schema>.`` (or ``<database>.<schema>.``) qualifier, and that qualifier decides where the view is created -- ``CREATE SEMANTIC VIEW analytics.sales`` puts the view in ``analytics`` regardless of which schema the session is currently in. Without a qualifier the view is created in the session's current schema, exactly as an unqualified ``CREATE TABLE`` would be. Naming a schema that does not exist is an error rather than a silent fall back to the current schema.

   Two schemas may each hold a view of the same name, so ``analytics.sales`` and ``staging.sales`` are two different views. A reference that names neither -- ``DROP SEMANTIC VIEW sales``, ``SEMANTIC_VIEW(sales METRICS ...)`` -- resolves through the session's ``search_path``, exactly as an unqualified table reference does: the first schema on the path holding a view of that name wins. A view that is the only one of its name resolves whether or not its schema is on the path, so an ordinary single-schema setup needs no ``search_path`` at all. Reads and writes resolve identically -- ``DROP SEMANTIC VIEW v`` removes the view ``semantic_view('v')`` returns.

   A name that exists only in schemas *off* the path is a miss: the error names the schemas it does live in, the path that was searched, and the two ways out (qualify the reference, or add the schema to ``search_path``). ``IF EXISTS`` does not absorb it -- that clause means "do not complain if the view is absent", and a view sitting off the path is not absent.

   The rule holds everywhere a view is named, :ref:`ref-get-ddl` and :ref:`READ_YAML_FROM_SEMANTIC_VIEW <ref-read-yaml>` included (before 0.16.0 those two ignored ``search_path`` and required a unique match).

   Unqualified table names in the body resolve in the **creating session's** schema, not in the view's -- so a semantic view in ``analytics`` built over ``main.orders`` can be written as ``CREATE SEMANTIC VIEW analytics.sales AS TABLES (o AS orders ...)`` from a session in ``main``. This follows DuckDB's rule for a view body.

.. note::

   All four ``CREATE`` body variants participate in your surrounding transaction. ``BEGIN ... ROLLBACK`` discards an uncommitted ``CREATE``. See :ref:`explanation-transactional-ddl`.

.. note::

   **Every member is bound at CREATE.** Each dimension, fact and metric, ``PRIVATE`` ones included, is bound in a query of its own against the view's tables, in the creating session, so a temporary table or one created earlier in the same transaction is visible. A member DuckDB cannot bind (an unknown column, table or function, a syntax error, or an argument DuckDB rejects such as ``date_trunc('fortnight', ...)``) refuses the whole ``CREATE`` with an error naming it: see :ref:`ref-err-member-bind`. Every table in ``TABLES`` must exist too, including one that no member reads, or the ``CREATE`` is refused naming its alias (``table '<alias>' does not bind``). This follows Snowflake, which compiles each expression and resolves each logical table at ``CREATE``. A refused ``CREATE OR REPLACE`` leaves the existing view as it was. Some things are still not checked at ``CREATE``: materialization tables, since they may be created later; and a member's type, so a ``LABELS = (FILTER)`` member that is not ``BOOLEAN`` fails when a query's ``WHERE`` uses it. A source table changed after ``CREATE`` can also break a member, which then fails when a query reaches it.

   .. versionchanged:: 0.17.0
      Before, such a member was stored and its error appeared only when a query reached it.

.. note::

   ``CREATE SEMANTIC VIEW IF NOT EXISTS`` reliably absorbs duplicates within a single connection or transaction (re-running a setup script, repeated statements in the same ``BEGIN`` block). It cannot absorb a race between two connections that both run ``CREATE IF NOT EXISTS`` against the same database at the same time -- one will succeed and the other will see a constraint error. Concurrent DDL across connections is unusual for typical DuckDB workloads, so most users will never hit this. See :ref:`explanation-txn-ddl-create-race` for the workaround.

.. note::

   Requires a writable database. On a read-only database this statement fails with DuckDB's standard ``Cannot execute statement of type "..." on database "<name>" which is attached in read-only mode!`` error. See :ref:`explanation-txn-ddl-readonly`.


.. _ref-create-clauses:

Clauses
=======

Clauses must appear in the following order: ``TABLES``, ``RELATIONSHIPS``, ``VARIABLES``, ``FACTS``, ``DIMENSIONS``, ``METRICS``, ``MATERIALIZATIONS``. ``TABLES`` is required. At least one of ``DIMENSIONS`` or ``METRICS`` is required. All other clauses are optional.


.. _ref-create-tables:

TABLES
------

Declares the logical tables available to the semantic view. Each entry assigns an alias and maps it to a physical table, or to a query (see :ref:`Tables defined by a query <ref-create-inline-query>`). A primary key declaration is optional but recommended for multi-table views (it drives JOIN synthesis and cardinality inference).

.. code-block:: sql

   TABLES (
       o AS orders    PRIMARY KEY (id) COMMENT = 'Order transactions',
       c AS customers PRIMARY KEY (id) WITH SYNONYMS = ('clients', 'buyers')
   )

**Parameters:**

- ``<alias>``, a short name used to reference this table in all other clauses. Optional -- ``AS <table_name>`` may be omitted (``TABLES (orders PRIMARY KEY (id))``), in which case the alias defaults to the table name.
- ``<table_name>``, the physical table name. Supports catalog-qualified names (``catalog.schema.table``).
- ``( <query> )``, in place of ``<table_name>``: a query that defines the table. The alias is then required. See :ref:`Tables defined by a query <ref-create-inline-query>`.
- ``PRIMARY KEY (<column>, ...)``, optional. One or more columns forming the table's primary key. Used for JOIN synthesis and cardinality inference. This is semantic metadata, not a DuckDB constraint. Omit for fact tables that do not need to be join targets.
- ``COMMENT = '<text>'``, optional. A human-readable description of the table.
- ``WITH SYNONYMS = ('<synonym>', ...)``, optional. Alternative names for discoverability. May be written before or after ``COMMENT`` when both are present.
- ``[WITH] TAG (<tag_name> = '<value>', ...)``, optional. Name/value metadata tags. See :ref:`Tags <ref-create-tags>`.

**Optional: UNIQUE constraints:**

.. code-block:: sql

   TABLES (
       o AS orders PRIMARY KEY (id) UNIQUE (email)
   )

``UNIQUE (<column>, ...)`` declares additional unique constraints. Used for cardinality inference: if a relationship's FK columns match a UNIQUE constraint, the relationship is inferred as one-to-one.

**Optional: DISTINCT RANGE constraints:**

.. versionadded:: 0.19.0

.. code-block:: sql

   TABLES (
       p AS price_periods PRIMARY KEY (period_id)
           CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE
   )

``CONSTRAINT <name> DISTINCT RANGE BETWEEN <start> AND <end> EXCLUSIVE`` declares that each row of the table covers the half-open period from ``<start>`` (included) to ``<end>`` (excluded), and that the periods do not overlap. A :ref:`range relationship <ref-create-range-relationships>` needs it on its target. It comes after ``PRIMARY KEY`` and ``UNIQUE``, and a table can declare more than one, each with its own name. As with the other keys, the data is not checked against it.

The first table in the ``TABLES`` clause is the **base table** (the root of the relationship graph). All other tables must be reachable from the base table through declared relationships.

.. _ref-create-inline-query:

**Tables defined by a query:**

A logical table can be a SQL query instead of a physical table, as in Snowflake. Write the query in parentheses after ``AS``; the alias is required. The table's other keywords follow the closing parenthesis.

.. code-block:: sql

   TABLES (
       o AS orders PRIMARY KEY (id),
       customer_info AS (
           SELECT * FROM customer JOIN customer_address
               ON customer.c_cust_id = customer_address.ca_cust_id
       ) PRIMARY KEY (c_cust_id) WITH SYNONYMS = ('customer_details')
         COMMENT = 'Information about customers'
   )

Members on the table read the query's output columns (``customer_info.c_first_name``), and relationships and keys work as for a physical table. Every query of the view reads the table through its query, so it can join, filter or aggregate (``SELECT cust_id, SUM(amount) AS lifetime FROM orders GROUP BY cust_id``).

- The query is bound at ``CREATE``, like every logical table: a query DuckDB cannot bind refuses the ``CREATE``, naming the table's alias.
- Table names in the query resolve as they would in a DuckDB view body, each time the view is queried: a temporary table of the querying session first, then the schema the view was created in, whatever schema the querying session is in, and never as a CTE of the querying statement. So a temporary table created after the view shadows the schema table of the same name in that session. A physical ``TABLES`` entry is different: whether it names a temporary table is settled at ``CREATE``, so one created later does not change what the entry reads.
- The query is one query. It cannot hold a ``;`` or a prepared-statement parameter (``$1``, ``?``).
- ``DESCRIBE SEMANTIC VIEW`` shows the query in a ``DEFINITION`` row in place of the ``BASE_TABLE_*`` rows, and names the table by its alias. ``GET_DDL`` writes the query back in its parentheses. In YAML the table has ``definition:`` in place of ``table:`` (see :ref:`ref-yaml-format`).
- Comments in the query are not kept. In the DDL form they are blanked before the query is stored, like the rest of the ``CREATE`` text. The YAML form refuses a ``definition`` with a comment in it, and stores the query without the line break a ``|`` block ends in.


.. _ref-create-relationships:

RELATIONSHIPS
-------------

Declares FK/PK join paths between tables. Each entry names a relationship, specifies the FK columns on the "from" side, and references the target table alias.

.. code-block:: sql

   RELATIONSHIPS (
       order_customer AS o(customer_id) REFERENCES c,
       order_product  AS o(product_id)  REFERENCES p
   )

**Parameters:**

- ``<rel_name>``, optional, a unique name identifying this relationship. It may be a quoted identifier (``"Dep Airport"``), including one with spaces or an embedded ``""``. A relationship declared without one, as in ``orders(customer_id) REFERENCES customers``, gets a generated name of the form ``SYS_RELATIONSHIP_<id>``, as in Snowflake, which ``DESCRIBE SEMANTIC VIEW`` shows. Snowflake draws a new random id on every ``CREATE``; here the id comes from the entry's position, tables and columns, so re-creating the same view, or re-creating it from its ``GET_DDL`` or YAML export, gives the same name; declaring a relationship before it changes the name. ``GET_DDL`` and the YAML export leave a generated name out. A metric's ``USING`` cannot name a generated name (``relationship '...' in USING clause of metric '...' was declared without a name``): name the relationship when a metric's ``USING`` needs to pick it. *(Added in 0.20.0.)*
- ``<from_alias>``, the table alias containing the FK columns.
- ``(<fk_column>, ...)``, one or more FK column names on the "from" table.
- ``REFERENCES <to_alias> [(<ref_column>, ...)]``, the target table alias. Optionally specify which columns on the target table to join against. If omitted, the target's ``PRIMARY KEY`` columns are used. The JOIN ON clause is synthesized as ``from_alias.fk_column = to_alias.ref_column``. Columns that are not the target's ``PRIMARY KEY`` or a ``UNIQUE`` key make the relationship :ref:`many-to-many <ref-create-direct-many-to-many>`.

**ASOF relationships:**

.. versionadded:: 0.19.0

Write ``ASOF`` before one column of the ``REFERENCES`` list to join each row of the "from" table to the latest matching row of the target, as with an address history or a price list:

.. code-block:: sql

   TABLES (
       o AS orders           PRIMARY KEY (order_id),
       a AS customer_address PRIMARY KEY (cust_id, start_date)
   )
   RELATIONSHIPS (
       order_address AS o(cust_id, order_date) REFERENCES a(cust_id, ASOF start_date)
   )

Each order takes the address of its customer with the greatest ``start_date`` on or before its ``order_date``. The other column pairs must be equal, and the ``ASOF`` pair matches on ``o.order_date >= a.start_date``, as in Snowflake. An order with no such address, or with a ``NULL`` in any of its columns, keeps its row, with ``NULL`` for the address's dimensions. The query joins the target with DuckDB's ``ASOF LEFT JOIN``. :ref:`howto-asof-range` works through an example with data.

- At most one column of a relationship can be ``ASOF``, and it can be any column of the list.
- The two ``ASOF`` columns must be numbers, dates, times or timestamps, of types that compare. ``CREATE`` checks this against the tables.
- The referenced columns, or those other than the ``ASOF`` one, must be the target's ``PRIMARY KEY`` or a ``UNIQUE`` key, as in Snowflake: ``REFERENCES a (cust_id, ASOF start_date)`` takes a key on ``(cust_id, start_date)`` or on ``cust_id`` alone. Another relationship to non-key columns is :ref:`many-to-many <ref-create-direct-many-to-many>`, which an ``ASOF`` one can't be. The data is not checked against it, and the answer for data that breaks the key is not defined, as for any key here. If two target rows share a key and a start value, an order that matches them is joined to one of the two (Snowflake also picks one).
- An ``ASOF`` relationship is always many-to-one, whatever keys the "from" table declares, since many rows can match the same target row. A metric on the target is computed over the target's own rows, and grouping it by a dimension of the "from" table is refused as a :ref:`fan trap <howto-fan-traps>`.
- ``DESCRIBE`` writes the column in ``REF_KEY`` as ``{"type":"ASOF","column":"<column>"}``, ``GET_DDL`` writes the keyword back, and the YAML export writes the column's 0-based position in the list as ``asof``. A release of the extension older than 0.19.0 cannot read a view with an ``ASOF`` relationship.

.. _ref-create-range-relationships:

**Range relationships:**

.. versionadded:: 0.19.0

Write ``BETWEEN <start> AND <end> EXCLUSIVE`` as the ``REFERENCES`` list to join each row of the "from" table to the target row whose period holds its value, as with price periods or fiscal quarters:

.. code-block:: sql

   TABLES (
       e AS events        PRIMARY KEY (event_id),
       p AS price_periods PRIMARY KEY (period_id)
           CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE
   )
   RELATIONSHIPS (
       event_period AS e(event_ts) REFERENCES p(BETWEEN start_ts AND end_ts EXCLUSIVE)
   )

Each event takes the period with ``start_ts <= event_ts`` and ``event_ts < end_ts``, as in Snowflake. A ``NULL`` ``start_ts`` or ``end_ts`` leaves that side of the period open. An event with no such period, or with a ``NULL`` ``event_ts``, keeps its row, with ``NULL`` for the period's dimensions. See :ref:`howto-range` for an example with data.

- The relationship has one foreign-key column, and the ``REFERENCES`` list is the one ``BETWEEN`` item. Only half-open ranges (``EXCLUSIVE``) are accepted, and the start and end must be two different columns.
- The target must declare a ``DISTINCT RANGE`` constraint on the same two columns, in the same order, and, like any relationship target, a ``PRIMARY KEY`` or ``UNIQUE`` key. ``CREATE`` checks that the three columns compare.
- The data is not checked for overlapping periods, as in Snowflake. An event that falls in two periods is counted under each of them when grouped by the period, and once in a total that does not use the period table. A query that does join it, for a filter on a period dimension say, meets the event once per period. Snowflake gives the same answers, also when two overlapping periods share a label: grouped by that label or filtered on it, an event in both counts twice.
- A range relationship is always many-to-one, since many rows can fall in the same period. A metric on the target is computed over the target's own rows, and grouping it by a dimension of the "from" table is refused as a :ref:`fan trap <howto-fan-traps>`.
- ``DESCRIBE`` writes the range in ``REF_KEY`` as ``{"start_column":"<start>","end_column":"<end>","type":"RANGE"}`` and shows the table's constraint as a ``CONSTRAINT`` row, ``GET_DDL`` writes both back, and the YAML export writes the end column as ``range_end`` and the constraint under ``distinct_ranges``. A release of the extension older than 0.19.0 cannot read a view with a range relationship or a ``DISTINCT RANGE`` constraint.

.. _ref-create-bridge-relationships:

**Many-to-many relationships through a bridge:**

.. versionadded:: 0.19.0

A table that references two others links them many-to-many, as ``book_authors`` links books and authors. No new syntax is needed: declare the bridge's two relationships, as in Snowflake.

.. code-block:: sql

   TABLES (
       a  AS authors      PRIMARY KEY (author_id),
       b  AS books        PRIMARY KEY (book_id),
       ba AS book_authors PRIMARY KEY (book_id, author_id)
   )
   RELATIONSHIPS (
       ba_author AS ba(author_id) REFERENCES a,
       ba_book   AS ba(book_id)   REFERENCES b
   )

A metric on books can then be grouped or filtered by an author dimension, and the other way round. Each book counts once per group, never once per bridge row, as in Snowflake: a book with two French authors counts once for ``FR``, a book with a French and a British author counts under both, and a book with no author counts in the ``NULL`` group. With no dimension the total is the books' own. A filter on an author dimension keeps a book when any of its authors matches, and counts it once. :ref:`howto-many-to-many` works through an example with data.

- The bridge must reference the metric's table, or a table the metric's table reaches by many-to-one hops. A dimension on the bridge itself (``ba.role``), on the far table, or on a table past it (``authors`` to ``countries``) works, and so does one reached by a further one-to-many hop after the bridge, each book still counted once per group. A fact table works as a bridge too: ``sales`` referencing ``customers`` and ``products`` lets a customer count be grouped by product category.
- After a hop up the rule is the same, as in Snowflake: with ``reviews`` referencing ``books``, a review count by author country counts each review once per country its book's authors have, and a review of a book with no author, or of no book, in the ``NULL`` group.
- A table whose only relationship is the one to the metric's table is a plain child, not a bridge. Grouping by it counts the same way, each row of the metric's table once per group, and so does a path with two one-to-many hops or a sibling child after a hop up, as in Snowflake (see :ref:`howto-fan-detect`).
- A semi-additive metric whose ``NON ADDITIVE BY`` dimension is left out of the query can't be grouped across a bridge or any other fan-out, and the fan trap error says so.
- A window metric can be grouped across a bridge: it is computed over its inner metric's result, each book counted once per group. Its ``PARTITION BY`` and ``ORDER BY`` cannot name a dimension across the bridge, since a book has no single author country to order by; ``CREATE`` refuses one, as Snowflake does (see :ref:`howto-window-relationships`).
- The metric's table needs a ``PRIMARY KEY``, which each of its rows is counted once by. After a hop up that is the metric's own table, not the one the bridge references (``rv AS reviews PRIMARY KEY (review_id)``). A ``UNIQUE`` key is not enough, because it can hold more than one ``NULL``, and without a ``PRIMARY KEY`` the query is refused as a fan trap.
- Two bridges between the same two tables are accepted, but a query that crosses from one side to the other is refused, as in Snowflake: each row is paired with the other side through either bridge, and ``USING`` cannot pick one, since a metric's ``USING`` must name a relationship from the metric's own table. So is a query by a dimension on one bridge when the other side is reached through both. A query on one side, or a metric on a bridge by the other side, is answered. See :ref:`the error <err-multi-path>`.
- A query with only dimensions on the two sides lists the pairs the bridge holds, as in Snowflake: ``DIMENSIONS b.title, a.country`` reads ``book_authors`` and joins up to both, so an author with no book and a book with no author are not listed. A dimension on one table alone, such as ``b.title``, lists all of that table's values (see :ref:`Dimensions only <ref-sv-modes>`).

.. _ref-create-direct-many-to-many:

**Direct many-to-many relationships:**

.. versionadded:: 0.20.0

A relationship whose referenced columns are not the target's ``PRIMARY KEY`` or a ``UNIQUE`` key is many-to-many, as in Snowflake: each row of the "from" table matches every target row with its values. With several promotions rows per code, ``orders(promo_code) REFERENCES promotions(promo_code)`` matches each order with every promotion of its code. The target needs no key at all.

.. code-block:: sql

   TABLES (
       orders     AS m_orders PRIMARY KEY (order_id),
       promotions AS m_promotions
   )
   RELATIONSHIPS (
       orders_to_promotions AS orders(promo_code) REFERENCES promotions(promo_code)
   )

The answers are Snowflake's:

- A metric grouped by a dimension across the relationship counts each row of its table once for each value it matches. An order whose code has two ``Web`` rows and an ``Email`` row counts once under ``Web`` and once under ``Email``, so the groups can add up to more than the total. An order whose code no promotion has, or whose code is ``NULL``, counts in the ``NULL`` group: a ``NULL`` matches nothing, on either side. With no dimension across it the total is the orders' own.
- A filter across it keeps a row when any row it matches passes, and counts it once.
- A query with only dimensions lists the combinations that occur together, every join inner: an order that matches no promotion, or reaches no customer when a customer dimension is queried, is not listed.
- A ``FACTS`` query returns one row per combination of matching rows, not deduplicated, every join inner. When the other side is only in the ``WHERE`` clause, it returns one row for each row of the queried table that passes the filter.
- ``SHOW SEMANTIC DIMENSIONS ... FOR METRIC`` lists the dimensions across it for a metric on a table with a ``PRIMARY KEY``.
- The metric's table needs a ``PRIMARY KEY`` to count its rows once by, and so does a ``FACTS`` query's table when the other side is only in the filter. Without one the query is refused (:ref:`ref-err-many-to-many-key`), as in Snowflake (010933); a metric on the keyless ``promotions`` grouped by a customer dimension is refused, and one with no dimension across the relationship is answered.
- Two many-to-many relationships between the same tables are accepted, and a query across them is refused, as in Snowflake (000002, :ref:`err-multi-path`).
- ``CREATE`` refuses a dimension that references a dimension across it, and a window metric, fact or dimension whose window names one, as Snowflake does (010227): an order has no single channel.
- ``DESCRIBE``, ``GET_DDL`` and the YAML export show the relationship as written. A view with one is stored in format 4: 0.19.0 and 0.18.0 refuse to read it, while 0.17.0 and older open it without checking, so don't open such a database with them.

**Cardinality inference:**

The extension infers cardinality from the "from" table's constraints:

- If the FK columns match a ``PRIMARY KEY`` or ``UNIQUE`` constraint on the "from" table, the relationship is **one-to-one**, unless it is ``ASOF`` or a range relationship.
- If the referenced columns are not the target's ``PRIMARY KEY`` or a ``UNIQUE`` key, the relationship is **many-to-many** (see above), unless it is ``ASOF`` or a range relationship, whose referenced columns must be a key (for ``ASOF``, with or without the ``ASOF`` column).
- Otherwise, the relationship is **many-to-one** (the default).

Cardinality is used for :ref:`fan trap detection <howto-fan-traps>`.

**Validation rules:**

- The relationship graph must be acyclic and connected. A table may be referenced by several tables, in any ``TABLES`` order.
- Cycles are rejected: ``cycle detected in relationships: a -> b -> a``.
- Several named relationships from the **same** source table to the same target are allowed. This is the role-playing pattern (``dep_airport`` and ``arr_airport`` from ``flights`` to ``airports``); pick the path per metric with ``USING``.
- One target reached from two **different** source tables (a diamond: orders reach regions through customers and through stores) is accepted, as are two bridges between the same tables. A query that reaches a member's table from a metric's table by two paths is refused unless the metric's ``USING`` names the first relationship of one path, ``o.rev_by_store USING (o_store) AS SUM(amount)``, which the metric then follows, as in Snowflake. A query that reaches a member by no chain of relationships, and two ways, is refused whatever the ``USING``: a customer count by store (customers reach stores through orders and through regions), or pages by author country across two bridges (``book_authors`` and ``book_editors``). See :ref:`the error <err-multi-path>`.
- Relationship names must be unique within the view, whichever tables the relationships connect. Names are compared the way DuckDB compares identifiers (case-insensitively, quoted or not), so ``route`` and ``"ROUTE"`` are the same name: ``duplicate relationship name 'route'``. A role-playing pair that repeats a name gets this error too.
- Self-references (``from_alias`` equals ``to_alias``) are rejected.
- Every table must be reachable from the base table (the first table in ``TABLES``) through some chain of relationships, in either direction. An orphan table (declared in ``TABLES`` but not connected by any relationship), a base table with no relationship, two separate groups of related tables, and several tables with no ``RELATIONSHIPS`` clause at all are all rejected, naming the table that cannot be reached. A single-table view needs no relationships.

.. versionchanged:: 0.19.0

   A table referenced by several tables is accepted in any ``TABLES`` order.
   It used to be rejected ("diamond: ... is reachable from multiple tables")
   unless it was declared first.

.. versionchanged:: 0.14.0

   Duplicate relationship names and tables that cannot be reached from the base
   table are now rejected at ``CREATE``. Both used to be accepted: a repeated
   name made ``USING`` silently pick the first relationship declared with it,
   and an unreachable table made every query that needed it fail when bound.
   Relationship names are now matched the way DuckDB matches identifiers, and
   quoted relationship names work on role-playing relationships. Views stored
   by earlier versions keep loading.


.. _ref-create-variables:

VARIABLES
---------

.. versionadded:: 0.18.0

Declares named values that member expressions read, as in Snowflake. Each query can set a variable to a value of its own, and a variable the query leaves unset takes its default. Use one for a threshold, a rate or a reporting date that changes from one question to the next, so that one view answers all of them.

This is Snowflake's example, over a ``sales_data`` table holding the sales ``(1, 'West', 1000)``, ``(2, 'West', 2500)``, ``(3, 'East', 500)`` and ``(4, 'East', 3000)`` as ``(sale_id, region, amount)``:

.. code-block:: sql

   CREATE SEMANTIC VIEW sales_analysis
     TABLES (sales AS sales_data PRIMARY KEY (sale_id))
     VARIABLES (
       min_amount INTEGER DEFAULT 1000,
       multiplier DOUBLE := 1.0,
       target_region VARCHAR COMMENT 'the region to report on'
     )
     FACTS (sales.adjusted_amount AS amount * multiplier)
     DIMENSIONS (
       sales.region AS region,
       sales.sale_category AS CASE WHEN amount >= min_amount THEN 'HIGH' ELSE 'LOW' END
     )
     METRICS (
       sales.total_sales AS SUM(amount),
       sales.weighted_sales AS SUM(amount * multiplier),
       sales.adjusted_total AS SUM(sales.adjusted_amount)
     );

A query sets the variables in a ``VARIABLES`` clause at the end of :ref:`SEMANTIC_VIEW(...) <ref-sv-variables>`, or in the ``variables`` parameter of ``semantic_view()``:

.. code-block:: sql

   SELECT * FROM SEMANTIC_VIEW(
     sales_analysis
     DIMENSIONS region, sale_category
     METRICS weighted_sales
     WHERE region = target_region
     VARIABLES min_amount = 2000, target_region => 'West', multiplier = 1.5
   ) ORDER BY ALL;

.. code-block:: text

   ┌────────┬───────────────┬────────────────┐
   │ region │ sale_category │ weighted_sales │
   ├────────┼───────────────┼────────────────┤
   │ West   │ HIGH          │         3750.0 │
   │ West   │ LOW           │         1500.0 │
   └────────┴───────────────┴────────────────┘

Against ``min_amount = 2000``, West's 2500 sale is ``HIGH`` and its 1000 sale ``LOW``, and each is weighted by 1.5. Only the query's ``WHERE`` reads ``target_region``.

**Parameters:**

- ``<var_name>``, the variable's name: one identifier, with no table alias. Names are compared the way DuckDB compares identifiers, case-insensitively whether quoted or not.
- ``<data_type>``, optional. A DuckDB type. Every value the variable takes, whether a query sets it or it comes from the default, is cast to this type. Without a type, a value keeps its own type.
- ``DEFAULT <default_expression>``, optional. The value used when a query does not set the variable. It is an expression that each query evaluates, not a value fixed at ``CREATE``, so ``as_of DATE DEFAULT current_date`` is the date of the query. ``:=`` is a synonym for ``DEFAULT``; ``GET_DDL`` writes ``DEFAULT``.
- ``COMMENT [=] '<text>'``, optional. A description. It comes last in the entry.

**Where a variable can be read:**

A variable is read by its bare name in a fact, dimension or metric expression (derived metrics and a window metric's arguments and ``ORDER BY`` included), in a query's ``WHERE`` (``where_clause``), and in a query's :ref:`expression items <ref-sv-expression-items>`. It cannot be used in a window frame bound such as ``ROWS BETWEEN n PRECEDING AND CURRENT ROW``, and keys and relationships name columns, not variables.

An unqualified name is the variable, and a qualified name is the column. With a variable named ``amount``, ``SUM(sales.amount * amount)`` multiplies the column by the variable. So a variable named like a column changes what an unqualified reference to that column means in every member; qualify the column to keep reading it.

**Defaults and required variables:**

- A variable without a default must be set by every query of the view, as in Snowflake, even a query that asks for no member that reads it. Otherwise the query fails with ``variable '<name>' has no default, so the query must set it``.
- A query in :ref:`standard SQL <howto-standard-sql>` (``SELECT ... FROM sales_analysis GROUP BY ...``) cannot set variables. Every variable takes its default, so a view with a variable that has no default cannot be queried that way.
- A materialization that covers a member reading a variable, directly or through another member, is not used for routing, since its table was computed with values the query may not have. Other materializations of the view still route. See :ref:`ref-create-materializations`.

**Validation rules:**

- A variable cannot have the name of a fact, dimension or metric, and two variables cannot share a name.
- A variable cannot be a list, an array, a ``STRUCT``, ``MAP``, ``UNION``, ``VARIANT`` or ``JSON``. Snowflake likewise refuses ``VARIANT``, ``OBJECT`` and ``ARRAY``. A query can't set a variable to such a value either, even one declared with no type.
- A type is one type: its brackets must nest, and it cannot hold a subquery, a ``;`` or a prepared-statement parameter.
- A default is one expression. It cannot hold a subquery, a ``;`` or a prepared-statement parameter.
- ``CREATE`` binds each variable, as Snowflake checks it at ``CREATE``: the type must exist, and the default, cast to the type, must bind on its own, so it cannot read a column (``k INTEGER DEFAULT amount`` is refused).
- A variable cannot be used in a window frame bound.
- ``VARIABLES ()`` with no entries is refused.

See :ref:`ref-err-variables` for the messages.

**Introspection:**

:ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` lists each variable in ``VARIABLE`` rows, and :ref:`ref-get-ddl` and the :ref:`YAML form <ref-yaml-format-variable>` write the clause back. To report the type of a member that reads a variable, ``DESCRIBE`` and ``SHOW SEMANTIC DIMENSIONS`` / ``METRICS`` / ``FACTS`` take the variable as its default, as a query that leaves it unset sees it, or as a ``NULL`` of its type when it has no default. So ``weighted_sales`` above is ``DOUBLE``, the type of ``SUM(amount * multiplier)`` with a ``DOUBLE`` multiplier.


.. _ref-create-facts:

FACTS
-----

Declares named row-level expressions. Facts are inlined into metric expressions at expansion time.

.. code-block:: sql

   FACTS (
       li.net_price  AS li.extended_price * (1 - li.discount)
           COMMENT = 'Price after discount',
       PRIVATE li.internal_cost AS li.unit_cost * li.quantity,
       li.tax_amount AS li.net_price * li.tax_rate
           WITH SYNONYMS = ('tax', 'vat')
   )

**Parameters:**

- ``PRIVATE``, optional. When present, the fact cannot be queried directly via ``facts := [...]`` but can still be referenced in metric expressions.
- ``<alias>.<fact_name>``, the table alias and fact name, appearing **before** ``AS``. Facts are scoped to a single table. The fact name is what you query (``FACTS net_price``) and what ``DESCRIBE`` returns as the output column. As in Snowflake, the entry reads ``name AS expression`` -- the reverse of a plain SQL ``expression AS alias``.
- ``<row_level_expression>``, the SQL expression **after** ``AS``: any expression that operates on individual rows. Must not contain aggregate functions. A fact may be named after its own backing column (``s.unit_price AS s.unit_price``), giving a passthrough fact.
- ``COMMENT = '<text>'``, optional. A human-readable description.
- ``WITH SYNONYMS = ('<synonym>', ...)``, optional. Alternative names for discoverability.
- ``LABELS = (FILTER)``, optional. Declares the fact a :ref:`named filter <howto-annotations-filters>` -- a boolean-valued member meant for reuse in a query's :ref:`WHERE <ref-sv-pre-agg-filtering>`. Metadata only: it does not restrict querying, and the ``BOOLEAN`` requirement is enforced by DuckDB's binder at query time. ``FILTER`` is the only accepted label. Write it between the fact's name and ``AS``, as Snowflake does, or after the expression.
- ``[WITH] TAG (<tag_name> = '<value>', ...)``, optional. Name/value metadata tags. See :ref:`Tags <ref-create-tags>`.
- ``SAMPLE_VALUES ('<value>', ...)``, optional. Example values, metadata only. See :ref:`Cortex Analyst metadata <ref-create-cortex-metadata>`.

**Fact chaining:**

Facts can reference other facts by name. The extension resolves dependencies in topological order and inlines them recursively. Circular references between distinct facts are rejected at define time. A fact whose expression contains its *own* name (``s.unit_price AS s.unit_price``) is treated as a reference to the physical column, not a self-cycle.

**Validation rules:**

- Aggregate functions (``SUM``, ``COUNT``, ``AVG``, ``MIN``, ``MAX``, etc.) in fact expressions are rejected. An aggregate inside a subquery or with ``OVER`` (a windowed aggregate) is one value per row and is allowed. A fact holding a window function is computed over every row of its table, and a metric can aggregate it (see :ref:`window functions in facts and dimensions <ref-create-window-members>`). See :ref:`ref-error-messages`.
- A prepared statement parameter (``?``, ``$1``, ``$name``) in a fact expression is rejected; use one in the query's ``WHERE`` clause instead.
- Circular references between distinct facts are rejected (a fact referencing its own name resolves to the physical column).

**Reported data type:**

As with dimensions and metrics, ``CREATE`` records no output type for a fact. The ``data_type`` column reported by :ref:`SHOW SEMANTIC FACTS <ref-show-semantic-facts>` and :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` is worked out when that command runs: it is the type of the fact's expression over the current source columns. See :ref:`Reported Data Types <explanation-sf-data-types>`.


.. _ref-create-dimensions:

DIMENSIONS
----------

Declares named grouping expressions available for queries.

.. code-block:: sql

   DIMENSIONS (
       o.region   AS o.region COMMENT = 'Sales region',
       o.category AS o.category WITH SYNONYMS = ('product_category'),
       o.month    AS date_trunc('month', o.ordered_at)
   )

**Parameters:**

- ``PUBLIC``, optional. Accepted as an explicit no-op (dimensions are always public). ``PRIVATE`` is **not** allowed on a dimension and is rejected rather than silently downgraded. This matches Snowflake, whose grammar lists ``{ PRIVATE | PUBLIC }`` on a dimension but whose rule is that `"You cannot mark a dimension as private. Dimensions are always public." <https://docs.snowflake.com/en/sql-reference/sql/create-semantic-view>`_
- ``<alias>.<dim_name>``, the table alias and dimension name. The alias indicates which table the dimension comes from (used for join dependency resolution).
- ``<expression>``, any row-level SQL expression: no aggregate (outside a subquery or ``OVER``) and no prepared statement parameter. Can be a simple column reference (``o.region``) or a computed expression (``date_trunc('month', o.ordered_at)``). It can also name a dimension of another table, written ``<alias>.<dim_name>`` (see :ref:`dimension references <ref-create-dimension-references>`).
- ``COMMENT = '<text>'``, optional. A human-readable description.
- ``WITH SYNONYMS = ('<synonym>', ...)``, optional. Alternative names for discoverability.
- ``LABELS = (FILTER)``, optional. Declares the dimension a :ref:`named filter <howto-annotations-filters>` -- a boolean-valued member meant for reuse in a query's :ref:`WHERE <ref-sv-pre-agg-filtering>`. Metadata only: it does not hide the dimension from output, and the ``BOOLEAN`` requirement is enforced by DuckDB's binder at query time. ``FILTER`` is the only accepted label. Write it between the dimension's name and ``AS``, as Snowflake does, or after the expression.
- ``[WITH] TAG (<tag_name> = '<value>', ...)``, optional. Name/value metadata tags. See :ref:`Tags <ref-create-tags>`.
- ``SAMPLE_VALUES ('<value>', ...)``, ``IS_ENUM`` and ``WITH CORTEX SEARCH SERVICE <service_name> [USING <column>]``, optional. Cortex Analyst metadata. See :ref:`Cortex Analyst metadata <ref-create-cortex-metadata>`.


.. _ref-create-dimension-references:

**Dimensions of other tables.** As in Snowflake, a dimension, fact or metric can read a dimension of a table its own table references, directly or through other tables, written ``<alias>.<dimension>``, so the value is read along that path:

.. code-block:: sql

   DIMENSIONS (
       region.d_region_name     AS r_name,
       customer.d_customer_region AS region.d_region_name,
       orders.d_order_region    AS customer.d_customer_region,
       nation.d_region_lower    AS LOWER(region.d_region_name)
   )

``customer.d_customer_region`` is the name of the customer's region, and ``orders.d_order_region`` the region of the order's customer. A fact or metric reads one the same way: ``orders.customer_tiers AS COUNT(DISTINCT customer.d_tier)`` counts the tiers of the orders' customers, and ``orders.total AS SUM(orders.amount + customer.d_bonus)`` adds each order's customer's bonus. A bare name is never another table's member: ``COUNT(DISTINCT d_tier)`` on ``orders`` is refused when ``orders`` has no such column (Snowflake's 000904). A reference can sit inside an expression, and it can name a dimension that is itself a reference. The value is always read along the referencing dimension's own path: when orders reach regions through their customer and through their store, ``customer.d_customer_region`` is the customer's region in every query, also for a metric whose ``USING`` takes the store path. A query that would also need the store path's region, through a dimension on ``region`` itself, is refused, since one join to the table cannot follow both. ``DESCRIBE``, ``GET_DDL`` and the YAML export show the reference as written. ``CREATE`` refuses a reference to a dimension of a table that references the dimension's own table, such as a child table, since that dimension has no single value per row (Snowflake's 010214). It also refuses a reference to a table reached more than one way, such as a role-played table (Snowflake's 010227), and references that form a cycle. A metric on ``customer`` can't read a dimension of ``orders`` for the same reason (Snowflake's 010219). A view with such a dimension is stored in format 4, or format 5 when a fact or metric reads one: 0.19.0 and 0.18.0 refuse to read format 4, 0.18.0 to 0.21.0 refuse format 5, while 0.17.0 and older open either without checking, so don't open such a database with them. Unlike Snowflake, where the form is DDL-only, the YAML format accepts it too.

.. _ref-create-own-dimensions:

**Dimensions of the member's own table.** In a dimension, fact or metric, a name of a dimension of the member's own table, bare or written with the table, reads that dimension, not a column of that name, as in Snowflake:

.. code-block:: sql

   DIMENSIONS (
       o.region AS UPPER(region),          -- the column region
       o.label  AS region || '!',          -- the dimension: EAST!, WEST!
       o.code   AS LEFT(o.region, 1)       -- the dimension: E, W
   )
   METRICS (
       o.regions AS COUNT(DISTINCT region) -- the dimension
   )

A member's own name in its own expression is the column, so ``o.region AS UPPER(region)`` reads the column ``region``. Members that read each other in a circle are refused (Snowflake's 010224): ``o.region AS status, o.status AS region`` is a cycle, since each reads the other dimension. A window metric's ``PARTITION BY``, ``PARTITION BY EXCLUDING`` and ``ORDER BY`` names and a ``NON ADDITIVE BY`` name are dimensions too. ``SHOW SEMANTIC METRICS`` types a metric from the dimension it reads. A view where a member reads a dimension of its table that is not just the column of its name, or a fact or metric reads another table's dimension, is stored in format 5 (see above); opening a database restamps such a view stored by an earlier release. A dimension that is just its column (``o.status AS status``) reads the same either way.

.. versionchanged:: 0.22.0

   Before, a dimension's name in its own table's expressions read the column of that name, and a fact or metric could not read another table's dimension. A view whose dimension differs from the column it is named after returns different numbers where its other members read that name: re-check such views after upgrading. A stored view whose dimensions read each other's columns is now a cycle, and its queries are refused until it is re-created.

.. _ref-create-member-names:

**Member names.** A table's dimensions, facts and metrics share one namespace: two of its members may not have one name, of one kind or of two, compared the way DuckDB compares identifiers (``region``, ``REGION`` and ``"Region"`` are one name). Members of different tables may, as in Snowflake:

.. code-block:: sql

   DIMENSIONS (
       o.region AS o.region,    -- the region an order ships to
       c.region AS c.region     -- the region a customer lives in
   )
   METRICS (
       o.order_count AS COUNT(*),
       c.order_count AS COUNT(o.o_id),
       per_customer  AS o.order_count / c.order_count
   )

A table's own expressions read a bare name as that table's member, so ``SUM(amount)`` on ``o`` reads ``o``'s fact ``amount`` when another table also has one, a metric reads its table's metric, and a dimension name reads its table's dimension (see :ref:`own-table dimensions <ref-create-own-dimensions>`). Anywhere else, the name is written with its table, as two parts: ``o.region`` or ``"o"."region"``, never ``"o.region"``, which names no member. A derived metric or a materialization that names a shared name bare is refused (Snowflake's 000904), as is a query (see :ref:`ref-sv-name-resolution`). A materialization's table has one column per member name, so one materialization cannot list two members of one name (``o.region`` and ``c.region``); give each its own. A derived metric's name may be no table member's name. ``SHOW``, ``DESCRIBE`` and ``GET_DDL`` list each member under its own table, as declared. A view where two tables share a name is stored in format 5: 0.18.0 to 0.21.0 refuse to read it, while 0.17.0 and older open it without checking, so don't open such a database with them.

.. versionchanged:: 0.22.0

   Before, every dimension, fact and metric name was unique in the view.

.. _ref-create-keyword-member-names:

**Members named after SQL keywords.** A member can take a SQL keyword as its name, such as ``order``, ``by`` or ``when``: ``o.order AS o.order_id``. Inside an expression, the bare word still means the keyword wherever SQL reads it as one, so the ``ORDER BY`` of ``PERCENTILE_DISC(0.9) WITHIN GROUP (ORDER BY o.amount)`` and the ``WHEN`` of a ``CASE`` are left alone. To read the member in an expression, quote it: ``"order" + 1`` or ``o."order"``. A query item that is only the name, ``dimensions := ['order']``, names the member.

.. code-block:: sql

   DIMENSIONS (
       o.order      AS o.order_id,
       o.next_order AS "order" + 1     -- reads the dimension
   )
   METRICS (
       o.p90 AS PERCENTILE_DISC(0.9) WITHIN GROUP (ORDER BY o.amount)   -- ORDER BY is the keyword
   )

.. versionchanged:: 0.22.2

   A dimension named after a keyword was read at the keyword in its table's other expressions in 0.22.0 and 0.22.1, and a fact in every earlier release, so ``CREATE`` failed with a parser error.

.. _ref-create-window-members:

**Window functions in facts and dimensions.** As in Snowflake, a fact or a dimension can hold a window function. Its value is computed over every row of its table, before the query's ``WHERE``:

.. code-block:: sql

   FACTS (
       sales.total_units         AS SUM(units) OVER (),
       sales.revenue_by_category AS SUM(revenue) OVER (PARTITION BY category),
       sales.region_revenue      AS SUM(revenue) OVER (PARTITION BY st.region)
   )
   DIMENSIONS (
       sales.units_rank    AS ROW_NUMBER() OVER (ORDER BY units),
       sales.prev_category AS COALESCE(LAG(category) OVER (ORDER BY id), 'none')
   )
   METRICS (
       sales.sum_cat_rev AS SUM(revenue_by_category)
   )

A query filtered on ``sales.category = 'A'`` still gets each sale's rank among all the sales, and ``total_units`` is the total of every sale. A query can group by a window dimension, filter on a window fact or dimension, and a metric, declared or written in the query (``METRICS MAX(units_rank)``), can aggregate a window fact or dimension. A window fact or dimension can read a table its own table references, directly or through other tables (``PARTITION BY st.region``, ``st`` being the store each sale references), also across an ASOF or range relationship, which is joined for it, and it can read another window fact. ``CREATE`` refuses one that reads a table that references its own, such as a child table, which has no single value per row of it, or a table reached more than one way. ``DESCRIBE``, ``GET_DDL`` and the YAML export show the expression as written.

.. versionchanged:: 0.20.0

   A metric over a window fact, a window fact that reads another table's dimension, and a window dimension on a table a metric's table references were refused at ``CREATE`` or failed at query time, and a window dimension's value was computed over the rows left after the ``WHERE``.

.. _ref-create-lod:

**Level-of-detail (LOD) expressions.**

.. versionadded:: 0.20.0

As in Snowflake, a fact, a dimension or an aggregate call in a metric can be an aggregate computed at another grain: an aggregate over the view's facts and dimensions, followed by ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS (...)`` and the dimensions or facts it names, each written as ``<table>.<name>``:

- ``FIXED DIMENSIONS (d, ...)`` computes it at those dimensions, whatever the query groups by. ``FIXED DIMENSIONS ()`` is the grand total.
- ``INCLUDE DIMENSIONS (d, ...)`` computes it at the query's dimensions plus those.
- ``EXCLUDE DIMENSIONS (d, ...)`` computes it at the query's dimensions minus those. One the query doesn't group by has no effect.

An LOD fact or dimension has no table prefix, and neither does a metric that reads one:

.. code-block:: sql

   FACTS (
       orders_per_customer AS COUNT(orders.order_id) FIXED DIMENSIONS (customers.customer_id),
       grand_total_revenue AS SUM(orders.order_amount) FIXED DIMENSIONS ()
   )
   DIMENSIONS (
       orders_by_region AS COUNT(orders.order_id) FIXED DIMENSIONS (customers.region)
   )
   METRICS (
       avg_orders_per_customer AS AVG(orders_per_customer),
       pct_of_total            AS SUM(orders.order_amount) / AVG(grand_total_revenue),
       avg_orders_inline       AS AVG(COUNT(orders.order_id) FIXED DIMENSIONS (customers.customer_id)),
       avg_customer_revenue    AS AVG(SUM(orders.order_amount) INCLUDE DIMENSIONS (customers.customer_id)),
       pct_of_region_revenue   AS SUM(orders.order_amount) / AVG(SUM(orders.order_amount) EXCLUDE DIMENSIONS (orders.category))
   )

The answers are Snowflake's:

- A ``FIXED`` value is computed over every row of the table it aggregates, with the tables it references left-joined, before the query's ``WHERE``. A filter decides which rows are left, not what the value counts.
- An ``INCLUDE`` or ``EXCLUDE`` value is computed over the rows the query's ``WHERE`` keeps. A query can read one only in ``METRICS``, inside an aggregate: not in ``DIMENSIONS``, ``FACTS`` or ``WHERE``. Beside one, a query can't group by an expression item or group or filter by an LOD dimension (:ref:`ref-err-lod-query`). Grouped or filtered by a table below the aggregated one, such as returns below orders, the value is computed over that table's rows, each joined up to the aggregated table, or beside a plain metric on the aggregated table over its rows, each once per group (see :ref:`howto-lod-child`). Across a diamond the value follows the path the relationship names pick, and a query that also groups or filters by a table on the other path is refused (see :ref:`howto-lod-diamond`). An ``EXCLUDE`` value is listed for every group a query of its dimensions lists, also one with no rows of the aggregated table.
- A metric over an LOD fact counts each fixed-grain value once per group: an average of ``orders_per_customer`` by region averages the region's customers, each once. Grouped by an order dimension, each customer counts once in each group its orders are in. An aggregate call that reads an LOD expression reads only it, with constants and variables; other calls of the same metric read the tables' facts and dimensions, as ``SUM(orders.order_amount)`` in ``pct_of_total``.
- A query can group and filter by an LOD dimension, and aggregate an LOD fact in an expression item (``METRICS AVG(orders_per_customer)``). Alone in ``FACTS``, an LOD fact returns one row per fixed-grain value; beside a fact or dimension of the table it aggregates, one row per row of that table.
- ``SHOW SEMANTIC DIMENSIONS ... FOR METRIC`` lists for a metric over an LOD expression every dimension it can be grouped by.
- A ``NULL`` fixed-dimension value is one value, where Snowflake reads the LOD value as ``NULL`` in some queries (see :ref:`howto-lod-nulls`).

``CREATE`` refuses, as Snowflake does (:ref:`ref-err-lod-rule`): a member with a table prefix that holds or reads an LOD expression; an LOD expression that reads another, that is not one aggregate over facts and dimensions, or whose ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS`` list an expression, an LOD expression or a name the view doesn't define; a metric that reads an LOD expression outside an aggregate call, two in one call, or another member in the same call; an LOD expression whose table doesn't reference the tables its dimensions read, or reaches one by more than one path; and a materialization covering an LOD expression or a metric that reads one. A query that reads an LOD expression across a :ref:`direct many-to-many relationship <ref-create-direct-many-to-many>` is refused (:ref:`ref-err-lod-many-to-many`, Snowflake's 010959). ``DESCRIBE`` shows an LOD fact or dimension with no table, its aggregate as its ``EXPRESSION`` and its dimensions in a ``FIXED_DIMENSIONS``, ``INCLUDE_DIMENSIONS`` or ``EXCLUDE_DIMENSIONS`` row; ``GET_DDL`` and the YAML export write it as written. A view with one is stored in format 4: 0.19.0 and 0.18.0 refuse to read it, while 0.17.0 and older open it without checking, so don't open such a database with them. See :ref:`howto-lod`.

.. note::

   **Column qualification in expressions.** The ``<alias>.<dim_name>`` on the left of ``AS`` (the logical name) must always carry its table-alias prefix. Column references *inside the expression* on the right of ``AS`` may be either qualified (``o.region``) or unqualified (``region``). As in Snowflake, an unqualified column is a column of the member's own table: ``ap.airport_count AS COUNT(code)`` counts the airports' ``code`` in every query, even one that also joins another table with a ``code`` column. The same rule applies to ``METRICS`` and ``FACTS`` expressions. An unqualified column that belongs only to *another* table is refused at ``CREATE`` (:ref:`ref-err-bare-column`); to use it, define a fact on that table and reference the fact. An unqualified name that is a variable, a dimension or a fact of the same table, or (in a metric, outside an aggregate call) another metric on the same table is that member, not a column (see :ref:`own-table dimensions <ref-create-own-dimensions>`), except that a fact on *another* table does not take over a column of the member's own table: beside ``c.amount AS c.credit``, ``o.rev AS SUM(amount)`` sums ``o.amount``; write ``c.amount`` to name the fact. A member's own name in its own expression is its column: ``li.qty AS qty`` and ``o.amount AS SUM(amount)`` read ``li.qty`` and ``o.amount``. A field or method read off an own column follows the same rule: ``s.a``, ``m.day`` and ``txt.upper()`` read the member's own ``s``, ``m`` and ``txt``, unless ``s``, ``m`` or ``txt`` is a table alias of the view, in which case the name is that table's column, as in DuckDB. Re-creating a view made by an earlier release unchanged, with ``CREATE OR ALTER``, keeps its materializations.

   .. versionchanged:: 0.19.0

      Before 0.19.0 an unqualified column was resolved against every table the query joined, so a column name two joined tables shared raised ``Ambiguous reference to column name``. ``CREATE`` now records each table's columns, which is how the expansion knows a member's own ones. A view created by an earlier release has no such record and keeps the old behaviour until it is created again (``CREATE OR REPLACE`` or ``CREATE OR ALTER``).

**Validation rules:**

- Dimension names must be unique within the view (case-insensitive, quoted or not -- DuckDB treats double-quoted identifiers as case-insensitive too). For example, ``region`` and ``Region`` cannot both appear in the same ``DIMENSIONS`` clause. See :ref:`ref-err-name-uniqueness`.
- A dimension name cannot collide with any metric name (case-insensitive, quoted or not -- DuckDB treats double-quoted identifiers as case-insensitive too). See :ref:`ref-err-name-uniqueness`.
- An aggregate function in the expression is rejected, unless it is inside a subquery or windowed with ``OVER``: a query groups by a dimension. So is a prepared statement parameter. See :ref:`ref-error-messages`.
- The table alias that qualifies the dimension name must be declared in ``TABLES``, in any case (``o`` or ``O`` for alias ``o``). This applies to a single-table view too: ``x.foo`` in a view whose only table is ``o`` is rejected with ``unknown source table 'x'; did you mean 'o'?`` (since v0.14.0; earlier versions accepted it). Metrics follow the same rule.

  .. note::

     A *quoted* qualifier (``"O".region`` for alias ``o``) is currently accepted only in a single-table view. In a view with several tables, ``CREATE`` rejects it with ``unknown source table '"O"'`` even though DuckDB treats ``"O"`` as the same identifier as ``o``; facts reject it in every view. Write the qualifier unquoted. This is a known limitation.

**Reported data type:**

``CREATE`` does not record an output type for a dimension, and no surface can declare one: the DDL grammar above has no clause for it, and the YAML ``output_type`` field was withdrawn because :ref:`ref-get-ddl` could not carry it (a restored view silently lost the cast). To force a type, write the cast into the expression (``CAST(o.code AS VARCHAR)``).

The ``data_type`` column reported by :ref:`SHOW SEMANTIC DIMENSIONS <ref-show-semantic-dimensions>` and :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` is worked out when that command runs, the same way :ref:`semantic_view() <ref-semantic-view-function>` types its output columns when a query is bound. It therefore always matches the type a query returns, and follows a source column whose type changes after ``CREATE``. See :ref:`Reported Data Types <explanation-sf-data-types>`.

.. versionchanged:: 0.10.0

   The define-time inference pass was removed, and ``data_type`` was empty for
   new views.

.. versionchanged:: 0.14.0

   ``data_type`` is worked out when the ``SHOW`` / ``DESCRIBE`` command runs,
   so it is populated again, also for views created by v0.10.0 to v0.13.0.


.. _ref-create-metrics:

METRICS
-------

Declares named aggregation expressions, derived metrics, semi-additive metrics, and window metrics.

**Clause order.** A metric entry reads ``[ PRIVATE ] <alias>.<name> [ USING (...) ] [ NON ADDITIVE BY (...) ] AS <expr>``. Both ``USING`` and ``NON ADDITIVE BY`` belong **before** ``AS``, never after it. Writing either after ``AS`` is rejected at define time -- ``CREATE`` fails with an error naming the misplaced clause rather than absorbing it into the aggregate expression, where its meaning would be silently lost. Wrapping the expression in parentheses does not change this.

**Base metrics** (with table alias, containing aggregate functions):

.. code-block:: sql

   METRICS (
       o.revenue     AS SUM(o.amount) COMMENT = 'Total revenue',
       o.order_count AS COUNT(*) WITH SYNONYMS = ('num_orders')
   )

**Derived metrics** (no table alias, referencing other metric names):

.. code-block:: sql

   METRICS (
       li.revenue AS SUM(li.net_price),
       li.cost    AS SUM(li.unit_cost),
       profit     AS revenue - cost,
       margin     AS profit / revenue * 100
   )

A derived metric is an unqualified name (no table alias) whose expression combines other metrics. ``USING``, ``NON ADDITIVE BY``, and ``OVER`` apply only to qualified (``alias.name``) metrics and are rejected on derived metrics.

**USING clause** (for role-playing dimensions):

.. code-block:: sql

   METRICS (
       f.departures USING (dep_airport) AS COUNT(*),
       f.arrivals   USING (arr_airport) AS COUNT(*)
   )

**Metrics over metrics on the same table.** A table-qualified metric's expression
can name other metrics on its own table, bare or qualified (``f.flight_count`` or
``flight_count``), as in Snowflake, where an expression "can refer to base table
columns or other expressions on the same logical table". The referenced metric's
aggregate is computed as part of the referencing metric, through the
referencing metric's own ``USING`` path. This is how Snowflake writes one metric
per role:

.. code-block:: sql

   METRICS (
       f.flight_count AS COUNT(*),
       f.departures   USING (dep_airport) AS f.flight_count,
       f.arrivals     USING (arr_airport) AS f.flight_count
   )

A name inside a call to a built-in aggregate (its arguments, ``FILTER`` and
``WITHIN GROUP``) is still a column: ``SUM(f.seats)`` sums the column ``seats``
even when a metric named ``seats`` exists. So is a lambda parameter. A name
inside a call to an aggregate from an extension or a macro is read like any
other name, as fact references are. The referenced metric must be a plain one: ``CREATE`` refuses a reference
to a window metric, a semi-additive metric, or a metric with ``USING`` of its own
(give the ``USING`` to the metric written over it instead), and a cycle of such
references. A window metric's expression keeps its own rules.

.. versionadded:: 0.18.0

**PRIVATE metrics:**

.. code-block:: sql

   METRICS (
       PRIVATE o.raw_total AS SUM(o.amount),
       net_total AS raw_total * 0.9
   )

**Semi-additive metrics** (with ``NON ADDITIVE BY``):

.. code-block:: sql

   METRICS (
       a.total_balance NON ADDITIVE BY (report_date) AS SUM(a.balance)
   )

When a query does not include the non-additive dimension, the extension generates a CTE with ``RANK`` to select the snapshot rows per group before aggregating (rows tied at the snapshot ordering value all aggregate). The default (ascending) direction selects the latest snapshot; ``DESC`` selects the earliest. When the non-additive dimension is included in the query, the metric behaves as a standard additive metric.

See :ref:`howto-semi-additive` for details.

**Window metrics** (with ``OVER`` clause):

Window metrics wrap another metric in a SQL window function. The ``OVER`` clause supports two mutually exclusive partitioning modes:

``PARTITION BY EXCLUDING`` computes the partition set dynamically at query time as "all queried dimensions minus the excluded ones." The partition changes depending on which dimensions are requested:

.. code-block:: sql

   METRICS (
       s.total_qty AS SUM(s.quantity),
       s.rolling_avg AS
           AVG(total_qty) OVER (PARTITION BY EXCLUDING date
               ORDER BY date NULLS LAST
               RANGE BETWEEN INTERVAL '6 days' PRECEDING AND CURRENT ROW)
   )

``PARTITION BY`` (without ``EXCLUDING``) specifies an explicit, fixed set of partition dimensions. The partition set is always exactly the listed dimensions, regardless of what other dimensions are queried:

.. code-block:: sql

   METRICS (
       s.total_qty AS SUM(s.quantity),
       s.store_avg AS
           AVG(total_qty) OVER (PARTITION BY store ORDER BY date NULLS LAST)
   )

With neither, the window runs over every row of the result, as in Snowflake: ``SUM(total_qty) OVER (ORDER BY date)`` is a running total across the whole result.

See :ref:`howto-window-metrics` for details on both modes.

.. warning::

   ``NON ADDITIVE BY`` and ``OVER`` cannot be combined on the same metric. A metric is either semi-additive or a window metric, not both.

**Parameters:**

- ``PRIVATE``, optional. When present, the metric cannot be queried directly but can be referenced by derived metric expressions.
- ``<alias>.<metric_name>``, table alias and metric name for base metrics.
- ``<metric_name>``, name only (no alias) for derived metrics.
- ``USING (<rel_name>, ...)``, optional. Specifies which named relationship(s) this metric traverses. Used to disambiguate when a dimension comes from a role-playing table.
- ``NON ADDITIVE BY (<dim_name> [ASC|DESC] [NULLS FIRST|NULLS LAST], ...)``, optional. Declares the metric as semi-additive, specifying which dimensions trigger snapshot selection.
- ``<aggregate_expression>``, for base metrics: any expression containing aggregate functions.
- ``<expression>``, for derived metrics: an expression referencing other metric names (no aggregate functions).
- ``<window_func>(<inner_metric>, ...) OVER (...)``, for window metrics: wraps another metric in a window function.
- ``COMMENT = '<text>'``, optional. A human-readable description.
- ``WITH SYNONYMS = ('<synonym>', ...)``, optional. Alternative names for discoverability.
- ``[WITH] TAG (<tag_name> = '<value>', ...)``, optional. Name/value metadata tags. See :ref:`Tags <ref-create-tags>`.

**Validation rules:**

- Metric names must be unique within the view (case-insensitive, quoted or not -- DuckDB treats double-quoted identifiers as case-insensitive too), across both base and derived metrics. See :ref:`ref-err-name-uniqueness`.
- A metric name cannot collide with any dimension name (case-insensitive, quoted or not -- DuckDB treats double-quoted identifiers as case-insensitive too). See :ref:`ref-err-name-uniqueness`.
- Derived metrics must not contain aggregate functions.
- A prepared statement parameter (``?``, ``$1``, ``$name``) in a metric expression, or in a window metric's arguments, ``ORDER BY`` or frame, is rejected. See :ref:`ref-error-messages`.
- Circular derived metric references are rejected.
- ``USING`` relationship names must match declared relationships. Names match the way DuckDB matches identifiers: case-insensitively, whether or not they are quoted, so ``USING (dep_airport)`` names a relationship declared as ``"Dep_Airport"``. Two relationships whose names differ only in case or quoting (``dep`` and ``"dep"``) are the same name. A name keeps its parts, though: the quoted ``"x.y"`` is one identifier containing a dot, so it is a different name from the two-part ``x.y`` (which ``"x"."y"`` also spells).
- ``NON ADDITIVE BY`` dimension names must match declared dimensions.
- Window metric inner metric name must match a declared metric, and that metric cannot itself be a window metric.
- Window metric ``EXCLUDING`` dimension names must match declared dimensions.
- Window metric ``PARTITION BY`` dimension names must match declared dimensions.
- Window metric ``ORDER BY`` dimension names must match declared dimensions.
- A bare name among those dimensions must be on the window metric's own table; another table's is written ``alias.name``. Each must be on the table its inner metric aggregates or on a table that table references along one chain of relationships, as in Snowflake (see :ref:`howto-window-relationships`).
- A window metric's inner metric cannot have ``USING`` (Snowflake's 010905). A window metric with ``USING`` of its own must have its inner metric on its own table.
- A window frame, or an order-sensitive function (``LAG``, ``LEAD``, ``FIRST_VALUE``, ``ROW_NUMBER``, ``RANK`` and the like), needs an ``ORDER BY``.
- These window checks run at ``CREATE``, ``CREATE OR ALTER`` and YAML import; a view created by 0.18.0 that breaks one keeps loading and answering.
- ``NON ADDITIVE BY`` and ``OVER`` cannot both appear on the same metric.
- ``OVER`` cannot appear on a derived metric (one without a table alias). Only qualified metrics (``alias.name``) can use ``OVER``.

**Reported data type:**

As with dimensions, ``CREATE`` does not record an output type for a metric. The ``data_type`` column reported by :ref:`SHOW SEMANTIC METRICS <ref-show-semantic-metrics>` and :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` is worked out when that command runs and is the type of the aggregate, not of its input: ``COUNT`` is ``BIGINT``, ``AVG`` is ``DOUBLE``, and ``SUM`` of an integer column is ``HUGEINT``, as DuckDB types the aggregate and :ref:`semantic_view() <ref-semantic-view-function>` returns it. See :ref:`Reported Data Types <explanation-sf-data-types>`.


.. _ref-create-materializations:

MATERIALIZATIONS
-----------------

.. versionadded:: 0.7.0

Declares named materializations that map pre-aggregated tables to the dimensions and metrics they cover. When a query's requested dimensions and metrics exactly match a materialization, the extension routes to the pre-aggregated table instead of expanding raw sources.

.. code-block:: sql

   MATERIALIZATIONS (
       region_agg AS (
           TABLE revenue_by_region,
           DIMENSIONS (region),
           METRICS (revenue, order_count)
       ),
       global_agg AS (
           TABLE global_totals,
           METRICS (revenue)
       )
   )

**Parameters:**

- ``<mat_name>``, a unique name identifying this materialization.
- ``TABLE <table_name>``, the physical table containing pre-aggregated data. Supports catalog-qualified names (``catalog.schema.table``). The table is not validated for existence at define time (it may be created later by external tools like dbt).
- ``DIMENSIONS (<dim_name>, ...)``, optional. Dimension names from the view's ``DIMENSIONS`` clause that the materialization table covers.
- ``METRICS (<metric_name>, ...)``, optional. Metric names from the view's ``METRICS`` clause that the materialization table covers.

A name in either list may carry its table (``o.region``), as in a query, and a name two tables share must (see :ref:`member names <ref-create-member-names>`). The table has one column per member, named as the member is declared, so one materialization cannot list two members of one name, such as ``o.region`` and ``c.region``.

.. versionchanged:: 0.22.0

   A name in ``DIMENSIONS`` or ``METRICS`` may carry its table.

At least one of ``DIMENSIONS`` or ``METRICS`` must be specified in each materialization entry.

**Routing behavior:**

- Routing uses **exact match**: both the dimension set and metric set must exactly equal the query's requested sets (case-insensitive comparison).
- Materializations are scanned in **definition order**; the **first match wins**.
- Semi-additive metrics (``NON ADDITIVE BY``) and window metrics (``OVER``) are **always excluded** from routing.
- A materialization that covers a member reading a :ref:`variable <ref-create-variables>`, directly or through another member, is never used: its table was computed with values the query may not have. Other materializations still route.
- When no match is found, the extension falls back to standard expansion.

See :ref:`howto-materializations` for a detailed guide.

**Validation rules:**

- Materialization names must be unique within a view.
- Dimension names must match declared dimensions in the view's ``DIMENSIONS`` clause.
- Metric names must match declared metrics in the view's ``METRICS`` clause.
- Each materialization must specify at least one of ``DIMENSIONS`` or ``METRICS``.


.. _ref-create-from-yaml:

FROM YAML
---------

.. versionadded:: 0.7.0

Creates a semantic view from a YAML definition instead of the keyword body. Two forms are supported:

**Inline YAML (dollar-quoted):**

.. code-block:: duckdb-sql

   CREATE SEMANTIC VIEW order_metrics FROM YAML $$
   tables:
     - alias: o
       table: orders
       pk_columns:
         - id
   dimensions:
     - name: region
       expr: o.region
       source_table: o
   metrics:
     - name: revenue
       expr: SUM(o.amount)
       source_table: o
   $$;

The YAML content is enclosed in dollar-quote delimiters. Tagged dollar-quoting (``$yaml$...$yaml$``) is also supported.

**YAML from file:**

.. code-block:: sql

   CREATE SEMANTIC VIEW order_metrics FROM YAML FILE '/path/to/definition.yaml';

The file path must be single-quoted. DuckDB reads the file contents and parses as YAML.

See :ref:`howto-yaml-definitions` for a detailed workflow guide.

**YAML size limit:** YAML definitions are capped at 1 MiB. Definitions exceeding this limit are rejected with an error.


.. _ref-create-from-ossie-yaml:

FROM OSSIE YAML
---------------

.. versionadded:: 0.22.0

Creates a semantic view from an `Apache Ossie <https://github.com/apache/ossie>`_ document (formerly Open Semantic Interchange, OSI), the vendor-neutral semantic model format that :ref:`READ_OSSIE_YAML_FROM_SEMANTIC_VIEW <ref-read-ossie-yaml>` writes and Snowflake and dbt Core read and write. Snowflake's counterpart is ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML``.

.. code-block:: duckdb-sql

   CREATE SEMANTIC VIEW sales FROM OSSIE YAML FILE 'sales.ossie.yaml';

   CREATE SEMANTIC VIEW sales FROM OSSIE YAML $$
   version: 0.1.1
   semantic_model:
     - name: sales
       datasets:
         - name: orders
           source: orders
           primary_key: [id]
           fields:
             - name: region
               expression: {dialects: [{dialect: ANSI_SQL, expression: region}]}
               dimension: {}
       metrics:
         - name: revenue
           expression: {dialects: [{dialect: ANSI_SQL, expression: SUM(orders.amount)}]}
   $$;

The document may be YAML or JSON (which is YAML), up to 1 MiB, in Ossie 0.1.1 or the unreleased 0.3.0 draft (``version: 0.3.0.dev0``, experimental, as for the export). A 0.1.1 document with several semantic models must have one named like the view, ignoring ASCII case. ``OR REPLACE``, ``IF NOT EXISTS``, ``OR ALTER`` and a view ``COMMENT = '...'`` before ``FROM`` work as for the other forms, and the view is checked as any ``CREATE`` checks it, each member bound against its table included.

How the document becomes a view:

.. list-table::
   :header-rows: 1
   :widths: 30 70

   * - Ossie
     - Semantic view
   * - Dataset
     - A table, aliased by the dataset's name. A ``source`` that reads as a query (``SELECT``, ``WITH``, ``FROM``, ``VALUES`` or a parenthesis first) is a :ref:`table defined by a query <ref-create-inline-query>`. ``primary_key`` and ``unique_keys`` are its keys; in 0.3.0 they name fields, each read as the one column its expression names.
   * - Field
     - A dimension when it has ``dimension``, a fact otherwise, on its dataset's table. ``label: filter`` makes it a named filter. ``is_time`` and other labels are not kept.
   * - Metric
     - A 0.3.0 dataset metric is on its dataset's table. A model metric is on the table this extension's export names for it, and otherwise on the one dataset whose columns it aggregates (``SUM(orders.amount)``), as dbt Core writes table metrics. Any other model metric (one with no aggregate, one over two datasets, a window or LOD one) is a derived metric on no table.
   * - Relationship
     - ``from (from_columns) REFERENCES to (to_columns)``. A 0.3.0 ``OneToMany`` relationship is read the other way round, ``OneToOne`` is kept.
   * - Expression
     - The first of the ``DUCKDB`` dialect (0.3.0), ``ANSI_SQL``, 0.3.0's portable ``sql``, ``SNOWFLAKE``, ``DATABRICKS``, used as written.
   * - ``description``, ``ai_context``
     - ``COMMENT``; synonyms from ``ai_context.synonyms``; the model's ``ai_context`` text, or its ``instructions``, as the SQL-generation instructions.
   * - This extension's entry (``COMMON`` / ``duckdb_semantic_views`` in 0.1.1, ``DUCKDB`` / ``semantic_views`` in 0.3.0)
     - Everything else the export wrote, under the :ref:`native YAML format's <ref-yaml-format>` keys.
   * - ``SNOWFLAKE`` entries
     - What Snowflake's export keeps there: a dataset's table metrics, synonyms, tags, sample values, ``private_access`` (``PRIVATE``), ``DISTINCT RANGE`` constraints and the model's SQL-generation instructions. Other vendors' entries are not read.

Names that are not plain identifiers, such as ``Ship To``, are quoted (``"Ship To"``).

This extension's export reads back as the view it came from, in both versions. The members of one kind come back grouped by table, since Ossie lists fields and metrics under their dataset.

``CREATE`` refuses a document a view cannot hold, with the reason. The common ones:

- One name for two members of one dataset, such as a field and a dataset metric. A name on two datasets is fine: each is its table's member.
- A relationship with no columns, as Snowflake writes a range relationship.
- An expression in no dialect DuckDB reads, such as ``MDX`` only.
- A model metric that aggregates more than one dataset's columns, or columns it doesn't qualify with a dataset (a derived metric cannot aggregate).
- An unsupported ``version``.

Inside the file form's errors, the reason follows ``FROM OSSIE YAML FILE failed:``. See :ref:`howto-ossie-import`.


.. _ref-create-examples:

Examples
========

**Single-table view:**

.. code-block:: sql

   CREATE SEMANTIC VIEW order_metrics AS
   TABLES (
       o AS orders PRIMARY KEY (id)
   )
   DIMENSIONS (
       o.region AS o.region
   )
   METRICS (
       o.revenue AS SUM(o.amount)
   );

**Multi-table star schema:**

.. code-block:: sql

   CREATE SEMANTIC VIEW analytics AS
   TABLES (
       o AS orders    PRIMARY KEY (id),
       c AS customers PRIMARY KEY (id),
       p AS products  PRIMARY KEY (id)
   )
   RELATIONSHIPS (
       order_customer AS o(customer_id) REFERENCES c,
       order_product  AS o(product_id)  REFERENCES p
   )
   DIMENSIONS (
       c.customer AS c.name,
       p.product  AS p.name,
       o.region   AS o.region
   )
   METRICS (
       o.revenue     AS SUM(o.amount),
       o.order_count AS COUNT(*)
   );

**Full feature set (facts, derived metrics, USING):**

.. code-block:: sql

   CREATE SEMANTIC VIEW flight_analytics AS
   TABLES (
       f AS flights  PRIMARY KEY (flight_id),
       a AS airports PRIMARY KEY (airport_code)
   )
   RELATIONSHIPS (
       dep_airport AS f(departure_code) REFERENCES a,
       arr_airport AS f(arrival_code)   REFERENCES a
   )
   FACTS (
       f.is_international AS CASE WHEN f.departure_country != f.arrival_country
                             THEN 1 ELSE 0 END
   )
   DIMENSIONS (
       a.city    AS a.city,
       f.carrier AS f.carrier
   )
   METRICS (
       f.departures            USING (dep_airport) AS COUNT(*),
       f.arrivals              USING (arr_airport) AS COUNT(*),
       f.international_flights AS SUM(f.is_international),
       total_flights           AS departures + arrivals
   );

**With metadata annotations:**

.. code-block:: sql

   CREATE SEMANTIC VIEW sales AS
   TABLES (
       li AS line_items PRIMARY KEY (id) COMMENT = 'Transaction line items'
   )
   FACTS (
       li.net_price AS li.extended_price * (1 - li.discount)
           COMMENT = 'Price after discount' WITH SYNONYMS = ('discounted_price')
   )
   DIMENSIONS (
       li.region AS li.region COMMENT = 'Sales territory'
   )
   METRICS (
       li.total_net AS SUM(li.net_price) COMMENT = 'Net revenue'
   );

**Semi-additive metric:**

.. code-block:: sql

   CREATE SEMANTIC VIEW account_metrics AS
   TABLES (
       a AS accounts PRIMARY KEY (id)
   )
   DIMENSIONS (
       a.customer_id AS a.customer_id,
       a.report_date AS a.report_date
   )
   METRICS (
       a.total_balance NON ADDITIVE BY (report_date) AS SUM(a.balance)
   );

**Window metric with PARTITION BY EXCLUDING:**

.. code-block:: sql

   CREATE SEMANTIC VIEW store_analytics AS
   TABLES (
       s AS sales PRIMARY KEY (id)
   )
   DIMENSIONS (
       s.store AS s.store,
       s.date  AS s.sale_date
   )
   METRICS (
       s.total_qty AS SUM(s.quantity),
       s.rolling_avg AS
           AVG(total_qty) OVER (PARTITION BY EXCLUDING date
               ORDER BY date NULLS LAST)
   );

**Window metric with explicit PARTITION BY:**

.. code-block:: sql

   CREATE SEMANTIC VIEW store_analytics AS
   TABLES (
       s AS sales PRIMARY KEY (id)
   )
   DIMENSIONS (
       s.store  AS s.store,
       s.date   AS s.sale_date,
       s.region AS s.region
   )
   METRICS (
       s.total_qty AS SUM(s.quantity),
       s.store_avg AS
           AVG(total_qty) OVER (PARTITION BY store
               ORDER BY date NULLS LAST)
   );

**With materializations:**

.. versionadded:: 0.7.0

.. code-block:: sql

   CREATE SEMANTIC VIEW order_metrics AS
   TABLES (
       o AS orders PRIMARY KEY (id)
   )
   DIMENSIONS (
       o.region AS o.region,
       o.status AS o.status
   )
   METRICS (
       o.revenue     AS SUM(o.amount),
       o.order_count AS COUNT(*)
   )
   MATERIALIZATIONS (
       region_agg AS (
           TABLE revenue_by_region,
           DIMENSIONS (region),
           METRICS (revenue, order_count)
       ),
       region_status_agg AS (
           TABLE revenue_by_region_status,
           DIMENSIONS (region, status),
           METRICS (revenue)
       )
   );

**From inline YAML:**

.. versionadded:: 0.7.0

.. code-block:: duckdb-sql

   CREATE SEMANTIC VIEW order_metrics FROM YAML $$
   tables:
     - alias: o
       table: orders
       pk_columns:
         - id
   dimensions:
     - name: region
       expr: o.region
       source_table: o
   metrics:
     - name: revenue
       expr: SUM(o.amount)
       source_table: o
   $$;

**From YAML file:**

.. versionadded:: 0.7.0

.. code-block:: sql

   CREATE SEMANTIC VIEW order_metrics FROM YAML FILE '/path/to/definition.yaml';
