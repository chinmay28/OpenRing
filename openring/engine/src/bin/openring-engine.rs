//! The phone's engine. Started by the Android shell, which reaches the ring
//! for it over the relay. The contract is in `openring_engine::launcher`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use openring_engine::data::DataDir;
use openring_engine::engine::Engine;
use openring_engine::gate::Gate;
use openring_engine::launcher::{self, Ready};
use openring_engine::link::RelayLink;
use openring_engine::relay::Relay;
use openring_engine::seal::Seal;
use openring_engine::{api, version};

/// How long a connect may take: the shell may have to wait for the ring to
/// advertise (it does so every few seconds) and bond.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Parser)]
#[command(version = version::VERSION, about = "Open Ring's engine, for the Android shell")]
struct Args {
    /// Directory for the database, the ring's settings and its key.
    #[arg(long)]
    data: PathBuf,
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// 0 picks a free port; the ready line says which.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// The device's timezone (IANA name), which Android does not expose to us.
    #[arg(long)]
    tz: Option<String>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    if let Some(tz) = &args.tz {
        launcher::set_timezone(tz);
    }
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let gate = match launcher::take_secret()
        .ok_or(format!("{} is not set", launcher::SECRET_ENV))
        .and_then(Gate::new)
    {
        Ok(g) => g,
        Err(e) => {
            eprintln!("openring-engine: {e}");
            return ExitCode::from(2);
        }
    };
    let seal = match launcher::take_seal() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("openring-engine: {}: {e}", launcher::SEAL_ENV);
            return ExitCode::from(2);
        }
    };
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    match runtime.block_on(run(args, gate, seal)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("openring-engine: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args, gate: Gate, seal: Option<Seal>) -> Result<(), String> {
    let mut data = DataDir::open(&args.data)
        .map_err(|e| format!("data directory {}: {e}", args.data.display()))?;
    if let Some(seal) = seal {
        data = data
            .with_seal(seal)
            .map_err(|e| format!("sealing the ring's key: {e}"))?;
    }
    let relay = Relay::default();
    let link = Arc::new(RelayLink::new(relay.clone(), CONNECT_TIMEOUT));
    let engine = Engine::new(data, link, Some(relay));
    engine.spawn_background();

    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port))
        .await
        .map_err(|e| format!("listening on {}:{}: {e}", args.host, args.port))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();

    launcher::exit_on_stdin_eof();
    let ready = Ready {
        port,
        api: version::API_LEVEL,
        version: version::VERSION.into(),
    };
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", ready.line())
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())?;
    drop(out);

    api::serve(listener, engine, gate)
        .await
        .map_err(|e| e.to_string())
}
