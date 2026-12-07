.. meta::
   :description: Create a DuckDB semantic view from an Apache Ossie (Open Semantic Interchange) document written by this extension, Snowflake, dbt Core or another tool, and fix what a view cannot hold

.. _howto-ossie-import:

===========================================
How to Create a View from an Ossie Document
===========================================

.. versionadded:: 0.22.0

This guide shows how to turn an `Apache Ossie <https://github.com/apache/ossie>`_ document into a semantic view. The document can come from this extension's :ref:`Ossie export <howto-ossie-export>`, from Snowflake's ``SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW``, from dbt Core's ``target/osi_document.json`` or from any other tool that writes Ossie 0.1.1 or the 0.3.0 draft.

**Prerequisites:**

- The ``semantic_views`` extension loaded
- The tables the document's datasets name, reachable from your DuckDB session under those names


.. _howto-ossie-import-create:

Create the view
===============

Point ``CREATE SEMANTIC VIEW`` at the file:

.. code-block:: duckdb-sql

   CREATE SEMANTIC VIEW sales FROM OSSIE YAML FILE 'sales.ossie.yaml';

Or paste the document between dollar quotes:

.. code-block:: duckdb-sql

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

Each dataset becomes a table aliased by the dataset's name, so query members as usual:

.. code-block:: duckdb-sql

   SELECT * FROM SEMANTIC_VIEW(sales DIMENSIONS region METRICS revenue);

``CREATE OR REPLACE``, ``IF NOT EXISTS``, ``CREATE OR ALTER`` and ``COMMENT = '...'`` before ``FROM`` work as with the other forms. ``revenue`` lands on the ``orders`` table because it aggregates that dataset's columns; the :ref:`reference <ref-create-from-ossie-yaml>` lists how every part of a document is read.


.. _howto-ossie-import-copy:

Copy a view through Ossie
=========================

This extension's export reads back as the view it came from, in both Ossie versions, so an Ossie file is also a way to copy a view to another DuckDB database:

.. code-block:: duckdb-sql

   COPY (SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales'))
   TO 'sales.ossie.yaml' (FORMAT CSV, HEADER FALSE, QUOTE '');

   -- in the other database
   CREATE SEMANTIC VIEW sales FROM OSSIE YAML FILE 'sales.ossie.yaml';

The members of each kind come back grouped by table, which only changes the order ``SHOW`` and ``DESCRIBE`` list them in. To keep that order too, or to edit the definition by hand, use the :ref:`native YAML format <howto-yaml-definitions>`.


.. _howto-ossie-import-snowflake:

Import Snowflake's export
=========================

Snowflake writes its expressions in the ``SNOWFLAKE`` dialect only, and keeps table metrics, synonyms, tags, sample values and ``PRIVATE`` in ``SNOWFLAKE`` extension entries. The import reads both, so a Snowflake view comes over with its table metrics, which Snowflake's own Ossie import drops.

Two things need a look first:

- The expressions are Snowflake SQL, used as written. Most read the same in DuckDB; check any Snowflake-only function.
- Snowflake writes a range relationship with no columns, which a view cannot hold, so ``CREATE`` refuses the document. Remove the relationship from it before importing. To add the relationship back, take the view's DDL from :ref:`GET_DDL <ref-get-ddl>`, write the relationship in it as a :ref:`range relationship <howto-asof-range>`, and re-create the view with ``CREATE OR REPLACE``.

The source tables keep Snowflake's names (``S_LAYER.SV_OSSIE_FIXTURE.OX_ORDERS``), so attach or create tables DuckDB resolves under those names, or edit each ``source``.


.. _howto-ossie-import-dbt:

Import dbt Core's document
==========================

dbt Core 1.12 writes ``target/osi_document.json``. It names fields within their dataset, so an entity or time field often appears in two datasets (``ordered_at`` on ``orders`` and ``order_items``). Each becomes its table's member, as two tables may each hold a member of one name, and a query names it with its table (``dimensions := ['orders.ordered_at']``); a bare ``ordered_at`` is ambiguous (see :ref:`ref-err-ambiguous-name`).

.. versionchanged:: 0.22.0

   Such a document was refused, since every member name in a view had to be unique.

dbt's metrics are model metrics: one that aggregates one dataset's qualified columns (``SUM(orders.amount)``) becomes that table's metric, while one that reads unqualified columns or two datasets is refused, since a derived metric cannot aggregate. Qualify the columns, or split the metric into table metrics and a derived metric over them.


See also
========

- :ref:`ref-create-from-ossie-yaml` -- the full mapping and the refusals
- :ref:`howto-ossie-export` -- write a view as an Ossie document
- :ref:`howto-yaml-definitions` -- the native YAML format
