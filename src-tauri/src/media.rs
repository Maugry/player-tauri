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
