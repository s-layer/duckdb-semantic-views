//! `sv_register_table_function` reports a registration failure through its
//! `error_buf` instead of failing silently.
//!
//! The symbol only exists in the `extension` build, where the C API is stubbed
//! out, so a unit test cannot call it. This test checks the C++ source instead:
//!
//!   1. The function body refuses a null `init_cb` with the message
//!      `init_cb is mandatory`, so the refusal reaches the caller.
//!   2. The signature carries the trailing
//!      `(char *error_buf, size_t error_buf_len)` pair.
//!
//! The behaviour itself is covered end to end by `just test-sql`, which loads
//! the extension and runs the registration sequence in `init_extension`.

use std::fs;
use std::path::Path;

#[test]
fn init_extension_surfaces_registration_error_buf() {
    // Locate cpp/src/shim.cpp relative to CARGO_MANIFEST_DIR so the test
    // runs from any working directory `cargo test` chooses.
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set under cargo");
    let shim_path = Path::new(&manifest_dir).join("cpp/src/shim.cpp");
    assert!(
        shim_path.exists(),
        "cpp/src/shim.cpp not found at {shim_path:?} — this structural check needs it",
    );
    let shim_src = fs::read_to_string(&shim_path).expect("read cpp/src/shim.cpp");

    // 1. Refusal text: the literal `init_cb is mandatory` must appear
    //    inside the body of `sv_register_table_function`. Locate the
    //    function header, then scan its body for the substring.
    let fn_header = "bool sv_register_table_function(";
    let fn_start = shim_src
        .find(fn_header)
        .unwrap_or_else(|| panic!("could not locate `{fn_header}` in cpp/src/shim.cpp",));

    // Find the opening brace `{` that starts the body (after the
    // closing parenthesis of the parameter list). Walk forward from
    // fn_start, count parens to find the matching `)`, then the next `{`.
    let after_header = &shim_src[fn_start..];
    let paren_open = after_header
        .find('(')
        .expect("function header must contain `(`");
    let mut depth: i32 = 0;
    let mut paren_close_rel: Option<usize> = None;
    for (i, ch) in after_header[paren_open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    paren_close_rel = Some(paren_open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let paren_close = paren_close_rel.expect("matching `)` for sv_register_table_function header");
    let body_brace_rel = after_header[paren_close..]
        .find('{')
        .expect("opening `{` of sv_register_table_function body");
    let body_open = paren_close + body_brace_rel;

    // Find the matching `}` of the body.
    let mut brace_depth: i32 = 0;
    let mut body_close_rel: Option<usize> = None;
    for (i, ch) in after_header[body_open..].char_indices() {
        match ch {
            '{' => brace_depth += 1,
            '}' => {
                brace_depth -= 1;
                if brace_depth == 0 {
                    body_close_rel = Some(body_open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let body_close = body_close_rel.expect("matching `}` for sv_register_table_function body");
    let body = &after_header[body_open..=body_close];

    assert!(
        body.contains("init_cb is mandatory"),
        "refusal text missing — `sv_register_table_function` body must contain \
         the literal `init_cb is mandatory` so a null `init_cb` is rejected at registration time \
         and the message reaches the caller via `error_buf`. Body excerpt (first 400 chars): {}",
        body.get(..400).unwrap_or(body),
    );

    // 2. ABI shape: the header must include the trailing
    //    `(char *error_buf, size_t error_buf_len)` pair.
    let header_slice = &after_header[..=paren_close];
    assert!(
        header_slice.contains("char *error_buf") && header_slice.contains("size_t error_buf_len"),
        "error_buf ABI missing — `sv_register_table_function` signature must carry \
         trailing `(char *error_buf, size_t error_buf_len)` so failures surface via the \
         ABI-stable buffer. Header excerpt: {header_slice}",
    );
}
