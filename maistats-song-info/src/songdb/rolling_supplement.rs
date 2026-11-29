//! INTL keeps receiving songs and charts that JP released after CiRCLE PLUS
//! while INTL itself still runs CiRCLE PLUS. The pinned CiRCLE PLUS snapshot
//! cannot know about them, so this module offers rolling JP snapshot rows as
//! candidates and keeps only the ones the INTL version pages actually list.
//! Rows already in the pinned snapshot are never replaced.

use std::collections::HashSet;

use models::ChartType;

use super::sheet_versions::SheetVersionMap;
use super::{SheetRow, SongIdentity, SongRow, normalize_song_title_value};

#[derive(Debug, Default)]
pub(crate) struct RollingSupplement {
    pub(crate) songs: Vec<SongRow>,
    pub(crate) sheets: Vec<SheetRow>,
}

/// Collects rolling rows that the pinned base does not cover: whole songs whose
/// title is unknown to the base, and new chart types for songs already in it.
pub(crate) fn collect_candidates(
    base_songs: &[SongRow],
    base_sheets: &[SheetRow],
    rolling_songs: Vec<SongRow>,
    rolling_sheets: Vec<SheetRow>,
) -> RollingSupplement {
    // Match by title rather than identity: JP sometimes rewrites artist strings,
    // and treating such songs as new would make INTL title lookups ambiguous.
    let base_titles = base_songs
        .iter()
        .map(|song| normalize_song_title_value(&song.identity.title))
        .collect::<HashSet<_>>();
    let base_identities = base_songs
        .iter()
        .map(|song| &song.identity)
        .collect::<HashSet<_>>();
    let base_charts = base_sheets
        .iter()
        .map(|sheet| (&sheet.song_identity, sheet.sheet_type))
        .collect::<HashSet<_>>();

    let new_songs = rolling_songs
        .into_iter()
        .filter(|song| !base_titles.contains(&normalize_song_title_value(&song.identity.title)))
        .collect::<Vec<_>>();
    let new_song_identities = new_songs
        .iter()
        .map(|song| song.identity.clone())
        .collect::<HashSet<_>>();

    let sheets = rolling_sheets
        .into_iter()
        .filter(|sheet| {
            new_song_identities.contains(&sheet.song_identity)
                || (base_identities.contains(&sheet.song_identity)
                    && !base_charts.contains(&(&sheet.song_identity, sheet.sheet_type)))
        })
        .collect();

    RollingSupplement {
        songs: new_songs,
        sheets,
    }
}

/// Keeps only candidate charts that INTL lists on its version pages, plus the
/// new songs that still own at least one such chart.
pub(crate) fn retain_intl_available(
    candidates: RollingSupplement,
    sheet_versions: &SheetVersionMap,
) -> RollingSupplement {
    let is_intl_chart = |identity: &SongIdentity, chart_type: ChartType| {
        sheet_versions
            .get(identity)
            .is_some_and(|versions| versions.contains_key(&chart_type))
    };

    let sheets = candidates
        .sheets
        .into_iter()
        .filter(|sheet| is_intl_chart(&sheet.song_identity, sheet.sheet_type))
        .collect::<Vec<_>>();
    let kept_identities = sheets
        .iter()
        .map(|sheet| &sheet.song_identity)
        .collect::<HashSet<_>>();
    let songs = candidates
        .songs
        .into_iter()
        .filter(|song| kept_identities.contains(&song.identity))
        .collect();

    RollingSupplement { songs, sheets }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use models::{DifficultyCategory, SongGenre};

    use super::super::SheetSource;
    use super::*;

    fn song(title: &str, artist: &str) -> SongRow {
        SongRow {
            identity: SongIdentity::new(title, SongGenre::Maimai, artist),
            image_name: format!("{title}.png"),
            image_url: format!("https://example.com/{title}.png"),
            release_date: None,
            sort_order: None,
            is_new: false,
            is_locked: false,
            comment: None,
        }
    }

    fn sheet(title: &str, artist: &str, chart_type: ChartType, level: &str) -> SheetRow {
        SheetRow {
            song_identity: SongIdentity::new(title, SongGenre::Maimai, artist),
            sheet_type: chart_type,
            difficulty: DifficultyCategory::Master,
            level: level.to_string(),
            source: SheetSource::Official,
        }
    }

    fn chart_keys(sheets: &[SheetRow]) -> Vec<(String, ChartType)> {
        let mut keys = sheets
            .iter()
            .map(|sheet| (sheet.song_identity.title.clone(), sheet.sheet_type))
            .collect::<Vec<_>>();
        keys.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.as_str().cmp(b.1.as_str())));
        keys
    }

    #[test]
    fn collects_only_rows_missing_from_the_base() {
        let base_songs = vec![song("Old", "A"), song("Renamed", "Before")];
        let base_sheets = vec![
            sheet("Old", "A", ChartType::Std, "13"),
            sheet("Renamed", "Before", ChartType::Dx, "12"),
        ];
        let rolling_songs = vec![
            song("Old", "A"),
            song("Renamed", "After"),
            song("Brand New", "B"),
        ];
        let rolling_sheets = vec![
            // Re-rated in JP: must not replace the pinned chart.
            sheet("Old", "A", ChartType::Std, "13+"),
            // New chart type for an existing song.
            sheet("Old", "A", ChartType::Dx, "14"),
            // Artist rewrite only: must not become a second "Renamed".
            sheet("Renamed", "After", ChartType::Dx, "12"),
            sheet("Brand New", "B", ChartType::Dx, "14+"),
        ];

        let supplement =
            collect_candidates(&base_songs, &base_sheets, rolling_songs, rolling_sheets);

        assert_eq!(
            supplement
                .songs
                .iter()
                .map(|song| song.identity.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Brand New"]
        );
        assert_eq!(
            chart_keys(&supplement.sheets),
            vec![
                ("Brand New".to_string(), ChartType::Dx),
                ("Old".to_string(), ChartType::Dx),
            ]
        );
    }

    #[test]
    fn keeps_only_charts_listed_on_intl() {
        let candidates = RollingSupplement {
            songs: vec![song("On INTL", "A"), song("JP Only", "B")],
            sheets: vec![
                sheet("On INTL", "A", ChartType::Dx, "14"),
                sheet("JP Only", "B", ChartType::Dx, "13"),
                sheet("Old", "C", ChartType::Dx, "12"),
                sheet("Old", "D", ChartType::Dx, "11"),
            ],
        };
        let sheet_versions: SheetVersionMap = HashMap::from([
            (
                SongIdentity::new("On INTL", SongGenre::Maimai, "A"),
                HashMap::from([(ChartType::Dx, "CiRCLE PLUS".to_string())]),
            ),
            (
                SongIdentity::new("Old", SongGenre::Maimai, "C"),
                HashMap::from([(ChartType::Dx, "CiRCLE PLUS".to_string())]),
            ),
            (
                SongIdentity::new("Old", SongGenre::Maimai, "D"),
                HashMap::from([(ChartType::Std, "maimai".to_string())]),
            ),
        ]);

        let kept = retain_intl_available(candidates, &sheet_versions);

        assert_eq!(
            kept.songs
                .iter()
                .map(|song| song.identity.title.as_str())
                .collect::<Vec<_>>(),
            vec!["On INTL"]
        );
        assert_eq!(
            chart_keys(&kept.sheets),
            vec![
                ("Old".to_string(), ChartType::Dx),
                ("On INTL".to_string(), ChartType::Dx),
            ]
        );
    }
}
