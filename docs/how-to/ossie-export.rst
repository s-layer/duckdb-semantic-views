.. meta::
   :description: Export a DuckDB semantic view as an Apache Ossie (Open Semantic Interchange) document for other semantic-layer and BI tools, and know what a reader of it keeps

.. _howto-ossie-export:

========================================
How to Export a View in Ossie Format
========================================

.. versionadded:: 0.22.0

This guide shows how to hand a semantic view to another tool as an `Apache Ossie <https://github.com/apache/ossie>`_ document. Ossie (formerly Open Semantic Interchange, OSI) is a vendor-neutral format for semantic models that Snowflake, dbt and a growing set of BI and AI tools read and write.

Use Ossie to move a model between tools. To read a document back into DuckDB, from this export or another tool's, see :ref:`howto-ossie-import`.

**Prerequisites:**

- The ``semantic_views`` extension loaded and a semantic view to export


.. _howto-ossie-export-write:

Write the document
==================

:ref:`READ_OSSIE_YAML_FROM_SEMANTIC_VIEW <ref-read-ossie-yaml>` returns the document as text. Write it to a file with ``COPY``:

.. code-block:: duckdb-sql

   COPY (SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales'))
   TO 'sales.ossie.yaml' (FORMAT CSV, HEADER FALSE, QUOTE '');

The default is Ossie 0.1.1, the released version. To try the 0.3.0 draft, which Apache has not released and may still change, pass its version:

.. code-block:: duckdb-sql

   SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales', '0.3.0');


.. _howto-ossie-export-reader:

Check what the reading tool keeps
=================================

Tables, dimensions, facts, metrics, relationships, keys, comments, synonyms and named filters are core Ossie, which every reader understands. The rest of the view goes in an extension entry (vendor ``COMMON`` in 0.1.1, ``DUCKDB`` in 0.3.0) that other tools carry or drop as they choose. See :ref:`what goes where <ref-read-ossie-yaml-mapping>`.

Some of that rest changes the numbers a query returns. A tool that ignores the extension reads:

- an :ref:`ASOF or range relationship <howto-asof-range>` as an equality join on its columns,
- a :ref:`many-to-many relationship <howto-many-to-many>` as many-to-one,
- a :ref:`semi-additive <howto-semi-additive>` or :ref:`window <howto-window-metrics>` metric as its plain expression,
- a metric with ``USING`` without its choice of relationship,
- a metric that reads another table's dimension (``o.tiers AS COUNT(DISTINCT c.tier)``) as a metric of that other table, since Ossie writes it at model level with its own table only in the extension, so a metric that sums per row of its own table (``SUM(LENGTH(c.tier))``) counts each customer once rather than once per order, and
- in 0.1.1, two metrics that two tables each declare under one name (``o.total`` and ``c.total``) as two model-level metrics of one name, which Ossie requires to be unique. A strict reader, this extension's own import included, refuses the document without the extension. The 0.3.0 draft scopes metrics to their dataset, so it has no such clash.

It also misses :ref:`LOD <howto-lod>` facts and dimensions, which belong to no table, and Ossie has no model-level field to hold them. If the view uses any of these, compare a few answers in the other tool with the same queries here before relying on it.

Expressions are DuckDB SQL. In 0.1.1, which has no DuckDB dialect, they are labelled ``ANSI_SQL``, so a reader that translates SQL may need to handle DuckDB-only functions.


.. _howto-ossie-export-snowflake:

Load the document into Snowflake
================================

Snowflake's ``SYSTEM$CREATE_SEMANTIC_VIEW_FROM_OSSIE_YAML`` reads Ossie 0.1.1 only, and in our tests it refused an ``ai_context`` written as an object, the form this export uses for synonyms, although Ossie allows it. A view with synonyms on any table or member therefore does not load as exported. Remove the synonyms first, or replace each ``ai_context`` object by a string. The `s-layer-semantic-formats guide <https://s-layer.github.io/semantic-formats/how-to/round-trip-ossie.html#load-the-document-into-snowflake>`_ has a short Python function that does this. Snowflake also ignores the extension entries on metrics, so what the previous section lists is lost there too.


See also
========

- :ref:`ref-read-ossie-yaml` -- the function's reference, with the full mapping
- :ref:`howto-ossie-import` -- create a view from an Ossie document
- :ref:`howto-yaml-definitions` -- the native YAML export and import
- :ref:`explanation-snowflake` -- how these functions line up with Snowflake's
