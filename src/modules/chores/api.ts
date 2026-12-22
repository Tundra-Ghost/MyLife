// Chores, timers and rewards. Matches src-tauri/src/commands/chores.rs.
import { invoke } from "@tauri-apps/api/core";
import type { Reminder } from "../../core/api";

export type Frequency = "daily" | "weekly" | "monthly";

export interface ChoreData {
  frequency: Frequency | null;
  zone: string;
  weekday?: number;
  month_day?: number;
  deep?: boolean;
  shared?: boolean;
  last_done_on?: string;
}

export interface Chore {
  id: string;
  title: string;
  est_minutes: number | null;
  data: ChoreData;
  due: boolean;
  done: boolean;
}

export interface ChoreInput {
  title: string;
  est_minutes: number | null;
  frequency: Frequency;
  zone: string;
  weekday: number | null;
  month_day: number | null;
  deep: boolean;
  shared: boolean;
}

export interface ChoresBoard {
  chores: Chore[];
  zones: string[];
  zone_of_week: { zone: string | null; chores: Chore[] };
  trash_day: number | null;
}

export interface Timer {
  id: string;
  title: string;
  fire_at: string;
}

export interface Rewards {
  enabled: boolean;
  total_xp: number;
  level: number;
  level_xp: number;
  today_xp: number;
  week_xp: number;
  month_wins: [string, number][];
}

export const choresApi = {
  board: () => invoke<ChoresBoard>("chores_board"),
  create: (chore: ChoreInput) => invoke<Chore>("chore_create", { chore }),
  update: (id: string, chore: ChoreInput) => invoke<Chore>("chore_update", { id, chore }),
  archive: (id: string) => invoke<void>("chore_archive", { id }),
  setDone: (id: string, done: boolean) => invoke<Chore>("chore_set_done", { id, done }),
  resetPick: (minutes?: number) => invoke<Chore[]>("chores_reset_pick", { minutes: minutes ?? null }),
  roulette: () => invoke<Chore | null>("chores_roulette"),
  seedStarters: () => invoke<number>("chores_seed_starters"),
  setTrashDay: (day: number | null) => invoke<void>("chores_set_trash_day", { day }),
  startTimer: (title: string, minutes: number) => invoke<Reminder>("timer_start", { title, minutes }),
  timers: () => invoke<Timer[]>("timers_running"),
  cancelTimer: (id: string) => invoke<void>("timer_cancel", { id }),
  rewards: () => invoke<Rewards>("rewards_summary"),
  setRewards: (on: boolean) => invoke<void>("rewards_set_enabled", { on }),
};
