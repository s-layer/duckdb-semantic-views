#!/usr/bin/env python3
"""
Run a .sql fixture on Snowflake one statement at a time, through dbt's
`snowflake` target of the `default` profile, and write every result or error
to a Markdown file. Credentials stay with dbt: this script never opens
profiles.yml.

Usage: python run_snowflake_fixture.py <fixture.sql> <results.md>
"""

import json
import re
import sys
import tempfile
import pathlib

from dbt.cli.main import dbtRunner

MACRO = r"""
{% macro sv_fixture_run(pre, sql) %}
  {% for p in pre %}{% do run_query(p) %}{% endfor %}
  {% set res = run_query(sql) %}
  {% set rows = [] %}
  {% if res is not none %}
    {% for r in res.rows %}{% do rows.append(r.values() | map('string') | list) %}{% endfor %}
    {% do log("SVRESULT " ~ tojson({'columns': res.column_names | list, 'rows': rows}),
              info=True) %}
  {% else %}
    {% do log("SVRESULT " ~ tojson({'columns': [], 'rows': []}), info=True) %}
  {% endif %}
{% endmacro %}
"""


def statements(text):
    """Split on ';' at the end of a line, keeping each statement's leading comments."""
    out, buf = [], []
    for line in text.splitlines():
        buf.append(line)
        if re.search(r";\s*(--.*)?$", line) and not line.lstrip().startswith("--"):
            block = "\n".join(buf).strip()
            buf = []
            code = "\n".join(
                ln for ln in block.splitlines() if not ln.lstrip().startswith("--")
            ).strip()
            comments = "\n".join(ln for ln in block.splitlines() if ln.lstrip().startswith("--"))
            out.append((comments, code.rstrip(";").rstrip()))
    return out


def main():
    fixture, results = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    project = pathlib.Path(tempfile.mkdtemp(prefix="sv_fixture_"))
    (project / "macros").mkdir()
    (project / "macros" / "run.sql").write_text(MACRO)
    (project / "dbt_project.yml").write_text(
        "name: sv_fixture\nversion: '1.0'\nprofile: default\nmacro-paths: ['macros']\n"
    )
    captured = []
    runner = dbtRunner(callbacks=[lambda e: captured.append(e.info.msg)])
    pre = []
    md = [f"# Results of {fixture.name}\n"]
    for comments, code in statements(fixture.read_text()):
        if not code:
            continue
        upper = code.upper()
        captured.clear()
        res = runner.invoke(
            [
                "run-operation",
                "sv_fixture_run",
                "--project-dir",
                str(project),
                "--target",
                "snowflake",
                "--args",
                json.dumps({"pre": pre, "sql": code}),
                "--quiet",
                "--log-format",
                "json",
            ]
        )
        found = [m for m in captured if m.startswith("SVRESULT ")]
        if found:
            data = json.loads(found[-1][len("SVRESULT ") :])
            outcome = data
        else:
            err = (
                next((m for m in reversed(captured) if re.search(r"\d{6} \(\w+\)", m)), None)
                or res.exception
                or next(
                    (m for m in reversed(captured) if "rror" in m and "usage events" not in m),
                    "failed",
                )
            )
            outcome = {"error": str(err).strip()}
        if upper.startswith("USE ") and "error" not in outcome:
            pre = [code]
        label = re.search(r"^--\s*([A-Z]\d+[a-z]?)\b", comments, re.M)
        md.append(f"## {label.group(1) if label else code.splitlines()[0][:60]}\n")
        md.append("```sql\n" + code + "\n```\n")
        if "error" in outcome:
            md.append("**Error:**\n\n```\n" + outcome["error"][:3000] + "\n```\n")
        elif (
            len(outcome["rows"]) == 1
            and len(outcome["rows"][0]) == 1
            and "\n" in outcome["rows"][0][0]
        ):
            # one multi-line value (an Ossie or semantic-view YAML document): keep its lines
            md.append(
                f"`{outcome['columns'][0]}`:\n\n```yaml\n" + outcome["rows"][0][0] + "\n```\n"
            )
        elif outcome["columns"]:
            md.append("| " + " | ".join(outcome["columns"]) + " |")
            md.append("|" + "---|" * len(outcome["columns"]))
            for r in outcome["rows"][:200]:
                md.append(
                    "| " + " | ".join(v.replace("|", "\\|").replace("\n", " ") for v in r) + " |"
                )
            md.append("")
        else:
            md.append("OK\n")
        results.write_text("\n".join(md))
        print(
            ("ERR " if "error" in outcome else "ok  ")
            + (label.group(1) if label else code.splitlines()[0][:60]),
            flush=True,
        )
    print(f"wrote {results}")


if __name__ == "__main__":
    main()
