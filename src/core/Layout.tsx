// Three zones: module sidebar, center work area, collapsible agenda panel.
import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { getVersion } from "@tauri-apps/api/app";
import { api } from "./api";
import { AgendaPanel } from "./AgendaPanel";
import { QuickCapture } from "./QuickCapture";
import { SearchBox } from "./SearchBox";
import { FocusMode } from "./FocusMode";
import { TodayView } from "./TodayView";
import { useUi, type Screen } from "./store";
import { TasksView } from "../modules/tasks/TasksView";
import { CalendarView } from "../modules/calendar/CalendarView";
import { RulesView } from "./RulesView";
import { SettingsView } from "./SettingsView";
import { ChoresView } from "../modules/chores/ChoresView";
import { GymView } from "../modules/gym/GymView";
import { MoneyView } from "../modules/money/MoneyView";
import { lifeApi } from "../modules/life/api";
import { useCatalog } from "../modules/life/Fields";
import { LifeDashboard } from "../modules/life/LifeDashboard";
import { LibraryView } from "../modules/life/Library";
import { ModuleView } from "../modules/life/ModuleView";
import { VaultView } from "../modules/vault/VaultView";
import { EmailView } from "../modules/email/EmailView";

/** Sidebar, in groups. Alt+1 to Alt+9 open the first nine. */
const NAV: { group: string; items: { id: Screen; label: string }[] }[] = [
  {
    group: "",
    items: [
      { id: "today", label: "Today" },
      { id: "calendar", label: "Calendar" },
      { id: "tasks", label: "Tasks" },
      { id: "chores", label: "Chores" },
      { id: "gym", label: "Gym" },
      { id: "money", label: "Money" },
      { id: "email", label: "Email" },
      { id: "vault", label: "Passwords" },
      { id: "rules", label: "Reminders" },
      { id: "life", label: "Life overview" },
    ],
  },
];

/** Which component draws each screen. */
const SCREENS: Record<string, () => JSX.Element | null> = {
  today: TodayView,
  calendar: CalendarView,
  tasks: TasksView,
  chores: ChoresView,
  gym: GymView,
  money: MoneyView,
  rules: RulesView,
  settings: SettingsView,
  life: LifeDashboard,
  library: LibraryView,
  vault: VaultView,
  email: EmailView,
};

export function Layout() {
  const { screen, setScreen, setCaptureOpen, agendaOpen, toggleAgenda } =
    useUi();
  const qc = useQueryClient();
  // Shown in the sidebar so you can tell which build is installed.
  const version = useQuery({
    queryKey: ["version"],
    queryFn: getVersion,
    staleTime: Infinity,
  });
  // Life sections come from the catalog. Ones you turned off are hidden.
  const catalog = useCatalog();
  const off = useQuery({ queryKey: ["life-off"], queryFn: lifeApi.modulesOff });
  const lifeNav = (catalog?.modules ?? [])
    .filter((m) => !(off.data ?? []).includes(m.id))
    .map((m) => ({ id: m.id as Screen, label: m.name }));
  const nav = [...NAV, { group: "Life", items: lifeNav }];
  const FLAT = nav.flatMap((g) => g.items);

  // Keyboard: Alt+1 to Alt+9 switch screens, Ctrl+N opens quick capture, Ctrl+K searches.
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (e.altKey) {
        const n = Number(e.key);
        if (n >= 1 && n <= 9 && FLAT[n - 1]) {
          e.preventDefault();
          setScreen(FLAT[n - 1].id);
        }
      }
      if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        useUi.getState().setSearchOpen(true);
      }
      if (e.ctrlKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        setCaptureOpen(true);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setScreen, setCaptureOpen, FLAT]);

  async function lock() {
    await api.lock();
    qc.clear();
    qc.invalidateQueries({ queryKey: ["status"] });
  }

  return (
    <div className="flex h-full">
      <nav className="flex w-48 shrink-0 flex-col gap-1 border-r border-slate-800 p-3">
        <div className="mb-4 px-3 text-lg font-semibold text-brand">MyLife</div>
        <div className="min-h-0 flex-1 space-y-1 overflow-y-auto">
          {nav.map((g) => (
            <div key={g.group} className="space-y-0.5">
              {g.group && (
                <div className="mt-3 px-3 pb-1 text-xs uppercase tracking-wide text-slate-600">
                  {g.group}
                </div>
              )}
              {g.items.map((n) => {
                const i = FLAT.findIndex((x) => x.id === n.id);
                return (
                  <button
                    key={n.id}
                    onClick={() => setScreen(n.id)}
                    title={i < 9 ? `Alt+${i + 1}` : undefined}
                    className={`block w-full rounded-lg px-3 py-1.5 text-left text-sm ${
                      screen === n.id
                        ? "bg-slate-800 text-slate-100"
                        : "text-slate-400 hover:bg-slate-900"
                    }`}
                  >
                    {n.label}
                  </button>
                );
              })}
            </div>
          ))}
        </div>
        <div className="space-y-1 pt-2">
          <button
            onClick={() => useUi.getState().setSearchOpen(true)}
            className="w-full rounded-lg px-3 py-2 text-left text-sm text-slate-300 hover:bg-slate-900"
            title="Ctrl+K"
          >
            Search
          </button>
          <button
            onClick={() => setCaptureOpen(true)}
            className="w-full rounded-lg px-3 py-2 text-left text-sm text-slate-300 hover:bg-slate-900"
            title="Ctrl+Shift+Space from anywhere"
          >
            + Quick capture
          </button>
          <button
            onClick={() => setScreen("settings")}
            className={`w-full rounded-lg px-3 py-2 text-left text-sm hover:bg-slate-900 ${screen === "settings" ? "text-slate-100" : "text-slate-500"}`}
          >
            Settings
          </button>
          <button
            onClick={toggleAgenda}
            className="w-full rounded-lg px-3 py-2 text-left text-sm text-slate-500 hover:bg-slate-900"
          >
            {agendaOpen ? "Hide agenda" : "Show agenda"}
          </button>
          <button
            onClick={lock}
            className="w-full rounded-lg px-3 py-2 text-left text-sm text-slate-500 hover:bg-slate-900"
          >
            Lock
          </button>
          {version.data && (
            <div className="px-3 pt-2 text-xs text-slate-700">
              v{version.data}
            </div>
          )}
        </div>
      </nav>

      <main className="min-w-0 flex-1 overflow-y-auto p-8">
        {(() => {
          if (catalog?.modules.some((m) => m.id === screen))
            return <ModuleView key={screen} moduleId={screen} />;
          const View = SCREENS[screen] ?? TodayView;
          return <View />;
        })()}
      </main>

      {/* The calendar already shows the day, so the agenda panel steps aside there. */}
      {agendaOpen && screen !== "calendar" && <AgendaPanel />}
      <QuickCapture />
      <SearchBox />
      <FocusMode />
    </div>
  );
}
