use std::path::{Path, PathBuf};
use tauri::Manager;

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

/// Per-install isolated cache dir under the OS app-data dir, hashed by exe dir
/// (mirrors the Electron userData hashing in main.ts).
pub fn media_cache_dir(app: &tauri::AppHandle) -> std::io::Result<PathBuf> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| base.clone());
    let hash = format!("{:x}", md5::compute(exe_dir.to_string_lossy().as_bytes()));
    let dir = base
        .join(format!("umka-player-{}", &hash[..8]))
        .join("media-cache");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Filename extension for a downloaded media file, keyed by mime type
/// (inverse of `mime_from_path`).
pub fn ext_from_mime(mime: &str) -> &'static str {
    match mime {
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        "video/ogg" => ".ogv",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "audio/mpeg" => ".mp3",
        "audio/ogg" => ".ogg",
        "audio/wav" => ".wav",
        _ => "",
    }
}

/// Mime type by file extension; mirrors getMimeTypeFromFilePath in media-range.ts.
pub fn mime_from_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Reject paths that escape the cache dir (matches the Electron protocol guard).
pub fn is_inside(dir: &Path, candidate: &Path) -> bool {
    match candidate.strip_prefix(dir) {
        Ok(rel) => !rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        Err(_) => false,
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;
    #[test]
    fn rejects_traversal() {
        let dir = PathBuf::from("/cache");
        assert!(is_inside(&dir, &PathBuf::from("/cache/a.mp4")));
        assert!(!is_inside(&dir, &PathBuf::from("/cache/../etc/passwd")));
        assert!(!is_inside(&dir, &PathBuf::from("/other/a.mp4")));
    }
    #[test]
    fn mime_roundtrip() {
        assert_eq!(mime_from_path(&PathBuf::from("x.MP4")), "video/mp4");
        assert_eq!(ext_from_mime("video/mp4"), ".mp4");
        assert_eq!(mime_from_path(&PathBuf::from("x.unknown")), "application/octet-stream");
    }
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
