use std::sync::Arc;

use zuis_herdr::{HerdrConfig, HerdrEngine};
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
    let herdr = HerdrConfig::session(
        &config.herdr_session,
        &config.config_home,
        config.state_dir.join("herdr.log"),
    );
    let engine = Arc::new(HerdrEngine::new(herdr));
    if let Err(why) = zuis_runner::run(config, engine).await {
        eprintln!("zuis-runner: {why}");
        std::process::exit(1);
    }
}
