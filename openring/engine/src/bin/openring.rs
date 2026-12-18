//! `openring serve`: the engine on a desktop, reaching the ring over the
//! host's own Bluetooth (btleplug). For trying the engine against a real ring
//! without the Android shell; later, the server a phone can connect to.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use openring_engine::data::{parse_key, DataDir, RingConfig};
use openring_engine::engine::Engine;
use openring_engine::gate::Gate;
use openring_engine::link::ble::BleLink;
use openring_engine::{api, version};

#[derive(Parser)]
#[command(version = version::VERSION, about = "Open Ring on a desktop")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the engine's API, reaching the ring over this machine's Bluetooth.
    Serve {
        /// Directory for the database, the ring's settings and its key.
        #[arg(long, default_value = "openring-data")]
        data: PathBuf,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8788)]
        port: u16,
        /// Remember this ring address (otherwise scan by --name).
        #[arg(long)]
        address: Option<String>,
        /// Scan name filter.
        #[arg(long)]
        name: Option<String>,
        /// Import the ring's auth key from this file (hex, as `oura pair` writes it).
        #[arg(long)]
        key_file: Option<PathBuf>,
        #[arg(long, default_value_t = 15)]
        scan_timeout: u64,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,btleplug=off".into()),
        )
        .init();
    let Command::Serve {
        data,
        host,
        port,
        address,
        name,
        key_file,
        scan_timeout,
    } = Cli::parse().command;
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let result = runtime.block_on(async move {
        let data =
            DataDir::open(&data).map_err(|e| format!("data directory {}: {e}", data.display()))?;
        if address.is_some() || name.is_some() {
            let ring = RingConfig { address, name };
            ring.validate()?;
            data.save_ring(&ring).map_err(|e| e.to_string())?;
        }
        if let Some(path) = key_file {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            data.save_key(&parse_key(&text)?)
                .map_err(|e| e.to_string())?;
        }
        let secret = match std::env::var("OPENRING_SECRET") {
            Ok(s) => s,
            Err(_) => {
                let mut bytes = [0u8; 24];
                getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
                hex::encode(bytes)
            }
        };
        let gate = Gate::new(secret.clone())?;
        let link = Arc::new(BleLink {
            scan_timeout: Duration::from_secs(scan_timeout),
        });
        let engine = Engine::new(data, link, None);
        engine.spawn_homeapi_loop();
        let listener = tokio::net::TcpListener::bind((host.as_str(), port))
            .await
            .map_err(|e| format!("listening on {host}:{port}: {e}"))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        eprintln!(
            "openring {}: open http://{addr}/_login?token={secret} in a browser \
             (or send \"Authorization: Bearer {secret}\")",
            version::VERSION,
        );
        api::serve(listener, engine, gate)
            .await
            .map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("openring: {e}");
            ExitCode::FAILURE
        }
    }
}
