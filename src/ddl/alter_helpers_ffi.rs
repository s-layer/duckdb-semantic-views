//! Rust↔C++ FFI bridges for the `__sv_compute_*` helper table functions.
//!
//! Phase 65 Plan 04 introduces the first such helper, `__sv_compute_create_from_yaml`,
//! whose C++ bind callback (in `cpp/src/shim.cpp`) reads the YAML file directly
//! through `DuckDB`'s `FileSystem` API (Phase 65.1 D-01..D-03 replaced the
//! earlier `read_text(?)` SQL path), then calls into Rust here to parse the
//! YAML, run validation +
//! cardinality inference, and serialize the resulting JSON. The bind returns
//! the JSON in a single VARCHAR row; the outer INSERT the CREATE lowers to (in
//! `src/parse/native_sql.rs::emit_native_create_from_yaml_file`) wraps that row with
//! `json_merge_patch` + `json_object` to add the metadata fields
//! (`created_on`, `database_name`, `schema_name`) on the caller's connection.
//!
//! Read-elimination architecture (Phase 65 D-11): the YAML read no longer
//! goes through any long-lived extension-owned connection (the `catalog_conn`
//! static and the `OverrideContext` that once held it were both retired —
//! see AR-7). The bind reads the file through `DuckDB`'s `FileSystem` API and
//! opens no connection, so nothing outlives the user's `close()`.
//!
//! FFI safety conventions (as for the grammar bridge, `src/grammar/ffi.rs`):
//!   * Every entry point wraps its body in `std::panic::catch_unwind(
//!     AssertUnwindSafe(...))` so panics never cross the C++ boundary (UB).
//!   * Heap-owned UTF-8 buffers are allocated as `Box<[u8]>::into_raw` and
//!     released by the caller via `sv_free_buffer(ptr, len)` with the exact
//!     (ptr, len) pair Rust returned. The buffer is NOT NUL-terminated.
//!   * Error messages are written to a fixed-size `error_buf` via the
//!     shared [`crate::ffi_util::write_error_to_buffer`], capped at
//!     `error_buf_len - 1` bytes (on a UTF-8 char boundary) with a NUL
//!     terminator. Buffer publication uses the shared both-or-drop
//!     [`crate::ffi_util::publish_owned_string`] (ST-4 consolidation —
//!     this module's local copies truncated mid-codepoint and leaked on
//!     null out-pointers).

#[cfg(feature = "extension")]
use crate::ffi_util::{publish_owned_string, write_error_to_buffer as write_error_buf};
#[cfg(feature = "extension")]
use std::panic::AssertUnwindSafe;

/// FFI entry point: parse + enrich + serialize a YAML semantic-view definition.
///
/// Called from the C++ bind callback for `__sv_compute_create_from_yaml`
/// (see `cpp/src/shim.cpp::sv_create_from_yaml_bind`). The C++ side has
/// already read the YAML file directly through `DuckDB`'s `FileSystem` API,
/// so this function only sees the already-loaded bytes — no file I/O on the
/// Rust side.
///
/// Returns the metadata-less JSON definition. The outer INSERT the CREATE
/// lowers to wraps the JSON with `json_merge_patch(new_def, json_object(...))`
/// to populate `created_on` / `database_name` / `schema_name` on the
/// caller's connection (preserving D-21 transactional contract).
///
/// # Parameters
///
/// * `content_ptr`/`content_len` — YAML bytes (the result of `read_text` on
///   the user-supplied file path). Validated as UTF-8 here; non-UTF-8
///   returns rc=1.
/// * `name_ptr`/`name_len` — bare view name (the identifier after `CREATE
///   SEMANTIC VIEW`). Must be valid UTF-8.
/// * `comment_ptr`/`comment_len` — optional `COMMENT='...'` clause value.
///   When `len == 0` the helper leaves `def.comment` untouched so the
///   YAML's own `comment:` field (if any) survives. When `len > 0` the
///   supplied comment overrides the YAML's comment.
/// * `out_ptr`/`out_len` — on rc=0, point to a heap-owned UTF-8 buffer
///   containing the JSON. Caller MUST release via `sv_free_buffer`.
/// * `error_buf`/`error_buf_len` — on rc != 0, gets a NUL-terminated
///   message.
///
/// # Return codes
///
/// * `0` — success; `(out_ptr, out_len)` populated.
/// * `1` — YAML parse / size-cap / UTF-8 error; `error_buf` populated.
/// * `2` — enrichment / validation error (D-06 hard error, graph validation
///   failure, etc.); `error_buf` populated.
/// * `3` — internal error (panic across FFI, serialization failure);
///   `error_buf` populated.
///
/// # Safety
///
/// * `content_ptr` must point to `content_len` valid bytes. Empty input
///   (`content_len == 0`) returns rc=1 with a "YAML is empty" message.
/// * `name_ptr` must point to `name_len` valid UTF-8 bytes. Non-UTF-8 or
///   empty name returns rc=1.
/// * `comment_ptr` may be null when `comment_len == 0`.
/// * `out_ptr` / `out_len` must point to writable slots, or be null (in
///   which case the success buffer is leaked — defensive only).
/// * `error_buf` must point to `error_buf_len` writable bytes.
#[cfg(feature = "extension")]
#[no_mangle]
pub unsafe extern "C" fn sv_compute_create_from_yaml_rust(
    content_ptr: *const u8,
    content_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    comment_ptr: *const u8,
    comment_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    compute_create_from_document(
        crate::parse::DocFormat::Yaml,
        content_ptr,
        content_len,
        name_ptr,
        name_len,
        comment_ptr,
        comment_len,
        out_ptr,
        out_len,
        error_buf,
        error_buf_len,
    )
}

/// [`sv_compute_create_from_yaml_rust`] for an Apache Ossie document, for
/// `__sv_compute_create_from_ossie` (`CREATE ... FROM OSSIE YAML FILE`).
/// Same parameters, return codes and safety contract.
///
/// # Safety
///
/// As for [`sv_compute_create_from_yaml_rust`].
#[cfg(feature = "extension")]
#[no_mangle]
pub unsafe extern "C" fn sv_compute_create_from_ossie_rust(
    content_ptr: *const u8,
    content_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    comment_ptr: *const u8,
    comment_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    compute_create_from_document(
        crate::parse::DocFormat::Ossie,
        content_ptr,
        content_len,
        name_ptr,
        name_len,
        comment_ptr,
        comment_len,
        out_ptr,
        out_len,
        error_buf,
        error_buf_len,
    )
}

/// The body both entry points share, reading the document in `format`.
#[cfg(feature = "extension")]
#[allow(clippy::too_many_arguments)]
unsafe fn compute_create_from_document(
    format: crate::parse::DocFormat,
    content_ptr: *const u8,
    content_len: usize,
    name_ptr: *const u8,
    name_len: usize,
    comment_ptr: *const u8,
    comment_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        // ---- Decode inputs ----
        if content_ptr.is_null() {
            write_error_buf(error_buf, error_buf_len, "YAML content pointer is null");
            return 1_u8;
        }
        if name_ptr.is_null() || name_len == 0 {
            write_error_buf(error_buf, error_buf_len, "view name is empty");
            return 1_u8;
        }

        let content_bytes = std::slice::from_raw_parts(content_ptr, content_len);
        let Ok(content) = std::str::from_utf8(content_bytes) else {
            write_error_buf(error_buf, error_buf_len, "YAML content is not valid UTF-8");
            return 1_u8;
        };

        let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
        let Ok(name) = std::str::from_utf8(name_bytes) else {
            write_error_buf(error_buf, error_buf_len, "view name is not valid UTF-8");
            return 1_u8;
        };

        let comment_opt: Option<String> = if comment_len == 0 || comment_ptr.is_null() {
            None
        } else {
            let comment_bytes = std::slice::from_raw_parts(comment_ptr, comment_len);
            if let Ok(s) = std::str::from_utf8(comment_bytes) {
                Some(s.to_owned())
            } else {
                write_error_buf(error_buf, error_buf_len, "COMMENT value is not valid UTF-8");
                return 1_u8;
            }
        };

        // ---- Parse the document (size cap enforced by the reader) ----
        let mut def = match format.read(name, content) {
            Ok(def) => def,
            Err(e) => {
                write_error_buf(error_buf, error_buf_len, &e);
                return 1_u8;
            }
        };

        // The COMMENT='...' clause from the outer CREATE statement (if any)
        // overrides whatever comment the YAML carries. When no clause is
        // present, the YAML's own comment survives.
        if let Some(c) = comment_opt {
            def.comment = Some(c);
        }

        // ---- Enrich (validation + cardinality + serialize) ----
        // The slimmed enrich_definition_for_create (Phase 65 Plan 03 D-16)
        // returns a metadata-less JSON. Plan 04 Task 4's outer INSERT wraps
        // it with json_merge_patch to add now()/current_database()/
        // current_schema() on the caller's connection.
        match crate::ddl::define::enrich_definition_for_create(name, def) {
            Ok(json) => {
                publish_owned_string(json, out_ptr, out_len);
                0_u8
            }
            Err(e) => {
                write_error_buf(error_buf, error_buf_len, &e.message);
                2_u8
            }
        }
    }));
    if let Ok(rc) = result {
        rc
    } else {
        let entry = match format {
            crate::parse::DocFormat::Yaml => "sv_compute_create_from_yaml_rust",
            crate::parse::DocFormat::Ossie => "sv_compute_create_from_ossie_rust",
        };
        write_error_buf(
            error_buf,
            error_buf_len,
            &format!("internal error: panic inside {entry}"),
        );
        3
    }
}

/// FFI entry point for the `__sv_check_create` helper table function's bind
/// (and the FROM YAML FILE helper's): refuse a CREATE whose definition has a
/// member `DuckDB` cannot bind ([`crate::ddl::read_ffi::check_create_members`]).
/// The C++ side runs it in an `SvCallerScope`, so the probes bind in the
/// caller's context.
///
/// # Arguments
///
/// * `name_ptr`/`name_len` — the view name, for the message.
/// * `def_ptr`/`def_len` — the definition JSON `enrich_definition_for_create`
///   produced.
/// * `database_ptr`/`database_len`, `schema_ptr`/`schema_len` — the caller's
///   current database and schema, which the CREATE stamps.
/// * `out_ptr`/`out_len` — on rc=1, the whole message in a heap-owned buffer
///   the caller releases via `sv_free_buffer` (a long member name or
///   `DuckDB` error is not cut off); on rc=0 after the check, the definition
///   to store, with each table's columns recorded (TECH-DEBT #83). Left null
///   when the check was skipped (the view is present), and the caller keeps
///   its definition.
///
/// # Return codes
///
/// * `0` — every member binds, or the check was skipped.
/// * `1` — a member does not bind, or the caller was cancelled; the message is
///   in `(out_ptr, out_len)`.
/// * `3` — internal error (non-UTF-8 input, panic); `error_buf` populated.
///
/// # Safety
///
/// Each `(ptr, len)` input pair must point to `len` valid bytes; `out_ptr` /
/// `out_len` must be writable slots; `error_buf` must point to
/// `error_buf_len` writable bytes.
#[cfg(feature = "extension")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sv_check_create_members_rust(
    name_ptr: *const u8,
    name_len: usize,
    def_ptr: *const u8,
    def_len: usize,
    database_ptr: *const u8,
    database_len: usize,
    schema_ptr: *const u8,
    schema_len: usize,
    target_schema_ptr: *const u8,
    target_schema_len: usize,
    skip_if_present: u8,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let text = |ptr: *const u8, len: usize| -> Option<&str> {
            if len == 0 {
                return Some("");
            }
            if ptr.is_null() {
                return None;
            }
            std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).ok()
        };
        let (Some(name), Some(def), Some(database), Some(schema), Some(target_schema)) = (
            text(name_ptr, name_len),
            text(def_ptr, def_len),
            text(database_ptr, database_len),
            text(schema_ptr, schema_len),
            text(target_schema_ptr, target_schema_len),
        ) else {
            write_error_buf(
                error_buf,
                error_buf_len,
                "internal error: input is not UTF-8",
            );
            return 3_u8;
        };
        let present = if skip_if_present != 0 {
            let target = if target_schema.is_empty() {
                schema
            } else {
                target_schema
            };
            match crate::ddl::read_ffi::view_present(name, target) {
                Ok(present) => present,
                Err(message) => {
                    publish_owned_string(message, out_ptr, out_len);
                    return 1_u8;
                }
            }
        } else {
            false
        };
        if present {
            return 0_u8;
        }
        match crate::ddl::read_ffi::check_create_members(name, def, database, schema) {
            Ok(stored) => {
                publish_owned_string(stored, out_ptr, out_len);
                0_u8
            }
            Err(message) => {
                publish_owned_string(message, out_ptr, out_len);
                1_u8
            }
        }
    }));
    if let Ok(rc) = result {
        rc
    } else {
        write_error_buf(
            error_buf,
            error_buf_len,
            "internal error: panic inside sv_check_create_members_rust",
        );
        3
    }
}

/// Whether the semantic view `name` is already in `target_schema` (the
/// caller's current `schema` when empty), read in the caller's transaction. A
/// `CREATE [IF NOT EXISTS] ... FROM [OSSIE] YAML FILE` asks before reading its
/// file: a view already there is not replaced, so its file is not read (a
/// missing one is no error for `IF NOT EXISTS`, and a plain `CREATE` says the
/// view exists).
///
/// # Return codes
///
/// * `0` — absent.
/// * `1` — present.
/// * `2` — the catalog could not be read, or the caller was cancelled; the
///   message is in `(out_ptr, out_len)`.
/// * `3` — internal error (non-UTF-8 input, panic); `error_buf` populated.
///
/// # Safety
///
/// Each `(ptr, len)` input pair must point to `len` valid bytes; `out_ptr` /
/// `out_len` must be writable slots; `error_buf` must point to
/// `error_buf_len` writable bytes.
#[cfg(feature = "extension")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sv_view_present_rust(
    name_ptr: *const u8,
    name_len: usize,
    schema_ptr: *const u8,
    schema_len: usize,
    target_schema_ptr: *const u8,
    target_schema_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let text = |ptr: *const u8, len: usize| -> Option<&str> {
            if len == 0 {
                return Some("");
            }
            if ptr.is_null() {
                return None;
            }
            std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).ok()
        };
        let (Some(name), Some(schema), Some(target_schema)) = (
            text(name_ptr, name_len),
            text(schema_ptr, schema_len),
            text(target_schema_ptr, target_schema_len),
        ) else {
            write_error_buf(
                error_buf,
                error_buf_len,
                "internal error: input is not UTF-8",
            );
            return 3_u8;
        };
        let target = if target_schema.is_empty() {
            schema
        } else {
            target_schema
        };
        match crate::ddl::read_ffi::view_present(name, target) {
            Ok(present) => u8::from(present),
            Err(message) => {
                publish_owned_string(message, out_ptr, out_len);
                2_u8
            }
        }
    }));
    if let Ok(rc) = result {
        rc
    } else {
        write_error_buf(
            error_buf,
            error_buf_len,
            "internal error: panic inside sv_view_present_rust",
        );
        3
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "extension"))]
mod tests {
    use super::*;
    use std::ffi::CStr;

    /// Convenience: call the FFI function, return rc + new_def (if any) +
    /// error message (if any). Frees the heap-owned buffer via the FFI
    /// `sv_free_buffer` path to mirror real C++ caller behaviour.
    unsafe fn call(yaml: &str, name: &str, comment: Option<&str>) -> (u8, Option<String>, String) {
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = vec![0u8; 1024];

        let (comment_ptr, comment_len) = match comment {
            Some(c) => (c.as_ptr(), c.len()),
            None => (std::ptr::null(), 0),
        };

        let rc = sv_compute_create_from_yaml_rust(
            yaml.as_ptr(),
            yaml.len(),
            name.as_ptr(),
            name.len(),
            comment_ptr,
            comment_len,
            &mut out_ptr,
            &mut out_len,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        );

        let new_def = if rc == 0 && !out_ptr.is_null() {
            let bytes = std::slice::from_raw_parts(out_ptr, out_len).to_vec();
            // Release through the same FFI path real callers use.
            crate::ffi_util::sv_free_buffer(out_ptr, out_len);
            Some(String::from_utf8(bytes).expect("FFI output is UTF-8"))
        } else {
            None
        };

        let err_str = CStr::from_ptr(err_buf.as_ptr() as *const i8)
            .to_string_lossy()
            .into_owned();

        (rc, new_def, err_str)
    }

    const VALID_YAML: &str = "\
base_table: t
tables:
  - alias: o
    table: t
    pk_columns:
      - id
dimensions:
  - name: id
    expr: o.id
    source_table: o
metrics:
  - name: c
    expr: COUNT(*)
    source_table: o
";

    #[test]
    fn happy_path_returns_metadata_less_json() {
        unsafe {
            let (rc, def, err) = call(VALID_YAML, "v", None);
            assert_eq!(rc, 0, "expected rc=0, got rc={rc} err={err}");
            let json = def.expect("rc=0 should populate new_def");
            // Should contain dimensions/metrics from the YAML.
            assert!(
                json.contains("\"dimensions\""),
                "json missing dimensions: {json}"
            );
            assert!(json.contains("\"metrics\""), "json missing metrics: {json}");
            // Metadata fields should NOT be populated — outer INSERT does that.
            // (created_on/database_name/schema_name use skip_serializing_if so
            // their absence is the success signal.)
            assert!(
                !json.contains("\"created_on\""),
                "json should not carry created_on: {json}"
            );
            assert!(
                !json.contains("\"database_name\""),
                "json should not carry database_name: {json}"
            );
        }
    }

    #[test]
    fn comment_clause_overrides_yaml_comment() {
        unsafe {
            let (rc, def, _err) = call(VALID_YAML, "v", Some("override-me"));
            assert_eq!(rc, 0);
            let json = def.unwrap();
            assert!(
                json.contains("\"override-me\""),
                "expected override comment in: {json}"
            );
        }
    }

    #[test]
    fn invalid_yaml_returns_rc1_with_error() {
        unsafe {
            let (rc, def, err) = call("not: valid: yaml: at all: :", "v", None);
            assert_eq!(rc, 1, "expected rc=1, got rc={rc}");
            assert!(def.is_none());
            assert!(!err.is_empty(), "expected error message");
        }
    }

    #[test]
    fn oversized_yaml_returns_rc1_with_size_cap_error() {
        unsafe {
            // 1 MiB + 1 byte — exceeds YAML_SIZE_CAP.
            let oversized = "a".repeat(crate::model::SemanticViewDefinition::YAML_SIZE_CAP + 1);
            let (rc, _def, err) = call(&oversized, "big", None);
            assert_eq!(rc, 1);
            assert!(err.contains("exceeds"), "expected size-cap message: {err}");
        }
    }

    #[test]
    fn empty_name_returns_rc1() {
        unsafe {
            let (rc, _def, err) = call(VALID_YAML, "", None);
            assert_eq!(rc, 1);
            assert!(err.contains("name"), "expected name-related error: {err}");
        }
    }

    #[test]
    fn null_content_pointer_returns_rc1() {
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = vec![0u8; 256];
        let rc = unsafe {
            sv_compute_create_from_yaml_rust(
                std::ptr::null(),
                0,
                b"v".as_ptr(),
                1,
                std::ptr::null(),
                0,
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        assert_eq!(rc, 1);
    }
}

/// `verify_semantic_view_yaml(view_name, yaml)` (Snowflake's `verify_only`):
/// everything `CREATE SEMANTIC VIEW <view_name> FROM YAML $$<yaml>$$` checks,
/// the member binding included, with nothing written
/// ([`crate::ddl::define::yaml_create_definition`], then
/// [`crate::ddl::read_ffi::check_create_members`]), and CREATE's database
/// guards. `database` and `schema` are the caller's current ones;
/// `catalog_elsewhere` is non-zero when another database holds the catalog and
/// `database` holds none, the condition CREATE's single-catalog guard refuses.
/// On success the buffer holds the schema the
/// name qualifies, empty for none, for the C++ side to check it exists as
/// CREATE does. The C++ side runs it in an `SvCallerScope`.
///
/// # Safety
///
/// Each `(ptr, len)` input pair must point to `len` valid bytes; the out
/// pointers and `error_buf` are as [`crate::ddl::read_ffi::run_dispatcher`]
/// takes them.
#[cfg(feature = "extension")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sv_verify_yaml_rust(
    name_ptr: *const u8,
    name_len: usize,
    yaml_ptr: *const u8,
    yaml_len: usize,
    database_ptr: *const u8,
    database_len: usize,
    schema_ptr: *const u8,
    schema_len: usize,
    catalog_elsewhere: u8,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    error_buf: *mut u8,
    error_buf_len: usize,
) -> u8 {
    crate::ddl::read_ffi::run_dispatcher(
        out_ptr,
        out_len,
        error_buf,
        error_buf_len,
        "sv_verify_yaml_rust",
        || {
            use crate::ddl::read_ffi::read_str_arg;
            let name = unsafe { read_str_arg(name_ptr, name_len, "view name") }?;
            let yaml = unsafe { read_str_arg(yaml_ptr, yaml_len, "YAML") }?;
            let database = unsafe { read_str_arg(database_ptr, database_len, "database") }?;
            let schema = unsafe { read_str_arg(schema_ptr, schema_len, "schema") }?;
            let (view, json) = crate::ddl::define::yaml_create_definition(&name, &yaml)?;
            if let Some(db) = view
                .database
                .as_ref()
                .filter(|db| !db.eq_ignore_ascii_case(&database))
            {
                return Err(format!(
                    "semantic_views: '{view}' names database '{db}', but semantic views are \
                     single-catalog and this session's database is '{database}'. Manage them \
                     from the database the extension was loaded into."
                ));
            }
            // CREATE's single-catalog guard (`managed_catalog_guard_select`),
            // whose condition the C++ bind evaluates: another database has the
            // catalog and this one has none.
            if catalog_elsewhere != 0 {
                return Err(format!(
                    "semantic_views: semantic-view DDL was issued against database '{database}', \
                     but the semantic view catalog lives in a different database. Semantic views \
                     are single-catalog: manage them from the database the extension was loaded \
                     into, without USE-ing into an attached database."
                ));
            }
            crate::ddl::read_ffi::check_create_members(&view.name, &json, &database, &schema)?;
            Ok(view.schema.unwrap_or_default().into_bytes())
        },
    )
}
