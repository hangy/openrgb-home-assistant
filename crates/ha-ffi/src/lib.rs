// SPDX-License-Identifier: GPL-2.0-or-later
//! C ABI for the OpenRGB Home Assistant plugin.
//!
//! All network work runs on a process-wide Tokio runtime. Functions return
//! quickly; setters only enqueue commands and state getters return a cached
//! JSON snapshot. Returned strings are owned by the calling thread and stay
//! valid until the next `ha_list_lights`/`ha_poll_states` call on that thread.

use ha_core::{HaClient, HaConfig};
use std::{
    cell::RefCell,
    ffi::{c_char, CStr, CString},
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tokio::runtime::{Builder, Runtime};

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
static CLIENT: Mutex<Option<HaClient>> = Mutex::new(None);

thread_local! {
    static JSON_BUFFER: RefCell<CString> =
        RefCell::new(CString::new("{}").expect("static JSON contains no NUL"));
}

fn runtime_slot() -> MutexGuard<'static, Option<Runtime>> {
    RUNTIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn create_runtime() -> Runtime {
    Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ha-ffi")
        .enable_all()
        .build()
        .expect("failed to create the Home Assistant Tokio runtime")
}

fn client() -> MutexGuard<'static, Option<HaClient>> {
    CLIENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the C caller promises a NUL-terminated string for the duration
    // of this call.
    let value = unsafe { CStr::from_ptr(pointer) };
    value.to_str().ok().map(str::to_owned)
}

fn snapshot_json() -> String {
    let snapshot = client()
        .as_ref()
        .map(HaClient::snapshot)
        .unwrap_or_default();
    serde_json::to_string(&snapshot).unwrap_or_else(|_| {
        r#"{"connected":false,"error":"serialization failed","lights":[]}"#.to_owned()
    })
}

fn store_json(json: String) -> *const c_char {
    JSON_BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        *buffer = CString::new(json.replace('\0', "")).unwrap_or_default();
        buffer.as_ptr()
    })
}

/// Connects to Home Assistant. The connection is established asynchronously;
/// poll `ha_list_lights` for the connection status and light list.
///
/// Returns 0 when the connection task was started, -1 for invalid arguments.
#[no_mangle]
pub extern "C" fn ha_connect(url: *const c_char, token: *const c_char) -> i32 {
    let (Some(url), Some(token)) = (read_string(url), read_string(token)) else {
        return -1;
    };
    if url.trim().is_empty() || token.trim().is_empty() {
        return -1;
    }

    let new_client = {
        let mut runtime = runtime_slot();
        let runtime = runtime.get_or_insert_with(create_runtime);
        let _entered = runtime.enter();
        let Ok(new_client) = HaClient::start(HaConfig { url, token }) else {
            return -1;
        };
        new_client
    };

    let old_client = client().replace(new_client);
    if let Some(old_client) = old_client {
        old_client.disconnect();
    }

    0
}

/// Stops the Home Assistant connection task and shuts down its Tokio runtime.
///
/// Safe to call repeatedly. The runtime is recreated by a later `ha_connect`.
#[no_mangle]
pub extern "C" fn ha_disconnect() {
    let client = client().take();
    if let Some(client) = client {
        client.disconnect();
    }

    // The plugin DLL may be unloaded immediately after this call. The
    // runtime's worker threads must be joined first, otherwise they could
    // execute code from an unloaded library.
    let runtime = runtime_slot().take();
    if let Some(runtime) = runtime {
        runtime.shutdown_timeout(Duration::from_secs(2));
    }
}

/// Returns a JSON snapshot: `{connected, error, lights[]}`.
///
/// The returned pointer is valid until the next snapshot call on this thread.
/// The caller must not free it.
#[no_mangle]
pub extern "C" fn ha_list_lights() -> *const c_char {
    store_json(snapshot_json())
}

/// Sets a light's colour. This only enqueues work on the Tokio runtime.
///
/// Returns 0 when queued, -1 when disconnected or given invalid arguments.
#[no_mangle]
pub extern "C" fn ha_set_rgb(entity_id: *const c_char, red: u8, green: u8, blue: u8) -> i32 {
    let Some(entity_id) = read_string(entity_id) else {
        return -1;
    };
    let client = client();
    match client.as_ref() {
        Some(client) if client.set_rgb(&entity_id, [red, green, blue]).is_ok() => 0,
        _ => -1,
    }
}

/// Sets a light's brightness (0..255). This only enqueues work on the runtime.
///
/// Returns 0 when queued, -1 when disconnected or given invalid arguments.
#[no_mangle]
pub extern "C" fn ha_set_brightness(entity_id: *const c_char, brightness: u8) -> i32 {
    let Some(entity_id) = read_string(entity_id) else {
        return -1;
    };
    let client = client();
    match client.as_ref() {
        Some(client) if client.set_brightness(&entity_id, brightness).is_ok() => 0,
        _ => -1,
    }
}

/// Returns the latest cached Home Assistant state as JSON.
///
/// The returned pointer is valid until the next snapshot call on this thread.
/// The caller must not free it.
#[no_mangle]
pub extern "C" fn ha_poll_states() -> *const c_char {
    store_json(snapshot_json())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn rejects_null_arguments_and_returns_json_snapshot() {
        assert_eq!(ha_connect(ptr::null(), ptr::null()), -1);
        assert_eq!(ha_set_rgb(ptr::null(), 1, 2, 3), -1);
        assert_eq!(ha_set_brightness(ptr::null(), 10), -1);
        ha_disconnect();

        let pointer = ha_list_lights();
        assert!(!pointer.is_null());
        // SAFETY: ha_list_lights returns a valid NUL-terminated string.
        let json = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap();
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["connected"], false);
        assert!(value["lights"].is_array());
    }
}
