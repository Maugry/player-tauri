/// Mirrors electron/download-validate.ts: a download is complete when the file
/// is non-empty and, if a Content-Length was advertised (total > 0), the actual
/// size matches it exactly. An unknown total (0) only requires a non-empty file.
pub fn is_download_complete(total_size: u64, actual_size: u64) -> bool {
    if actual_size == 0 {
        return false;
    }
    if total_size > 0 {
        return actual_size == total_size;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_match() {
        assert!(is_download_complete(1000, 1000));
    }
    #[test]
    fn mismatch() {
        assert!(!is_download_complete(1000, 900));
    }
    #[test]
    fn unknown_length_with_bytes() {
        assert!(is_download_complete(0, 1234));
    }
    #[test]
    fn unknown_length_no_bytes() {
        assert!(!is_download_complete(0, 0));
    }
}
