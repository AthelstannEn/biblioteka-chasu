// Виклики до room.exe (команди Tauri). Жодних інших каналів назовні немає.
import { invoke } from '@tauri-apps/api/core';

export interface CatMeta { id: string; name: string; color: string; icon: string }
export interface CatTotal { id: string; name: string; color: string; ms: number }
export interface AppTotal { app: string; category: string; ms: number }
export interface WindowTotal { app: string; exe: string; title: string | null; category: string; ms: number }
export interface Span { start_ms: number; end_ms: number }
export interface Focus { category: string; start_ms: number; end_ms: number }
export interface Inputs { clicks: number; scrolls: number; drags: number; keys: number; moves: number }
export interface HourBucket { hour: number; categories: [string, number][]; pause_ms: number }

export interface DaySummary {
  day: number;
  active_ms: number;
  first_ms: number | null;
  last_ms: number | null;
  categories: CatTotal[];
  apps: AppTotal[];
  windows: WindowTotal[];
  switches: number;
  switches_per_hour: number;
  focus: Focus[];
  longest_focus: Focus | null;
  pauses: Span[];
  pause_ms: number;
  paused_ms: number;
  inputs: Inputs;
  hours: HourBucket[];
  unrecognized: WindowTotal[];
}

/** Відрізок дня: s/e — мс від місцевої півночі; k: 0 активно, 1 неактивно, 2 запис на паузі. */
export interface Seg { s: number; e: number; k: 0 | 1 | 2; c: string; a: string; x: string; t: string | null }

export interface DayView {
  day: string;
  weekday: number;
  today: boolean;
  tz_min: number;
  now_local: number;
  categories: CatMeta[];
  summary: DaySummary;
  segs: Seg[];
}

export interface WeekDay {
  day: string;
  weekday: number;
  active_ms: number;
  first_ms: number | null;
  last_ms: number | null;
  categories: CatTotal[];
  longest_focus: Focus | null;
  switches: number;
  drags: number;
  pause_ms: number;
}

export interface WeekView { first: string; last: string; tz_min: number; categories: CatMeta[]; days: WeekDay[] }

export type CatMotion = 'lively' | 'calm' | 'still';

export interface RoomSettings { motion: boolean; auto_mood: boolean; mood: 'evening' | 'day' | string }

export interface Status {
  version: string;
  running: boolean;
  paused: boolean;
  paused_since_ms: number | null;
  paused_until_ms: number | null;
  store_titles: boolean;
  count_mouse: boolean;
  count_keys: boolean;
  retention_days: number;
  autostart: boolean;
  room: RoomSettings;
  /** Рух кота у віджеті. */
  cat_motion?: CatMotion;
  db_bytes: number;
  tz_min: number;
  now_ms: number;
}

export interface Rule { process: string; title: string; category: string; app?: string }
export interface Pattern { process?: string; title?: string }
export interface Exclusion { name: string; patterns: Pattern[] }
export interface Rules {
  version: number;
  categories: { id: string; name: string; color: string; icon: string }[];
  browsers: string[];
  app_names: Record<string, string>;
  meetings: { processes: string[]; browser_titles: string[] };
  rules: Rule[];
  exclusions: Exclusion[];
}

export interface SettingsPatch {
  store_titles?: boolean;
  count_mouse?: boolean;
  count_keys?: boolean;
  retention_days?: number;
  autostart?: boolean;
  room?: RoomSettings;
  cat_motion?: CatMotion;
}

export const api = {
  day: (date?: string) => invoke<DayView>('day', { date: date ?? null }),
  week: (date?: string) => invoke<WeekView>('week', { date: date ?? null }),
  status: () => invoke<Status>('status'),
  saveSettings: (patch: SettingsPatch) => invoke<void>('save_settings', { patch }),
  rules: () => invoke<Rules>('rules'),
  saveRules: (rules: Rules) => invoke<void>('save_rules', { rules }),
  pause: (untilMs: number) => invoke<void>('pause', { untilMs }),
  resume: () => invoke<void>('resume'),
  deleteRecords: (scope: 'today' | 'week' | 'all') => invoke<void>('delete_records', { scope }),
  startCollector: () => invoke<void>('start_collector'),
  initialView: () => invoke<string>('initial_view'),
  /** 'all' або 'week:YYYY-MM-DD'. Повертає назву збереженого файлу, null — скасовано. */
  exportCsv: (scope: string) => invoke<string | null>('export_csv', { scope }),
};
