.. meta::
   :description: Deploy and change views, route queries to pre-aggregated tables, and move definitions between databases and tools as YAML or Apache Ossie documents.

.. _howto-group-managing:

==========================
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

   create-or-alter
   materializations
   yaml-definitions
   ossie-export
   ossie-import
