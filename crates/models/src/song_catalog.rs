use crate::SongGenre;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct SongDatabase {
    #[serde(rename = "generatedAt")]
    pub generated_at: String,
    pub songs: Vec<SongCatalogSong>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SongCatalog {
    pub songs: Vec<SongCatalogSong>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SongCatalogSong {
    pub title: String,
    pub genre: SongGenre,
    pub artist: String,
    /// Jacket image URL on SEGA's server, as provided by maishift. Must be
    /// linked as-is and never copied or re-hosted (maishift Developer Terms §8).
    #[serde(rename = "jacketUrl", default, skip_serializing_if = "Option::is_none")]
    pub jacket_url: Option<String>,
    #[serde(default, skip_serializing_if = "SongAliases::is_empty")]
    pub aliases: SongAliases,
    pub sheets: Vec<SongCatalogChart>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongAliases {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub en: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ko: Vec<String>,
}

impl SongAliases {
    pub fn is_empty(&self) -> bool {
        self.en.is_empty() && self.ko.is_empty()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SongCatalogChart {
    #[serde(rename = "type")]
    pub chart_type: String,
    pub difficulty: String,
    pub level: String,
    #[serde(rename = "version", skip_serializing_if = "Option::is_none")]
    pub version_name: Option<String>,
    #[serde(rename = "internalLevel", skip_serializing_if = "Option::is_none")]
    pub internal_level: Option<String>,
    pub region: SongChartRegion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongChartRegion {
    pub jp: bool,
    pub intl: bool,
}
