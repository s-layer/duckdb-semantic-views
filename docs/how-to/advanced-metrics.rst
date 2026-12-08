.. meta::
   :description: Metrics that need more than one aggregate: snapshot balances, window functions, and values computed at another grain than the query's.

.. _howto-group-advanced-metrics:

================
Advanced Metrics
================

Metrics that need more than one aggregate: snapshot balances, window functions, and values computed at another grain than the query's.

- :ref:`howto-semi-additive` -- Define metrics with NON ADDITIVE BY for snapshot data like account balances and inventory levels.
- :ref:`howto-window-metrics` -- Define window function metrics for rolling averages, lag comparisons, and rankings using OVER clauses, and window facts or dimensions that rank or total each row.
- :ref:`howto-lod` -- Compute a value at another grain than the query's, such as orders per customer averaged by region or a category's share of its region, with ``FIXED``, ``INCLUDE`` or ``EXCLUDE DIMENSIONS``.

.. toctree::
   :hidden:

   semi-additive-metrics
   window-metrics
   lod-expressions
