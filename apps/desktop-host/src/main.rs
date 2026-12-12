use anyhow::Result;
use mdas_audio::AudioProfile;
use mdas_core::{EngineConfig, MdasEngine};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,mdas_server=info,mdas_audio=info".into()),
        )
        .init();

    let mut cfg = EngineConfig::default();
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                if let Some(val) = args.next() {
                    cfg.port = val.parse()?;
                }
            }
            "--pin" => {
                cfg.pin = args.next();
            }
            "--synthetic" => {
                cfg.synthetic_audio = true;
            }
            "--low-latency" => {
                cfg.profile = AudioProfile::LowLatency;
            }
            "--device" => {
                cfg.device_filter = args.next();
            }
            "--help" | "-h" => {
                println!(
                    "MDAS Desktop Audio Host\n\
                     Usage: desktop-host [--port 8765] [--pin 4821] [--synthetic] [--low-latency] [--device <substr>]"
                );
                return Ok(());
            }
            other => {
                anyhow::bail!("Unknown argument: {other}");
            }
        }
    }

    let engine = MdasEngine::start(cfg).await?;
    let qr = engine.terminal_qr()?;

    println!("\n============================================================");
    println!(" MDAS Audio Broadcast Active");
    println!("------------------------------------------------------------");
    println!(" Host Dashboard : {}", engine.host_dashboard_url());
    println!(" Phone Join URL : {}", engine.pairing_url());
    if engine.interfaces.is_empty() {
        println!(" WARNING: No physical LAN IPv4 adapter found (using loopback).");
    } else {
        println!(" Detected NICs  :");
        for iface in &engine.interfaces {
            println!("   - {} ({})", iface.name, iface.ipv4);
        }
    }
    println!("------------------------------------------------------------");
    println!("{qr}");
    println!("============================================================");
    println!("Press Ctrl+C to stop broadcasting.\n");

    tokio::signal::ctrl_c().await?;
    println!("Shutting down MDAS host...");
    engine.shutdown().await;
    Ok(())
}
