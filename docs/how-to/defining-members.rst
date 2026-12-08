.. meta::
   :description: Declare the members of a view: reusable facts, metrics built from other metrics, dimensions read from related tables, names two tables share, and the comments, synonyms and filters that describe them.

.. _howto-group-members:

================
Defining Members
================

Declare the members of a view: reusable facts, metrics built from other metrics, dimensions read from related tables, names two tables share, and the comments, synonyms and filters that describe them.

- :ref:`howto-facts` -- Define reusable row-level expressions that can be referenced inside metric aggregations.
- :ref:`howto-derived-metrics` -- Compose metrics from other metrics using arithmetic without repeating aggregate logic.
- :ref:`howto-dimension-references` -- Write a dimension as a dimension of a table its table references, such as an order's region read through its customer, and read one in a fact or metric.
- :ref:`howto-shared-names` -- Give two tables a dimension, fact or metric of one name, such as where an order ships and where its customer lives, and query each by its table.
- :ref:`howto-metadata-annotations` -- Add comments, synonyms, access modifiers, and named filters to dimensions, metrics, facts, and tables.

.. toctree::
   :hidden:

   facts
   derived-metrics
   dimension-references
   shared-member-names
   metadata-annotations
