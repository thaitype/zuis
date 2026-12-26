use std::sync::Arc;

use zuis_herdr::HerdrEngine;
use zuis_runner::Config;

#[tokio::main]
async fn main() {
    let config = match Config::from_env(&|name| std::env::var(name).ok()) {
        Ok(config) => config,
        Err(why) => {
            eprintln!("zuis-runner: {why}");
            std::process::exit(2);
        }
    };
    let herdr = match zuis_runner::herdr::config(&config) {
        Ok(herdr) => herdr,
        Err(why) => {
            eprintln!("zuis-runner: cannot prepare Herdr: {why}");
            std::process::exit(1);
        }
    };
    let engine = Arc::new(HerdrEngine::new(herdr));
    if let Err(why) = zuis_runner::run_until(config, engine, signalled()).await {
        eprintln!("zuis-runner: {why}");
        std::process::exit(1);
    }
}

/// SIGTERM, which `docker stop` sends, or SIGINT.
async fn signalled() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        // No handler can be set: this never ends, and the signal acts as it does.
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}
