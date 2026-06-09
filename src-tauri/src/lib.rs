mod cache;
mod commands;
mod media;
mod mqtt;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(mqtt::MqttState::default())
        .register_asynchronous_uri_scheme_protocol("media-cache", |ctx, request, responder| {
            media::handle_media_cache(ctx, request, responder);
        })
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
                // Dev: drop the kiosk lockdown flags so `pnpm tauri dev` stays
                // windowed and movable. Production keeps the tauri.conf.json flags.
                use tauri::Manager;
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_fullscreen(false);
                    let _ = w.set_always_on_top(false);
                    let _ = w.set_decorations(true);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_version,
            commands::get_media_path,
            commands::file_exists,
            commands::get_file_size,
            commands::clear_media_cache,
            commands::wipe_database,
            commands::quit_app,
            commands::system_shutdown,
            commands::system_reboot,
            commands::load_settings,
            commands::download_media,
            mqtt::mqtt_connect,
            mqtt::mqtt_publish,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
