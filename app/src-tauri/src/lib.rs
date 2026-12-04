//! Tauri shell for Red Wings: Enterprise v2. All logic lives in `rw-app`.

use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

#[tauri::command]
async fn call(app: tauri::AppHandle, cmd: String, args: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<rw_app::Shared>();
        rw_app::dispatch(&st, &cmd, args.unwrap_or(serde_json::Value::Null))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Fleet, settings and price cache live in %APPDATA%\RedWingsEnterprise.
            let base = app.path().data_dir().unwrap_or_else(|_| PathBuf::from("."));
            let dir = base.join("RedWingsEnterprise");
            app.manage(Mutex::new(rw_app::init_state(dir)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call])
        .run(tauri::generate_context!())
        .expect("error while running Red Wings");
}
