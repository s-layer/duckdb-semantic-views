//! `READ_OSSIE_YAML_FROM_SEMANTIC_VIEW` scalar function: wraps
//! [`crate::render_ossie::render_ossie_export`] as a C++ Catalog API scalar
//! so that `SELECT READ_OSSIE_YAML_FROM_SEMANTIC_VIEW('name' [, 'version'])`
//! works inside `DuckDB`. Snowflake's counterpart is
//! `SYSTEM$READ_OSSIE_YAML_FROM_SEMANTIC_VIEW`.
//!
//! The render logic lives in [`crate::render_ossie`] (always compiled,
//! unit-tested under `cargo test`). This module adds the extension-only Rust
//! FFI dispatcher reached from `sv_register_read_ossie_yaml_from_semantic_view`
//! in `cpp/src/shim.cpp`, shaped like [`crate::ddl::read_yaml`]'s.

#[cfg(feature = "extension")]
use crate::catalog::CatalogReader;
#[cfg(feature = "extension")]
use crate::model::SemanticViewDefinition;
#[cfg(feature = "extension")]
use crate::render_ossie::{render_ossie_export, OssieVersion};

/// # Safety
///
/// `name_ptr` must point to `name_len` UTF-8 bytes (not NUL-terminated), and
/// `version_ptr` to `version_len` bytes or be null for the one-argument form.
#[cfg(feature = "extension")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sv_read_ossie_yaml_from_semantic_view_exec_rust(
    name_ptr: *const u8,
    name_len: usize,
    version_ptr: *const u8,
    version_len: usize,
    sp_ptr: *const u8,
    sp_len: usize,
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
        "sv_read_ossie_yaml_from_semantic_view_exec_rust",
        || unsafe {
            read_ossie_export(name_ptr, name_len, version_ptr, version_len, sp_ptr, sp_len)
        },
    )
}

/// Body for [`sv_read_ossie_yaml_from_semantic_view_exec_rust`]: read the
/// version, resolve the view and render its Ossie export.
///
/// # Safety
///
/// `name_ptr` must be null or point to `name_len` readable bytes; likewise
/// `version_ptr`, null meaning the default version.
#[cfg(feature = "extension")]
unsafe fn read_ossie_export(
    name_ptr: *const u8,
    name_len: usize,
    version_ptr: *const u8,
    version_len: usize,
    sp_ptr: *const u8,
    sp_len: usize,
) -> Result<Vec<u8>, String> {
    use crate::ddl::read_ffi::read_str_arg;

    // The version is checked first, so a bad one is reported for any view.
    let version = if version_ptr.is_null() {
        OssieVersion::DEFAULT
    } else {
        OssieVersion::parse(&read_str_arg(version_ptr, version_len, "Ossie version")?)?
    };
    let raw_name = read_str_arg(name_ptr, name_len, "view name")?;
    let view = crate::ident::parse_view_ref_lenient(&raw_name);
    let search_path = unsafe { crate::ddl::read_ffi::read_search_path(sp_ptr, sp_len) }?;
    let json = CatalogReader::lookup_in_caller(&view, &search_path)?
        .ok_or_else(|| crate::catalog::view_not_found_msg(&view.to_string()))?;
    let def = SemanticViewDefinition::from_json(&view.name, &json)?;
    render_ossie_export(&view.name, &def, version).map(String::into_bytes)
}
