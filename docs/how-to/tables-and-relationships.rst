.. meta::
   :description: Connect source tables to a view, define a table by a query, and relate tables: role-played tables, fan-outs, ASOF and range joins, and many-to-many relationships.

.. _howto-group-tables:

========================
Tables and Relationships
========================

Connect source tables to a view, define a table by a query, and relate tables: role-played tables, fan-outs, ASOF and range joins, and many-to-many relationships.

- :ref:`howto-data-sources` -- Connect semantic views to CSV, Parquet, Iceberg, and database tables.
- :ref:`howto-query-tables` -- Make a ``TABLES`` entry a query that joins, filters or pre-aggregates source tables inside the view.
- :ref:`howto-role-playing` -- Join the same table through several named relationships, pick the route with ``USING``, and query a diamond.
- :ref:`howto-fan-traps` -- See how a metric grouped below its grain is counted, which queries still raise the fan trap error, and how to fix them.
- :ref:`howto-asof-range` -- Join each row to the record in effect at its date, or to the period that holds it, with ASOF and range relationships.
- :ref:`howto-many-to-many` -- Group a metric by a dimension linked many-to-many, through a bridge table or directly on a non-key column, counting each row once per group.

.. toctree::
   :hidden:

   data-sources
   query-defined-tables
   role-playing-dimensions
   fan-traps
   asof-and-range-relationships
   many-to-many-relationships
