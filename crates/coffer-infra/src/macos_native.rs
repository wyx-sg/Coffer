//! Rust bindings to the `macos-privileged` Objective-C shim (only compiled when
//! the feature is enabled on macOS; zero-entitlement targets never link these).

use std::ffi::CString;
use std::os::raw::{c_char, c_double, c_int, c_long};
use zeroize::Zeroizing;

// SAFETY: Declares the C ABI symbols compiled from `native/coffer_macos.m` via `build.rs`.
#[allow(unsafe_code)]
unsafe extern "C" {
    fn coffer_keychain_load(
        service: *const c_char,
        account: *const c_char,
        out: *mut u8,
        out_cap: c_long,
    ) -> c_long;
    fn coffer_keychain_store(
        service: *const c_char,
        account: *const c_char,
        data: *const u8,
        data_len: c_long,
    ) -> c_int;
    fn coffer_touchid_evaluate(reason: *const c_char, timeout_secs: c_double) -> c_int;
    fn coffer_uds_verify_peer(fd: c_int, team_id: *const c_char, bundle_id: *const c_char)
    -> c_int;
}

// SAFETY: `service_c`/`account_c` are valid NUL-terminated C strings and `out` has capacity 32 bytes.
#[allow(unsafe_code)]
pub fn keychain_load(service: &str, account: &str) -> Result<Option<Zeroizing<[u8; 32]>>, String> {
    let service_c = CString::new(service).map_err(|e| e.to_string())?;
    let account_c = CString::new(account).map_err(|e| e.to_string())?;
    let mut out = Zeroizing::new([0u8; 32]);
    let rc = unsafe {
        coffer_keychain_load(service_c.as_ptr(), account_c.as_ptr(), out.as_mut_ptr(), 32)
    };
    match rc {
        -1 => Ok(None),
        32 => Ok(Some(out)),
        other => Err(format!("keychain load failed (code {other})")),
    }
}

// SAFETY: `service_c`/`account_c` are valid NUL-terminated C strings and `data` points to 32 readable bytes.
#[allow(unsafe_code)]
pub fn keychain_store(service: &str, account: &str, data: &[u8; 32]) -> Result<(), String> {
    let service_c = CString::new(service).map_err(|e| e.to_string())?;
    let account_c = CString::new(account).map_err(|e| e.to_string())?;
    let rc =
        unsafe { coffer_keychain_store(service_c.as_ptr(), account_c.as_ptr(), data.as_ptr(), 32) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("keychain store failed (code {rc})"))
    }
}

// SAFETY: `reason_c` is a valid NUL-terminated C string; `timeout_secs` is bounded in `[1.0, 3600.0]`.
#[allow(unsafe_code)]
pub fn touchid_evaluate(reason: &str, timeout_secs: f64) -> i32 {
    let Ok(reason_c) = CString::new(reason) else {
        return 2;
    };
    let clamped = if timeout_secs.is_finite() {
        timeout_secs.clamp(1.0, 3600.0)
    } else {
        60.0
    };
    unsafe { coffer_touchid_evaluate(reason_c.as_ptr(), clamped) }
}

// SAFETY: `team_c`/`bundle_c` are valid NUL-terminated C strings and `fd` is validated non-negative in C.
#[allow(unsafe_code)]
pub fn uds_verify_peer(fd: i32, team_id: &str, bundle_id: &str) -> bool {
    let Ok(team_c) = CString::new(team_id) else {
        return false;
    };
    let Ok(bundle_c) = CString::new(bundle_id) else {
        return false;
    };
    unsafe { coffer_uds_verify_peer(fd, team_c.as_ptr(), bundle_c.as_ptr()) == 0 }
}
