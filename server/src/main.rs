use anyhow::{bail, Context, Result};
use std::{io::IsTerminal, net::SocketAddr, time::Duration};
use tower_sessions::ExpiredDeletion;
use tower_sessions_sqlx_store::PostgresStore;
use tracing_subscriber::EnvFilter;
use workbench_server::{
    account::{hash_password, random_password},
    config::Config,
    store::Store,
    web::{self, App},
};

const HELP: &str = "\
workbench-server                     starts the server
workbench-server new-password EMAIL  gives a person a new random password, and shows it

The settings are environment variables. server/README.md lists them.";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve().await,
        ["new-password", email] => new_password(email).await,
        ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => bail!("unknown command\n\n{HELP}"),
    }
}

async fn new_password(email: &str) -> Result<()> {
    let store = Store::open(&Config::from_env()?.database_url).await?;
    let password = random_password()?;
    store
        .set_password(email, &hash_password(password.clone()).await?)
        .await?;
    println!("The new password for {email} is:\n\n{password}\n\nIt is shown only here. They are signed out everywhere.");
    Ok(())
}

async fn serve() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        // Docker keeps the log as plain text.
        .with_ansi(std::io::stdout().is_terminal())
        .init();
    let config = Config::from_env()?;
    let store = Store::open(&config.database_url).await?;
    let sessions = PostgresStore::new(store.pool.clone());
    sessions
        .migrate()
        .await
        .context("could not prepare the sign-ins")?;
    tokio::spawn(clear_old_sign_ins(sessions.clone()));

    let setup_code = if store.is_new().await? {
        let code = random_password()?;
        tracing::info!(
            "This server is new. Open {}/first-setup and enter this setup code: {code}",
            config.address.trim_end_matches('/')
        );
        Some(code.into())
    } else {
        None
    };
    let app = web::router(
        &config,
        App {
            store,
            setup_code,
            address: config.address.as_str().into(),
        },
        sessions,
    );
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("could not listen on {}", config.listen))?;
    let address: SocketAddr = listener.local_addr()?;
    tracing::info!("Listening on {address}. People open {}", config.address);
    axum::serve(listener, app)
        .with_graceful_shutdown(asked_to_stop())
        .await?;
    Ok(())
}

/// Deletes the sign-ins that have run out, every hour.
async fn clear_old_sign_ins(sessions: PostgresStore) {
    loop {
        if let Err(error) = sessions.delete_expired().await {
            tracing::warn!("could not clear old sign-ins: {error}");
        }
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
}

/// Waits for Ctrl+C, or for Docker to ask the server to stop.
async fn asked_to_stop() {
    let interrupted = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        let Ok(mut terminated) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            return interrupted.await;
        };
        tokio::select! {
            () = interrupted => {}
            _ = terminated.recv() => {}
        }
    }
    #[cfg(not(unix))]
    interrupted.await;
}
