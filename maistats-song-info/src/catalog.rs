//! Builds the shared song catalog from maishift's INTL and JP song lists.
//!
//! Song identity (title, genre, artist) must match what the record collector
//! scrapes from maimai DX NET. maishift's JP list carries the full official
//! artist strings, while its INTL list shortens some (for example
//! `幽閉サテライト` instead of `幽閉サテライト(Produce:…)`) and reports brand new
//! songs with genre `UNKNOWN`. So identity comes from the JP entry when one
//! matches, and chart data comes from INTL whenever INTL has the chart.

use std::collections::{BTreeMap, HashMap, HashSet};

use models::{
    ChartType, DifficultyCategory, MaimaiVersion, SongAliases, SongCatalog, SongCatalogChart,
    SongCatalogSong, SongChartRegion, SongGenre,
};

use crate::aliases::AliasSource;
use crate::maishift::{ApiChart, ApiSong};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SongIdentity {
    pub(crate) title: String,
    pub(crate) genre: SongGenre,
    pub(crate) artist: String,
}

/// One chart type of one song, joined across regions.
#[derive(Debug)]
struct JoinedEntry<'a> {
    identity: SongIdentity,
    chart_type: ChartType,
    intl: Option<&'a ApiSong>,
    jp: Option<&'a ApiSong>,
}

pub(crate) fn build_catalog(
    intl_songs: &[ApiSong],
    jp_songs: &[ApiSong],
    aliases: &AliasSource,
) -> eyre::Result<SongCatalog> {
    let entries = join_regions(intl_songs, jp_songs);

    let mut songs: BTreeMap<SongIdentity, SongCatalogSong> = BTreeMap::new();
    let mut seen_sheets = HashSet::new();
    let mut intl_jackets: HashMap<SongIdentity, String> = HashMap::new();
    let mut ordered = entries;
    // Within a song, list DX sheets before STD sheets.
    ordered.sort_by_key(|entry| std::cmp::Reverse(entry.chart_type.as_u8()));

    for entry in &ordered {
        let song = songs
            .entry(entry.identity.clone())
            .or_insert_with(|| SongCatalogSong {
                title: entry.identity.title.clone(),
                genre: entry.identity.genre.clone(),
                artist: entry.identity.artist.clone(),
                jacket_url: None,
                aliases: SongAliases::default(),
                sheets: Vec::new(),
            });
        // Prefer JP jackets (maimaidx.jp) across all chart types of the song,
        // and fall back to INTL only for songs JP does not have.
        if song.jacket_url.is_none() {
            song.jacket_url = entry.jp.and_then(|api| api.jacket_url.clone());
        }
        if let Some(url) = entry.intl.and_then(|api| api.jacket_url.clone()) {
            intl_jackets.entry(entry.identity.clone()).or_insert(url);
        }
        for api in [entry.intl, entry.jp].into_iter().flatten() {
            add_translations(&mut song.aliases, &song.title, api);
        }

        for sheet in build_sheets(entry) {
            let key = (
                entry.identity.clone(),
                entry.chart_type,
                sheet.difficulty.clone(),
            );
            eyre::ensure!(
                seen_sheets.insert(key),
                "duplicate chart: {:?} {} {}",
                entry.identity,
                entry.chart_type.as_str(),
                sheet.difficulty
            );
            song.sheets.push(sheet);
        }
    }

    for (identity, song) in &mut songs {
        if song.jacket_url.is_none() {
            song.jacket_url = intl_jackets.remove(identity);
        }
        let mut merged = aliases.aliases_for(identity);
        merge_aliases(&mut merged, std::mem::take(&mut song.aliases), &song.title);
        song.aliases = merged;
    }

    Ok(SongCatalog {
        songs: songs.into_values().collect(),
    })
}

fn join_regions<'a>(intl_songs: &'a [ApiSong], jp_songs: &'a [ApiSong]) -> Vec<JoinedEntry<'a>> {
    let mut jp_by_key: HashMap<(String, ChartType), Vec<usize>> = HashMap::new();
    for (index, song) in jp_songs.iter().enumerate() {
        if let Some(chart_type) = parse_chart_type(song) {
            jp_by_key
                .entry((normalize(&song.title), chart_type))
                .or_default()
                .push(index);
        }
    }

    let mut used_jp = HashSet::new();
    let mut entries = Vec::new();

    for intl in intl_songs {
        let Some(chart_type) = parse_chart_type(intl) else {
            tracing::warn!("skipping INTL song with unknown chart type: {}", intl.title);
            continue;
        };
        let candidates = jp_by_key
            .get(&(normalize(&intl.title), chart_type))
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|index| !used_jp.contains(index))
            .collect::<Vec<_>>();
        let matched = pick_jp_match(intl, &candidates, jp_songs);

        let identity = match matched {
            Some(index) => {
                used_jp.insert(index);
                identity_of(&jp_songs[index])
            }
            None => identity_of(intl),
        };
        let Some(identity) = identity else {
            tracing::warn!(
                "skipping INTL song without a known genre: {} / {}",
                intl.title,
                intl.artist.as_deref().unwrap_or_default()
            );
            continue;
        };
        entries.push(JoinedEntry {
            identity,
            chart_type,
            intl: Some(intl),
            jp: matched.map(|index| &jp_songs[index]),
        });
    }

    for (index, jp) in jp_songs.iter().enumerate() {
        if used_jp.contains(&index) {
            continue;
        }
        let (Some(chart_type), Some(identity)) = (parse_chart_type(jp), identity_of(jp)) else {
            tracing::warn!("skipping JP song with unknown type or genre: {}", jp.title);
            continue;
        };
        entries.push(JoinedEntry {
            identity,
            chart_type,
            intl: None,
            jp: Some(jp),
        });
    }

    entries
}

/// Picks the JP entry for an INTL entry with the same title and chart type.
/// Same-title songs (such as the two `Link`s) are told apart by genre and
/// artist; INTL artists may be a shortened prefix of the JP artist.
fn pick_jp_match(intl: &ApiSong, candidates: &[usize], jp_songs: &[ApiSong]) -> Option<usize> {
    if let [only] = candidates {
        return Some(*only);
    }
    let intl_genre = map_genre(&intl.genre);
    let intl_artist = normalize(intl.artist.as_deref().unwrap_or_default());
    let genre_ok = |jp: &ApiSong| intl_genre.is_none() || map_genre(&jp.genre) == intl_genre;

    let exact = candidates
        .iter()
        .copied()
        .filter(|&index| {
            let jp = &jp_songs[index];
            genre_ok(jp) && normalize(jp.artist.as_deref().unwrap_or_default()) == intl_artist
        })
        .collect::<Vec<_>>();
    if let [only] = exact.as_slice() {
        return Some(*only);
    }

    let prefixed = candidates
        .iter()
        .copied()
        .filter(|&index| {
            let jp = &jp_songs[index];
            genre_ok(jp)
                && !intl_artist.is_empty()
                && normalize(jp.artist.as_deref().unwrap_or_default()).starts_with(&intl_artist)
        })
        .collect::<Vec<_>>();
    match prefixed.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

fn build_sheets(entry: &JoinedEntry<'_>) -> Vec<SongCatalogChart> {
    let intl_charts = charts_by_difficulty(entry.intl);
    let jp_charts = charts_by_difficulty(entry.jp);

    let mut difficulties = intl_charts
        .keys()
        .chain(jp_charts.keys())
        .copied()
        .collect::<Vec<_>>();
    difficulties.sort();
    difficulties.dedup();

    difficulties
        .into_iter()
        .filter_map(|difficulty| {
            let in_jp = jp_charts.contains_key(&difficulty);
            // INTL values win: the INTL game may still run an older version
            // with different chart constants than JP.
            let (song, chart, in_intl) = match intl_charts.get(&difficulty) {
                Some(chart) => (entry.intl?, *chart, true),
                None => (entry.jp?, *jp_charts.get(&difficulty)?, false),
            };
            Some(SongCatalogChart {
                chart_type: entry.chart_type.as_lowercase().to_string(),
                difficulty: difficulty.as_lowercase().to_string(),
                level: chart.level.trim().to_string(),
                version_name: version_name(song.version),
                internal_level: Some(format_internal_level(chart.internal_level)),
                region: SongChartRegion {
                    jp: in_jp,
                    intl: in_intl,
                },
            })
        })
        .collect()
}

fn charts_by_difficulty(song: Option<&ApiSong>) -> BTreeMap<DifficultyCategory, &ApiChart> {
    song.map(|song| {
        song.charts
            .iter()
            .filter_map(|chart| {
                let difficulty = chart.difficulty.parse::<DifficultyCategory>().ok();
                if difficulty.is_none() {
                    tracing::warn!(
                        "skipping chart with unknown difficulty: {} {}",
                        song.title,
                        chart.difficulty
                    );
                }
                Some((difficulty?, chart))
            })
            .collect()
    })
    .unwrap_or_default()
}

fn add_translations(aliases: &mut SongAliases, title: &str, song: &ApiSong) {
    let translations = SongAliases {
        en: song.title_translations.en.iter().cloned().collect(),
        ko: song.title_translations.ko.iter().cloned().collect(),
    };
    merge_aliases(aliases, translations, title);
}

/// Appends aliases that are new, non-empty and differ from the title.
pub(crate) fn merge_aliases(target: &mut SongAliases, extra: SongAliases, title: &str) {
    fn push_all(target: &mut Vec<String>, extra: Vec<String>, title: &str) {
        for alias in extra {
            let alias = alias.trim();
            if alias.is_empty() || alias == title || target.iter().any(|value| value == alias) {
                continue;
            }
            target.push(alias.to_string());
        }
    }
    push_all(&mut target.en, extra.en, title);
    push_all(&mut target.ko, extra.ko, title);
}

fn identity_of(song: &ApiSong) -> Option<SongIdentity> {
    Some(SongIdentity {
        title: normalize(&song.title),
        genre: map_genre(&song.genre)?,
        artist: normalize(song.artist.as_deref().unwrap_or_default()),
    })
}

fn parse_chart_type(song: &ApiSong) -> Option<ChartType> {
    song.chart_type.parse::<ChartType>().ok()
}

fn map_genre(value: &str) -> Option<SongGenre> {
    match value {
        "POPS_AND_ANIME" => Some(SongGenre::PopsAnime),
        "NICONICO_AND_VOCALOID" => Some(SongGenre::NiconicoVocaloid),
        "TOUHOU_PROJECT" => Some(SongGenre::TouhouProject),
        "GAME_AND_VARIETY" => Some(SongGenre::GameVariety),
        "MAIMAI" => Some(SongGenre::Maimai),
        "ONGEKI_AND_CHUNITHM" => Some(SongGenre::OngekiChunithm),
        _ => None,
    }
}

fn version_name(version: u8) -> Option<String> {
    let name = MaimaiVersion::from_index(version).map(|version| version.as_str().to_string());
    if name.is_none() {
        tracing::warn!("unknown maishift version id: {version}");
    }
    name
}

fn format_internal_level(tenths: u16) -> String {
    format!("{}.{}", tenths / 10, tenths % 10)
}

fn normalize(value: &str) -> String {
    value.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maishift::TitleTranslations;

    fn chart(difficulty: &str, level: &str, internal_level: u16) -> ApiChart {
        ApiChart {
            difficulty: difficulty.to_string(),
            level: level.to_string(),
            internal_level,
        }
    }

    fn song(
        title: &str,
        genre: &str,
        artist: &str,
        chart_type: &str,
        charts: Vec<ApiChart>,
    ) -> ApiSong {
        ApiSong {
            title: title.to_string(),
            artist: Some(artist.to_string()),
            genre: genre.to_string(),
            chart_type: chart_type.to_string(),
            version: 26,
            jacket_url: Some(format!("https://example.com/{title}.png")),
            title_translations: TitleTranslations::default(),
            charts,
        }
    }

    fn build(intl: &[ApiSong], jp: &[ApiSong]) -> SongCatalog {
        build_catalog(intl, jp, &AliasSource::default()).expect("build catalog")
    }

    #[test]
    fn identity_comes_from_jp_when_intl_artist_is_shortened() {
        let intl = [song(
            "華鳥風月",
            "TOUHOU_PROJECT",
            "幽閉サテライト",
            "STANDARD",
            vec![chart("MASTER", "13", 130)],
        )];
        let jp = [song(
            "華鳥風月",
            "TOUHOU_PROJECT",
            "幽閉サテライト(Produce:嵯峨飛鳥 Arranged:Iceon)",
            "STANDARD",
            vec![chart("MASTER", "13", 131)],
        )];

        let catalog = build(&intl, &jp);

        assert_eq!(catalog.songs.len(), 1);
        let song = &catalog.songs[0];
        assert_eq!(
            song.artist,
            "幽閉サテライト(Produce:嵯峨飛鳥 Arranged:Iceon)"
        );
        assert_eq!(song.sheets[0].internal_level.as_deref(), Some("13.0"));
        assert_eq!(
            song.sheets[0].region,
            SongChartRegion {
                jp: true,
                intl: true
            }
        );
    }

    #[test]
    fn unknown_intl_genre_uses_jp_genre() {
        let intl = [song(
            "OV3RCLOCK",
            "UNKNOWN",
            "Alicemetix",
            "DX",
            vec![chart("MASTER", "14+", 147)],
        )];
        let jp = [song(
            "OV3RCLOCK",
            "MAIMAI",
            "Alicemetix",
            "DX",
            vec![chart("MASTER", "14+", 148)],
        )];

        let catalog = build(&intl, &jp);

        assert_eq!(catalog.songs[0].genre, SongGenre::Maimai);
        assert_eq!(
            catalog.songs[0].sheets[0].internal_level.as_deref(),
            Some("14.7")
        );
    }

    #[test]
    fn same_title_songs_are_split_by_genre_and_artist() {
        let intl = [
            song(
                "Link",
                "MAIMAI",
                "Clean Tears feat. Youna",
                "STANDARD",
                vec![chart("MASTER", "12", 125)],
            ),
            song(
                "Link",
                "NICONICO_AND_VOCALOID",
                "Circle of friends",
                "STANDARD",
                vec![chart("MASTER", "12", 126)],
            ),
        ];
        let jp = [
            song(
                "Link",
                "NICONICO_AND_VOCALOID",
                "Circle of friends",
                "STANDARD",
                vec![chart("MASTER", "12", 126)],
            ),
            song(
                "Link",
                "MAIMAI",
                "Clean Tears feat. Youna",
                "STANDARD",
                vec![chart("MASTER", "12", 125)],
            ),
        ];

        let catalog = build(&intl, &jp);

        assert_eq!(catalog.songs.len(), 2);
        for song in &catalog.songs {
            assert!(song.sheets[0].region.intl && song.sheets[0].region.jp);
        }
    }

    #[test]
    fn jp_only_charts_and_songs_are_marked_jp_only() {
        let intl = [song(
            "A",
            "MAIMAI",
            "x",
            "DX",
            vec![chart("MASTER", "13", 130)],
        )];
        let jp = [
            song(
                "A",
                "MAIMAI",
                "x",
                "DX",
                vec![chart("MASTER", "13", 132), chart("RE_MASTER", "14", 140)],
            ),
            song("B", "MAIMAI", "y", "DX", vec![chart("EXPERT", "11", 110)]),
        ];

        let catalog = build(&intl, &jp);

        let a = catalog.songs.iter().find(|song| song.title == "A").unwrap();
        assert_eq!(a.sheets.len(), 2);
        assert_eq!(a.sheets[1].difficulty, "remaster");
        assert_eq!(
            a.sheets[1].region,
            SongChartRegion {
                jp: true,
                intl: false
            }
        );
        let b = catalog.songs.iter().find(|song| song.title == "B").unwrap();
        assert_eq!(
            b.sheets[0].region,
            SongChartRegion {
                jp: true,
                intl: false
            }
        );
    }

    #[test]
    fn dx_and_std_entries_merge_into_one_song_with_version_names() {
        let mut std_song = song(
            "C",
            "MAIMAI",
            "z",
            "STANDARD",
            vec![chart("BASIC", "3", 30)],
        );
        std_song.version = 13;
        let intl = [
            song("C", "MAIMAI", "z", "DX", vec![chart("BASIC", "4", 40)]),
            std_song,
        ];

        let catalog = build(&intl, &[]);

        let sheets = &catalog.songs[0].sheets;
        assert_eq!(sheets[0].chart_type, "dx");
        assert_eq!(sheets[0].version_name.as_deref(), Some("CiRCLE PLUS"));
        assert_eq!(sheets[1].chart_type, "std");
        assert_eq!(sheets[1].version_name.as_deref(), Some("maimaiでらっくす"));
        assert_eq!(
            catalog.songs[0].jacket_url.as_deref(),
            Some("https://example.com/C.png")
        );
    }

    #[test]
    fn jacket_prefers_jp_and_falls_back_to_intl() {
        let jacket = |host: &str, name: &str| Some(format!("https://{host}/{name}.png"));
        // INTL-only DX entry sorts first, but the JP jacket of the STD entry wins.
        let mut intl_dx = song("A", "MAIMAI", "a", "DX", vec![chart("BASIC", "1", 10)]);
        intl_dx.jacket_url = jacket("intl", "a");
        let mut intl_std = song(
            "A",
            "MAIMAI",
            "a",
            "STANDARD",
            vec![chart("BASIC", "1", 10)],
        );
        intl_std.jacket_url = jacket("intl", "a");
        let mut jp_std = song(
            "A",
            "MAIMAI",
            "a",
            "STANDARD",
            vec![chart("BASIC", "1", 10)],
        );
        jp_std.jacket_url = jacket("jp", "a");
        let mut intl_only = song("B", "MAIMAI", "b", "DX", vec![chart("BASIC", "1", 10)]);
        intl_only.jacket_url = jacket("intl", "b");

        let catalog = build(&[intl_dx, intl_std, intl_only], &[jp_std]);

        let jacket_of = |title: &str| {
            catalog
                .songs
                .iter()
                .find(|song| song.title == title)
                .and_then(|song| song.jacket_url.clone())
        };
        assert_eq!(jacket_of("A"), jacket("jp", "a"));
        assert_eq!(jacket_of("B"), jacket("intl", "b"));
    }

    #[test]
    fn title_translations_become_aliases() {
        let mut translated = song("曲", "MAIMAI", "a", "DX", vec![chart("BASIC", "1", 10)]);
        translated.title_translations = TitleTranslations {
            ko: Some("곡".to_string()),
            en: Some("曲".to_string()),
        };

        let catalog = build(&[translated], &[]);

        assert_eq!(catalog.songs[0].aliases.ko, vec!["곡".to_string()]);
        assert!(catalog.songs[0].aliases.en.is_empty());
    }
}
