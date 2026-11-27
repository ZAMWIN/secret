//! Binary entry point: environment setup, logging, and app dispatch.

use std::io::{self, BufRead as _, Write as _};
use std::process::ExitCode;

mod app;
mod proxy_bridge;
mod tg;
mod ui;
mod utils;

fn main() -> ExitCode {
    let start = std::time::Instant::now();
    if std::env::args_os().any(|arg| arg == "--mem-report") {
        return match app::report::run(start) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("memory report: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    run_client()
}

#[tokio::main]
async fn run_client() -> ExitCode {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tg_rs=debug".into()),
        )
        .init();

    if let Err(err) = start_proxy_bridge().await {
        tracing::warn!(error = %err, "proxy bridge not started; using direct connection");
    }

    if std::env::args().any(|arg| arg == "--login") {
        return match run_login().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                tracing::error!(error = %err, "login failed");
                ExitCode::FAILURE
            }
        };
    }

    // Credentials come from the environment only. Never hardcode or log them.
    let (api_id, api_hash) = match load_config() {
        Ok(config) => config,
        Err(err) => {
            tracing::error!(error = %err, "configuration error");
            return ExitCode::FAILURE;
        }
    };

    tracing::info!("tg-rs starting");
    match app::run(api_id, &api_hash).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "fatal");
            ExitCode::FAILURE
        }
    }
}

/// Start the SOCKS5-to-MTProto bridge in the background when a secret is set.
async fn start_proxy_bridge() -> anyhow::Result<()> {
    match proxy_bridge::from_env()? {
        Some(config) => {
            proxy_bridge::spawn(config).await?;
            tracing::info!("proxy bridge ready (SOCKS5 -> MTProto)");
        }
        None => tracing::info!("TG_MT_PROXY_SECRET is unset; proxy bridge disabled"),
    }
    Ok(())
}

/// Handle `--login`: credentials from env, phone from `--phone` or stdin.
async fn run_login() -> anyhow::Result<()> {
    let (api_id, api_hash) = load_config()?;

    let args: Vec<String> = std::env::args().collect();
    let phone = match args.iter().position(|arg| arg == "--phone") {
        Some(index) => args
            .get(index + 1)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("--phone requires a phone number"))?
            .to_owned(),
        None => {
            print!("Phone number (international format): ");
            io::stdout().flush()?;
            let mut line = String::new();
            io::stdin().lock().read_line(&mut line)?;
            line.trim().to_owned()
        }
    };
    if phone.is_empty() {
        anyhow::bail!("phone number is empty");
    }

    let session_path = tg::auth::login_interactive(api_id, &api_hash, &phone).await?;
    println!("session: {}", session_path.display());
    Ok(())
}

/// Read and validate credentials without printing any of their values.
fn load_config() -> anyhow::Result<(i32, String)> {
    let api_id = std::env::var("TG_API_ID")
        .map_err(|_| anyhow::anyhow!("TG_API_ID is missing; copy .env.example to .env"))?
        .parse::<i32>()
        .map_err(|_| anyhow::anyhow!("TG_API_ID must be an integer"))?;
    let api_hash = std::env::var("TG_API_HASH")
        .map_err(|_| anyhow::anyhow!("TG_API_HASH is missing; copy .env.example to .env"))?;
    if api_hash.is_empty() {
        anyhow::bail!("TG_API_HASH is empty");
    }
    Ok((api_id, api_hash))
}

#[cfg(test)]
mod tests {
    #[test]
    fn binary_compiles() {
        // Compiling the binary crate is the assertion for now.
    }
}
