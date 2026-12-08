.. meta::
   :description: Reference for all error messages produced by the extension, with causes and fixes for syntax, DDL, and query errors

.. _ref-error-messages:

==============
Error Messages
==============

This page documents the error messages produced by DuckDB Semantic Views, their causes, and how to resolve them.


.. _ref-err-load:

Load Errors
===========

These errors occur when ``LOAD semantic_views`` runs.


.. _ref-err-load-version:

Built for a different DuckDB release
------------------------------------

.. versionchanged:: 0.15.0

   This release is built for DuckDB 2.0. Earlier releases were built for
   DuckDB 1.5, and v0.14.2 is the latest release for 1.5.

.. code-block:: text

   semantic_views was built for DuckDB <built> and cannot run in DuckDB <host>,
   because it depends on that exact DuckDB release. If a semantic_views build
   for this DuckDB has been published, install it with: FORCE INSTALL
   semantic_views FROM community;

DuckDB prefixes the message with ``An error was thrown during initialization of the extension '<path>':``.

**Cause:** Each build of the extension is compiled against one exact DuckDB release. The file being loaded was built for ``<built>``, but the running DuckDB is ``<host>``. The extension checks this before it starts, so the ``LOAD`` fails instead of crashing DuckDB. A common source is an extension file installed before a DuckDB upgrade or downgrade.

**Fix:** Run ``SELECT version();`` to see which DuckDB you are running, then install the build that matches it and load it. ``FORCE INSTALL`` replaces the installed file even when one is already present:

.. code-block:: sql

   FORCE INSTALL semantic_views FROM community;
   LOAD semantic_views;

If no build for ``<host>`` has been published yet, the install fails. Until one is, run DuckDB ``<built>``. The latest release for DuckDB 1.5 is v0.14.2.

When ``<host>`` is a development or nightly DuckDB build (its version contains a ``-``, such as ``v2.0.1-dev42``), the message ends with ``Load a semantic_views build compiled against this DuckDB.`` instead. The community repository only has builds for tagged releases, so build the extension from source against that DuckDB.



.. _ref-err-newer-format:

View written by a newer release
-------------------------------

.. versionadded:: 0.18.0

.. code-block:: text

   semantic view '<name>' was written by a newer version of semantic_views
   (storage format <n>; this version reads up to <m>); upgrade the extension to read it

**Cause:** Each stored view records the oldest storage format that can read it, which depends on the features the view uses. A view that uses a feature from a later release can hold settings this release does not know, so reading it with this release could return other numbers without saying why. Any query, ``DESCRIBE`` or ``GET_DDL`` of such a view is refused instead. This happens when a database file is opened with an older release than the one that last created or changed the view, and the view uses a feature added since. Other views in the same database still work.

**Fix:** Install the release that wrote the view, or a later one:

.. code-block:: sql

   FORCE INSTALL semantic_views FROM community;
   LOAD semantic_views;

Releases up to 0.17.0 have no such check. A view that uses variables, a table defined by a query, or a metric written over another metric on its own table must not be read by one of them.

.. _ref-err-ddl:

DDL Errors (CREATE SEMANTIC VIEW)
=================================

These errors occur at define time when creating or replacing a semantic view.


Expected AS, TABLES or FROM YAML
--------------------------------

.. code-block:: text

   Expected 'AS', 'TABLES' or 'FROM YAML' after view name. Use: CREATE SEMANTIC
   VIEW name [AS] TABLES (...) DIMENSIONS (...) METRICS (...) or: ...

**Cause:** The statement has no view name (``CREATE SEMANTIC VIEW AS ...`` reads ``AS`` as the name), or the text after the view name is neither a body starting with ``AS`` or ``TABLES`` nor ``FROM YAML``.

**Fix:** Use either the keyword body (``CREATE SEMANTIC VIEW my_view TABLES (...)``, with or without ``AS`` before ``TABLES``) or the YAML body (``CREATE SEMANTIC VIEW my_view FROM YAML $$ ... $$``).


Missing TABLES clause
---------------------

.. code-block:: text

   Missing required clause 'TABLES'.

**Cause:** The body does not include a ``TABLES`` clause.

**Fix:** Add a ``TABLES`` clause as the first clause in the body.


No DIMENSIONS or METRICS
-------------------------

.. code-block:: text

   At least one of 'DIMENSIONS' or 'METRICS' is required.

**Cause:** The body has a ``TABLES`` clause but neither ``DIMENSIONS`` nor ``METRICS``.

**Fix:** Add at least one ``DIMENSIONS`` or ``METRICS`` clause.


No tables in TABLES
-------------------

.. code-block:: text

   A semantic view needs at least one table in TABLES.

**Cause:** The ``TABLES`` clause is empty: ``TABLES ()``.

**Fix:** List the view's tables in ``TABLES``, for example ``TABLES (o AS orders PRIMARY KEY (id))``.


No dimension or metric
----------------------

.. code-block:: text

   A semantic view needs at least one dimension or metric.

**Cause:** The ``DIMENSIONS`` and ``METRICS`` clauses that the body has are all empty, as in ``DIMENSIONS () METRICS ()`` or a lone ``METRICS ()``. Facts alone do not count: a view is queried through its dimensions and metrics.

**Fix:** Declare at least one dimension or metric.


Unknown clause keyword
----------------------

.. code-block:: text

   Unknown clause keyword '<word>'; did you mean '<KEYWORD>'?

**Cause:** A word in the body does not match any known clause keyword (TABLES, RELATIONSHIPS, VARIABLES, FACTS, DIMENSIONS, METRICS, MATERIALIZATIONS).

**Fix:** Check spelling. The error suggests the closest valid keyword.


Duplicate clause
----------------

.. code-block:: text

   Duplicate clause keyword '<KEYWORD>'.

**Cause:** The same clause keyword appears more than once.

**Fix:** Combine entries into a single clause.


Clause out of order
-------------------

.. code-block:: text

   Clause '<KEYWORD>' appears out of order; clauses must appear as: TABLES,
   RELATIONSHIPS (optional), VARIABLES (optional), FACTS (optional),
   DIMENSIONS (optional), METRICS (optional), MATERIALIZATIONS (optional).

**Cause:** Clauses are not in the required order.

**Fix:** Reorder clauses to: TABLES, RELATIONSHIPS, VARIABLES, FACTS, DIMENSIONS, METRICS, MATERIALIZATIONS.


Unclosed parenthesis
--------------------

.. code-block:: text

   Unclosed '(' in clause '<KEYWORD>'.

**Cause:** A clause's opening parenthesis has no matching closing parenthesis.

**Fix:** Check for mismatched parentheses in the clause body.


Parser strictness
-----------------

.. versionchanged:: 0.11.0

   Several malformed statements that earlier releases silently accepted (dropping
   or mis-storing part of the input) are now rejected. If a statement that used
   to "work" begins to error after upgrading, it was almost certainly one of
   these:

- **Stray or leading commas** in a clause list are rejected -- ``DIMENSIONS (a AS x,, b AS y)`` and ``TABLES (,o AS orders ...)`` no longer silently drop an entry. A single *trailing* comma (``METRICS (a AS ..., )``) is still tolerated.
- **Malformed identifier slots** are rejected instead of being stored as unqueryable names: a whitespace-separated multi-token name (``o.d junk AS ...``, which used to name the dimension ``d junk``) and an empty quoted identifier ``""`` in a name or alias slot now error. An unqualified entry name whose expression happens to contain a dot (``region AS upper(o.region)``) now reports the missing ``alias.name`` qualifier rather than a misleading "Expected 'AS'".
- **Trailing tokens** after the view name on a name-only statement (``DROP`` / ``DESCRIBE`` / :ref:`SHOW COLUMNS IN SEMANTIC VIEW <ref-show-columns>`) are rejected -- ``DROP SEMANTIC VIEW a b c`` no longer executes and silently discards the extra tokens. ``ALTER`` sub-operations do the same.
- **DDL prefix keywords require a word boundary** -- ``DROP SEMANTIC VIEWS`` (plural typo) no longer drops a view named ``s``, and ``CREATE SEMANTIC VIEWfoo`` is no longer recognized as ``CREATE SEMANTIC VIEW``.


.. _ref-err-quoted-identifier:

Malformed quoted identifier
---------------------------

.. versionchanged:: 0.15.0

   DuckDB 2.0 rejects these statements before the extension sees them, so the
   messages are DuckDB's own. Earlier releases reported
   ``Unterminated quoted identifier`` and ``empty quoted identifier``.

.. code-block:: text

   Parser Error: unterminated quoted identifier

   Parser Error: zero-length delimited identifier

**Cause:** A double-quoted identifier in a semantic-view statement has no closing ``"`` (for example ``ORDER BY "unclosed ASC`` in a window metric, or ``SHOW SEMANTIC VIEWS IN SCHEMA "oops``), or is empty (``TABLES ("" AS orders ...)``).

**Fix:** Close the quote, or give the identifier a name. Quote only names that need it (spaces, special characters, reserved words): DuckDB matches identifiers case-insensitively whether they are quoted or not, so quoting does not change which name matches.


.. _ref-err-syntax:
.. _ref-err-one-statement:

Syntax errors in semantic-view statements
-----------------------------------------

.. versionchanged:: 0.16.0

   A statement the grammar cannot match gets DuckDB's own syntax error. Earlier
   releases answered some of them with the extension's messages, such as
   ``Did you mean 'CREATE SEMANTIC VIEW'?``, ``Missing view name after DDL
   prefix.`` or ``semantic-view DDL must be sent as its own statement``.

.. code-block:: text

   Parser Error: syntax error at or near "CREAT"

   LINE 1: CREAT SEMANTIC VIEW sales AS ...
           ^^^^^

**Cause:** The semantic-view statements are part of DuckDB's grammar, so a statement that does not match any of them is a syntax error at the first token that does not fit, as for DuckDB's own SQL. Common causes:

- A misspelt keyword: ``CREAT SEMANTIC VIEW``, ``DROP SEMANTC VIEW``.
- A missing view name, or an ``ALTER SEMANTIC VIEW`` with no operation.
- A view name that is a DuckDB reserved word written without quotes, such as ``CREATE SEMANTIC VIEW select AS ...`` or ``DESCRIBE SEMANTIC VIEW order``. DuckDB accepts its reserved keywords, and most of its ``type_function`` keywords such as ``left`` and ``join``, as a name only when it is quoted; ``duckdb_keywords()`` lists both kinds.
- A connection that was already open when another connection ran ``LOAD semantic_views``. It parses without the semantic-view statements until it runs a statement DuckDB parses on its own, so retrying the failed statement fails again (see :ref:`explanation-txn-ddl-peg`).

**Fix:** Correct the token the pointer marks. Quote a reserved-word name (``CREATE SEMANTIC VIEW "select" AS ...``); ``GET_DDL`` quotes such names for you. On a connection opened before the ``LOAD``, run ``LOAD semantic_views`` (or any other statement, such as ``SELECT 1``) on it first, then the semantic-view statement.


.. _ref-err-name-uniqueness:

Duplicate or colliding names
----------------------------

.. versionchanged:: 0.22.0

   Two tables may each hold a member of one name, as in Snowflake. Before,
   every dimension, metric and fact name in a view had to be unique.

.. code-block:: text

   duplicate name '<name>': <kind> '<name>' collides with <kind> '<other>'
   on table '<alias>' -- a table's dimension, metric, and fact names share one
   namespace and are case-insensitive

   duplicate name '<name>': derived metric '<name>' collides with <kind>
   '<alias>.<other>' -- a name declared without a table may not also be a
   table's member name

**Cause:** A table's dimensions, metrics, and facts share one namespace, so two of its members collide whether they are of one kind (two metrics named ``revenue`` on ``o``) or of two (a dimension and a metric both named ``amount`` on ``o``). The comparison is case-insensitive, so ``region`` and ``Region`` collide. A derived metric belongs to no table, and its name may be no table's member name. Members of *different* tables may share a name: see :ref:`ref-err-ambiguous-name` for how a query names one.

**Fix:** Rename one of the members.

.. code-block:: sql

   -- This will fail: "duplicate name 'Amount': metric 'Amount' collides
   -- with dimension 'amount' on table 'o' ..."
   DIMENSIONS (
       o.amount AS o.amount_category
   )
   METRICS (
       o.Amount AS SUM(o.amount)
   )

   -- Fix: use a distinct name for the metric
   DIMENSIONS (
       o.amount AS o.amount_category
   )
   METRICS (
       o.total_amount AS SUM(o.amount)
   )

   -- Fine: the two `region` dimensions are on different tables
   DIMENSIONS (
       o.region AS o.ship_region,
       c.region AS c.home_region
   )

.. note::

   The name check runs at ``CREATE`` (and ``ALTER``) time, before the view definition is persisted. It is independent of the query-time duplicate checks described in :ref:`the next section <ref-err-query>`, which catch the same dimension or metric being requested twice in a single ``semantic_view()`` call.


.. _ref-err-ambiguous-name:

Ambiguous name
--------------

.. versionadded:: 0.22.0

.. code-block:: text

   semantic view '<view>': ambiguous name '<name>', which is a member of more
   than one table (<alias> and <alias>); name it with its table: <alias>.<name>
   or <alias>.<name>

   derived metric '<metric>' names '<name>', which is a member of more than
   one table (<alias> and <alias>); name it with its table: <alias>.<name> or
   <alias>.<name>

**Cause:** Two tables hold a member of that name, and a query (in ``DIMENSIONS``, ``METRICS``, ``FACTS``, an expression item or the ``WHERE`` clause) or a derived metric or materialization names it without its table. As in Snowflake, the bare name is ambiguous even when only one of the members could serve the query. A table's own member expressions may name it bare: there it means that table's member.

**Fix:** Name the member with its table, as the message suggests: ``dimensions := ['o.region']``, ``WHERE c.region = 'EU'``, ``METRICS o.total / c.customer_count``. When a query reads both, the second column is named ``region_2``; give either an alias with ``AS`` to name it yourself.

.. code-block:: text

   semantic view '<view>': '"<alias>.<name>"', which names no member; name the
   member with its table: <alias>.<name>

**Cause:** A query or a member expression writes a table and a member name as one quoted identifier, ``"o.region"``, where two tables share the name. That spelling names no member (and no column).

**Fix:** Write the table and the name as two parts, ``o.region`` or ``"o"."region"``.


.. _ref-err-member-bind:

Members that do not bind
------------------------

.. versionchanged:: 0.17.0

   ``CREATE`` now binds every member. Before, a member DuckDB could not bind was
   stored, and its error appeared only when a query reached it.

.. code-block:: text

   semantic view '<view>': <kind> '<name>' does not bind: <DuckDB error>

**Cause:** ``CREATE`` binds each dimension, fact and metric in a query of its own against the view's tables, as Snowflake compiles each expression at ``CREATE``. DuckDB cannot bind the member the message names: its expression refers to a column, table or function that does not exist, has a syntax error, or passes an argument DuckDB rejects. The rest of the message is DuckDB's own error. ``PRIVATE`` members are bound too, and every ``CREATE`` form is checked: ``OR REPLACE``, ``IF NOT EXISTS``, ``FROM YAML`` and ``FROM YAML FILE``. A :ref:`table defined by a query <ref-create-inline-query>` is bound before the members, so a query DuckDB cannot bind is reported with ``<kind>`` ``table`` and ``<name>`` the table's alias; when the query names one of the view's variables, which are not read inside a table's query, the message says so: ``table '<alias>' does not bind: variables are not read inside a table's query, and it names variable '<name>'``. When every member binds, each physical table in ``TABLES`` is resolved as well, with ``<kind>`` ``table``, for a table that does not exist even if no member reads it.

**Fix:** Correct the expression, or create the missing table, column or function before the view.

.. code-block:: sql

   -- This will fail: "semantic view 'orders_v': dimension 'fn' does not bind:
   -- Conversion Error: extract specifier "fortnight" not recognized"
   DIMENSIONS (
       o.fn AS date_trunc('fortnight', o.ordered_at)
   )

   -- Fix: use a date part DuckDB knows
   DIMENSIONS (
       o.week AS date_trunc('week', o.ordered_at)
   )


.. _ref-err-inline-query:

Tables defined by a query
-------------------------

.. versionadded:: 0.18.0

.. code-block:: text

   An inline query in TABLES needs an alias: write 'alias AS (<query>)'.

   Invalid inline query for table '<alias>': <reason>.

   table '<alias>' has an invalid inline query: <reason>

   table '<alias>' has both a table name and a definition; give one

**Cause:** A :ref:`table defined by a query <ref-create-inline-query>` needs an alias, and its query must stay one query inside the parentheses every expansion reads it through. ``<reason>`` says what is wrong: the query is empty, a comment, string or quoted name in it is never closed, its brackets do not nest, it holds a ``;``, or it holds a prepared-statement parameter (``$1``, ``?``), which has no value inside the view's definition. The last two forms come from ``FROM YAML``, where the table has ``definition:``. There the query also cannot hold a comment, which ``CREATE`` from the view's ``GET_DDL`` would drop, and a table cannot have both ``table:`` and ``definition:``.

**Fix:** Give the query an alias, and write it as one complete query. Remove a comment from a YAML ``definition``. Move a parameter into the ``WHERE`` clause of a ``SEMANTIC_VIEW(...)`` query.

.. code-block:: sql

   -- This will fail: "An inline query in TABLES needs an alias"
   TABLES ((SELECT * FROM orders WHERE amount > 0) PRIMARY KEY (id))

   -- Fix
   TABLES (paid AS (SELECT * FROM orders WHERE amount > 0) PRIMARY KEY (id))


.. _ref-err-asof:

ASOF relationships
------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Relationship '<rel>' has more than one ASOF column; at most one referenced column can be ASOF.

   ASOF in relationship '<rel>' must mark a column of the REFERENCES list, not a foreign-key column: write 'REFERENCES t (key, ASOF column)'.

   semantic view '<view>': relationship '<rel>': ASOF column <alias>.<column> has type <type>; an ASOF column must be numeric, a date, a time or a timestamp

   semantic view '<view>': relationship '<rel>' does not bind: <DuckDB's error>

**Cause:** An :ref:`ASOF relationship <ref-create-relationships>` marks one column of its ``REFERENCES`` list with ``ASOF``. Its pair of columns must both be numbers, dates, times or timestamps, as in Snowflake, and of types DuckDB can compare (a ``DATE`` does not compare with an ``INTEGER``). ``CREATE`` checks the types against the tables, so the last two errors name the column or show DuckDB's comparison error.

**Fix:** Mark one referenced column, and give the ``ASOF`` pair comparable numeric or temporal types, casting in a :ref:`table defined by a query <ref-create-inline-query>` if needed.

.. code-block:: sql

   -- This will fail: "an ASOF column must be numeric, a date, a time or a timestamp"
   RELATIONSHIPS (r AS o(cust_id, city) REFERENCES a(cust_id, ASOF city))

   -- Fix: match on the date
   RELATIONSHIPS (r AS o(cust_id, order_date) REFERENCES a(cust_id, ASOF start_date))


.. _ref-err-range:

Range relationships
-------------------

.. versionadded:: 0.19.0

.. code-block:: text

   The range in relationship '<rel>' must read 'BETWEEN start_column AND end_column EXCLUSIVE': only half-open ranges, which include the start and exclude the end, are supported.

   The range in relationship '<rel>' names '<column>' as both its start and its end; a range needs two columns (use ASOF for one).

   range relationship '<rel>' references BETWEEN <start> AND <end> on table '<alias>', which has no matching DISTINCT RANGE constraint: it declares none. Declare 'CONSTRAINT name DISTINCT RANGE BETWEEN <start> AND <end> EXCLUSIVE' on the table, with the same columns in the same order.

   range relationship '<rel>' must have exactly one foreign-key column, the value matched against the range; it has 2.

   semantic view '<view>': range relationship '<rel>' does not bind: <DuckDB's error>

   Table '<alias>' has no PRIMARY KEY declared but is referenced by range relationship '<rel>'. A range relationship's target needs a PRIMARY KEY (cols) or UNIQUE (cols) in the TABLES clause, as well as its DISTINCT RANGE constraint.

   table '<alias>' has more than one constraint named '<name>'.

**Cause:** A :ref:`range relationship <ref-create-range-relationships>` matches one column against a half-open period, ``BETWEEN start AND end EXCLUSIVE``, and its target must declare that period as a ``DISTINCT RANGE`` constraint on the same two columns, in the same order, and a key, as any relationship target does. The constraints on a table need different names. ``CREATE`` also checks that the value and the two bounds compare, so the last error shows DuckDB's comparison error. A table's constraint whose columns are missing or do not compare is refused the same way, as ``constraint '<name>' on table '<alias>' does not bind``.

**Fix:** Write ``EXCLUSIVE``, use two different columns, declare the matching constraint on the target, and give the value and bounds comparable types.

.. code-block:: sql

   -- This will fail: "has no matching DISTINCT RANGE constraint"
   TABLES (e AS events PRIMARY KEY (id), p AS periods PRIMARY KEY (id))
   RELATIONSHIPS (r AS e(ts) REFERENCES p(BETWEEN start_ts AND end_ts EXCLUSIVE))

   -- Fix: declare the range on the target
   TABLES (e AS events PRIMARY KEY (id),
           p AS periods PRIMARY KEY (id)
               CONSTRAINT period_range DISTINCT RANGE BETWEEN start_ts AND end_ts EXCLUSIVE)
   RELATIONSHIPS (r AS e(ts) REFERENCES p(BETWEEN start_ts AND end_ts EXCLUSIVE))


.. _ref-err-create-or-alter:

CREATE OR ALTER
---------------

.. versionadded:: 0.18.0

.. code-block:: text

   CREATE OR ALTER SEMANTIC VIEW can't set tags, as in Snowflake, and <owner> has one: an altered view keeps its existing tags. Set the view's own with ALTER SEMANTIC VIEW ... SET TAG, or use CREATE OR REPLACE to give every tag anew

   COPY GRANTS can't be used with CREATE OR ALTER SEMANTIC VIEW, as in Snowflake: an altered view keeps its grants.

   IF NOT EXISTS can't be used with CREATE OR ALTER SEMANTIC VIEW, as in Snowflake: the statement creates the view when it is missing and alters it otherwise.

**Cause:** Snowflake's :ref:`CREATE OR ALTER <ref-create-or-alter>` grammar has no tags, ``COPY GRANTS`` or ``IF NOT EXISTS``. ``<owner>`` is the view, or the table, dimension, fact or metric whose ``WITH TAG``, or YAML ``tags:``, the statement gives. A ``FROM YAML FILE`` body is checked when the file is read.

**Fix:** Remove the clause. An altered view keeps the tags it has; change the view's own with ``ALTER SEMANTIC VIEW ... SET TAG``, or use ``CREATE OR REPLACE`` to set every tag in one statement.

.. code-block:: sql

   -- This will fail: "CREATE OR ALTER SEMANTIC VIEW can't set tags, ..."
   CREATE OR ALTER SEMANTIC VIEW sales
     TABLES (o AS orders PRIMARY KEY (id))
     DIMENSIONS (o.region AS o.region)
     METRICS (o.revenue AS SUM(o.amount))
     WITH TAG (owner = 'ops');

   -- Fix
   CREATE OR ALTER SEMANTIC VIEW sales
     TABLES (o AS orders PRIMARY KEY (id))
     DIMENSIONS (o.region AS o.region)
     METRICS (o.revenue AS SUM(o.amount));
   ALTER SEMANTIC VIEW sales SET TAG owner = 'ops';


.. _ref-err-variables:

Variables
---------

.. versionadded:: 0.18.0

.. code-block:: text

   VARIABLES needs at least one variable: 'name [type] [DEFAULT <expr>]'.

   variable '<name>' is declared twice

   variable '<name>' has the name of a <kind>; a variable can't share a name with a fact, dimension or metric

   variable '<name>' has an invalid default: <reason>

   variable '<name>' has an invalid type: <reason>

   metric '<metric>' uses variable '<name>' in its window frame; a variable can't be used in a window frame bound

   semantic view '<view>': variable '<name>' has type <type>; a variable can't be a list, array, STRUCT, MAP, UNION, VARIANT or JSON

   semantic view '<view>': variable '<name>' does not bind: <DuckDB error>

**Cause and fix**, in the same order:

- ``VARIABLES ()`` lists no variable. Declare one, or leave the clause out.
- Two variables have the same name, compared the way DuckDB compares identifiers (case-insensitively, quoted or not), so ``k`` and ``K`` collide. Rename one.
- A variable has the name of a fact, dimension or metric (``<kind>`` says which). Rename the variable.
- The default is not one expression a query can evaluate. ``<reason>`` says why: it is empty, holds a ``;``, holds a subquery, or holds a prepared-statement parameter. Write a single expression. To supply a value at run time, set the variable in the query instead (see :ref:`ref-sv-variables`).
- The type is not one type. ``<reason>`` says why: its brackets do not nest, or it holds a ``;``, a subquery or a prepared-statement parameter. The type is written into a cast wherever the variable is read, so it can't carry more SQL. Write a single DuckDB type, such as ``DECIMAL(10, 2)``.
- A window metric's frame bound (``ROWS BETWEEN n PRECEDING AND CURRENT ROW``) names a variable. Write the bound as a number.
- The variable's type is nested or semi-structured, which Snowflake also refuses. Use a scalar type.
- ``CREATE`` binds each variable on its own, and DuckDB could not bind this one. The rest of the message is DuckDB's error: usually the type does not exist (``Type with name NOT_A_TYPE does not exist``), or the default reads a column (``Referenced column "amount" was not found``), which a default cannot do. Use an existing type, and read columns in the member expressions instead.

.. code-block:: sql

   -- This will fail: "semantic view 'v': variable 'k' does not bind:
   -- Binder Error: Referenced column "amount" was not found ..."
   VARIABLES (k INTEGER DEFAULT amount)

   -- Fix: give the variable a value, and read the column in the member
   VARIABLES (k INTEGER DEFAULT 1)
   METRICS (sales.n AS SUM(amount * k))

A ``VARIABLES`` entry that does not follow ``name [type] [{DEFAULT | :=} <expr>] [COMMENT '...']`` is refused while the statement is parsed:

.. code-block:: text

   Expected a variable name at the start of '<entry>': a variable is 'name [type] [DEFAULT <expr>] [COMMENT '...']'.

   Variable '<name>' has two defaults; give one.

   Expected an expression after the default of variable '<name>'.

   Unexpected '<text>' after the comment of variable '<name>'; COMMENT comes last.

A variable's name is one identifier, with no table alias and no quotes around it as a string (``o.v`` and ``'v'`` are refused). ``DEFAULT`` and ``:=`` are the same keyword, so an entry takes one of them, once, with an expression after it, and ``COMMENT`` ends the entry.

``CREATE SEMANTIC VIEW ... FROM YAML`` also refuses a variable that ``GET_DDL`` could not write back as it was declared:

.. code-block:: text

   variable '<name>' holds a SQL comment marker, which CREATE would drop

   variable '<name>' does not read back from GET_DDL as written ('<entry>'); a type or default can't hold surrounding whitespace, or a DEFAULT, := or COMMENT of its own outside brackets

**Fix:** Remove the comment from the ``data_type`` or ``default``, and write each as one type or one expression. See :ref:`ref-yaml-format-variable`.


Graph validation errors
-----------------------

.. versionchanged:: 0.14.0

   ``CREATE`` now also rejects a table that cannot be reached from the base
   table (whether or not the view has a ``RELATIONSHIPS`` clause), a YAML
   relationship without ``fk_columns``, two relationships with the same name,
   and a member qualified by an undeclared alias in a single-table view. Each of
   these used to be accepted and failed later, at query time, or silently used
   the first relationship with a repeated name. Views stored by earlier versions
   keep loading.

.. code-block:: text

   table '<alias>' cannot reference itself

   cycle detected in relationships: <alias1> -> <alias2> -> <alias1>

   '<from>' references '<alias>' more than once; name each relationship from
   '<from>' to '<alias>' so each one is joined under its own alias

   orphan table '<alias>' is not connected by any relationship; did you mean '<suggestion>'?

   base table '<alias>' (the first table in TABLES) is not connected by any
   relationship to the other tables ('<alias>', ...); declare a relationship that
   reaches it, or list a connected table first

   table '<alias>' is not reachable from the base table '<alias>' (the first table
   in TABLES) through any chain of relationships; unreachable: '<alias>', ...

   relationship '<name>' from '<alias>' to '<alias>' declares no foreign-key columns;
   the form is 'rel_name AS from_alias(fk_cols) REFERENCES to_alias'

   duplicate relationship name '<name>': '<name>' (<from> -> <to>) and '<other>'
   (<from> -> <to>) name the same relationship; relationship names must be unique
   within a semantic view (compared case-insensitively, quoted or not)

   relationships '<name>' and '<other>' to '<alias>' would both be joined as
   '<alias>__<name>'; role-playing relationships to one table need names that differ
   once quotes are removed and case is folded

   unknown source table '<alias>'; did you mean '<suggestion>'?

**Cause:** The relationship graph is invalid: a self-reference, a cycle, an unnamed or unconnected relationship, or a naming clash.

**Fix:**

- **Self-reference:** A table cannot have a relationship pointing to itself.
- **Cycle:** Follow the chain in the error message to find the circular dependency and remove it.
- **Unnamed role-playing relationships:** One table references another twice and at least one of the relationships has no name. Name each one, so each is joined under its own alias; that is the role-playing pattern (see :ref:`howto-role-playing`). A table referenced by two *different* tables is accepted since 0.19.0, in any ``TABLES`` order; a query that would have to pick one of its paths is refused instead (see :ref:`err-multi-path`).
- **Orphan:** Add a relationship that connects the table, or remove it from ``TABLES``.
- **Not connected / not reachable:** Every table must be reachable from the first table in ``TABLES``. Add the missing relationship, or remove the table. A view that lists several tables but no ``RELATIONSHIPS`` at all gets the base-table form of this error.
- **No foreign-key columns:** A YAML ``joins`` entry needs ``fk_columns`` (the DDL form always has them).
- **Duplicate relationship name:** Two relationships share a name. Names are compared the way DuckDB compares identifiers, so ``route``, ``ROUTE`` and ``"route"`` are one name, whichever tables the relationships connect. Rename one of them. Before this check, ``USING`` silently used the first relationship with the name. Views stored before the check keep loading and keep that behaviour. A quoted name containing a dot (``"x.y"``) is one identifier, a different name from the two-part ``x.y``.
- **Role-playing names sharing an alias:** Two relationships from one table to the same target are joined under ``<target>__<name>``, with the name's quotes removed and its case folded. ``x.y`` and ``"x.y"`` are different names but would get the same alias. Rename one of them.
- **Unknown source table:** A dimension or metric is qualified by a table alias that ``TABLES`` does not declare, such as ``x.foo`` when the only table is ``o``. This applies to single-table views too. Qualify the member with a declared alias, in any case. Write the alias unquoted: a quoted qualifier such as ``"O"`` for alias ``o`` is accepted only in a single-table view, and a view with several tables rejects it with this error (a known limitation; DuckDB itself treats ``"O"`` and ``o`` as the same identifier).


Key missing on a relationship target
------------------------------------

.. code-block:: text

   Table '<target>' has no PRIMARY KEY declared but is referenced by FK in
   '<from>'. Add PRIMARY KEY (cols) or UNIQUE (cols) to the TABLES clause for
   <target>. (v0.10.0: physical-catalog PK auto-inference removed -- see
   CHANGELOG.)

**Cause:** A relationship references a table whose ``TABLES`` entry declares neither ``PRIMARY KEY`` nor ``UNIQUE``, with no column list (``REFERENCES <target>``), so there is no key to join on. With a column list (``REFERENCES <target>(<cols>)``) the relationship is many-to-many since 0.20.0, and the target needs no key (see :ref:`direct many-to-many relationships <ref-create-direct-many-to-many>`).

**Fix:** Declare the key on the target table's ``TABLES`` entry: ``c AS customers PRIMARY KEY (id)``, or ``UNIQUE (email)`` when the relationship joins on a unique column.


Expression references another table's column
--------------------------------------------

.. code-block:: text

   semantic view: fact '<name>' references '<alias>.<column>', a column of
   table '<alias>', but a fact expression may only reference columns of its
   own table ('<own>'). To use a value from another table, define a FACT on
   that table and reference the fact by name (e.g. '<alias>.<fact_name>').

The same message is raised for a dimension or metric expression, with ``fact`` replaced by the member kind.

**Cause:** A fact, dimension, or metric expression names a raw column of a different logical table.

**Fix:** Define a fact or a dimension on the other table and reference it by name (``<alias>.<name>``). See :ref:`howto-facts` and :ref:`dimension references <ref-create-dimension-references>`.

.. _ref-err-dimension-reference:

Dimension reference to a table not reached by one path
------------------------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   dimension '<own>.<name>' references dimension '<table>.<target>', but table
   '<own>' does not reach table '<table>' along its relationships, so '<target>'
   has no single value per row of '<own>'. As in Snowflake, a dimension can
   reference a dimension of a table it references, directly or through other
   tables, not of a table that references it.

.. code-block:: text

   dimension '<own>.<name>' references dimension '<table>.<target>', but table
   '<own>' reaches table '<table>' by more than one path (for example, as two
   roles), so which one is meant is not said. As in Snowflake, a dimension
   reference must reach its table by a single path; define a dimension on
   '<own>' for each role instead.

.. code-block:: text

   members read each other in a cycle: <table>.<name> -> <table>.<name>. A
   member's expression cannot read itself through other members, as in
   Snowflake (010224); only a member's own name in its own expression is a
   column rather than the member.

**Cause:** A dimension, fact or metric is written as a dimension of another table (see :ref:`dimension references <ref-create-dimension-references>`), and that table is not one the member's own table references (it is a child table, or unrelated), or it is reached two ways, such as a role-played table. Or members read each other in a circle: ``o.region AS status, o.status AS region`` reads the ``status`` dimension in ``region`` and the ``region`` dimension in ``status`` (see :ref:`own-table dimensions <ref-create-own-dimensions>`).

**Fix:** Reference a dimension of a table the member's table references along one chain of relationships. For a child table's value, define a metric there instead; for a role-played table, define one dimension per role on the table that references it, each over a fact that names its role's relationship. To break a cycle, have one of the members read the column it needs: its own name in its own expression is the column, or define a fact over the column under another name.

The first two messages are raised for a fact or a metric too, with ``fact`` or ``metric`` in place of ``dimension``.

.. versionchanged:: 0.22.0

   Facts and metrics may reference another table's dimension, and a cycle through a table's own dimensions and facts is refused with the third message.

.. code-block:: text

   metric '<own>.<name>' reads '<name>', which is no column or member of table
   '<own>' but a dimension of table '<table>'. As in Snowflake, a bare name is
   read on the member's own table; write another table's dimension with its
   table: '<table>.<name>'.

**Cause:** A dimension, fact or metric names another table's dimension without its table (Snowflake's 000904). A bare name is read on the member's own table only.

**Fix:** Write the dimension with its table, as the message suggests.

.. _ref-err-window-member:

Window fact or dimension reading a table not reached by one path
----------------------------------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   <kind> '<own>.<name>' holds a window function and reads table '<other>', but
   table '<from>' does not reach table '<other>' along its relationships, so
   '<other>' has no single value per row of '<from>'. A window <kind> can read a
   table its own table references, directly or through other tables, not one
   that references it.

.. code-block:: text

   <kind> '<own>.<name>' holds a window function and reads table '<other>', but
   table '<from>' reaches table '<other>' by more than one path (for example, as
   two roles), so which one is meant is not said.

**Cause:** A fact or dimension holding a window function (see :ref:`window functions in facts and dimensions <ref-create-window-members>`) reads, directly or through a fact, a table its own table does not reach along foreign keys, such as a child table, or one it reaches two ways. Its window runs over one row per row of its own table, which such a table cannot give. ``<from>`` is the member's own table, or, for a table read through a fact, that fact's table: the table is measured from there, as the query reaches it.

**Fix:** Read only the member's own table and the tables it references along one chain. For a child table's value, aggregate it in a metric instead; for a role-played table, read a fact on the member's own table that names the role's column.

.. _ref-err-bare-column:

Unqualified column of another table
-----------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   semantic view '<view>': metric '<name>' references '<column>', a column of
   table '<alias>', but a metric expression may only reference columns of its
   own table ('<own>'). To use a value from another table, define a FACT on
   that table and reference the fact by name (e.g. '<alias>.<fact_name>').

**Cause:** The rule above, for an unqualified column: the expression names, without a table, a column that the member's own table does not have and another table in the view does. An unqualified column is read from the member's own table, as Snowflake reads it, so it cannot reach the other table's.

**Fix:** Define a fact on the other table and reference that fact, or correct the column name if the own table's column was meant.


Unknown metric in a derived metric
----------------------------------

.. code-block:: text

   unknown metric '<name>' referenced in derived metric '<derived>'; did you mean '<suggestion>'?.
   Available metrics: [<list>]

**Cause:** A derived metric's expression names a metric that the view does not declare, often a typo. The ``did you mean`` clause appears only when a declared metric's name is close enough to suggest.

**Fix:** Correct the name. The error lists every metric in the view.


LABELS on a metric
------------------

.. code-block:: text

   LABELS is not valid on a metric; it applies to facts and dimensions.

**Cause:** A ``METRICS`` entry carries ``LABELS = (FILTER)``. Named filters are row-level members, so only facts and dimensions can be labeled.

**Fix:** Remove ``LABELS`` from the metric. To reuse a filter condition, declare it as a fact or dimension with ``LABELS = (FILTER)``. See :ref:`howto-annotations-filters`.


Duplicate LABELS
----------------

.. code-block:: text

   Duplicate LABELS annotation in dimensions entry '<entry>'.

**Cause:** A fact or dimension entry has ``LABELS`` both between its name and ``AS`` and after its expression.

**Fix:** Keep one of them. ``o.is_large LABELS = (FILTER) AS o.amount > 100`` is Snowflake's placement and the one ``GET_DDL`` writes.


Annotation before AS
--------------------

.. code-block:: text

   Only LABELS may come between the name and 'AS' in facts entry '<entry>'.
   Put COMMENT, WITH SYNONYMS, TAG and the other annotations after the expression.

**Cause:** A fact or dimension entry has ``COMMENT``, ``WITH SYNONYMS``, ``TAG`` or a :ref:`Cortex Analyst <ref-create-cortex-metadata>` clause such as ``SAMPLE_VALUES`` between its name and ``AS``. Only ``LABELS`` may go there.

**Fix:** Move the other annotations after the expression: ``o.is_large LABELS = (FILTER) AS o.amount > 100 COMMENT = 'Large order'``.


Cortex Analyst clause in the wrong place
----------------------------------------

.. code-block:: text

   IS_ENUM is not valid on a fact; it applies to dimensions.
   SAMPLE_VALUES is not valid on a metric; it applies to facts and dimensions.
   WITH CORTEX SEARCH SERVICE is not valid at the view level; it applies to dimensions.

**Cause:** A :ref:`Cortex Analyst <ref-create-cortex-metadata>` member clause is on an object Snowflake does not allow it on. ``SAMPLE_VALUES`` goes on facts and dimensions; ``IS_ENUM`` and ``WITH CORTEX SEARCH SERVICE`` go on dimensions only. The view-level clauses (``MAX_STALENESS``, ``AI_SQL_GENERATION``, ``AI_QUESTION_CATEGORIZATION``, ``AI_VERIFIED_QUERIES``, ``COPY GRANTS``) go after the last clause; after a member's annotations they raise ``Unexpected text in annotations``.

**Fix:** Move the clause to the kind of object it applies to, or remove it.


WITH EXTENSION
--------------

.. code-block:: text

   WITH EXTENSION is not supported: it is Snowflake's undocumented Cortex Analyst export from GET_DDL. ...

**Cause:** The DDL ends with ``WITH EXTENSION (CA = '<json>')``. Snowflake's ``GET_DDL`` writes this clause for Cortex Analyst metadata that was set outside the DDL, such as sample values entered in Snowsight. It is not part of Snowflake's ``CREATE SEMANTIC VIEW`` syntax, and its JSON format is not documented, so this extension does not read it.

**Fix:** Remove the clause. To keep the sample values, write them as ``SAMPLE_VALUES ('...')`` on their dimensions and facts (see :ref:`Cortex Analyst metadata <ref-create-cortex-metadata>`).


MAX_STALENESS out of range
--------------------------

.. code-block:: text

   MAX_STALENESS is 60 seconds; the minimum is 120 seconds.
   MAX_STALENESS '1 fortnight' is not an interval; ...

**Cause:** ``MAX_STALENESS`` (in ``CREATE``, ``ALTER ... SET`` or YAML ``max_staleness``) is under Snowflake's 120-second minimum, or its quoted form is not a count and a unit of seconds, minutes, hours or days.

**Fix:** Write at least 120 seconds: ``MAX_STALENESS = 120`` or ``MAX_STALENESS = '2 minutes'``.


Aggregate in a dimension or fact
--------------------------------

.. code-block:: text

   semantic view: dimension '<name>' must not contain the aggregate function
   '<func>'. A dimension is a row-level value; define a metric for the aggregate.

   semantic view: fact '<name>' must not contain the aggregate function
   '<func>'. A fact is a row-level value; define a metric for the aggregate.

**Cause:** A dimension or fact expression calls an aggregate function such as ``SUM``, ``COUNT``, ``AVG`` or ``arg_max``. A query groups by a dimension, and a metric aggregates a fact, so neither can hold an aggregate of its own.

**Fix:** Move the aggregation to the ``METRICS`` clause. An aggregate inside a subquery (``(SELECT max(t) FROM tiers)``) and a windowed aggregate (``SUM(o.amount) OVER (PARTITION BY o.region)``) are one value per row and are allowed.


Parameter in a member
---------------------

.. code-block:: text

   semantic view: dimension '<name>' holds the prepared statement parameter $1,
   which has no value inside the view's definition. Use parameters in the WHERE
   clause of a SEMANTIC_VIEW(...) query instead.

**Cause:** A dimension, fact or metric expression (or a window metric's arguments, ``ORDER BY`` or frame) holds a prepared statement parameter: ``?``, ``?1``, ``$1`` or ``$name``. A member is expanded inside the view's own query, where no parameter has a value. The message names ``fact`` or ``metric`` for those members.

**Fix:** Write the value into the expression, or filter with a parameter in the query's ``WHERE`` clause. See :ref:`ref-sv-pre-agg-filtering`.


Circular fact or metric references
----------------------------------

.. code-block:: text

   cycle detected in facts: <name1> -> <name2> -> <name1>

   cycle detected in derived metrics: <name1> -> <name2> -> <name1>

**Cause:** Facts or derived metrics reference each other in a cycle.

**Fix:** Break the cycle by removing or restructuring the circular reference.


NON ADDITIVE BY dimension not found
------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   NON ADDITIVE BY dimension '<dim>' on metric '<name>' does not match any
   declared dimension. Did you mean '<suggestion>'?

**Cause:** A ``NON ADDITIVE BY`` clause references a dimension name that does not exist in the view's ``DIMENSIONS`` clause.

**Fix:** Check the dimension name against the declared dimensions. The error suggests close matches when available.


Window metric inner metric not found
-------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   Window metric '<name>': inner metric '<inner>' not found in semantic view
   metrics. Did you mean '<suggestion>'?

**Cause:** A window function metric wraps another metric (e.g., ``AVG(total_qty) OVER (...)``), but the inner metric ``total_qty`` does not exist in the ``METRICS`` clause.

**Fix:** Ensure the inner metric is declared before the window metric. The error suggests close matches.


Window metric EXCLUDING dimension not found
--------------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   Window metric '<name>': EXCLUDING dimension '<dim>' not found in semantic
   view dimensions. Did you mean '<suggestion>'?

**Cause:** A window metric's ``PARTITION BY EXCLUDING`` clause references a dimension that does not exist.

**Fix:** Check the dimension name. The error suggests close matches. All dimensions in ``EXCLUDING`` must be declared in the view's ``DIMENSIONS`` clause, written bare (``title``) or qualified by their table (``b.title``).

.. versionchanged:: 0.19.0

   ``PARTITION BY EXCLUDING`` and ``PARTITION BY`` accept qualified dimension names, as ``ORDER BY`` already did.


Window metric names an unrelated dimension
-------------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>': its window clause names dimension '<dim>' of table
   '<table>', which is unrelated to the metric's table '<metric_table>', whose
   rows its inner metric '<inner>' aggregates: neither reaches the other along
   relationships (for example, they are joined through a many-to-many bridge).
   A window clause may name dimensions of '<metric_table>' or of a table it
   references.

**Cause:** A window metric's ``PARTITION BY``, ``PARTITION BY EXCLUDING`` or ``ORDER BY`` names a dimension whose table is not related to the table its inner metric aggregates, whose rows the window runs over: books ordered by their authors' country, through a ``book_authors`` bridge, or orders ordered by a dimension of a table that only shares a parent with orders. A book has no single country to order it by. For a derived inner metric, each of its base metrics' tables is checked. Snowflake refuses these at ``CREATE`` too (010211).

**Fix:** Order or partition the window by dimensions of the inner metric's table or of tables related to it. To see a window's rows split by the other dimension, keep it out of the window clause and query it as a dimension beside the window metric: the window then runs over those rows.


Window metric USING over an inner metric on another table
-----------------------------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>' has a USING clause, but its inner metric '<inner>' is
   not on its table. A window metric's USING applies to its inner metric, so
   the inner metric must be declared on the window metric's table.

**Cause:** ``CREATE SEMANTIC VIEW`` refuses a window metric with ``USING`` whose inner metric has none and is declared on another table, or is a derived metric. The window's ``USING`` names relationships from the window metric's table, and the window reads its inner metric along them, which a metric on another table, or with no table, cannot follow. A view stored before 0.19.0 with such a metric is refused when it is queried, with ``semantic view '<view>': window function metric '<name>' has a USING clause, but its inner metric '<inner>' is not on its table.``

**Fix:** Declare the inner metric on the window metric's table. Giving the inner metric its own ``USING`` instead is refused too (see `Window metric over a metric with USING`_).


Window metric over a metric with USING
---------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>' is computed over metric '<inner>', which has a USING
   clause. As in Snowflake, only a derived metric may refer to a metric with
   USING; write the window over a metric without one.

**Cause:** ``CREATE SEMANTIC VIEW`` refuses a window metric whose inner metric has ``USING``, as Snowflake does (010905). A view created by 0.18.0 with such a window keeps loading, and its queries follow the inner metric's ``USING``.

**Fix:** Write the window over a metric without ``USING``. A ``USING`` on the window metric itself applies to its inner metric when that metric is on the window metric's table.


Window metric names another table's dimension bare
---------------------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>': its window clause names dimension '<dim>' bare, but
   it is on table '<table>', not on the metric's table '<metric_table>'. As in
   Snowflake, a bare name in a window clause names a dimension of the metric's
   own table; write '<table>.<dim>' to name another table's.

**Cause:** A window metric's ``PARTITION BY``, ``PARTITION BY EXCLUDING`` or ``ORDER BY`` names a dimension of another table without its table alias. Snowflake refuses it too (000904).

**Fix:** Qualify the name, as the message shows: ``OVER (ORDER BY r.region)``.


Window metric names a finer or doubly reached dimension
--------------------------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>': its window clause names dimension '<dim>' of table
   '<table>', which references the metric's table '<metric_table>', whose rows
   its inner metric '<inner>' aggregates, so it is at a finer grain. ...

   Window metric '<name>': its window clause names dimension '<dim>' of table
   '<table>', which the metric's table '<metric_table>' reaches by more than one
   path (a table it references twice, or two chains of relationships). ...

**Cause:** The window clause names a dimension of a table below the metric's table, such as a line item's quantity in a window over an order metric, or of a table the metric's table reaches more than one way, such as airports that flights reference as departure and as arrival. Snowflake refuses both at ``CREATE`` (010262, 010259 for ``PARTITION BY EXCLUDING``, and 010227).

**Fix:** Name a dimension of the metric's table or of a table it references along one chain of relationships. To split a window's rows by the other dimension, query that dimension beside the window metric instead: the window runs over those rows.


Window metric needs an ORDER BY
--------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<name>': a window frame requires an ORDER BY clause, as in
   Snowflake. ...

   Window metric '<name>': window function LAG requires ORDER BY in its window
   specification, as in Snowflake. ...

**Cause:** A window metric has a frame (``ROWS BETWEEN ...``) or an order-sensitive function (``LAG``, ``LEAD``, ``FIRST_VALUE``, ``LAST_VALUE``, ``NTH_VALUE``, ``ROW_NUMBER``, ``RANK``, ``DENSE_RANK``, ``PERCENT_RANK``, ``CUME_DIST``, ``NTILE``) and no ``ORDER BY``, so its value would depend on the order the grouped rows come in. Snowflake refuses these too (002305, 002061).

**Fix:** Add an ``ORDER BY`` to the window's ``OVER`` clause.


Window metric PARTITION BY dimension not found
-----------------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   Window metric '<name>': PARTITION BY dimension '<dim>' not found in semantic
   view dimensions. Did you mean '<suggestion>'?

**Cause:** A window metric's ``PARTITION BY`` clause (without ``EXCLUDING``) references a dimension that does not exist in the view's ``DIMENSIONS`` clause.

**Fix:** Check the dimension name. The error suggests close matches. All dimensions in ``PARTITION BY`` must be declared in the view's ``DIMENSIONS`` clause.


Window metric PARTITION BY names no dimension
----------------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   PARTITION BY names no dimension in OVER clause. Name at least one dimension,
   or leave the clause out to run the window over every result row.

The same error says ``PARTITION BY EXCLUDING`` when that is the clause.

**Cause:** A window metric's ``PARTITION BY`` or ``PARTITION BY EXCLUDING`` is followed by no dimension, as in ``OVER (PARTITION BY ORDER BY date)``. SQL's window grammar needs at least one expression after ``PARTITION BY``. A dimension named like a frame keyword (``rows``, ``range``, ``groups``) with no ``ORDER BY`` after it is read as the frame, so it gets this error too.

**Fix:** Name the dimensions to partition by. To run the window over every result row, leave ``PARTITION BY`` out: ``OVER (ORDER BY date)``.


Window metric ORDER BY dimension not found
-------------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   Window metric '<name>': ORDER BY dimension '<dim>' not found in semantic
   view dimensions. Did you mean '<suggestion>'?

**Cause:** A window metric's ``ORDER BY`` clause references a dimension that does not exist in the view's ``DIMENSIONS`` clause.

**Fix:** Check the dimension name. The error suggests close matches.


OVER and NON ADDITIVE BY conflict
-----------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   Cannot combine OVER clause with NON ADDITIVE BY on metric '<name>'.
   Use one or the other.

**Cause:** A metric definition includes both a window function ``OVER (...)`` clause and a ``NON ADDITIVE BY (...)`` clause. These are mutually exclusive features.

**Fix:** Use either ``NON ADDITIVE BY`` (for semi-additive snapshot aggregation) or ``OVER`` (for window functions), not both on the same metric.


OVER clause not allowed on derived metric
-------------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   OVER clause not allowed on derived metric '<name>'. Only qualified metrics
   (alias.name) can use OVER.

**Cause:** A derived metric (one without a table alias) has an ``OVER`` clause. Window metrics require a qualified name (``alias.metric_name``) because they need a source table for join resolution.

**Fix:** Add a table alias to the metric name: change ``my_metric AS AVG(total) OVER (...)`` to ``alias.my_metric AS AVG(total) OVER (...)``.


.. _ref-err-materialization:

Materialization Errors
-----------------------

.. versionadded:: 0.7.0

These errors occur when validating the ``MATERIALIZATIONS`` clause.


Duplicate materialization name
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: text

   Duplicate materialization name '<name>'.

**Cause:** Two or more materializations in the same view share the same name.

**Fix:** Give each materialization a unique name.


Materialization dimension not found
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: text

   Materialization '<name>': dimension '<dim>' not found in semantic view
   dimensions. Did you mean '<suggestion>'?

**Cause:** A materialization references a dimension name that does not exist in the view's ``DIMENSIONS`` clause.

**Fix:** Check the dimension name against the declared dimensions. The error suggests close matches.


Materialization metric not found
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: text

   Materialization '<name>': metric '<met>' not found in semantic view
   metrics. Did you mean '<suggestion>'?

**Cause:** A materialization references a metric name that does not exist in the view's ``METRICS`` clause.

**Fix:** Check the metric name against the declared metrics. The error suggests close matches.


Two members of one name in a materialization
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: text

   materialization '<name>' names o.region and c.region, which its table would
   hold in one column 'region'; list them in separate materializations

**Cause:** A materialization lists two members that two tables each declare under one name. Its table holds one column per member name, so it cannot hold both.

**Fix:** List each of them in a materialization of its own, over a table of its own.


Empty materialization coverage
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: text

   Materialization '<name>': must specify at least one of DIMENSIONS or METRICS.

**Cause:** A materialization entry declares only a ``TABLE`` with neither ``DIMENSIONS`` nor ``METRICS``.

**Fix:** Add at least one of ``DIMENSIONS (...)`` or ``METRICS (...)`` to the materialization entry.


.. _ref-err-yaml:

YAML Errors
============

.. versionadded:: 0.7.0

These errors occur when using ``FROM YAML`` or ``FROM YAML FILE`` to create a semantic view, or when exporting with :ref:`READ_YAML_FROM_SEMANTIC_VIEW() <ref-read-yaml>`.


Dollar-quote errors
--------------------

.. code-block:: text

   Expected '$' to begin dollar-quoted string

   Unterminated dollar-quote opening delimiter

   Unterminated dollar-quoted string (expected closing '<delimiter>')

**Cause:** The ``FROM YAML`` body is not properly enclosed in dollar-quote delimiters.

**Fix:** Ensure the YAML content starts with ``$$`` (or ``$tag$``) and ends with the matching closing delimiter.


Trailing content after dollar-quote
-------------------------------------

.. code-block:: text

   Unexpected content after closing dollar-quote: '<text>'

**Cause:** Extra text appears after the closing ``$$`` delimiter.

**Fix:** Remove any content between the closing ``$$`` and the statement terminator.


Empty file path
----------------

.. code-block:: text

   File path cannot be empty.

**Cause:** ``FROM YAML FILE`` was used with an empty single-quoted string.

**Fix:** Provide a valid file path: ``FROM YAML FILE '/path/to/file.yaml'``


Missing file path quotes
--------------------------

.. code-block:: text

   Expected single-quoted file path after FILE keyword.

**Cause:** The file path after ``FROM YAML FILE`` is not enclosed in single quotes.

**Fix:** Use single quotes around the file path: ``FROM YAML FILE '/path/to/file.yaml'``


YAML size limit exceeded
--------------------------

.. code-block:: text

   YAML definition for semantic view '<name>' exceeds size limit
   (<size> bytes > <cap> bytes).

**Cause:** The YAML content exceeds the 1 MiB (1,048,576 bytes) size cap.

**Fix:** Reduce the YAML definition size, or split the semantic view into multiple smaller views.


YAML parsing error
-------------------

.. code-block:: text

   invalid YAML definition for semantic view '<name>': <details>

For example, a definition without a ``metrics`` key fails with:

.. code-block:: text

   invalid YAML definition for semantic view 'sales': missing field `metrics`

**Cause:** The YAML content is not valid YAML or does not match the expected semantic view definition schema.

**Fix:** Check the YAML syntax and structure against :ref:`ref-yaml-format`. The definition must include ``tables`` and both the ``dimensions`` and ``metrics`` keys (use ``[]`` for one of them if the view has none), and at least one of the two must be non-empty.


.. _ref-err-query:

Query Errors
============

These errors occur at query time, when querying with the :ref:`SEMANTIC_VIEW(...) <ref-sv-construct>` construct, :ref:`semantic_view() <ref-semantic-view-function>`, :ref:`explain_semantic_view() <ref-explain-semantic-view>`, or :ref:`standard SQL <howto-standard-sql>` over the view by name. A standard-SQL query turns into the construct, so after the checks under :ref:`ref-err-standard-sql` it can raise any error in this section; those messages name the construct's clauses (``METRICS``, ``FACTS``) or the matching function parameter (``where_clause`` for the query's ``WHERE``).


.. _ref-err-construct:

Malformed SEMANTIC_VIEW(...)
----------------------------

.. versionadded:: 0.16.0

.. code-block:: text

   Parser Error: expected DIMENSIONS, METRICS, FACTS, WHERE or VARIABLES after the view name in SEMANTIC_VIEW(...), got: ,

   Parser Error: METRICS given twice in SEMANTIC_VIEW(...)

   Parser Error: METRICS needs at least one item

**Cause:** The construct's clauses are not where the grammar expects them. The usual slips are a comma after the view name (the construct has none), a clause written twice, and a clause with no items.

**Fix:** Write the view name, then each clause at most once, each with at least one item: ``SEMANTIC_VIEW(shop DIMENSIONS region METRICS revenue, order_count)``. To add items, extend the one clause rather than repeating it.


Parameter outside WHERE
-----------------------

.. versionadded:: 0.16.0

.. code-block:: text

   Parser Error: prepared statement parameters are only supported in the WHERE clause of SEMANTIC_VIEW(...)

**Cause:** A prepared-statement parameter (``?``, ``$1``, ``$name``) appears in ``DIMENSIONS``, ``METRICS`` or ``FACTS``.

**Fix:** Use parameters only in the construct's ``WHERE`` and in the values of its ``VARIABLES`` (see :ref:`ref-sv-variables`). To choose the view, the dimensions or the metrics at run time, use :ref:`semantic_view() <ref-semantic-view-function>`, whose arguments can all be bound.


Two columns with the same name
------------------------------

.. versionadded:: 0.16.0

.. code-block:: text

   semantic view '<view>': two columns of the query are named '<name>'; give one of them another name with AS

**Cause:** Two items produce the same column name, through an alias or because an alias repeats a member's name.

**Fix:** Give one of them another alias.


.. _ref-err-reads-itself:

View that reads itself
----------------------

.. versionadded:: 0.18.0

.. code-block:: text

   semantic view '<view>' reads itself: a table defined by a query in it reads the view, directly or through other semantic views, so it would expand without end

**Cause:** A :ref:`table defined by a query <howto-query-tables>` calls ``semantic_view()`` on the view it belongs to, or on another semantic view whose definition leads back to it. ``CREATE OR REPLACE`` checks the query against the view it replaces, so such a definition is stored, but no query of it can finish. Releases up to 0.18.0 expanded the view until DuckDB's expression depth limit, and on Windows the process could crash first.

**Fix:** Change the table's query so that it reads the tables the view is built on, not the view.


.. _ref-err-query-variables:

Variables in a query
--------------------

.. versionadded:: 0.18.0

.. code-block:: text

   semantic view '<view>': variable '<name>' has no default, so the query must set it: VARIABLES <name> = <value> in SEMANTIC_VIEW(...), or variables := {'<name>': <value>} in semantic_view(); a standard-SQL query cannot set variables, so query the view one of those ways, or give the variable a default

   semantic view '<view>': variable '<name>' is set twice

   semantic view '<view>' has no variable '<name>'. Did you mean '<closest>'?

   Binder Error: semantic_view: variables must be a struct of values by name, e.g. variables := {'min_amount': 2000}, not <type>

   Parser Error: VARIABLES comes last in SEMANTIC_VIEW(...), after <CLAUSE>

   Parser Error: expected 'name = value' in VARIABLES, got: <text>

   Parser Error: a variable's value can't be a query

   Binder Error: semantic_view: variable '<name>' is set to a <type>; a variable can't be a list, array, STRUCT, MAP, UNION, VARIANT or JSON

**Cause and fix**, in the same order:

- The view declares a :ref:`variable <ref-create-variables>` with no default, and the query does not set it. Every query of the view must set such a variable, even one that reads no member that uses it, as in Snowflake. Set it in the construct's ``VARIABLES`` or in ``variables := {...}``. A :ref:`standard-SQL query <howto-standard-sql>` cannot set variables, so query such a view with ``SEMANTIC_VIEW(...)`` instead, or give the variable a default.
- The query sets a variable the view does not declare. The hint names the closest declared variable, when one is close. Check the spelling against :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>`.
- ``variables`` is not a struct with named fields, such as ``row(1)``. Pass ``{'name': value, ...}``. ``explain_semantic_view`` reports the same error under its own name.
- A clause follows ``VARIABLES`` in the construct. Move ``VARIABLES`` to the end, after ``WHERE``.
- An item in ``VARIABLES`` is not an assignment. Write ``name = value`` or ``name => value``.
- A value is a ``SEMANTIC_VIEW(...)`` query. A variable's value cannot be a query. A plain subquery as a value, such as ``(SELECT 'x')``, gets DuckDB's own ``Table function cannot contain subqueries``. Compute the value first, and pass it as a value or a prepared-statement parameter.
- The value is nested or semi-structured, which a variable can't be, even one declared with no type. Pass a scalar value.


.. _ref-err-expression-items:

Expression item errors
----------------------

.. versionadded:: 0.16.0

An :ref:`expression item <ref-sv-expression-items>` is checked against the rules for its clause. Each message quotes the expression as you wrote it:

.. code-block:: text

   '<name>' in '<expression>' is not a dimension, fact or metric of semantic view '<view>'; an expression item can only read the view's members

   '<expression>' uses '<a>' and '<b>', which belong to different tables; the dimensions and facts of <item> must belong to one table

   '<expression>' in DIMENSIONS holds the aggregate function '<function>'; an aggregate goes in METRICS

   '<name>' in '<expression>' is a fact; in METRICS a dimension or fact can only be used inside an aggregate

   '<name>' in '<expression>' is a metric; an ad-hoc aggregate can only use dimensions and facts

   '<expression>' refers to no dimension or fact; an ad-hoc aggregate must use at least one. To count rows, declare a metric on a table, such as '<alias>.order_count AS COUNT(*)', and query that metric

   '<expression>' holds a window function; a query item cannot, so declare a window metric in the semantic view

   '<expression>' in FACTS holds a subquery; only a DIMENSIONS item or the WHERE clause can

   '<expression>' in METRICS holds a subquery; only a DIMENSIONS item or the WHERE clause can

**Cause and fix**, in the same order:

- The expression names a column the view does not declare, such as a raw table column. An expression reads only the view's members. Declare the column as a dimension or fact, or use the member that already wraps it.
- A ``DIMENSIONS`` or ``FACTS`` expression, or one aggregate in ``METRICS``, mixes members of two tables. Its members must belong to one table, so query them as two items.
- An aggregate in ``DIMENSIONS`` or ``FACTS``. Move the item to ``METRICS``.
- A dimension or fact used bare in ``METRICS``. Wrap it in an aggregate (``max(amount)``), or move it to ``DIMENSIONS``.
- An aggregate over a metric, as in ``sum(revenue)``. A metric is already aggregated; use it as it is, or aggregate the fact it is built from.
- An aggregate that names no member, such as ``count(*)``, has no table to be computed over. Declare it as a metric in the view (``o.order_count AS COUNT(*)``) and query that.
- A window function. Declare a :ref:`window metric <howto-window-metrics>`.
- A ``DIMENSIONS`` expression whose members all sit inside a subquery, such as ``(SELECT max(code) FROM codes)``, gets the "refers to no dimension or fact" error above. Use a dimension outside the subquery, as in ``region IN (SELECT code FROM codes)``.
- A subquery in a ``FACTS`` or ``METRICS`` item. Move the comparison to a ``DIMENSIONS`` item or to ``WHERE``, or declare a member over the subquery.


.. _ref-err-standard-sql:

Standard-SQL query refused
--------------------------

.. versionadded:: 0.17.0

A :ref:`standard-SQL query <howto-standard-sql>` over a semantic view follows Snowflake's rules for that form. A query that breaks one is refused before it becomes a ``SEMANTIC_VIEW(...)`` query, with an error naming the view:

.. code-block:: text

   semantic view '<view>': metric '<name>' must be passed to AGG, e.g. AGG(<name>)

   semantic view '<view>': dimension '<name>' must appear in GROUP BY

   semantic view '<view>': '<name>' must be passed to an aggregate or appear in GROUP BY

   semantic view '<view>': HAVING may refer only to metrics passed to AGG or another aggregate, not '<expression>'; filter dimensions in WHERE

   semantic view '<view>': AGG takes one metric, e.g. AGG(revenue)

   semantic view '<view>': GROUP BY position <n> is not in the SELECT list

   semantic view '<view>': SELECT * is not supported in a query over a semantic view; name the dimensions, metrics and facts to return

   semantic view '<view>' cannot be joined, pivoted or read alongside other tables; query it on its own (in a subquery or CTE) and join the result

   semantic view '<view>': window functions are not supported in a query over a semantic view; query it in a subquery and apply the window to the result

   semantic view '<view>': QUALIFY is not supported in a query over a semantic view; query it in a subquery and filter the result

   semantic view '<view>': GROUPING SETS, ROLLUP and CUBE are not supported in a query over a semantic view

   semantic view '<view>': sampling is not supported in a query over a semantic view; query it in a subquery and sample the result

   semantic view '<view>': a column alias list is not supported on a semantic view; alias the SELECT items instead

   semantic view '<view>': '<expression>' refers to '<table>' of an enclosing query; correlated references are not supported in a query over a semantic view (if '<table>' is meant as the view's own table, give the enclosing one another alias)

**Cause and fix**, in the same order:

- A metric named bare in ``SELECT``, ``ORDER BY`` or ``HAVING``. A metric is already aggregated: pass it to ``AGG``. In ``HAVING`` a ``SELECT`` alias that repeats a metric's name still names the metric, so write ``HAVING AGG(revenue) > 400``.
- A dimension in ``SELECT`` or ``ORDER BY`` that is not grouped. Add it to ``GROUP BY``, or write ``GROUP BY ALL``.
- A fact or name that is neither grouped nor aggregated, in a query with a ``GROUP BY`` (``SELECT region, amount ... GROUP BY region``) or inside an expression with an aggregate (``AGG(revenue) + amount``). Aggregate the fact, or group by it. A misspelled member name gives this error too.
- ``HAVING`` over a dimension or fact. Filter those in ``WHERE``, which runs before the metrics are computed.
- ``AGG`` with more than one argument, or with ``DISTINCT``, ``FILTER`` or ``ORDER BY`` inside it. Pass one metric.
- ``GROUP BY`` a position past the end of the ``SELECT`` list. Correct the number.
- ``SELECT *``. Name the dimensions and metrics, or use ``SELECT * FROM SEMANTIC_VIEW(...)``.
- The rest are refused in the query block that reads the view: a join or ``FROM`` list with other tables, ``PIVOT``, a window function, ``QUALIFY``, grouping sets, sampling, a column alias list (``FROM v AS s(a, b)``), or a qualified reference to a table of an enclosing query. Query the view in a subquery or CTE, then join, window, filter or sample its result.

In a query with no ``GROUP BY``, a ``SELECT`` item that is neither grouped nor aggregated is a fact. Alongside an ``AGG`` it raises :ref:`Cannot combine facts and metrics <ref-err-facts-metrics>`, which is also what a misspelled member name next to an ``AGG`` gives there.

A name in ``FROM`` that is a table, a view, a CTE in scope, or a Python DataFrame or relation is read as that, not as a semantic view, and a name that is none of these gets DuckDB's own ``Catalog Error: Table with name ... does not exist!``.


View not found
--------------

.. code-block:: text

   Semantic view '<name>' not found. Did you mean '<suggestion>'?
   Available views: [<list>].
   Run SHOW SEMANTIC VIEWS to see all registered views.

**Cause:** No semantic view with the given name exists.

**Fix:** Check the view name. The error shows available views and suggests close matches.


Empty request
-------------

.. code-block:: text

   semantic view '<name>': specify at least one of DIMENSIONS, METRICS or FACTS
   (dimensions := [...], metrics := [...] or facts := [...]).
   Run DESCRIBE SEMANTIC VIEW <name> to see available dimensions, metrics, and facts.

**Cause:** Neither ``dimensions``, ``metrics``, nor ``facts`` was specified in the query.

**Fix:** Add at least one of ``DIMENSIONS``, ``METRICS`` or ``FACTS`` (``dimensions := [...]``, ``metrics := [...]``, or ``facts := [...]``).


Unknown dimension
-----------------

.. code-block:: text

   semantic view '<view>': unknown dimension '<name>'. Available: [<list>].
   Did you mean '<suggestion>'?

**Cause:** A requested dimension name does not match any dimension in the view.

**Fix:** Check the dimension name. Use :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` to see all available dimensions.


Unknown metric
--------------

.. code-block:: text

   semantic view '<view>': unknown metric '<name>'. Available: [<list>].
   Did you mean '<suggestion>'?

**Cause:** A requested metric name does not match any metric in the view.

**Fix:** Check the metric name. Use :ref:`DESCRIBE SEMANTIC VIEW <ref-describe-semantic-view>` to see all available metrics.


Duplicate dimension or metric
-----------------------------

.. code-block:: text

   semantic view '<view>': duplicate dimension '<name>'

   semantic view '<view>': duplicate metric '<name>'

**Cause:** The same dimension or metric appears more than once in the request. Duplicates are detected on the *resolved* item, so requesting both the bare and the table-qualified spelling of the same item (``'region'`` and ``'o.region'``) is also rejected.

**Fix:** Remove the duplicate from the ``dimensions`` or ``metrics`` list.


COUNT(*) on a joined table requires a PRIMARY KEY
-------------------------------------------------

.. code-block:: text

   semantic view '<view>': metric '<name>' uses COUNT(*) on joined table
   '<alias>'. The generated LEFT JOIN produces one NULL-extended row per
   base-table row with no match in '<alias>', which COUNT(*) would count --
   so the expansion rewrites COUNT(*) to COUNT(<primary key>) for non-base
   tables, but table '<alias>' has no PRIMARY KEY declared in the TABLES
   clause. Add PRIMARY KEY (cols) to '<alias>' or use an explicit column:
   COUNT(<alias>.<column>).

**Cause:** A queried metric (directly, via a derived metric, or as a window metric's inner aggregate) is ``COUNT(*)`` on a table other than the base table. Generated joins are ``LEFT JOIN``\ s, so ``COUNT(*)`` would also count the NULL-extended row produced for each base row with no match -- silently inflating the result. The expansion protects against this by rewriting ``COUNT(*)`` to ``COUNT(<first primary key column>)`` for non-base source tables, which requires the table to declare a ``PRIMARY KEY``.

Since v0.14.0 a metric is normally aggregated from its own table, where there are no NULL-extended rows, so this error is rare: it is raised only for the query shapes that still use a base-table ``LEFT JOIN`` (for example a dimension with no source table in a definition stored by an older version).

**Fix:** Declare ``PRIMARY KEY (<cols>)`` for the metric's source table in the ``TABLES`` clause, or define the metric as ``COUNT(<alias>.<column>)`` over a NOT NULL column.


.. _ref-err-fan-trap:

Fan trap detected
-----------------

.. code-block:: text

   semantic view '<view>': fan trap detected -- metric '<metric>' (table '<table>')
   would be duplicated when joined to dimension '<dim>' (table '<table>') via
   relationship '<rel>' (many-to-one cardinality, inferred: FK is not PK/UNIQUE).
   This would inflate aggregation results. Remove the dimension, use a metric from
   the same table, or restructure the relationship.

**Cause:** A dimension or filter sits below the metric's grain: reaching it from the metric's table crosses a one-to-many join boundary. Such a query is normally answered, each row of the metric's table counted once in every group it reaches, as in Snowflake (see :ref:`howto-fan-detect`). It is refused, as a fan trap, when that can't be done:

- the metric's table has no ``PRIMARY KEY`` to count its rows by;
- the metric is a semi-additive metric whose ``NON ADDITIVE BY`` dimension is not queried;
- the hop crosses one of a role-played table's relationships back toward the table that holds them, such as an airport count by a flight's carrier (the message calls this a role-played table);
- the one-to-many hop walks an ASOF or range relationship backwards, from the referenced table to the referencing one, which Snowflake refuses for ASOF too.

In the first three cases the message ends with a sentence saying why the fan-out could not be counted once. When another metric in the query whose rows fan out too is the reason, the error is reported for that metric and the sentence names it and its cause, for example ``... only when every metric in the query can be, and metric 'last_rev' is semi-additive and its NON ADDITIVE BY dimension 'day' is not queried.`` Each of the other metrics is answered on its own.

**Fix:** Declare a ``PRIMARY KEY`` on the metric's table when that is the cause. Otherwise see :ref:`howto-fan-traps`: remove the problematic dimension, use a metric from the same table as the dimension, or restructure the view.


Fact reached across a fan-out
-----------------------------

.. code-block:: text

   semantic view '<view>': fan trap detected -- '<metric>' (table '<table>')
   references the fact '<fact>' on table '<fact_table>', and relationship
   '<rel>' fans out on the way there, so joining it would multiply '<metric>'s
   rows. Reference a fact on a table reachable without fanning out, or define
   the fact on '<table>'.

**Cause:** A metric references a fact on a table that sits on the "many" side of a relationship from the metric's table (for example, a metric on ``orders`` using a fact on ``line_items``). Joining that table would repeat each of the metric's rows once per child row.

**Fix:** Move the fact to the metric's own table, reference a fact on a parent (many-to-one) table instead, or define the metric on the child table. See :ref:`howto-facts`.


Ambiguous dimension path
-------------------------

.. code-block:: text

   semantic view '<view>': dimension '<dim>' is ambiguous -- table '<table>'
   is reached via multiple relationships: [<rel1>, <rel2>]. Give every metric
   in the query a USING that names one of them, or use a dimension from a
   non-ambiguous table. If every metric already has one, this query cannot be
   split by path (metrics beside a semi-additive one): query the metrics
   separately.

**Cause:** A dimension comes from a table reachable via multiple named relationships (role-playing pattern), and a metric in the query reaches it across those relationships with no ``USING`` clause that selects one path (or the query has no metrics and also names a member on the table that holds the relationships, so it has to cross one of them). With no metrics and every member on the role-playing table or above it, the query reads that table's own rows and needs no path. A metric whose own way to the table avoids those relationships needs none either: a ``lounges`` table that references ``airports`` once, or a ``regions`` table above them, is grouped by an airport's city along its own relationship, as in Snowflake. A metric on a table further from the dimension, such as a child of the table that holds the relationships, cannot name a path at all, because a ``USING`` relationship must start at the metric's own table. The same message appears when every metric names a path but they name different ones in a query that is not grouped per path: metrics beside a semi-additive metric whose ``NON ADDITIVE BY`` dimension is not queried. A window metric names its path through its inner metric, or through its own ``USING`` when the inner metric has none.

**Fix:** See :ref:`howto-role-playing`. Give each metric ``USING (<rel_name>)``, for example by writing ``f.departures USING (<rel_name>) AS f.flight_count`` over a plain metric, or use a dimension from a table that is not a role-playing target.

.. versionchanged:: 0.18.0

   Every metric needs its own ``USING``. A metric without one used to take the
   path of a co-queried metric that had one.

A dimension on a table reached only *through* the role-playing table, such as
``regions`` referenced by ``airports``, or ``airport_details`` that references
``airports`` one-to-one, reports the same problem in this form:

.. code-block:: text

   semantic view '<view>': dimension '<dim>' is ambiguous -- its table '<table>'
   is reachable only through the role-playing table '<rp_table>', which is
   joined via multiple relationships: [<rel1>, <rel2>]. Query it with metrics
   that each name one of them in their USING (a metric on '<rp_table>' itself
   cannot), ...

When the dimension's table itself references the role-playing table, such as
``gates`` that reference ``airports``, it is below that table rather than
reached through it: a flights metric would cross one of the airports' roles and
then fan out from the airports to their gates, which no ``USING`` changes, and
Snowflake refuses it too. That case reads:

.. code-block:: text

   semantic view '<view>': dimension '<dim>' cannot be grouped by here -- its
   table '<table>' references the role-playing table '<rp_table>', so a metric
   that reaches '<rp_table>' across one of its relationships [<rel1>, <rel2>]
   then fans out from table '<rp_table>' to table '<table>', which no USING
   changes ...

Query it with metrics on either of those two tables, which reach it without
crossing a role.

The relationships each message lists are the roles: those of a table that
references the role-playing table more than once. A relationship from a table
that references it once (the gates' own) is not one a ``USING`` can pick, so it
is left out.

The first form has the same causes and fixes as above. The dimension takes its path from the
metrics, so a query with no metrics, or with a metric declared on the
role-playing table (whose ``USING`` cannot start there), has no path to give
it. When every metric names a path, the region follows it: ``departures`` by
region groups by the departure airport's region, and ``departures`` by
terminal reads the departure airport's details.

.. versionchanged:: 0.18.0

   A dimension past the role-playing table used to be refused even when every
   metric named a path to it.

.. versionchanged:: 0.19.0

   A dimension on a table that references the role-playing one, such as
   ``airport_details``, follows the metric's path too. It used to be refused
   even when every metric named one.


Ambiguous fact or metric on a role-playing table
------------------------------------------------

.. versionchanged:: 0.14.0

   These queries used to return the numbers of whichever relationship was
   declared first.

.. code-block:: text

   semantic view '<view>': '<member>' is ambiguous -- it references fact '<fact>'
   on table '<table>', which requires the role-playing table '<table>', joined via
   multiple relationships: [<rel1>, <rel2>]. A metric over a fact on '<table>'
   itself must name exactly one of them with USING; a dimension, or a fact on a
   table reached only through '<table>', has no way to pick a role.

   semantic view '<view>': metric '<metric>' is ambiguous -- it aggregates table
   '<table>', which requires the role-playing table '<table>', joined via
   multiple relationships: [<rel1>, <rel2>]. A metric on that table cannot name a
   role (USING relationships must originate from the metric's own table); declare
   it on the referencing table with USING instead, e.g.
   <table>.<metric> USING (<relationship>) AS SUM(<fact>).

**Cause:** The first form: a metric, dimension, or fact reaches a fact on a role-playing table (or on a table reached only through one), and nothing says which relationship to read it through. The second form: a metric is declared on the role-playing table itself (or on a table reached only through it), where ``USING`` cannot be attached, and the query would join the metric's rows to a table across those relationships without saying which one. Since 0.19.0 the usual case, such a metric grouped or filtered by a dimension across them (a flight's carrier, beside an airport count) or with a ``NON ADDITIVE BY`` dimension there, is reported as a :ref:`fan trap <ref-err-fan-trap>` instead. A metric on the role-playing table queried with no dimension, alone or beside metrics on other tables, is computed over its own table's rows and needs no role, and so is one grouped or filtered by its own table's dimensions, or by a dimension it reaches without crossing those relationships (the airports' one-to-one details).

**Fix:** Declare the metric on the referencing table and give it a ``USING`` that names one relationship, for example ``f.dep_elev USING (dep_airport) AS SUM(a.elev)``. See :ref:`howto-rp-facts`.


Metric cannot be co-queried with a semi-additive metric
--------------------------------------------------------

.. code-block:: text

   semantic view '<view>': metric '<name>' (expression: <expr>) cannot be
   co-queried with semi-additive metric '<semi>': <reason>. Snapshot expansion
   for NON ADDITIVE BY requires every co-queried metric to be a single
   aggregate call SUM/COUNT/AVG/MIN/MAX(<expression>) without '*', DISTINCT,
   or surrounding expression text. Query '<name>' and '<semi>' separately.

**Cause:** The query mixes an active semi-additive metric (its ``NON ADDITIVE BY`` dimension is not in the query) with a metric whose expression cannot be decomposed for the snapshot CTE: ``COUNT(*)``, a ``DISTINCT`` aggregate, arithmetic around the aggregate (``SUM(x) * 0.1``), a wrapped aggregate (``COALESCE(SUM(x), 0)``), or a derived metric.

**Fix:** Query the two metrics separately, or redefine the co-queried metric as a single bare aggregate call (e.g. ``COUNT(<pk_column>)`` instead of ``COUNT(*)``).


Semi-additive metric expression cannot be expanded
---------------------------------------------------

.. code-block:: text

   semantic view '<view>': semi-additive metric '<name>' (expression: <expr>)
   cannot be expanded: <reason>. NON ADDITIVE BY snapshot expansion requires
   the metric to be a single aggregate call SUM/COUNT/AVG/MIN/MAX(<expression>)
   without '*' or DISTINCT.

**Cause:** The ``NON ADDITIVE BY`` metric's own expression is not a single decomposable aggregate call, so the snapshot CTE cannot split it into a per-row column plus an outer re-aggregation.

**Fix:** Redefine the metric as a single aggregate call over a plain expression (e.g. ``SUM(a.balance)``).


Private metric
--------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': metric '<name>' is private and cannot be queried
   directly. Private metrics can only be used in derived metric expressions.

**Cause:** A metric marked ``PRIVATE`` was requested in ``METRICS`` (the ``metrics := [...]`` list), or used in an expression item.

**Fix:** Private metrics exist for internal composition only. Query a public derived metric that uses the private metric, or recreate the view without the ``PRIVATE`` keyword. See :ref:`howto-metadata-annotations`.


Private fact
------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': fact '<name>' is private and cannot be queried
   directly. Private facts can only be used in derived expressions.

**Cause:** A fact marked ``PRIVATE`` was requested in ``FACTS`` (the ``facts := [...]`` list), or used in an expression item.

**Fix:** Remove the ``PRIVATE`` keyword from the fact to make it queryable, or reference the fact only from metric expressions.


.. _ref-err-many-to-many-key:

Many-to-many relationship without a key
---------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   semantic view '<view>': metric '<metric>' cannot be grouped or filtered by
   dimension '<dim>' across many-to-many relationship '<rel>': each row of table
   '<table>' is counted once per value it matches, by its key, and table
   '<table>' has no PRIMARY KEY. Declare PRIMARY KEY (cols) for '<table>' in the
   TABLES clause, or leave out the members across the relationship.

**Cause:** A metric is grouped or filtered by a member on the other side of a :ref:`direct many-to-many relationship <ref-create-direct-many-to-many>`, and its table has no ``PRIMARY KEY`` to count each of its rows once by. Snowflake refuses the same query (010933). A ``FACTS`` query filtered across the relationship, with nothing from the other side in its list, says ``a FACTS query of table '<table>'`` in place of the metric: it returns each row of its table once, by the key.

**Fix:** Declare a ``PRIMARY KEY`` for the table in the ``TABLES`` clause, or query the metric without members across the relationship.


.. _ref-err-lod-rule:

LOD expression rules
--------------------

.. versionadded:: 0.20.0

.. code-block:: text

   metric 'avg_orders' reads two LOD expressions in one aggregate call. An
   aggregate function can read only one LOD expression; aggregate each on its own.

**Cause:** ``CREATE`` found an :ref:`LOD expression <ref-create-lod>` that breaks one of Snowflake's rules. The message names the member and the rule; the rules are:

- A fact, dimension or metric with a table prefix cannot hold or read an LOD expression (Snowflake's 010946): ``... has a table prefix and reads LOD expression '<name>'``.
- An LOD expression is one aggregate over facts and dimensions (010943): ``... must be a single aggregate over facts or dimensions``, or ``... reads '<name>', which is no fact or dimension of the view``.
- An LOD fact or dimension is the aggregate and its clause, nothing around them: ``... holds an LOD expression inside a larger expression``.
- An LOD expression cannot read another (010952), and its ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS`` cannot list one (010945), an expression (000002), or an empty entry (``... has an empty entry in FIXED DIMENSIONS``).
- A metric reads an LOD expression inside an aggregate call, one per call (010951), with nothing else from the view in that call.
- The table the expression aggregates must reference every table its dimensions read, along one path.
- A materialization cannot cover an LOD expression.

**Fix:** Follow the rule the message names: drop the table prefix, define an expression as a dimension first and list the dimension, or aggregate each LOD expression in its own call.


.. _ref-err-lod-query:

INCLUDE or EXCLUDE expression in a query
----------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   semantic view 'sales': LOD fact 'orders_incl_customer' uses INCLUDE DIMENSIONS,
   so it is computed at the query's grain, and can be read only in METRICS, as
   the argument of an aggregate function (such as AVG(orders_incl_customer)),
   not in FACTS.

**Cause:** The query reads an :ref:`LOD expression <ref-create-lod>` with ``INCLUDE DIMENSIONS`` or ``EXCLUDE DIMENSIONS``, which is computed at the query's dimensions, and the query gives it no grain to compute at. Snowflake refuses the same queries (010969, 010970). The message names the expression and says which:

- It is named in ``DIMENSIONS``, ``FACTS`` or ``WHERE``, where it has no grain: ``... can be read only in METRICS ...``.
- The query groups by an expression item: ``... can't be beside an expression in DIMENSIONS``.
- The query groups or filters by an LOD dimension, which has a grain of its own: ``... can't be grouped by LOD dimension '<name>' ...``, or ``... that WHERE reads LOD expression '<name>' ...``.
- The query groups or filters by a table that neither the aggregated table nor the table the query's rows are listed from (a table below it, such as returns below orders) reaches along foreign keys by one path: ``... does not reference along foreign keys by one path``. Across a diamond the expression follows one path (see :ref:`howto-lod-diamond`), and this is the error for a query that also groups or filters by a table on the other path, such as orders by manager filtered by store when the path through the customers is taken.

**Fix:** Read the expression in a metric, as the argument of an aggregate function. Group by dimensions the view defines (define an expression as a dimension first), and leave out the LOD dimension or the table the message names.


.. _ref-err-lod-many-to-many:

LOD expression across a many-to-many relationship
-------------------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   semantic view '<view>': the query reads an LOD expression and reaches across
   many-to-many relationship '<rel>'. An LOD expression cannot be read across a
   many-to-many relationship; query it without the members on the relationship's
   far side

**Cause:** The query reads an :ref:`LOD expression <ref-create-lod>`, in a metric, a dimension, a fact or the filter, and also a member across a :ref:`direct many-to-many relationship <ref-create-direct-many-to-many>`. Snowflake refuses the same query (010959).

**Fix:** Query the LOD expression without the members on the relationship's far side, or query those members without the LOD expression.


.. _ref-err-lod-row-level:

LOD expression read as a row-level value
----------------------------------------

.. versionadded:: 0.20.0

.. code-block:: text

   '<name>' in '<item>' is an LOD dimension; an expression item cannot read one
   as a row-level value. Name it on its own, or aggregate it in METRICS

**Cause:** An expression item of a query, such as ``DIMENSIONS orders_by_region + 1``, reads an LOD fact or dimension inside a larger expression. Only a bare LOD member, or an aggregate of an LOD fact alone (``METRICS AVG(orders_per_customer)``), can be read.

**Fix:** Name the LOD member on its own, or declare the expression in the view as a new LOD expression.


.. _ref-err-facts-metrics:

Cannot combine facts and metrics
----------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': cannot combine facts and metrics in the same query.
   Use FACTS or METRICS (facts := [...] or metrics := [...]), not both.

**Cause:** The query includes both ``FACTS`` and ``METRICS`` (``facts := [...]`` and ``metrics := [...]``). Facts are row-level expressions; metrics are aggregated. These modes are mutually exclusive.

**Fix:** Run two separate queries -- one for facts and one for metrics.


.. _ref-err-facts-dimensions:

Cannot query facts with dimensions
----------------------------------

.. versionadded:: 0.18.0

.. code-block:: text

   semantic view '<view>': querying FACTS with DIMENSIONS is not supported. List the dimensions in FACTS
   for one row per source row, or the facts in DIMENSIONS for one row per distinct value.

**Cause:** The query lists facts in ``FACTS`` and dimensions in ``DIMENSIONS`` (``facts := [...]`` and ``dimensions := [...]``). As in Snowflake, a query reads members either row by row or grouped, not both.

**Fix:** For one row per source row, move the dimensions into ``FACTS``: a dimension listed there is read row by row. For one row per distinct value, move the facts into ``DIMENSIONS``: a fact listed there is grouped on. See :ref:`howto-query-facts-dims`.


Unknown fact
------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': unknown fact '<name>'. Available: [<list>].
   Did you mean '<suggestion>'?

**Cause:** A requested fact name does not match any fact in the view's ``FACTS`` clause.

**Fix:** Check the fact name against declared facts. The error suggests close matches.


Duplicate fact
--------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': duplicate fact '<name>'

**Cause:** The same fact name appears more than once in the ``facts := [...]`` list.

**Fix:** Remove the duplicate from the ``facts`` list.


Incompatible table paths for facts
------------------------------------

.. versionadded:: 0.6.0

.. versionchanged:: 0.12.0
   The rule is now about row multiplication rather than tree position, and the
   message wording changed to match. Pairs that are reachable one way without
   fanning out -- a fact on a table that references the base table, with a
   dimension on a table the base table references -- are now accepted.

.. versionchanged:: 0.17.0
   Two tables that neither reaches are accepted when a third table the query
   reads reaches both: a fact on ``orders`` with a dimension on ``customers``
   and one on ``products``, which ``orders`` both references.

.. code-block:: text

   semantic view '<view>': fact query references objects from incompatible
   table paths -- neither table '<table_a>' nor '<table_b>' can be reached
   from the other without crossing a one-to-many relationship, so joining
   them would duplicate the rows returned

**Cause:** A fact query does not aggregate, so it returns rows as they are. Reaching one of these two tables from the other means traversing a one-to-many relationship *against* its direction -- every row on one side matching many on the other -- and that holds whichever of the two you start from. The rows returned would silently be duplicates. The usual shape is two tables that both reference a third (``line_items`` and ``shipments`` both referencing ``orders``): joining both multiplies each one's rows by the other's.

**Fix:** Query the two tables separately. Facts and dimensions can be combined freely as long as one table of the query reaches every other without fanning out -- a chain of many-to-one relationships is fine, however long, and so are two tables that one the query reads both references.



Unrelated tables
----------------

.. versionadded:: 0.19.0

.. code-block:: text

   semantic view '<view>': tables '<table_a>' and '<table_b>' are not related
   -- no table reaches both by following relationships many-to-one, and their
   paths do not meet at a table that a table with a metric reaches them
   through, along one path of plain relationships (none ASOF, range or a
   second role), so no rows hold their members together. Query them separately

**Cause:** A query with dimensions and no metrics reads the one table that every queried dimension, and every member its ``WHERE`` names, can be reached from by following relationships toward the referenced table. When no table reaches two of them, the query is still answered if the table where their paths meet has a metric, or a table every member is reached from through it does, such as a parent of that table (see :ref:`Dimensions only <ref-sv-modes>`). The error means neither holds. The usual shape is dimensions on two children of one parent, such as ``orders`` and ``tickets`` that both reference ``customers``, when ``customers`` and the tables above it have no metric. A metric on one of the children does not count: the other child is not reached from it. Adding a dimension on the parent does not relate them. Snowflake refuses the same query: ``The entities ... are not related``. The same error is raised when the table where the paths meet has a metric but the paths cannot be followed to it: two members are joined by more than one path, the paths meet more than once, or a hop on the way is an ``ASOF`` or range relationship or a table's second role.

**Fix:** Query each child's dimensions separately, each with the parent's if you need them. If no metric sits on the meeting table or above it and one belongs in the view, declaring it makes the query answerable, as in Snowflake. A metric does not help when the paths cannot be followed; query the members one path reaches instead.


.. _err-multi-path:

Table reached by more than one path
-----------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   semantic view '<view>': dimension '<dim>' is on table '<table>', which
   metric '<metric>' reaches from table '<from>' by more than one path:
   o -> c -> r, o -> s -> r. Give the metric a USING that names the first
   relationship of the path to follow, or query members one path reaches

**Cause:** The view reaches ``<table>`` from the metric's table along two chains of relationships through different tables (a diamond): orders reach regions through their customer and through their store. Grouping or filtering orders by region has to pick one, and the two give different numbers. The same error names a filter member (``filter member '<name>'``) or a fact the metric is written over, a semi-additive metric's ``NON ADDITIVE BY`` dimension (``NON ADDITIVE BY dimension '<dim>' of metric '<metric>'``: its snapshot reads the dimension whether or not it is queried), and a query with no metrics whose rows are read from ``<from>`` (``the query (with no metrics)``). Snowflake refuses the same queries: ``Multi-path relationship between the dimension entity ... and the base metric or dimension entity ... is not supported``.

**Fix:** Give the metric a ``USING`` that names the first relationship of one path, ``o.rev_by_store USING (o_store) AS SUM(amount)``, and the metric follows it: each order counts in its store's region. Metrics with different paths can be queried together; each is grouped through its own path and the results are merged on the queried dimensions. A query with no metrics cannot name a path: query members one path reaches, such as customers and their regions.

.. versionchanged:: 0.19.0

   These queries used to follow the path declared first, without saying so. A semi-additive metric's snapshot did too, for a ``NON ADDITIVE BY`` dimension on such a table.

.. code-block:: text

   semantic view '<view>': dimension '<dim>' is on table '<table>', which
   metric '<metric>' reaches from table '<from>' by no chain of relationships
   and by more than one path across a many-to-many relationship:
   c -> r <- s, c <- o -> s. A USING cannot choose between them, and
   Snowflake does not support this either (multi-path in a many-to-many
   relationship). Query members one path reaches

**Cause:** No chain of relationships leads from the metric's table to ``<table>``, so reaching it crosses a many-to-many relationship (``c <- o -> s``: the orders between customers and stores) or steps back along a relationship, and there is more than one way to do that. Customers reach stores through their orders and through their regions; books reach authors through either of two bridges (``b <- ba -> a``, ``b <- be -> a``); a book reaches ``book_authors`` directly and through its lead author (``b <- ba``, ``b -> a <- ba``). Each path gives a different number. The same error names a filter member, a semi-additive metric's ``NON ADDITIVE BY`` dimension (``NON ADDITIVE BY dimension '<dim>' of metric '<metric>'``) whether or not it is queried, and a query with no metrics whose members two bridges pair. Snowflake refuses the same queries: ``000002: Unsupported feature 'Multi-path in many-to-many relationship'``.

**Fix:** Query a metric on a table that reaches the member by a chain of relationships (``o.revenue`` by store, ``ba.credits`` by author country), or members one path reaches. To cross one way only, declare a view without the other path.

.. versionchanged:: 0.19.0

   Such views used to be refused at ``CREATE``.

.. code-block:: text

   semantic view '<view>': metric '<metric>' reaches table '<table>' along the
   path its USING names (o -> s -> r), which this query cannot follow: only the
   plan that computes each metric at its own grain follows a USING path, and
   this query does not fit that plan (a member that names no table, which only
   a view stored before every member had to name one can hold). Query the
   metric with fewer members

**Cause:** Only part of the query planner follows a path a ``USING`` picks through a diamond. A dimension or filter member declared on no table sends the query elsewhere, where it would follow the path declared first. ``CREATE`` and ``FROM YAML`` require a table on every member, so only a view stored by an earlier release can hold such a member; re-create it to name one. When the query also has a dimension or filter below the metric's grain, it is reported as a fan trap instead, since the plan that would count each row once per group declined the query too.

**Fix:** Query the ``USING`` metric without the members the message names.

.. versionchanged:: 0.19.0

   A semi-additive metric whose ``NON ADDITIVE BY`` dimension is not queried follows its ``USING`` path, its snapshot included. It used to be refused with this error.


Window metric over a window metric
------------------------------------

.. versionadded:: 0.19.0

.. code-block:: text

   Window metric '<metric>': inner metric '<inner>' is itself a window function
   metric. A window metric must be computed over an aggregate metric.

**Cause:** ``CREATE SEMANTIC VIEW`` refuses a window metric whose inner metric is a window metric. A window metric runs over the rows its inner metric gives per group, and a window metric gives no such rows of its own. A view stored before 0.19.0 with such a metric is refused when it is queried, with ``semantic view '<view>': window function metric '<metric>' is computed over '<inner>', which is itself a window function metric.``

**Fix:** Compute the window over the aggregate metric the inner window is built on.

.. versionchanged:: 0.19.0

   The error *cannot mix window function metrics with aggregate metrics* is gone: a window metric can be queried beside aggregate metrics (see :ref:`howto-window-beside`).


Window metric required dimension missing
------------------------------------------

.. versionadded:: 0.6.0

.. code-block:: text

   semantic view '<view>': window function metric '<metric>' requires
   dimension '<dim>' to be included in the query (used in <reason>)

**Cause:** A window function metric references a dimension in its ``PARTITION BY EXCLUDING``, ``PARTITION BY``, or ``ORDER BY`` clause, but that dimension was not included in the query's ``dimensions := [...]`` list. The ``<reason>`` value indicates which clause requires the dimension (``PARTITION BY EXCLUDING``, ``PARTITION BY``, or ``ORDER BY``).

**Fix:** Add the required dimension to the query. Use :ref:`SHOW SEMANTIC DIMENSIONS FOR METRIC <ref-show-dims-for-metric>` to see which dimensions are required (``required = TRUE``) for a window metric.


.. _ref-err-time-limit:

Query time limit exceeded
-------------------------

.. versionadded:: 0.15.0

.. code-block:: text

   INTERRUPT Error: Query exceeded maximum execution time

**Cause:** The session has a per-query time limit (``SET max_execution_time``, in milliseconds), and the query ran past it. This is DuckDB's own error. It applies to semantic-view queries and to the ``SHOW`` and ``DESCRIBE`` commands that report member data types (see :ref:`ref-sv-time-limits`).

**Fix:** Raise the limit, or turn it off for the session:

.. code-block:: sql

   SET max_execution_time = 60000;  -- 60 seconds
   RESET max_execution_time;        -- no limit


.. _ref-err-concurrent-ddl:

Concurrent DDL Errors
=====================

These errors relate to :ref:`DROP <ref-drop-semantic-view>` or :ref:`ALTER SEMANTIC VIEW <ref-alter-semantic-view>` when another writer modifies the catalog around the same time.


Existence guard on DROP / ALTER (and its autocommit window)
-----------------------------------------------------------

A non-``IF EXISTS`` ``DROP`` or ``ALTER`` runs a small existence check before its ``DELETE`` / ``UPDATE``. When the view is absent at check time you get:

.. code-block:: text

   semantic view '<name>' does not exist

and ``ALTER ... RENAME`` additionally raises, when the target name is taken:

.. code-block:: text

   semantic view '<new_name>' already exists

**Cause:** The view was not present (or the rename target was already present) when the guard evaluated -- either it never existed, or another connection had already committed the change by the time your statement ran.

**A subtlety under autocommit:** the guard and the ``DELETE`` / ``UPDATE`` are separate statements. Under autocommit (the default) they commit independently, so a concurrent commit that lands in the window *between* them is **not** caught by the guard: a concurrent ``DROP`` leaves your ``DROP`` deleting 0 rows and reporting success, and a rename target taken in that window surfaces a raw ``Constraint Error: Duplicate key`` from DuckDB instead of the friendly ``already exists`` message.

**Fix:** Decide on the contract you want. Use ``IF EXISTS`` if a missing target should silently no-op (``DROP SEMANTIC VIEW IF EXISTS my_view``, ``ALTER SEMANTIC VIEW IF EXISTS my_view ...``). If you need the check and the write to be atomic under concurrency, wrap the statement in an explicit transaction (``BEGIN; DROP SEMANTIC VIEW my_view; COMMIT;``): all statements then share one snapshot, and a conflicting concurrent commit makes your ``COMMIT`` fail with a retryable transaction-conflict error instead of slipping through the window. See :ref:`explanation-transactional-ddl` for the full mechanism.


.. _ref-err-resolution:

Name Resolution and Catalog Errors
==================================

These errors come from how a view name is resolved to a schema, and from which database holds the semantic view catalog.


Unqualified name that is not on the search path
-----------------------------------------------

.. code-block:: text

   semantic view '<name>' does not exist on the search path. It exists in
   schemas <schemas>, none of which are on the current search path (<path>).
   Qualify the reference as <schema>.<name>, or add the schema to search_path.

**Cause:** An unqualified reference resolves through the session's ``search_path``, the same rule DuckDB applies to an unqualified table name. A view of this name exists, but only in schemas that are not on the path -- so by that rule it is not visible from here. DuckDB would report a plain "does not exist"; this message says where the view actually is instead, because a bare not-found is confusing for something :ref:`SHOW SEMANTIC VIEWS <ref-show-semantic-views>` plainly lists.

This applies to reads and writes alike, and ``IF EXISTS`` does not suppress it: that clause means "do not complain if the view is absent", and a view sitting off the path is not absent. Suppressing it would let a ``DROP`` silently remove one of several same-named views.

**Fix:** Either qualify the reference (``DROP SEMANTIC VIEW analytics.sales``, ``SEMANTIC_VIEW(analytics.sales METRICS ...)``) or put the schema on the path (``SET search_path = 'analytics'``). When several schemas hold the name, the first one on the path wins.

**Note:** A view that is the *only* one of its name resolves whether or not its schema is on the path, so this error only appears once a second view shares the name.


DDL issued from an attached database
------------------------------------

.. code-block:: text

   semantic_views: semantic-view DDL was issued against database '<db>', but
   the semantic view catalog lives in a different database. Semantic views are
   single-catalog: manage them from the database the extension was loaded
   into, without USE-ing into an attached database.

**Cause:** The session ran ``USE`` on an attached database, then issued ``CREATE``, ``ALTER``, or ``DROP SEMANTIC VIEW``. Semantic view definitions are stored only in the database the extension was loaded into.

**Fix:** Switch back to that database (``USE memory``, or the name of your file database) before running semantic-view DDL. A view body can still read tables from an attached database by qualifying them (``TABLES (o AS other.main.orders ...)``). See :ref:`explanation-txn-ddl-attach`.


.. _ref-err-wildcard:

Wildcard Errors
================

.. versionadded:: 0.6.0

These errors occur when using ``alias.*`` wildcard patterns in ``dimensions``, ``metrics``, or ``facts`` parameters.


Unqualified wildcard
--------------------

.. code-block:: text

   unqualified wildcard '*' is not supported. Use table_alias.* to select
   all items for a specific table.

**Cause:** A bare ``*`` was used without a table alias prefix.

**Fix:** Use ``alias.*`` instead of ``*``. For example: ``DIMENSIONS o.*`` (``dimensions := ['o.*']``) to select all dimensions from the ``o`` table alias.


Unknown table alias in wildcard
---------------------------------

.. code-block:: text

   unknown table alias '<alias>' in wildcard '<alias>.*'. Available aliases:
   [<list>]

**Cause:** The table alias in a wildcard expression does not match any alias declared in the view's ``TABLES`` clause.

**Fix:** Check the alias name against the declared table aliases. The error lists all available aliases.
