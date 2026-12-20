//! C interface for the AppKit image writer. The native editor supplies its composited image
//! and metadata as an in-memory PNG. The same encoder serves the other frontends.
use super::ImageDocument;
use std::ffi::c_void;

type Receive = extern "C" fn(*mut c_void, *const u8, usize);

/// # Safety
/// The caller owns the PNG and optional RGB colour-profile buffers and a valid callback context
/// for the duration of this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_encode_webp(
    png: *const u8,
    length: usize,
    profile: *const u8,
    profile_length: usize,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        if png.is_null() || length == 0 || length as u64 > super::MAX_FILE_BYTES {
            return false;
        }
        let input = unsafe { std::slice::from_raw_parts(png, length) };
        let Ok(mut image) = ImageDocument::open_raster_bytes(input) else { return false };
        // ImageIO can express a standard colour space as a PNG sRGB chunk instead of an
        // embedded profile. WebP carries named colour spaces as ICC data.
        if image.icc.is_none() && profile_length != 0 {
            if profile.is_null() || profile_length > 16 * 1024 * 1024 { return false; }
            let bytes = unsafe { std::slice::from_raw_parts(profile, profile_length) };
            if bytes.get(16..20) != Some(b"RGB ") || bytes.get(36..40) != Some(b"acsp") { return false; }
            image.icc = Some(bytes.to_vec());
        }
        let Ok((bytes, _)) = image.save_snapshot_format("webp") else { return false };
        receive(context, bytes.as_ptr(), bytes.len());
        true
    }))
    .unwrap_or(false)
}

/// Image provenance (AI generation, C2PA Content Credentials, IPTC/XMP, generator text, EXIF) as UTF-8 JSON
/// (`Provenance::to_json`), passed to `receive` once. Returns false only for invalid arguments; images without
/// metadata produce `"verdict": "unknown"`.
///
/// # Safety
/// The caller owns the image buffer and a valid callback context for the duration of this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_image_provenance(
    bytes: *const u8,
    length: usize,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        if bytes.is_null() || length == 0 || length as u64 > super::MAX_FILE_BYTES {
            return false;
        }
        let input = unsafe { std::slice::from_raw_parts(bytes, length) };
        let json = super::provenance(input).to_json();
        receive(context, json.as_ptr(), json.len());
        true
    }))
    .unwrap_or(false)
}

/// Carries the opened file's provenance into a new encoding made by the native editor (see
/// `provenance::carry_provenance`): `edited` false with the same container returns `source` with its Content
/// Credentials; otherwise XMP with the digital source type, generator, history and prompt is added. The result is
/// passed to `receive` once (unchanged `output` when `source` has no provenance).
///
/// # Safety
/// The caller owns both buffers and a valid callback context for the duration of this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_carry_provenance(
    source: *const u8,
    source_length: usize,
    output: *const u8,
    output_length: usize,
    edited: bool,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        let limit = super::MAX_FILE_BYTES;
        if source.is_null() || output.is_null() || source_length == 0 || output_length == 0
            || source_length as u64 > limit || output_length as u64 > limit
        {
            return false;
        }
        let source = unsafe { std::slice::from_raw_parts(source, source_length) };
        let output = unsafe { std::slice::from_raw_parts(output, output_length) };
        let Ok(bytes) = super::carry_provenance(source, output, edited) else { return false };
        receive(context, bytes.as_ptr(), bytes.len());
        true
    }))
    .unwrap_or(false)
}

/// Removes all metadata from a JPEG, PNG or WebP without re-encoding (`remove_metadata`). The bytes go to `receive`;
/// `flags` (optional) gets bit 0 = something removed, bit 1 = provenance removed, bit 2 = an AI label removed.
///
/// # Safety
/// The caller owns the buffer, the optional `flags` pointer and a valid callback context for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_remove_metadata(
    bytes: *const u8,
    length: usize,
    flags: *mut u32,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        if bytes.is_null() || length == 0 || length as u64 > super::MAX_FILE_BYTES {
            return false;
        }
        let input = unsafe { std::slice::from_raw_parts(bytes, length) };
        let Ok(r) = super::remove_metadata(input) else { return false };
        if !flags.is_null() {
            unsafe { *flags = u32::from(r.removed) | u32::from(r.provenance_removed) << 1 | u32::from(r.ai_label_removed) << 2 };
        }
        receive(context, r.bytes.as_ptr(), r.bytes.len());
        true
    }))
    .unwrap_or(false)
}

/// Parses SRT, WebVTT, or ASS/SSA subtitle bytes and passes UTF-8 JSON (`{"format","cues":[{"startMs","endMs","text"}]}`)
/// to `receive`. Returns false on invalid arguments or unparseable subtitles.
///
/// # Safety
/// The caller owns `bytes` and a valid callback context for the duration of this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_parse_subtitles(
    bytes: *const u8,
    length: usize,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        if bytes.is_null() || length == 0 || length > super::media::MAX_SUBTITLE_BYTES {
            return false;
        }
        let input = unsafe { std::slice::from_raw_parts(bytes, length) };
        let Ok(track) = super::media::parse_subtitles(input) else { return false };
        let json = track.to_json();
        receive(context, json.as_ptr(), json.len());
        true
    }))
    .unwrap_or(false)
}

/// Validates a `VideoEditPlan` JSON against `duration_ms` and passes `{"valid", "canStreamCopy", "outputDurationMs"}`
/// to `receive`.
///
/// # Safety
/// The caller owns `json` and a valid callback context for the duration of this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn off42_video_plan_check(
    json: *const u8,
    length: usize,
    duration_ms: u64,
    context: *mut c_void,
    receive: Option<Receive>,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(receive) = receive else { return false };
        if json.is_null() || length == 0 || length > 1024 * 1024 {
            return false;
        }
        let input = unsafe { std::slice::from_raw_parts(json, length) };
        let Ok(text) = std::str::from_utf8(input) else { return false };
        let Ok(plan) = super::media::VideoEditPlan::from_json(text) else { return false };
        let Ok(summary) = plan.summary_json(duration_ms) else { return false };
        receive(context, summary.as_ptr(), summary.len());
        true
    }))
    .unwrap_or(false)
}
