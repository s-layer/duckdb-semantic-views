#![no_main]
use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use semantic_views::expand::{expand, QueryRequest};
use semantic_views::model::SemanticViewDefinition;

#[derive(Debug, Arbitrary)]
struct FuzzInput {
    def: SemanticViewDefinition,
    dim_names: Vec<String>,
    metric_names: Vec<String>,
}

/// TC-9 oracle (code-review 2026-07-02): quote and bracket balance. Walks
/// the text as `DuckDB`'s lexer does, written here independently of the
/// crate's own scanners so it can catch them: `''` inside strings, `\\`
/// escapes inside `E'...'` strings, `""` inside quoted identifiers,
/// `$tag$...$tag$` dollar-quoted strings, `--` line comments (ended by `\n`
/// or `\r`) and nested `/* */` block comments. Parens are counted only in
/// live code. Unbalanced output for balanced input would be a generator bug
/// that the old "non-empty + starts with WITH" oracle waved through.
///
/// An unterminated string, identifier, dollar quote or block comment is
/// unbalanced. Before dollar quotes and comments were modelled, a `"` inside
/// `$$"$$` opened an identifier here that a `"` inside a trailing `/* ... "`
/// comment closed, so the input looked balanced; expansion blanks that
/// comment as `DuckDB` would skip it, and the output then looked unbalanced
/// (issue #388, a false positive).
fn is_balanced(sql: &str) -> bool {
    scan(sql).is_some()
}

/// [`is_balanced`]'s walk: `None` when `sql` is unbalanced, else whether it
/// holds something CREATE refuses (see [`def_fragments_balanced`]): a comment
/// in live code, or a dollar quote right after a number.
fn scan(sql: &str) -> Option<bool> {
    let bytes = sql.as_bytes();
    let mut refused = false;
    let ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
    let ident_cont = |b: u8| ident_start(b) || b.is_ascii_digit() || b == b'$';
    let mut depth: i64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if ident_start(b) {
            // A bare word, which takes in any `$` after its first byte
            // (`price$usd$` is one name, not a dollar quote).
            let escape = (b == b'e' || b == b'E') && bytes.get(i + 1) == Some(&b'\'');
            if escape {
                // E'...': a backslash escapes the next byte.
                let mut j = i + 2;
                loop {
                    match bytes.get(j) {
                        None => return None,
                        Some(b'\\') => j += 2,
                        Some(b'\'') if bytes.get(j + 1) == Some(&b'\'') => j += 2,
                        Some(b'\'') => break,
                        Some(_) => j += 1,
                    }
                }
                i = j + 1;
                continue;
            }
            while i < bytes.len() && ident_cont(bytes[i]) {
                i += 1;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => {
                // A string or quoted identifier; a doubled quote is data.
                let mut j = i + 1;
                loop {
                    match bytes.get(j) {
                        None => return None,
                        Some(&c) if c == b && bytes.get(j + 1) == Some(&b) => j += 2,
                        Some(&c) if c == b => break,
                        Some(_) => j += 1,
                    }
                }
                i = j + 1;
            }
            b'$' => {
                // `$tag$` opens a dollar quote, the tag empty or a word that
                // does not start with a digit (`$1` is a parameter).
                let mut j = i + 1;
                if j < bytes.len() && ident_start(bytes[j]) {
                    while j < bytes.len() && bytes[j] != b'$' && ident_cont(bytes[j]) {
                        j += 1;
                    }
                }
                if bytes.get(j) != Some(&b'$') {
                    i += 1;
                    continue;
                }
                // A dollar quote right after a number (`1$$x$$`) or right
                // after another dollar quote (`$$a2$$$$x$$`) is a syntax error
                // in DuckDB. The crate's scanners read the `$`s before it as
                // continuing a word (`1$$x$$`, `a2$$$$`), so they disagree
                // with DuckDB about where its string is.
                refused |= i > 0 && (bytes[i - 1].is_ascii_digit() || bytes[i - 1] == b'$');
                let tag = &bytes[i..=j];
                match bytes[j + 1..].windows(tag.len()).position(|w| w == tag) {
                    Some(at) => i = j + 1 + at + tag.len(),
                    None => return None,
                }
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                refused = true;
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                refused = true;
                let mut nest = 0usize;
                loop {
                    if i + 1 >= bytes.len() {
                        return None;
                    }
                    if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        nest += 1;
                        i += 2;
                    } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        nest -= 1;
                        i += 2;
                        if nest == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    (depth == 0).then_some(refused)
}

/// The balance oracle only holds when the *input* definition's verbatim
/// SQL fragments are themselves balanced — expansion copies expressions
/// through, and define-time validation (not exercised here) is what keeps
/// unbalanced fragments out of the real catalog.
///
/// A "verbatim fragment" is anything `expand` interpolates UN-quoted into the
/// generated SQL. That is every `expr`, plus the `output_type` that fills the
/// `CAST(expr AS <output_type>)` slot (`sql_gen.rs` / `window.rs`) and a window
/// metric's `window_function` (the `FUNC(...)` head, `window.rs`). It is NOT the
/// names/aliases — those pass through `quote_ident`, whose output is always
/// balanced. Omitting `output_type` / `window_function` let an unbalanced type
/// or function name manufacture unbalanced SQL from otherwise-balanced inputs
/// and trip the `is_balanced` assertion on a non-bug (fuzz_sql_expand,
/// 2026-07-18). Over-inclusion is harmless — it can only make the guard skip
/// more inputs, never assert a false positive.
///
/// A fragment with a comment in live code is skipped too: CREATE refuses one
/// (the DDL front door blanks comments before parsing, and YAML is checked
/// for comment markers), so the catalog never holds it. Expansion wraps
/// expressions on one line, so a trailing `-- note` in `CAST(x -- note AS T)`
/// would comment out the rest of that line (fuzz_sql_expand, 2026-12-01,
/// found once the oracle above saw comments). So is one with a dollar quote
/// right after a number (`$1$$x$$`) or right after another dollar quote
/// (`$$a2$$$$x$$`): `DuckDB` rejects both as syntax errors, so CREATE's
/// binding does too, and the crate's scanners, which read the `$`s before the
/// quote as continuing a word, never meet them in a stored expression.
fn def_fragments_balanced(def: &SemanticViewDefinition) -> bool {
    let mut frags: Vec<&str> = Vec::new();
    // An inline-query table's query is emitted inside `(...)` in FROM/JOIN.
    frags.extend(def.tables.iter().filter_map(|t| t.definition.as_deref()));
    for d in &def.dimensions {
        frags.push(&d.expr);
        if let Some(ot) = &d.output_type {
            frags.push(ot);
        }
    }
    for f in &def.facts {
        frags.push(&f.expr);
        if let Some(ot) = &f.output_type {
            frags.push(ot);
        }
    }
    for m in &def.metrics {
        frags.push(&m.expr);
        if let Some(ot) = &m.output_type {
            frags.push(ot);
        }
        for na in &m.non_additive_by {
            frags.push(&na.dimension);
        }
        if let Some(ws) = &m.window_spec {
            frags.push(&ws.window_function);
            frags.push(&ws.inner_metric);
            frags.extend(ws.extra_args.iter().map(String::as_str));
            frags.extend(ws.excluding_dims.iter().map(String::as_str));
            frags.extend(ws.partition_dims.iter().map(String::as_str));
            for ob in &ws.order_by {
                frags.push(&ob.expr);
            }
            if let Some(fc) = &ws.frame_clause {
                frags.push(fc);
            }
        }
    }
    frags.into_iter().all(|f| scan(f) == Some(false))
}

fuzz_target!(|input: FuzzInput| {
    let req = QueryRequest {
        // No predicate: this target's oracle is about name/definition
        // handling. `fuzz_where_predicate` covers the predicate splice.
        where_clause: None,
        dimensions: input.dim_names.into_iter().map(Into::into).collect(),
        metrics: input.metric_names.into_iter().map(Into::into).collect(),
        facts: vec![],
    };
    let fragments_ok = def_fragments_balanced(&input.def);
    if let Ok(sql) = expand("fuzz_view", &input.def, &req) {
        // Successful expansion must produce non-empty SQL
        assert!(!sql.is_empty());
        // Structural validity (TC-9): balanced quotes and parens whenever
        // the input fragments were balanced.
        if fragments_ok {
            assert!(
                is_balanced(&sql),
                "unbalanced quotes/parens in generated SQL: {sql}"
            );
        }
    }
    // Errors are fine -- expand() returning Err is expected for invalid combos
});
