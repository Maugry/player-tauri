// Range resolution mirrors electron/media-range.ts.
// Maps to HTTP status: Full=200, Partial=206, Unsatisfiable=416.
// Parity note: a malformed/unparseable Range header resolves to Unsatisfiable
// (416), exactly as the reference resolveRange() does — NOT a silent 200.

#[derive(Debug, PartialEq)]
pub enum RangeResult {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

/// Resolve an HTTP Range header against a known file size (RFC 7233 subset:
/// `bytes=start-end`, `bytes=start-`, `bytes=-suffix`). Pure; mirrors the
/// reference TypeScript byte-for-byte.
pub fn resolve_range(header: Option<&str>, file_size: u64) -> RangeResult {
    let Some(h) = header else { return RangeResult::Full };
    // Must match /^bytes=(\d*)-(\d*)$/i exactly, else 416. The value is only
    // digits and a dash, so lowercasing the whole string is safe.
    let lower = h.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("bytes=") else { return RangeResult::Unsatisfiable };
    resolve_spec(rest, file_size)
}

fn resolve_spec(rest: &str, file_size: u64) -> RangeResult {
    let Some((a, b)) = rest.split_once('-') else { return RangeResult::Unsatisfiable };
    // Both sides must be all-digits (possibly empty); anything else is malformed.
    if !a.bytes().all(|c| c.is_ascii_digit()) || !b.bytes().all(|c| c.is_ascii_digit()) {
        return RangeResult::Unsatisfiable;
    }
    let start_raw: Option<u64> = if a.is_empty() { None } else { a.parse().ok() };
    let end_raw: Option<u64> = if b.is_empty() { None } else { b.parse().ok() };
    if start_raw.is_none() && end_raw.is_none() {
        return RangeResult::Unsatisfiable;
    }
    // Reject digit strings that overflowed u64 (parse returned None on a non-empty field).
    if (!a.is_empty() && start_raw.is_none()) || (!b.is_empty() && end_raw.is_none()) {
        return RangeResult::Unsatisfiable;
    }

    let (start, mut end) = match start_raw {
        None => {
            // suffix: last N bytes
            let suffix = end_raw.unwrap_or(0).min(file_size);
            (file_size.saturating_sub(suffix), file_size.saturating_sub(1))
        }
        Some(s) => (s, end_raw.unwrap_or(file_size.saturating_sub(1))),
    };

    if file_size == 0 || end < start || start >= file_size {
        return RangeResult::Unsatisfiable;
    }
    end = end.min(file_size - 1);
    RangeResult::Partial { start, end }
}

use crate::cache;
use std::io::{Read, Seek, SeekFrom};
use tauri::{AppHandle, UriSchemeContext, UriSchemeResponder};

/// Handle media-cache://local/<file>. Reads the Range header and replies 200/206/416.
pub fn handle_media_cache(
    ctx: UriSchemeContext<tauri::Wry>,
    request: http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app: AppHandle = ctx.app_handle().clone();
    let range_header = request
        .headers()
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let uri = request.uri().clone();

    std::thread::spawn(move || {
        let resp = build_response(&app, &uri, range_header.as_deref());
        responder.respond(resp);
    });
}

fn not_found() -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(404)
        .header("content-type", "text/plain")
        .body(b"Not Found".to_vec())
        .unwrap()
}

fn build_response(app: &AppHandle, uri: &http::Uri, range: Option<&str>) -> http::Response<Vec<u8>> {
    // URL form: media-cache://local/<file>  (Windows: http://media-cache.localhost/<file>)
    // The filename is the path's last segment; the host ("local") is ignored.
    let file_name = uri.path().trim_start_matches('/').to_string();
    let file_name = match urlencoding_decode(&file_name) {
        Some(f) if !f.is_empty() => f,
        _ => return not_found(),
    };

    let dir = match cache::media_cache_dir(app) {
        Ok(d) => d,
        Err(_) => return not_found(),
    };
    let path = dir.join(&file_name);
    if !cache::is_inside(&dir, &path) {
        return http::Response::builder()
            .status(403)
            .body(b"Forbidden".to_vec())
            .unwrap();
    }
    let meta = match std::fs::metadata(&path) {
        Ok(m) if m.is_file() => m,
        _ => return not_found(),
    };
    let size = meta.len();
    let mime = cache::mime_from_path(&path);

    match resolve_range(range, size) {
        RangeResult::Unsatisfiable => http::Response::builder()
            .status(416)
            .header("content-type", "text/plain")
            .header("accept-ranges", "bytes")
            .header("content-range", format!("bytes */{}", size))
            .body(b"Range Not Satisfiable".to_vec())
            .unwrap(),
        RangeResult::Partial { start, end } => {
            let len = end - start + 1;
            let mut buf = vec![0u8; len as usize];
            let mut f = match std::fs::File::open(&path) {
                Ok(f) => f,
                Err(_) => return not_found(),
            };
            if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut buf).is_err() {
                return not_found();
            }
            http::Response::builder()
                .status(206)
                .header("content-type", mime)
                .header("accept-ranges", "bytes")
                .header("content-length", len.to_string())
                .header("content-range", format!("bytes {}-{}/{}", start, end, size))
                .body(buf)
                .unwrap()
        }
        RangeResult::Full => {
            let mut buf = Vec::with_capacity(size as usize);
            let mut f = match std::fs::File::open(&path) {
                Ok(f) => f,
                Err(_) => return not_found(),
            };
            if f.read_to_end(&mut buf).is_err() {
                return not_found();
            }
            http::Response::builder()
                .status(200)
                .header("content-type", mime)
                .header("accept-ranges", "bytes")
                .header("content-length", size.to_string())
                .body(buf)
                .unwrap()
        }
    }
}

/// Minimal percent-decoder (avoids an extra crate). Returns None on malformed input.
fn urlencoding_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return None;
                }
                let h = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16).ok()?;
                out.push(h);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod readback_tests {
    use super::*;
    #[test]
    fn partial_math_is_consistent() {
        if let RangeResult::Partial { start, end } = resolve_range(Some("bytes=10-19"), 100) {
            assert_eq!(end - start + 1, 10);
        } else {
            panic!("expected partial");
        }
    }
    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(urlencoding_decode("a%20b.mp4").as_deref(), Some("a b.mp4"));
        assert_eq!(urlencoding_decode("plain.mp4").as_deref(), Some("plain.mp4"));
        assert_eq!(urlencoding_decode("bad%2").as_deref(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_header_is_full() {
        assert_eq!(resolve_range(None, 1000), RangeResult::Full);
    }
    #[test]
    fn bytes_0_499() {
        assert_eq!(resolve_range(Some("bytes=0-499"), 1000), RangeResult::Partial { start: 0, end: 499 });
    }
    #[test]
    fn open_ended() {
        assert_eq!(resolve_range(Some("bytes=500-"), 1000), RangeResult::Partial { start: 500, end: 999 });
    }
    #[test]
    fn suffix_range() {
        assert_eq!(resolve_range(Some("bytes=-200"), 1000), RangeResult::Partial { start: 800, end: 999 });
    }
    #[test]
    fn clamps_end_to_size() {
        assert_eq!(resolve_range(Some("bytes=0-99999"), 1000), RangeResult::Partial { start: 0, end: 999 });
    }
    #[test]
    fn start_past_end_unsatisfiable() {
        assert_eq!(resolve_range(Some("bytes=2000-3000"), 1000), RangeResult::Unsatisfiable);
    }
    #[test]
    fn malformed_is_unsatisfiable() {
        // Parity with reference media-range.ts: a non-matching header is 416, not 200.
        assert_eq!(resolve_range(Some("garbage"), 1000), RangeResult::Unsatisfiable);
    }
    #[test]
    fn empty_dash_is_unsatisfiable() {
        assert_eq!(resolve_range(Some("bytes=-"), 1000), RangeResult::Unsatisfiable);
    }
    #[test]
    fn zero_suffix_is_unsatisfiable() {
        assert_eq!(resolve_range(Some("bytes=-0"), 1000), RangeResult::Unsatisfiable);
    }
    #[test]
    fn case_insensitive_prefix() {
        assert_eq!(resolve_range(Some("BYTES=0-9"), 1000), RangeResult::Partial { start: 0, end: 9 });
    }
}
