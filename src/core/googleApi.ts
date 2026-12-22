// Google sign-in and Calendar sync. Matches src-tauri/src/commands/google.rs.
import { invoke } from "@tauri-apps/api/core";

export type ConnectState =
  | { state: "idle" }
  | { state: "waiting" }
  | { state: "done" }
  | { state: "failed"; message: string };

export interface GoogleInfo {
  has_client: boolean;
  connected: boolean;
  calendar: boolean;
  gmail: boolean;
  connect: ConnectState;
  last_sync_at: string | null;
  last_error: string | null;
}

export const googleApi = {
  info: () => invoke<GoogleInfo>("google_info"),
  saveClient: (clientId: string, clientSecret: string) => invoke<void>("google_save_client", { clientId, clientSecret }),
  connect: (gmail: boolean) => invoke<void>("google_connect", { gmail }),
  disconnect: () => invoke<void>("google_disconnect"),
  syncNow: () => invoke<{ pushed: number; pulled: number }>("gcal_sync_now"),
};
