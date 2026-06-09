use crate::cache;
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, Clone)]
struct DownloadProgress {
    id: String,
    percent: u8,
}

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn get_media_path(app: AppHandle) -> Result<String, String> {
    cache::media_cache_dir(&app)
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn file_exists(path: String) -> bool {
    std::path::Path::new(&path).is_file()
}

#[tauri::command]
pub fn get_file_size(path: String) -> i64 {
    std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(-1)
}

#[tauri::command]
pub fn clear_media_cache(app: AppHandle) -> Result<(), String> {
    let dir = cache::media_cache_dir(&app).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

/// Best-effort wipe of the webview data dir (IndexedDB recovery). Less surgical
/// than Electron's session.clearStorageData — documented as a known gap.
#[tauri::command]
pub fn wipe_database(app: AppHandle) -> Result<(), String> {
    // Renderer-side deleteDatabase is the primary path; this is the fallback.
    if let Ok(dir) = app.path().app_local_data_dir() {
        // Only the known webview storage subtrees, never the whole dir.
        for sub in ["EBWebView", "WebKitCache", "databases", "IndexedDB"] {
            let target = dir.join(sub);
            if target.exists() {
                let _ = std::fs::remove_dir_all(&target);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn system_shutdown() {
    let _ = if cfg!(windows) {
        std::process::Command::new("shutdown").args(["/s", "/t", "5"]).spawn()
    } else {
        std::process::Command::new("sudo").args(["shutdown", "-h", "now"]).spawn()
    };
}

#[tauri::command]
pub fn system_reboot() {
    let _ = if cfg!(windows) {
        std::process::Command::new("shutdown").args(["/r", "/t", "5"]).spawn()
    } else {
        std::process::Command::new("sudo").arg("reboot").spawn()
    };
}

/// Load kiosk-settings.json: next-to-exe, then resource dir, then app-data.
#[tauri::command]
pub fn load_settings(app: AppHandle) -> Option<serde_json::Value> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("kiosk-settings.json"));
        }
    }
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("kiosk-settings.json"));
    }
    if let Ok(data) = app.path().app_data_dir() {
        candidates.push(data.join("kiosk-settings.json"));
    }
    for c in candidates {
        if let Ok(s) = std::fs::read_to_string(&c) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                return Some(v);
            }
        }
    }
    None
}

/// Download a media file into the cache, emitting `download-progress` events.
/// Reuses an existing non-empty file unless `force`. Mirrors main.ts download-media.
#[tauri::command]
pub async fn download_media(
    app: AppHandle,
    url: String,
    id: String,
    mime_type: String,
    force: Option<bool>,
) -> Result<String, String> {
    use futures_util::StreamExt;
    use std::io::Write;

    let dir = cache::media_cache_dir(&app).map_err(|e| e.to_string())?;
    let file_path = dir.join(format!("{}{}", id, cache::ext_from_mime(&mime_type)));

    if file_path.is_file() {
        let len = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
        if !force.unwrap_or(false) && len > 0 {
            return Ok(file_path.to_string_lossy().into_owned());
        }
        let _ = std::fs::remove_file(&file_path);
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let total = resp.content_length().unwrap_or(0);

    let mut file = std::fs::File::create(&file_path).map_err(|e| e.to_string())?;
    let mut downloaded: u64 = 0;
    let mut last_percent: u8 = 0;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| {
            let _ = std::fs::remove_file(&file_path);
            e.to_string()
        })?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if total > 0 {
            let percent = ((downloaded as f64 / total as f64) * 100.0).round() as u8;
            if percent != last_percent {
                last_percent = percent;
                let _ = app.emit(
                    "download-progress",
                    DownloadProgress { id: id.clone(), percent },
                );
            }
        }
    }
    drop(file);

    let actual = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
    if !cache::is_download_complete(total, actual) {
        let _ = std::fs::remove_file(&file_path);
        return Err(format!("Downloaded file invalid: expected {}, got {}", total, actual));
    }
    Ok(file_path.to_string_lossy().into_owned())
}
