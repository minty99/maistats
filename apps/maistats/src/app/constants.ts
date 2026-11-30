import type { ChartType, DifficultyCategory, FcStatus, SyncStatus } from '../types';

export const SONG_INFO_STORAGE_KEY = 'maistats.song-info-url';
export const SONG_DATABASE_STORAGE_KEY = 'maistats.song-database-url';
export const RECORD_STORAGE_KEY = 'maistats.record-url';
export const SCORE_FILTERS_STORAGE_KEY = 'maistats.score-filters';
export const PLAYLOG_FILTERS_STORAGE_KEY = 'maistats.playlog-filters';
export const THEME_STORAGE_KEY = 'maistats.theme';

const ENV_SONG_DATABASE_URL = import.meta.env.SONG_DATABASE_URL?.trim();

export const DEFAULT_SONG_DATABASE_URL =
  ENV_SONG_DATABASE_URL || 'https://maimai-charts.muhwan.dev';

export const CHART_TYPES: ChartType[] = ['STD', 'DX'];
export const DIFFICULTIES: DifficultyCategory[] = [
  'BASIC',
  'ADVANCED',
  'EXPERT',
  'MASTER',
  'Re:MASTER',
];
export const VERSION_ORDER = [
  'maimai',
  'maimai PLUS',
  'GreeN',
  'GreeN PLUS',
  'ORANGE',
  'ORANGE PLUS',
  'PiNK',
  'PiNK PLUS',
  'MURASAKi',
  'MURASAKi PLUS',
  'MiLK',
  'MiLK PLUS',
  'FiNALE',
  'maimaiでらっくす',
  'maimaiでらっくす PLUS',
  'Splash',
  'Splash PLUS',
  'UNiVERSE',
  'UNiVERSE PLUS',
  'FESTiVAL',
  'FESTiVAL PLUS',
  'BUDDiES',
  'BUDDiES PLUS',
  'PRiSM',
  'PRiSM PLUS',
  'CiRCLE',
  'CiRCLE PLUS',
] as const;

export const FC_ORDER: FcStatus[] = ['AP+', 'AP', 'FC+', 'FC'];
export const SYNC_ORDER: SyncStatus[] = ['FDX+', 'FDX', 'FS+', 'FS', 'SYNC'];

export const VERSION_ORDER_MAP: Map<string, number> = new Map(
  VERSION_ORDER.map((value, index) => [value, index]),
);
export const FC_ORDER_MAP: Map<string, number> = new Map(
  FC_ORDER.map((value, index) => [value, index]),
);
export const SYNC_ORDER_MAP: Map<string, number> = new Map(
  SYNC_ORDER.map((value, index) => [value, index]),
);

export type ScoreSortKey =
  | 'title'
  | 'achievement'
  | 'rating'
  | 'internal'
  | 'dxRatio'
  | 'playCount'
  | 'lastPlayed'
  | 'fc'
  | 'sync'
  | 'version';

export type PlaylogSortKey =
  | 'playedAt'
  | 'achievement'
  | 'rating'
  | 'internal'
  | 'dxRatio'
  | 'playCount'
  | 'title';
