#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex};

use mdas_core::{EngineConfig, MdasEngine};
use tauri::{RunEvent, WebviewUrl, WebviewWindowBuilder};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,mdas_server=info,mdas_audio=info".into()),
        )
        .init();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let engine = rt.block_on(async {
        match MdasEngine::start(EngineConfig::default()).await {
            Ok(eng) => Ok(eng),
            Err(_) => {
                // Fallback to any free ephemeral port if 8765 is occupied
                MdasEngine::start(EngineConfig {
                    port: 0,
                    ..Default::default()
                })
                .await
            }
        }
    })?;

    let dashboard_url = engine.host_dashboard_url();
    let pairing_url = engine.pairing_url();
    tracing::info!("MDAS Host Dashboard: {dashboard_url}");
    tracing::info!("MDAS Phone Join URL: {pairing_url}");

    let engine_holder: Arc<Mutex<Option<MdasEngine>>> = Arc::new(Mutex::new(Some(engine)));
    let exit_holder = Arc::clone(&engine_holder);
    let webview_dir = std::env::temp_dir().join(format!("mdas-webview-{}", std::process::id()));
    let cleanup_dir = webview_dir.clone();

    let app = tauri::Builder::default()
        .setup(move |app| {
            let parsed_url: tauri::Url = dashboard_url.parse()?;
            tracing::info!("Creating Tauri window for {parsed_url}");
            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(parsed_url))
                .title("MDAS — Multi-Device Audio Streaming Host")
                .inner_size(1060.0, 740.0)
                .min_inner_size(840.0, 580.0)
                .center()
                .resizable(true)
                .visible(true)
                .data_directory(webview_dir.clone())
                .build()?;
            tracing::info!("Window built: visible={:?}, hwnd={:?}", win.is_visible(), win.hwnd());
            let _ = win.show();
            let _ = win.set_focus();
            Ok(())
        })
        .build(tauri::generate_context!())?;

    app.run(move |_app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(eng) = exit_holder
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                rt.block_on(eng.shutdown());
            }
            let _ = std::fs::remove_dir_all(&cleanup_dir);
        }
    });

    Ok(())
}
