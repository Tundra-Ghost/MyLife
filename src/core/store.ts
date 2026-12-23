// Small UI state that many screens share. Data from the backend goes
// through TanStack Query instead.
import { create } from "zustand";
import type { Task } from "./api";

/** Every screen in the app. Modules add theirs here and in nav.ts. */
export type Screen = string;

interface UiState {
  screen: Screen;
  setScreen: (s: Screen) => void;
  captureOpen: boolean;
  setCaptureOpen: (open: boolean) => void;
  agendaOpen: boolean;
  toggleAgenda: () => void;
  /** "Just one thing" mode on the Today view hides everything but the next step. */
  justOne: boolean;
  setJustOne: (on: boolean) => void;
  /** Focus mode hides the whole app except the timer. */
  focus: boolean;
  setFocus: (on: boolean) => void;
  /** The task focus mode is working on, if any. */
  focusTask: Task | null;
  startFocus: (t: Task | null) => void;
  /** Energy matching: show only tasks at or below this energy. */
  energyFilter: "low" | "medium" | null;
  setEnergyFilter: (e: "low" | "medium" | null) => void;
  /** Global search box (Ctrl+K). */
  searchOpen: boolean;
  setSearchOpen: (open: boolean) => void;
  /** A life item to open when its section loads (from search). */
  openItem: string | null;
  setOpenItem: (id: string | null) => void;
}

export const useUi = create<UiState>((set) => ({
  screen: "today",
  setScreen: (screen) => set({ screen }),
  captureOpen: false,
  setCaptureOpen: (captureOpen) => set({ captureOpen }),
  agendaOpen: true,
  toggleAgenda: () => set((s) => ({ agendaOpen: !s.agendaOpen })),
  justOne: false,
  setJustOne: (justOne) => set({ justOne }),
  focus: false,
  setFocus: (focus) => set({ focus }),
  focusTask: null,
  startFocus: (focusTask) => set({ focus: true, focusTask }),
  energyFilter: null,
  setEnergyFilter: (energyFilter) => set({ energyFilter }),
  searchOpen: false,
  setSearchOpen: (searchOpen) => set({ searchOpen }),
  openItem: null,
  setOpenItem: (openItem) => set({ openItem }),
}));
