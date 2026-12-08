.. meta::
   :description: Goal-oriented guides for standard-SQL queries, view variables, tables defined by a query, CREATE OR ALTER, FACTS, derived metrics, role-playing dimensions, fan trap and multi-grain resolution, ASOF and range relationships, many-to-many relationships, dimension references, member names shared by two tables, data source connectivity, query filtering, metadata annotations, semi-additive metrics, window metrics, LOD expressions, wildcard selection, fact queries, materializations, YAML definitions, and Ossie export and import

.. _how-to-guides:

=============
How-To Guides
=============

Goal-oriented guides for specific tasks with DuckDB Semantic Views.

Tables and Relationships
========================

Connect source tables to a view, define a table by a query, and relate tables: role-played tables, fan-outs, ASOF and range joins, and many-to-many relationships.

- :ref:`howto-data-sources` -- Connect semantic views to CSV, Parquet, Iceberg, and database tables.
- :ref:`howto-query-tables` -- Make a ``TABLES`` entry a query that joins, filters or pre-aggregates source tables inside the view.
- :ref:`howto-role-playing` -- Join the same table through several named relationships, pick the route with ``USING``, and query a diamond.
- :ref:`howto-fan-traps` -- See how a metric grouped below its grain is counted, which queries still raise the fan trap error, and how to fix them.
- :ref:`howto-asof-range` -- Join each row to the record in effect at its date, or to the period that holds it, with ASOF and range relationships.
- :ref:`howto-many-to-many` -- Group a metric by a dimension linked many-to-many, through a bridge table or directly on a non-key column, counting each row once per group.

Defining Members
================

Declare the members of a view: reusable facts, metrics built from other metrics, dimensions read from related tables, names two tables share, and the comments, synonyms and filters that describe them.

- :ref:`howto-facts` -- Define reusable row-level expressions that can be referenced inside metric aggregations.
- :ref:`howto-derived-metrics` -- Compose metrics from other metrics using arithmetic without repeating aggregate logic.
- :ref:`howto-dimension-references` -- Write a dimension as a dimension of a table its table references, such as an order's region read through its customer, and read one in a fact or metric.
- :ref:`howto-shared-names` -- Give two tables a dimension, fact or metric of one name, such as where an order ships and where its customer lives, and query each by its table.
- :ref:`howto-metadata-annotations` -- Add comments, synonyms, access modifiers, and named filters to dimensions, metrics, facts, and tables.

Advanced Metrics
================

Metrics that need more than one aggregate: snapshot balances, window functions, and values computed at another grain than the query's.

- :ref:`howto-semi-additive` -- Define metrics with NON ADDITIVE BY for snapshot data like account balances and inventory levels.
- :ref:`howto-window-metrics` -- Define window function metrics for rolling averages, lag comparisons, and rankings using OVER clauses, and window facts or dimensions that rank or total each row.
- :ref:`howto-lod` -- Compute a value at another grain than the query's, such as orders per customer averaged by region or a category's share of its region, with ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS``.

Querying
========

Query a view: with ordinary SQL, with filters before or after aggregation, with view variables, row by row through facts, and with wildcards.

- :ref:`howto-standard-sql` -- Query a semantic view by name with an ordinary ``SELECT ... GROUP BY``, passing each metric to ``AGG``.
- :ref:`howto-filtering` -- Filter a query before aggregation with a ``WHERE`` inside ``SEMANTIC_VIEW(...)`` or after it with an outer ``WHERE``, tell which one a filter needs, and pass request values from application code safely.
- :ref:`howto-variables` -- Declare thresholds, rates and reporting dates as view variables and set them per query or from application code.
- :ref:`howto-query-facts` -- Query facts directly as row-level columns without aggregation.
- :ref:`howto-wildcard-selection` -- Select all dimensions, metrics, or facts for a table alias using wildcard patterns in queries.

Managing and Sharing Views
==========================

Deploy and change views, route queries to pre-aggregated tables, and move definitions between databases and tools as YAML or Apache Ossie documents.

- :ref:`howto-create-or-alter` -- Deploy a view definition repeatedly with ``CREATE OR ALTER``, keeping its creation time, tags and still-valid materializations.
- :ref:`howto-materializations` -- Declare materializations that route matching queries to pre-aggregated tables.
- :ref:`howto-yaml-definitions` -- Import and export semantic view definitions as YAML for version control and migration.
- :ref:`howto-ossie-export` -- Export a view as an Apache Ossie document for other semantic-layer and BI tools, and check what the reading tool keeps.
- :ref:`howto-ossie-import` -- Create a view from an Apache Ossie document, written by this extension, Snowflake, dbt or another tool.

.. toctree::
   :hidden:

   tables-and-relationships
   defining-members
   advanced-metrics
   querying
   managing-views
