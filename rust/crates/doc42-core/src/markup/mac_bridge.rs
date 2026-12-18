//! C interface for DOC42 on the Mac: an open markup file is a handle; blocks and changes come back as JSON.
use super::{Command, Kind, Session};
use std::ffi::c_void;

type Receive = extern "C" fn(*mut c_void, *const u8, usize);

/// Opens a Markdown (`kind` 0) or HTML (`kind` 1) text given as UTF-8. Returns null for an unknown kind or invalid
/// UTF-8. Free the handle with `off42_markup_free`.
///
/// # Safety
/// `text` must point to `length` readable bytes for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn off42_markup_open(text: *const u8, length: usize, kind: u32) -> *mut c_void {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let kind = match kind {
            0 => Kind::Markdown,
            1 => Kind::Html,
            _ => return std::ptr::null_mut(),
        };
        let bytes = if length == 0 { &[][..] } else if text.is_null() { return std::ptr::null_mut() } else { unsafe { std::slice::from_raw_parts(text, length) } };
        let Ok(source) = std::str::from_utf8(bytes) else { return std::ptr::null_mut() };
        Box::into_raw(Box::new(Session::new(kind, source))) as *mut c_void
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `handle` must come from `off42_markup_open` and not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn off42_markup_free(handle: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !handle.is_null() {
            drop(unsafe { Box::from_raw(handle as *mut Session) });
        }
    }));
}

fn session<'a>(handle: *mut c_void) -> Option<&'a mut Session> {
    if handle.is_null() { None } else { Some(unsafe { &mut *(handle as *mut Session) }) }
}

/// Receives the formatted view as a JSON array of blocks.
///
/// # Safety
/// `handle` must be a live handle; `receive` copies the bytes before returning.
#[no_mangle]
pub unsafe extern "C" fn off42_markup_blocks(handle: *mut c_void, context: *mut c_void, receive: Option<Receive>) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (Some(s), Some(receive)) = (session(handle), receive) else { return false };
        let Ok(json) = serde_json::to_vec(s.blocks()) else { return false };
        receive(context, json.as_ptr(), json.len());
        true
    }))
    .unwrap_or(false)
}

/// Receives the source text as UTF-8.
///
/// # Safety
/// As for `off42_markup_blocks`.
#[no_mangle]
pub unsafe extern "C" fn off42_markup_source(handle: *mut c_void, context: *mut c_void, receive: Option<Receive>) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (Some(s), Some(receive)) = (session(handle), receive) else { return false };
        receive(context, s.source().as_ptr(), s.source().len());
        true
    }))
    .unwrap_or(false)
}

/// Applies one command (JSON, see `Command`). On success receives the change as JSON and returns true; otherwise
/// receives an error message and returns false, and the text is unchanged.
///
/// # Safety
/// `json` must point to `length` readable bytes; otherwise as for `off42_markup_blocks`.
#[no_mangle]
pub unsafe extern "C" fn off42_markup_apply(
    handle: *mut c_void,
    json: *const u8,
    length: usize,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (Some(s), Some(receive)) = (session(handle), receive) else { return false };
        if json.is_null() {
            return false;
        }
        let bytes = unsafe { std::slice::from_raw_parts(json, length) };
        let result = serde_json::from_slice::<Command>(bytes)
            .map_err(|e| e.to_string())
            .and_then(|command| s.apply(&command).map_err(|e| e.to_string()))
            .and_then(|change| serde_json::to_vec(&change).map_err(|e| e.to_string()));
        match result {
            Ok(out) => {
                receive(context, out.as_ptr(), out.len());
                true
            }
            Err(message) => {
                receive(context, message.as_ptr(), message.len());
                false
            }
        }
    }))
    .unwrap_or(false)
}
