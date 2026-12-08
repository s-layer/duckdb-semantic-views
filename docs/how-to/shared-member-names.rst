.. meta::
   :description: Give two tables of a semantic view a dimension, fact or metric of the same name, such as where an order ships and where its customer lives, and query each by its table

.. _howto-shared-names:

===========================================
How to Give Two Tables a Member of One Name
===========================================

.. versionadded:: 0.22.0

This guide shows how to declare a dimension, fact or metric of the same name on two tables, such as an order's ``region`` (where it ships) and a customer's ``region`` (where they live), and how to query each one. Snowflake allows this, and so does this extension: a member's name only has to be unique within its own table.

**Prerequisites:**

- A working multi-table semantic view (see :ref:`tutorial-multi-table`)
- Familiarity with querying through ``SEMANTIC_VIEW(...)`` (see :ref:`ref-semantic-view-function`)


.. _howto-shared-names-setup:

Set Up Example Tables
=====================

Three customers and four orders. Each table has its own ``region`` column, and an order can ship somewhere other than where its customer lives:

.. code-block:: sql

   CREATE TABLE sn_customers (c_id INTEGER, region VARCHAR);
   INSERT INTO sn_customers VALUES (1, 'eu'), (2, 'us'), (3, 'eu');

   CREATE TABLE sn_orders (o_id INTEGER, c_id INTEGER, region VARCHAR, amount INTEGER);
   INSERT INTO sn_orders VALUES
       (10, 1, 'us', 100), (11, 1, 'eu', 50), (12, 2, 'us', 70), (13, 3, 'eu', 30);


.. _howto-shared-names-declare:

Declare the Same Name on Two Tables
===================================

Prefix each member with its table, as usual. ``o.region`` and ``c.region`` are two dimensions, and ``o.cnt`` and ``c.cnt`` two metrics:

.. code-block:: sql
   :emphasize-lines: 9-10,13-14

   CREATE SEMANTIC VIEW sales
   TABLES (
       o AS sn_orders    PRIMARY KEY (o_id),
       c AS sn_customers PRIMARY KEY (c_id)
   )
   RELATIONSHIPS (order_customer AS o(c_id) REFERENCES c)
   DIMENSIONS (
       o.region AS UPPER(region) COMMENT = 'Where the order ships',
       c.region AS UPPER(region) COMMENT = 'Where the customer lives'
   )
   METRICS (
       o.cnt     AS COUNT(*),
       c.cnt     AS COUNT(*),
       o.revenue AS SUM(amount)
   );

Inside a table's own expressions, a bare name is that table's member. So a metric on ``o`` written ``COUNT(DISTINCT region)`` reads ``o.region``, never ``c.region``. A derived metric has no table, so it must write a shared name with its table: ``o.cnt / c.cnt``, not ``cnt / cnt``.


.. _howto-shared-names-query:

Query Each Member by Its Table
==============================

Name each member with its table. The output columns take the member's name without the table; a repeated name gets a ``_2`` suffix, as in Snowflake:

.. code-block:: sql

   SELECT * FROM SEMANTIC_VIEW(sales
       DIMENSIONS o.region, c.region
       METRICS o.cnt, o.revenue
   ) ORDER BY ALL;

.. code-block:: text

   ┌─────────┬──────────┬───────┬─────────┐
   │ region  │ region_2 │  cnt  │ revenue │
   │ varchar │ varchar  │ int64 │ int128  │
   ├─────────┼──────────┼───────┼─────────┤
   │ EU      │ EU       │     2 │      80 │
   │ US      │ EU       │     1 │     100 │
   │ US      │ US       │     1 │      70 │
   └─────────┴──────────┴───────┴─────────┘

Customer 1 lives in the EU and has one order shipped to the US: the middle row. To pick your own column names, use an alias in the standard-SQL form or an outer ``SELECT``.

The bare name is refused, even when only one of the members could serve the query:

.. code-block:: sql

   SELECT * FROM SEMANTIC_VIEW(sales DIMENSIONS region METRICS o.cnt);

.. code-block:: text

   Binder Error: semantic_view: semantic view 'sales': ambiguous name 'region', which is a member of more than one table (c and o); name it with its table: c.region or o.region

The same holds in ``WHERE``, in an expression item and in the standard-SQL form: write ``o.region``, not ``region``.


.. _howto-shared-names-limits:

What Still Needs Distinct Names
===============================

``CREATE`` refuses, as Snowflake does:

- **Two members of one name on one table**, whatever their kinds: a dimension ``o.region`` and a fact ``o.region`` clash.
- **A derived metric named like a table's metric.** Derived metrics have no table, so ``cnt AS o.cnt + c.cnt`` clashes with ``o.cnt``.

A :ref:`materialization <howto-materializations>` names shared members with their table, and cannot list two members of one name, since its table has one column per name. Put them in separate materializations.

``SHOW``, ``DESCRIBE``, ``GET_DDL`` and the YAML and Ossie exports list each member under its own table.

.. note::

   A view with a shared name is stored in format 5. Releases 0.18.0 to 0.21.0 refuse to open it, and 0.17.0 and older open it without checking, so don't open such a database with them.


.. _howto-shared-names-related:

Related
=======

- :ref:`Member names <ref-create-member-names>` -- The rules in the ``CREATE SEMANTIC VIEW`` reference
- :ref:`ref-err-ambiguous-name` -- The error for a bare shared name
- :ref:`howto-dimension-references` -- Reading another table's dimension in a member expression
