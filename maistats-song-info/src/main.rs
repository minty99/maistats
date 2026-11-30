mod aliases;
mod catalog;
mod config;
mod maishift;

use std::path::Path;

use chrono::Utc;
use eyre::WrapErr;
use tracing_subscriber::EnvFilter;

use crate::aliases::AliasSource;
use crate::maishift::{MaishiftClient, Region};

const USER_AGENT: &str = concat!("maistats-song-info/", env!("CARGO_PKG_VERSION"));

/// Guards against publishing a truncated catalog if maishift ever returns a
/// partial list.
const MIN_INTL_SONGS: usize = 1000;

#[tokio::main]
async fn main() -> eyre::Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    tracing::info!("Song database generator starting...");

    let config = config::Config::from_env().wrap_err("Failed to load song database config")?;
    generate_song_database(&config).await?;
    tracing::info!("Song database generation complete");
    Ok(())
}

async fn generate_song_database(config: &config::Config) -> eyre::Result<()> {
    let maishift = MaishiftClient::new(config.maishift_api_key.clone(), USER_AGENT)?;

    tracing::info!("Fetching maishift INTL songs...");
    let intl = maishift.songs(Region::Intl).await?.songs;
    tracing::info!("Fetching maishift JP songs...");
    let jp = maishift.songs(Region::Jp).await?.songs;
    eyre::ensure!(
        intl.len() >= MIN_INTL_SONGS,
        "maishift returned only {} INTL songs; refusing to publish",
        intl.len()
    );

    tracing::info!("Fetching song aliases...");
    let http = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .wrap_err("build alias http client")?;
    let aliases = AliasSource::load(&http).await?;

    let catalog = catalog::build_catalog(&intl, &jp, &aliases)?;
    tracing::info!(
        "Built {} songs with {} charts",
        catalog.songs.len(),
        catalog
            .songs
            .iter()
            .map(|song| song.sheets.len())
            .sum::<usize>()
    );

    let output_dir = Path::new(&config.song_data_path);
    std::fs::create_dir_all(output_dir).wrap_err("create song_data output dir")?;
    let data_root = models::SongDatabase {
        generated_at: Utc::now().to_rfc3339(),
        songs: catalog.songs,
    };
    let json_bytes = serde_json::to_vec_pretty(&data_root).wrap_err("serialize data.json")?;
    std::fs::write(output_dir.join("data.json"), json_bytes).wrap_err("write data.json")?;
    Ok(())
}
