#!/usr/bin/env python3
# /// script
# dependencies = ["duckdb==2.0.1", "jsonschema==4.25.1", "pyyaml==6.0.3"]
# requires-python = ">=3.10"
# ///
"""
`CREATE SEMANTIC VIEW ... FROM OSSIE YAML FILE` on the export of views CREATE built.

`tests/ossie_export_proptest.rs` round-trips generated definitions through the
export and the reader. This file does it through the extension, on the views
test_ossie_export.py exports (ASOF, range, many-to-many, semi-additive, USING,
window and LOD members, tags, private members, an inline query table), which a
generator can drift away from. For every view, in both versions:

  1. the export imports, through the file form, as a new view;
  2. the new view is the old one: READ_YAML_FROM_SEMANTIC_VIEW (the whole
     definition) is the same text;
  3. the new view exports the same document (bar the view's own name).

Exit codes:
    0 = all tests passed
    1 = at least one test failed
"""

import sys
import tempfile
import traceback
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_ossie_export import TABLES, VIEWS, connect

failures = []


def check(label, got, expected):
    if got == expected:
        print(f"  PASS  {label}")
    else:
        print(f"  FAIL  {label}:\n--- got ---\n{got}\n--- expected ---\n{expected}")
        failures.append(label)


def scalar(conn, sql, params=()):
    return conn.execute(sql, list(params)).fetchone()[0]


def main():
    conn = connect()
    for stmt in TABLES.strip().split(";"):
        if stmt.strip():
            conn.execute(stmt)
    for ddl in VIEWS.values():
        conn.execute(ddl)

    with tempfile.TemporaryDirectory() as tmp:
        for view in VIEWS:
            for version, suffix in (("0.1.1", "011"), ("0.3.0", "030")):
                label = f"{view} {version}"
                copy = f"{view}_from_{suffix}"
                try:
                    text = scalar(
                        conn, "SELECT read_ossie_yaml_from_semantic_view(?, ?)", (view, version)
                    )
                    path = Path(tmp) / f"{copy}.yaml"
                    path.write_text(text)
                    conn.execute(
                        f"CREATE SEMANTIC VIEW {copy} FROM OSSIE YAML FILE '{path}'"
                    )
                    print(f"  PASS  {label}: imports")
                    check(
                        f"{label}: same definition",
                        scalar(conn, "SELECT read_yaml_from_semantic_view(?)", (copy,)),
                        scalar(conn, "SELECT read_yaml_from_semantic_view(?)", (view,)),
                    )
                    again = scalar(
                        conn, "SELECT read_ossie_yaml_from_semantic_view(?, ?)", (copy, version)
                    )
                    check(
                        f"{label}: same export",
                        again.replace(f"name: {copy}\n", f"name: {view}\n", 1),
                        text,
                    )
                except Exception:
                    print(f"  FAIL  {label}:\n{traceback.format_exc()}")
                    failures.append(label)

    if failures:
        print(f"\n{len(failures)} failure(s): {', '.join(failures)}")
        return 1
    print("\nAll Ossie import checks passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
