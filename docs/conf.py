import os
import sys

sys.path.insert(0, os.path.abspath(os.path.join(os.path.dirname(__file__))))

# Opinionated defaults for Sphinx + Shibuya theme projects
# Source: based on Shibuya official docs and sphinx-autoapi best practices
# Template variables: {project_name}, {author_name}, {copyright_year}, {github_url}
# Used by /doc-writer:setup when no conf.py exists in the project

# -- Project metadata -------------------------------------------------------

project = "DuckDB Semantic Views"
author = "Anentropic"
copyright = "2026, Anentropic"

# -- Path exclusions ----------------------------------------------------------

exclude_patterns = ["_build", ".venv"]

# -- Extensions --------------------------------------------------------------

extensions = [
    "sphinx_design",
    "sphinx.ext.githubpages",
    "myst_parser",
]

# -- MyST parser -------------------------------------------------------------

myst_enable_extensions = ["colon_fence"]
myst_heading_anchors = 3
suppress_warnings = ["myst.header"]

# -- Shibuya theme -----------------------------------------------------------

html_theme = "shibuya"
html_theme_options = {
    "accent_color": "orange",
    "color_mode": "auto",
    "github_url": "https://github.com/s-layer/duckdb-semantic-views",
    "toctree_maxdepth": 3,
    "toctree_titles_only": True,
    "nav_links": [
        {"title": "Overview", "url": "index"},
        {
            "title": "Tutorials",
            "url": "tutorials/index",
            "children": [
                {
                    "title": "Getting Started",
                    "url": "tutorials/getting-started",
                    "summary": "Install the extension and run your first query in 5 minutes",
                },
                {
                    "title": "Multi-Table Semantic Views",
                    "url": "tutorials/multi-table",
                    "summary": "Model multi-table schemas with relationships",
                },
                {
                    "title": "Building a Model",
                    "url": "tutorials/building-a-model",
                    "summary": "Build a realistic model with facts and derived metrics",
                },
            ],
        },
        {
            "title": "How-To Guides",
            "url": "how-to/index",
            "children": [
                {
                    "title": "Tables and Relationships",
                    "url": "how-to/tables-and-relationships",
                    "summary": "Source tables, joins, role-playing, fan traps, ASOF, many-to-many",
                },
                {
                    "title": "Defining Members",
                    "url": "how-to/defining-members",
                    "summary": (
                        "Facts, derived metrics, dimension references, shared names, annotations"
                    ),
                },
                {
                    "title": "Advanced Metrics",
                    "url": "how-to/advanced-metrics",
                    "summary": "Semi-additive, window and level-of-detail metrics",
                },
                {
                    "title": "Querying",
                    "url": "how-to/querying",
                    "summary": "Standard SQL, filters, variables, fact queries, wildcards",
                },
                {
                    "title": "Managing and Sharing Views",
                    "url": "how-to/managing-views",
                    "summary": "CREATE OR ALTER, materializations, YAML, Ossie export and import",
                },
            ],
        },
        {
            "title": "Explanation",
            "url": "explanation/index",
            "children": [
                {
                    "title": "Semantic Views vs Regular Views",
                    "url": "explanation/semantic-views-vs-regular-views",
                    "summary": "What semantic views add beyond standard SQL views",
                },
                {
                    "title": "Metric Grain",
                    "url": "explanation/metric-grain",
                    "summary": (
                        "Why each metric aggregates at its own grain"
                        " and how multi-grain queries are assembled"
                    ),
                },
                {
                    "title": "Snowflake Comparison",
                    "url": "explanation/snowflake-comparison",
                    "summary": "Feature comparison with Snowflake SQL DDL semantic views",
                },
                {
                    "title": "Databricks Comparison",
                    "url": "explanation/databricks-comparison",
                    "summary": "Feature comparison with Databricks metric views",
                },
                {
                    "title": "Transactional DDL and Limitations",
                    "url": "explanation/transactional-ddl-and-limitations",
                    "summary": (
                        "How DDL participates in transactions,"
                        " plus read-only and concurrency caveats"
                    ),
                },
            ],
        },
        {"title": "Reference", "url": "reference/index"},
        {"title": "Release notes", "url": "changelog"},
    ],
}
html_css_files = [
    "css/s-layer.css",
]

html_static_path = ["_static"]
templates_path = ["_templates"]


def setup(app):
    from _ext.duckdb_sql_lexer import DuckDBSqlLexer
    from _ext.sqlgrammar_lexer import SqlGrammarLexer

    app.add_lexer("sqlgrammar", SqlGrammarLexer)
    app.add_lexer("duckdb-sql", DuckDBSqlLexer)
