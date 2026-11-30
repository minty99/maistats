#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) song_data_path: String,
    pub(crate) maishift_api_key: String,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("song_data_path", &self.song_data_path)
            .field("maishift_api_key", &"<redacted>")
            .finish()
    }
}

impl Config {
    pub(crate) fn from_env() -> eyre::Result<Self> {
        let song_data_path =
            std::env::var("SONG_DATA_PATH").unwrap_or_else(|_| "data/song_data".to_string());
        let maishift_api_key = std::env::var("MAISHIFT_API_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| eyre::eyre!("missing env var: MAISHIFT_API_KEY"))?;

        Ok(Self {
            song_data_path,
            maishift_api_key,
        })
    }
}
