//! Song aliases: GCM-bot alias files keyed by title, plus identity-keyed
//! overrides for titles that are blank or shared by several songs.

use eyre::WrapErr;
use models::{SongAliases, SongGenre};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

use crate::catalog::SongIdentity;

// The GCM-bot author granted permission to reuse these maimai alias files here.
const GENERATED_EN_ALIAS_TSV: &str = include_str!("data/en_generated_aliases.tsv");
const GENERATED_KO_ALIAS_TSV: &str = include_str!("data/ko_generated_aliases.tsv");
const EN_ALIAS_URL: &str =
    "https://raw.githubusercontent.com/lomotos10/GCM-bot/main/data/aliases/en/maimai.tsv";
const KO_ALIAS_URL: &str =
    "https://raw.githubusercontent.com/lomotos10/GCM-bot/main/data/aliases/ko/maimai.tsv";
const ALIAS_OVERRIDES_JSON: &str = include_str!("data/alias_overrides.json");

#[derive(Debug, Default)]
pub(crate) struct AliasSource {
    by_title: HashMap<String, SongAliases>,
    overrides: HashMap<SongIdentity, SongAliases>,
    overridden_titles: HashSet<String>,
}

impl AliasSource {
    /// Loads GCM-bot aliases (continuing without them if the fetch fails) and
    /// the bundled identity overrides.
    pub(crate) async fn load(client: &reqwest::Client) -> eyre::Result<Self> {
        let by_title = fetch_song_aliases(client).await.unwrap_or_else(|err| {
            tracing::warn!("failed to fetch song aliases; continuing without them: {err:#}");
            HashMap::new()
        });
        Self::from_parts(by_title, ALIAS_OVERRIDES_JSON)
    }

    fn from_parts(
        by_title: HashMap<String, SongAliases>,
        overrides_json: &str,
    ) -> eyre::Result<Self> {
        #[derive(Deserialize)]
        struct OverrideRow {
            title: String,
            genre: SongGenre,
            artist: String,
            aliases: SongAliases,
        }

        let rows = serde_json::from_str::<Vec<OverrideRow>>(overrides_json)
            .wrap_err("parse alias_overrides.json")?;
        let mut overrides = HashMap::new();
        let mut overridden_titles = HashSet::new();
        for row in rows {
            let title = row.title.trim().to_string();
            overridden_titles.insert(title.clone());
            overrides.insert(
                SongIdentity {
                    title,
                    genre: row.genre,
                    artist: row.artist.trim().to_string(),
                },
                row.aliases,
            );
        }
        Ok(Self {
            by_title,
            overrides,
            overridden_titles,
        })
    }

    /// Title-keyed aliases cannot tell same-title songs apart, so titles with
    /// an override only ever get the override.
    pub(crate) fn aliases_for(&self, identity: &SongIdentity) -> SongAliases {
        if let Some(aliases) = self.overrides.get(identity) {
            return aliases.clone();
        }
        if self.overridden_titles.contains(&identity.title) {
            return SongAliases::default();
        }
        self.by_title
            .get(&identity.title)
            .cloned()
            .unwrap_or_default()
    }
}

pub(crate) async fn fetch_song_aliases(
    client: &reqwest::Client,
) -> eyre::Result<HashMap<String, SongAliases>> {
    let generated_ko =
        parse_alias_tsv(GENERATED_KO_ALIAS_TSV).wrap_err("parse bundled ko aliases")?;
    let generated_en =
        parse_alias_tsv(GENERATED_EN_ALIAS_TSV).wrap_err("parse bundled en aliases")?;
    let en = fetch_aliases(client, "en", EN_ALIAS_URL).await?;
    let en = merge_language_alias_maps(en, generated_en);
    let ko = fetch_aliases(client, "ko", KO_ALIAS_URL).await?;
    let ko = merge_language_alias_maps(ko, generated_ko);

    Ok(merge_alias_maps(en, ko))
}

async fn fetch_aliases(
    client: &reqwest::Client,
    language: &str,
    url: &str,
) -> eyre::Result<HashMap<String, Vec<String>>> {
    let body = fetch_alias_file(client, url)
        .await
        .wrap_err_with(|| format!("fetch {language} aliases"))?;
    parse_alias_tsv(&body).wrap_err_with(|| format!("parse fetched {language} alias file"))
}

async fn fetch_alias_file(client: &reqwest::Client, url: &str) -> eyre::Result<String> {
    client
        .get(url)
        .send()
        .await
        .wrap_err("request alias file")?
        .error_for_status()
        .wrap_err("alias file status")?
        .text()
        .await
        .wrap_err("read alias file body")
}

fn parse_alias_tsv(input: &str) -> eyre::Result<HashMap<String, Vec<String>>> {
    let mut aliases_by_title = HashMap::<String, Vec<String>>::new();

    for raw_line in input.lines() {
        if raw_line.trim().is_empty() {
            continue;
        }

        let columns = raw_line.split('\t').map(str::trim).collect::<Vec<_>>();

        let Some(title) = columns.first() else {
            continue;
        };

        let mut aliases = aliases_by_title.remove(*title).unwrap_or_default();
        for alias in columns.iter().skip(1).filter(|value| !value.is_empty()) {
            if *alias == *title || aliases.iter().any(|existing| existing == alias) {
                continue;
            }
            aliases.push((*alias).to_string());
        }
        aliases_by_title.insert((*title).to_string(), aliases);
    }

    Ok(aliases_by_title)
}

fn merge_alias_maps(
    en: HashMap<String, Vec<String>>,
    ko: HashMap<String, Vec<String>>,
) -> HashMap<String, SongAliases> {
    let mut merged = HashMap::<String, SongAliases>::new();

    for (title, aliases) in en {
        merged.entry(title).or_default().en = aliases;
    }

    for (title, aliases) in ko {
        merged.entry(title).or_default().ko = aliases;
    }

    merged
}

fn merge_language_alias_maps(
    primary: HashMap<String, Vec<String>>,
    secondary: HashMap<String, Vec<String>>,
) -> HashMap<String, Vec<String>> {
    let mut merged = primary;

    for (title, aliases) in secondary {
        let existing = merged.entry(title).or_default();
        for alias in aliases {
            if existing.iter().any(|current| current == &alias) {
                continue;
            }
            existing.push(alias);
        }
    }

    merged
}

#[cfg(test)]
mod tests {
    use super::{AliasSource, merge_language_alias_maps, parse_alias_tsv};
    use crate::catalog::SongIdentity;
    use models::{SongAliases, SongGenre};
    use std::collections::HashMap;

    #[test]
    fn overrides_win_and_block_title_aliases_for_shared_titles() {
        let by_title = HashMap::from([(
            "Link".to_string(),
            SongAliases {
                en: vec!["generic".to_string()],
                ko: Vec::new(),
            },
        )]);
        let overrides = r#"[{"title":"Link","genre":"maimai","artist":"A","aliases":{"en":["Link (maimai)"]}}]"#;
        let source = AliasSource::from_parts(by_title, overrides).expect("alias source");

        let identity = |artist: &str| SongIdentity {
            title: "Link".to_string(),
            genre: SongGenre::Maimai,
            artist: artist.to_string(),
        };
        assert_eq!(source.aliases_for(&identity("A")).en, vec!["Link (maimai)"]);
        assert!(source.aliases_for(&identity("B")).is_empty());
    }

    #[test]
    fn bundled_alias_overrides_parse() {
        let source = AliasSource::from_parts(HashMap::new(), super::ALIAS_OVERRIDES_JSON)
            .expect("bundled overrides");
        assert!(source.overridden_titles.contains("Link"));
    }

    #[test]
    fn parse_alias_tsv_collects_alias_columns() {
        let parsed = parse_alias_tsv("Song A\tAlias 1\tAlias 2\nSong B\n").expect("parse aliases");

        assert_eq!(
            parsed.get("Song A").cloned(),
            Some(vec!["Alias 1".to_string(), "Alias 2".to_string()])
        );
        assert_eq!(parsed.get("Song B").cloned(), Some(Vec::new()));
    }

    #[test]
    fn parse_alias_tsv_deduplicates_repeated_aliases() {
        let parsed = parse_alias_tsv("Song A\tSong A\tAlias 1\nSong A\tAlias 1\tAlias 2\n")
            .expect("parse aliases");

        assert_eq!(
            parsed.get("Song A").cloned(),
            Some(vec!["Alias 1".to_string(), "Alias 2".to_string()])
        );
    }

    #[test]
    fn parse_alias_tsv_allows_empty_title() {
        let parsed =
            parse_alias_tsv("\tAlias 1\tAlias 2\n").expect("parse aliases with empty title");

        assert_eq!(
            parsed.get("").cloned(),
            Some(vec!["Alias 1".to_string(), "Alias 2".to_string()])
        );
    }

    #[test]
    fn merge_language_alias_maps_appends_new_aliases_without_duplicates() {
        let primary = HashMap::from([
            (
                "Song A".to_string(),
                vec!["Alias 1".to_string(), "Alias 2".to_string()],
            ),
            ("Song B".to_string(), vec!["Alias 3".to_string()]),
        ]);
        let secondary = HashMap::from([
            (
                "Song A".to_string(),
                vec!["Alias 2".to_string(), "Alias 4".to_string()],
            ),
            ("Song C".to_string(), vec!["Alias 5".to_string()]),
        ]);

        let merged = merge_language_alias_maps(primary, secondary);

        assert_eq!(
            merged.get("Song A").cloned(),
            Some(vec![
                "Alias 1".to_string(),
                "Alias 2".to_string(),
                "Alias 4".to_string()
            ])
        );
        assert_eq!(
            merged.get("Song B").cloned(),
            Some(vec!["Alias 3".to_string()])
        );
        assert_eq!(
            merged.get("Song C").cloned(),
            Some(vec!["Alias 5".to_string()])
        );
    }
}
