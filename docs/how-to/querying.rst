.. meta::
   :description: Query a view: with ordinary SQL, with filters before or after aggregation, with view variables, row by row through facts, and with wildcards.

.. _howto-group-querying:

========
Querying
========

Query a view: with ordinary SQL, with filters before or after aggregation, with view variables, row by row through facts, and with wildcards.

- :ref:`howto-standard-sql` -- Query a semantic view by name with an ordinary ``SELECT ... GROUP BY``, passing each metric to ``AGG``.
- :ref:`howto-filtering` -- Filter a query before aggregation with a ``WHERE`` inside ``SEMANTIC_VIEW(...)`` or after it with an outer ``WHERE``, tell which one a filter needs, and pass request values from application code safely.
- :ref:`howto-variables` -- Declare thresholds, rates and reporting dates as view variables and set them per query or from application code.
- :ref:`howto-query-facts` -- Query facts directly as row-level columns without aggregation.
- :ref:`howto-wildcard-selection` -- Select all dimensions, metrics, or facts for a table alias using wildcard patterns in queries.

.. toctree::
   :hidden:

   standard-sql
   filtering
   view-variables
   query-facts
   wildcard-selection
