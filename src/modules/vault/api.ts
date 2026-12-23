// Password vault. Matches src-tauri/src/commands/vault.rs.
// Secrets are never kept in the query cache. Show them only in local state.
import { invoke } from "@tauri-apps/api/core";

export interface VaultStatus {
  exists: boolean;
  unlocked: boolean;
  locks_in: number | null;
}

export interface Login {
  username: string;
  password: string;
  notes: string;
}

export interface Flags {
  weak: boolean;
  reused: boolean;
  leaked: boolean | null;
  checked_on: string | null;
}

export interface AccountRow {
  id: string;
  title: string;
  url: string | null;
  importance: string | null;
  twofa: string | null;
  has_password: boolean;
  flags: Flags | null;
  needs_2fa: boolean;
  unused: boolean;
  old_password: boolean;
}

export interface GenOptions {
  length: number;
  upper: boolean;
  lower: boolean;
  digits: boolean;
  symbols: boolean;
}

export interface CheckDone {
  checked: number;
  weak: number;
  reused: number;
  leaked: number;
  tasks: number;
  leak_checked: boolean;
}

export const vaultApi = {
  status: () => invoke<VaultStatus>("vault_status"),
  create: (master: string) => invoke<string>("vault_create", { master }),
  unlock: (master: string) => invoke<void>("vault_unlock", { master }),
  recover: (recovery: string, master: string) =>
    invoke<void>("vault_recover", { recovery, master }),
  lock: () => invoke<void>("vault_lock"),
  changeMaster: (old: string, next: string) =>
    invoke<void>("vault_change_master", { old, new: next }),
  reveal: (accountId: string, master?: string) =>
    invoke<Login | null>("vault_reveal", { accountId, master: master ?? null }),
  copy: (accountId: string, field: "username" | "password", master?: string) =>
    invoke<void>("vault_copy", { accountId, field, master: master ?? null }),
  save: (accountId: string, login: Login) =>
    invoke<void>("vault_save", { accountId, login }),
  remove: (accountId: string) => invoke<void>("vault_delete", { accountId }),
  generate: (options: GenOptions) =>
    invoke<string>("vault_generate", { options }),
  importCsv: (path: string, deleteAfter: boolean) =>
    invoke<{
      result: { added: number; updated: number; unchanged: number };
      deleted: boolean;
    }>("vault_import", { path, deleteAfter }),
  accounts: () => invoke<AccountRow[]>("accounts_overview"),
  check: () => invoke<CheckDone>("vault_check"),
};

/** The backend asks for the master password again before showing a secret. */
export const NEEDS_CONFIRM = "CONFIRM";
