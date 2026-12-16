.. meta::
   :description: A DuckDB extension that brings Snowflake-style semantic views to DuckDB -- define dimensions and metrics as DDL, query any combination with SEMANTIC_VIEW(...) or a plain SELECT ... GROUP BY

.. _overview:

========================
DuckDB Semantic Views
========================

.. raw:: html

   <p class="cycling-subtitle">
     The semantic layer for your <span id="typed-target"></span>
   </p>
   <script src="https://unpkg.com/typed.js@3.0.0/dist/typed.umd.js"></script>
   <script>
     new Typed('#typed-target', {
       strings: ['Iceberg tables', 'CSV files', 'DuckLake', 'dataframes'],
       typeSpeed: 50,
       backSpeed: 30,
       backDelay: 2000,
       loop: true,
       showCursor: true,
       cursorChar: '|',
     });
   </script>

A `Semantic Layer <https://www.databricks.com/blog/what-is-a-semantic-layer>`_ sits between your raw tables and the people querying them. Instead of everyone writing their own ``SUM(amount)`` and hoping they ``GROUP BY`` the same columns, you define each metric and dimension once, in one place. Analysts pick the ones they want; the system assembles the SQL.

Snowflake and Databricks, along with dbt Cloud, Cube.dev and others, all ship semantic layers in different forms. Snowflake has `Semantic Views <https://docs.snowflake.com/en/user-guide/views-semantic/overview>`_ and Databricks has `Metric Views <https://docs.databricks.com/aws/en/uc-semantics/metric-views/>`_. Both expose the semantic layer as a SQL object: a view-like interface over metrics and dimensions that you can query in any combination.

This extension brings the same idea to DuckDB. You declare a view's tables, relationships, dimensions and metrics once with ``CREATE SEMANTIC VIEW``, then query any combination of them. The extension writes the joins and the ``GROUP BY``, joining only the tables a query needs, and DuckDB runs the result.

Features
========

- **Snowflake's syntax and semantics.** The DDL, the ``SEMANTIC_VIEW(...)`` query construct and the ``SHOW`` and ``DESCRIBE`` commands follow Snowflake's. :ref:`explanation-snowflake` lists where they differ.
- **Two ways to query.** Pick dimensions and metrics with ``SEMANTIC_VIEW(...)``, or query the view by name with an ordinary ``SELECT region, AGG(revenue) ... GROUP BY region`` (:ref:`howto-group-querying`).
- **Multi-table models.** Relate tables by key, by date (ASOF and range) or many-to-many, with checks that stop a join from counting a row twice (:ref:`howto-group-tables`).
- **More than simple aggregates.** Reusable facts, metrics built from other metrics, snapshot balances, window functions and values computed at another grain than the query's (:ref:`howto-group-members`, :ref:`howto-group-advanced-metrics`).
- **Any data DuckDB can read.** Tables, Parquet and CSV files, Iceberg, DuckLake and other databases (:ref:`howto-data-sources`).
- **Managing and sharing views.** Redeploy a view with ``CREATE OR ALTER``, route queries to pre-aggregated tables, save a view as YAML, or move it to and from Snowflake, dbt and other tools as an `Apache Ossie <https://github.com/apache/ossie>`_ document (:ref:`howto-group-managing`).

.. grid:: 1 2 3 3
   :gutter: 3

   .. grid-item-card:: Getting started
      :link: tutorial-getting-started
      :link-type: ref

      Install the extension, create your first semantic view, and run a query in 5 minutes.

   .. grid-item-card:: Multi-table semantic views
      :link: tutorial-multi-table
      :link-type: ref

      Model relationships between tables and query across them.

   .. grid-item-card:: Building a complete model
      :link: tutorial-building-model
      :link-type: ref

      Facts, derived metrics, and iterative model refinement in 15 minutes.

.. grid:: 1 2 3 3
   :gutter: 3

   .. grid-item-card:: DDL reference
      :link: ref-create-semantic-view
      :link-type: ref

      Full syntax for ``CREATE SEMANTIC VIEW`` and related DDL.

   .. grid-item-card:: How-to guides
      :link: how-to-guides
      :link-type: ref

      Modeling, advanced metrics, data sources, materializations, YAML definitions, and more.

   .. grid-item-card:: Snowflake comparison
      :link: explanation-snowflake
      :link-type: ref

      Feature-by-feature comparison with Snowflake's ``CREATE SEMANTIC VIEW``.

.. toctree::
   :hidden:

   tutorials/index
   how-to/index
   explanation/index
   reference/index
   changelog
