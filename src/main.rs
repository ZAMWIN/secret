//! Binary entry point: environment setup, logging, and app dispatch.

use std::process::ExitCode;

mod app;
mod error;
mod tg;
mod ui;

#[tokio::main]
async fn main() -> ExitCode {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tg_rs=debug".into()),
        )
        .init();

    // Credentials come from the environment only. Never hardcode or log them.
    if let Err(err) = load_config() {
        tracing::error!(error = %err, "configuration error");
        return ExitCode::FAILURE;
    }

    tracing::info!("tg-rs starting");
    match app::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "fatal");
            ExitCode::FAILURE
        }
    }
}

/// Read and validate credentials without printing any of their values.
fn load_config() -> anyhow::Result<()> {
    let api_id = std::env::var("TG_API_ID")
        .map_err(|_| anyhow::anyhow!("TG_API_ID is missing; copy .env.example to .env"))?;
    let api_hash = std::env::var("TG_API_HASH")
        .map_err(|_| anyhow::anyhow!("TG_API_HASH is missing; copy .env.example to .env"))?;

    api_id
        .parse::<i32>()
        .map_err(|_| anyhow::anyhow!("TG_API_ID must be an integer"))?;
    if api_hash.is_empty() {
        anyhow::bail!("TG_API_HASH is empty");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn binary_compiles() {
        // Compiling the binary crate is the assertion for now.
    }
}
