// Optional local AI (Ollama). Matches commands/extras.rs.
import { invoke } from "@tauri-apps/api/core";
import type { Rule } from "./api";

export interface AiSettings {
  on: boolean;
  url: string;
  model: string;
}

export const aiApi = {
  get: () => invoke<AiSettings>("ai_get"),
  save: (on: boolean, url: string, model: string) =>
    invoke<void>("ai_save", { on, url, model }),
  breakdown: (taskId: string) => invoke<string[]>("ai_breakdown", { taskId }),
  rule: (text: string) => invoke<Rule>("ai_rule", { text }),
  weeklyNote: () => invoke<string>("ai_weekly_note"),
};
