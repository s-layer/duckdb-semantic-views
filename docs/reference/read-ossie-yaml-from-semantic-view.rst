.. meta::
   :description: Syntax reference for READ_OSSIE_YAML_FROM_SEMANTIC_VIEW(), which exports a stored semantic view as an Apache Ossie (Open Semantic Interchange) YAML document

.. _ref-read-ossie-yaml:

====================================
READ_OSSIE_YAML_FROM_SEMANTIC_VIEW
====================================

Scalar function that returns a stored semantic view as an `Apache Ossie <https://github.com/apache/ossie>`_ document, in YAML. Ossie (formerly Open Semantic Interchange, OSI) is a vendor-neutral format for semantic models; Snowflake, dbt and other tools read and write it. Snowflake's counterpart is ``SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW``.

:ref:`CREATE SEMANTIC VIEW ... FROM OSSIE YAML <ref-create-from-ossie-yaml>` reads the document back as the view it came from. :ref:`READ_YAML_FROM_SEMANTIC_VIEW <ref-read-yaml>` is the format to edit by hand.

.. versionadded:: 0.22.0


.. _ref-read-ossie-yaml-syntax:

Syntax
======

.. code-block:: sqlgrammar

   SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('<view_name>' [, '<version>'])


.. _ref-read-ossie-yaml-params:

Parameters
==========

.. list-table::
   :header-rows: 1
   :widths: 20 15 65

   * - Parameter
     - Type
     - Description
   * - ``<view_name>``
     - VARCHAR
     - The semantic view to export, resolved as :ref:`READ_YAML_FROM_SEMANTIC_VIEW <ref-read-yaml>` resolves it: unqualified, schema-qualified or catalog-qualified.
   * - ``<version>``
     - VARCHAR
     - The Ossie version to write. ``'0.1.1'`` (the default) is the released version, the one Snowflake and dbt Core use. ``'0.3.0'`` (or ``'0.3.0.dev0'``) writes the unreleased 0.3.0 draft. It is **experimental**: the draft can still change before Apache releases it, and the output with it. Any other value is an error.

A ``NULL`` in either argument returns ``NULL``.


.. _ref-read-ossie-yaml-output:

Output
======

One VARCHAR holding the document. Its shape depends on the version:

.. list-table::
   :header-rows: 1
   :widths: 28 36 36

   * -
     - 0.1.1
     - 0.3.0 (experimental)
   * - Document
     - ``version: 0.1.1`` and a ``semantic_model`` list with one model
     - ``version: 0.3.0.dev0`` and the model's keys at the top level
   * - Expressions
     - ``expression.dialects``, dialect ``ANSI_SQL``
     - ``expression.nonportable_dialects``, dialect ``DUCKDB``
   * - Metrics on a table
     - In the model's ``metrics``; the extension's ``source_table`` names the table's dataset
     - In the dataset's ``metrics``. A metric whose expression reads another table (by its alias, or through a member on another table) is in the model's ``metrics`` instead, with ``source_table`` as in 0.1.1, because 0.3.0 requires a dataset metric to resolve within its dataset
   * - Keys and relationships
     - Name columns
     - Name fields. A key or relationship column that no dimension or fact reads gets a field of its own, marked ``hidden`` and ``key_column``; if a member already has the column's name, the field is named ``<column>_key``
   * - Types
     - Not written
     - ``datatype`` from the member's declared ``output_type``, when it has one; ``Opaque`` for a type with no portable form, such as a list, array or struct
   * - Extension entries
     - ``custom_extensions``: vendor ``COMMON``, ``data`` a JSON string ``{"duckdb_semantic_views": {...}}``
     - ``nonportable_extensions``: vendor ``DUCKDB``, ``data`` an object ``{"semantic_views": {...}}``

Expressions are DuckDB SQL, written as stored (``o.region``, qualified by the table alias the dataset is named after). 0.1.1 has no DuckDB dialect, so they are labelled ``ANSI_SQL``, as dbt Core labels its own SQL.


.. _ref-read-ossie-yaml-mapping:

What goes where
===============

Core Ossie carries the parts every Ossie reader understands:

.. list-table::
   :header-rows: 1
   :widths: 35 65

   * - In the view
     - In the Ossie document
   * - View name, ``COMMENT``
     - Model ``name``, ``description``
   * - ``AI_SQL_GENERATION``
     - Model ``ai_context`` (a string)
   * - Table (``TABLES`` entry)
     - A dataset named after the alias; ``source`` is the table as written, or the query of a query-defined table (the extension's ``query_source: true`` says which)
   * - ``PRIMARY KEY``, ``UNIQUE``
     - ``primary_key``, ``unique_keys``
   * - Dimension
     - A field of its table's dataset, with ``dimension`` (``is_time: true`` in 0.1.1 when its declared type is a date or time)
   * - Fact
     - A field with no ``dimension``
   * - Metric
     - A metric (see the version table for where)
   * - ``COMMENT``, ``WITH SYNONYMS`` on a table or member
     - ``description``, ``ai_context.synonyms``
   * - ``LABELS = (FILTER)``
     - ``label: filter``
   * - Relationship
     - ``relationships`` entry: ``name``, ``from``, ``to``, ``from_columns``, ``to_columns``; one-to-one as ``cardinality: OneToOne`` in 0.3.0

Everything else goes in the extension entry of the object it belongs to, under the key the :ref:`native YAML format <ref-yaml-format>` uses, so the document holds the whole view: tags, ``PRIVATE``, ``SAMPLE_VALUES``, ``IS_ENUM``, Cortex Search services, declared types, ``NON ADDITIVE BY`` (``non_additive_by``), window specifications (``window_spec``), ``USING`` (``using_relationships``), ASOF (``asof``, the position of the ASOF column pair) and range relationships (``range_end``), many-to-many cardinality, ``DISTINCT RANGE`` constraints (``distinct_ranges``), generated relationship names (``generated_name: true``), and at model level variables, materializations, ``MAX_STALENESS``, ``AI_QUESTION_CATEGORIZATION`` and verified queries. An LOD fact or dimension belongs to no table, and Ossie has no model-level field, so the model's extension holds it whole under ``facts`` or ``dimensions``.

.. warning::

   A tool that ignores the extension sees the core only, and some of what the extension holds changes a query's answer. Such a tool reads an ASOF or range relationship as an equality join on all its columns, a many-to-many relationship as many-to-one, and a semi-additive or window metric as its plain expression. It also reads a metric that reads another table's dimension as a metric of that other table, and, in 0.1.1, finds two model-level metrics of one name where two tables each declare a metric of that name (see :ref:`howto-ossie-export-reader`). Check what a tool keeps before relying on numbers it computes from the export.


.. _ref-read-ossie-yaml-examples:

Examples
========

.. code-block:: sql

   CREATE SEMANTIC VIEW sales AS
     TABLES (
       o AS orders PRIMARY KEY (id),
       c AS customers PRIMARY KEY (id)
     )
     RELATIONSHIPS (orders_to_customers AS o (customer_id) REFERENCES c)
     DIMENSIONS (o.region AS o.region WITH SYNONYMS ('territory'))
     METRICS (o.revenue AS SUM(o.amount))
     COMMENT = 'Sales';

   SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales');

.. code-block:: yaml

   version: 0.1.1
   semantic_model:
   - name: sales
     description: Sales
     datasets:
     - name: o
       source: orders
       primary_key:
       - id
       fields:
       - name: region
         expression:
           dialects:
           - dialect: ANSI_SQL
             expression: o.region
         dimension: {}
         ai_context:
           synonyms:
           - territory
     - name: c
       source: customers
       primary_key:
       - id
     relationships:
     - name: orders_to_customers
       from: o
       to: c
       from_columns:
       - customer_id
       to_columns:
       - id
     metrics:
     - name: revenue
       expression:
         dialects:
         - dialect: ANSI_SQL
           expression: SUM(o.amount)
       custom_extensions:
       - vendor_name: COMMON
         data: '{"duckdb_semantic_views":{"source_table":"o"}}'

**The 0.3.0 draft (experimental):**

.. code-block:: sql

   SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales', '0.3.0');

**Save the document to a file:**

.. code-block:: sql

   COPY (SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales'))
   TO '/path/to/sales.ossie.yaml' (FORMAT CSV, HEADER FALSE, QUOTE '');


.. _ref-read-ossie-yaml-errors:

Error Cases
===========

**Unsupported version:**

.. code-block:: sql

   SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('sales', '0.2.0');

.. code-block:: text

   Error: read_ossie_yaml_from_semantic_view: unsupported Ossie version '0.2.0'; supported versions are '0.1.1' (the default) and '0.3.0' (experimental: the 0.3.0.dev0 draft)

**View does not exist:** as for :ref:`READ_YAML_FROM_SEMANTIC_VIEW <ref-read-yaml-errors>`.
