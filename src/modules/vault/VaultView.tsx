// Password vault screen. Setup, unlock, accounts list, health check,
// import from Google or Firefox, and a password generator.
// Secrets live only in component state and are dropped when you leave.
import { useState, type FormEvent } from "react";
import { useQuery } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Button,
  ErrorText,
  Field,
  field,
  Modal,
  Section,
  useAction,
} from "../../core/ui";
import { lifeApi } from "../life/api";
import {
  NEEDS_CONFIRM,
  vaultApi,
  type AccountRow,
  type GenOptions,
  type Login,
} from "./api";

const MIN_MASTER = 12;

export function useVaultStatus() {
  return useQuery({
    queryKey: ["vault-status"],
    queryFn: vaultApi.status,
    refetchInterval: 15_000,
  });
}

export function VaultView() {
  const status = useVaultStatus();
  // Held here so a status refresh can't hide the key before it's saved.
  const [key, setKey] = useState("");
  const s = status.data;
  if (!s) return null;
  return (
    <div className="mx-auto max-w-3xl space-y-6">
      <h1 className="text-2xl font-semibold">Passwords</h1>
      {key ? (
        <KeyCard recoveryKey={key} onDone={() => setKey("")} />
      ) : !s.exists ? (
        <Setup onKey={setKey} />
      ) : !s.unlocked ? (
        <Unlock />
      ) : (
        <Open locksIn={s.locks_in ?? 0} />
      )}
    </div>
  );
}

function Setup({ onKey }: { onKey: (k: string) => void }) {
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const { error, setError } = useAction();
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (a.length < MIN_MASTER)
      return setError(
        `Use at least ${MIN_MASTER} characters. A short phrase works well.`,
      );
    if (a !== b) return setError("The two passwords don't match.");
    setError("");
    setBusy(true);
    try {
      onKey(await vaultApi.create(a));
    } catch (x) {
      setError(String(x));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Section title="Set up the vault">
      <p className="text-sm text-slate-300">
        The vault is a separate file with its own master password. Nobody can
        reset it for you, so pick something you will remember.
      </p>
      <form onSubmit={submit} className="space-y-3">
        <Field label="Master password">
          <input
            type="password"
            className={field}
            value={a}
            onChange={(e) => setA(e.target.value)}
            autoFocus
          />
        </Field>
        <Field label="Type it again">
          <input
            type="password"
            className={field}
            value={b}
            onChange={(e) => setB(e.target.value)}
          />
        </Field>
        <ErrorText error={error} />
        <Button kind="primary" type="submit" disabled={busy}>
          Create vault
        </Button>
      </form>
    </Section>
  );
}

function KeyCard({
  recoveryKey: key,
  onDone,
}: {
  recoveryKey: string;
  onDone: () => void;
}) {
  const [saved, setSaved] = useState(false);
  const { run } = useAction();
  return (
    <Section title="Your recovery key">
      <p className="text-sm text-slate-300">
        This is the only way back in if you forget your master password. It is
        shown once. Print it or write it down and keep it somewhere safe, away
        from this PC.
      </p>
      <p className="select-all rounded-lg bg-slate-900 p-4 text-center font-mono text-xl tracking-widest">
        {key}
      </p>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={saved}
          onChange={(e) => setSaved(e.target.checked)}
        />{" "}
        I saved it
      </label>
      <Button
        kind="primary"
        disabled={!saved}
        onClick={() => run(async () => onDone())}
      >
        Done
      </Button>
    </Section>
  );
}

function Unlock() {
  const [pw, setPw] = useState("");
  const [rk, setRk] = useState("");
  const [forgot, setForgot] = useState(false);
  const { run, error, setError, busy } = useAction();

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (forgot) {
      if (pw.length < MIN_MASTER)
        return setError(
          `New master password: at least ${MIN_MASTER} characters.`,
        );
      await run(() => vaultApi.recover(rk, pw));
    } else {
      await run(() => vaultApi.unlock(pw));
    }
    setPw("");
  }

  return (
    <Section title="Vault is locked">
      <form onSubmit={submit} className="space-y-3">
        {forgot && (
          <Field label="Recovery key">
            <input
              className={`${field} font-mono`}
              value={rk}
              onChange={(e) => setRk(e.target.value)}
              placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX"
              autoFocus
            />
          </Field>
        )}
        <Field label={forgot ? "New master password" : "Master password"}>
          <input
            type="password"
            className={field}
            value={pw}
            onChange={(e) => setPw(e.target.value)}
            autoFocus={!forgot}
          />
        </Field>
        <ErrorText error={error} />
        <div className="flex gap-2">
          <Button kind="primary" type="submit" disabled={busy}>
            {busy ? "Opening..." : forgot ? "Reset and open" : "Unlock"}
          </Button>
          <Button onClick={() => setForgot(!forgot)}>
            {forgot ? "Use master password" : "Forgot it?"}
          </Button>
        </div>
      </form>
    </Section>
  );
}

function Open({ locksIn }: { locksIn: number }) {
  const accounts = useQuery({
    queryKey: ["accounts-overview"],
    queryFn: vaultApi.accounts,
  });
  const [pick, setPick] = useState<AccountRow | null>(null);
  const [panel, setPanel] = useState<"" | "import" | "gen" | "master">("");
  const [title, setTitle] = useState("");
  const [check, setCheck] = useState("");
  const { run, error, busy } = useAction();
  const list = accounts.data ?? [];

  async function add(e: FormEvent) {
    e.preventDefault();
    if (!title.trim()) return;
    const it = await run(() =>
      lifeApi.save(null, {
        module: "accounts",
        type: "account",
        title: title.trim(),
        data: {},
      }),
    );
    setTitle("");
    if (it)
      setPick({
        id: it.id,
        title: it.title,
        url: null,
        importance: null,
        twofa: null,
        has_password: false,
        flags: null,
        needs_2fa: false,
        unused: false,
        old_password: false,
      });
  }

  async function runCheck() {
    const r = await run(vaultApi.check);
    if (!r) return;
    const parts = [
      `${r.checked} checked`,
      `${r.weak} weak`,
      `${r.reused} reused`,
      r.leak_checked ? `${r.leaked} found in leaks` : "leak check offline",
    ];
    setCheck(
      `${parts.join(", ")}. ${r.tasks ? `${r.tasks} new "Change password" tasks.` : "No new tasks."}`,
    );
  }

  return (
    <>
      <p className="-mt-4 text-sm text-slate-400">
        Open. Locks after {Math.max(1, Math.ceil(locksIn / 60))} min idle.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button onClick={runCheck} disabled={busy}>
          {busy ? "Checking..." : "Check passwords"}
        </Button>
        <Button onClick={() => setPanel(panel === "import" ? "" : "import")}>
          Import
        </Button>
        <Button onClick={() => setPanel(panel === "gen" ? "" : "gen")}>
          Generator
        </Button>
        <Button onClick={() => setPanel(panel === "master" ? "" : "master")}>
          Master password
        </Button>
        <Button onClick={() => run(vaultApi.lock)}>Lock</Button>
      </div>
      {check && <p className="rounded-lg bg-slate-900 p-3 text-sm">{check}</p>}
      <ErrorText error={error} />
      {panel === "import" && <ImportCard />}
      {panel === "gen" && <Generator />}
      {panel === "master" && <ChangeMaster onDone={() => setPanel("")} />}
      <Section title={`Accounts (${list.length})`}>
        <form onSubmit={add} className="flex gap-2">
          <input
            className={field}
            placeholder="Add an account, like Gmail"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
          />
          <Button type="submit">Add</Button>
        </form>
        {list.length === 0 && (
          <p className="text-sm text-slate-400">
            No accounts yet. Add one, or import from Chrome or Firefox.
          </p>
        )}
        <ul className="divide-y divide-slate-800">
          {list.map((a) => (
            <li key={a.id}>
              <button
                className="flex w-full items-center gap-3 py-2 text-left hover:bg-slate-900"
                onClick={() => setPick(a)}
              >
                <span className="font-medium">{a.title}</span>
                {a.importance && (
                  <span className="text-xs text-slate-500">{a.importance}</span>
                )}
                <span className="ml-auto flex flex-wrap justify-end gap-1">
                  <AccountBadges a={a} />
                </span>
              </button>
            </li>
          ))}
        </ul>
      </Section>
      {pick && (
        <Modal title={pick.title} onClose={() => setPick(null)}>
          <LoginCard accountId={pick.id} />
        </Modal>
      )}
    </>
  );
}

/** Small flags next to an account. Only problems get color. */
export function AccountBadges({ a }: { a: AccountRow }) {
  const bad: string[] = [];
  const meh: string[] = [];
  if (a.flags?.leaked) bad.push("Leaked");
  if (a.flags?.reused) bad.push("Reused");
  if (a.flags?.weak) bad.push("Weak");
  if (a.needs_2fa) meh.push("Turn on 2FA");
  if (a.old_password) meh.push("Old password");
  if (a.unused) meh.push("Unused 2+ yrs");
  if (!a.has_password) meh.push("No login saved");
  return (
    <>
      {bad.map((b) => (
        <span
          key={b}
          className="rounded bg-accent/20 px-2 py-0.5 text-xs text-accent"
        >
          {b}
        </span>
      ))}
      {meh.map((b) => (
        <span
          key={b}
          className="rounded bg-slate-800 px-2 py-0.5 text-xs text-slate-300"
        >
          {b}
        </span>
      ))}
    </>
  );
}

/**
 * Shows, copies, edits, or deletes one account's login. Used on the
 * Passwords screen and on an account's page.
 */
export function LoginCard({ accountId }: { accountId: string }) {
  const [login, setLogin] = useState<Login | null>(null);
  const [edit, setEdit] = useState<Login | null>(null);
  const [ask, setAsk] = useState<null | ((m: string) => Promise<void>)>(null);
  const [master, setMaster] = useState("");
  const [note, setNote] = useState("");
  const { run, error, setError, busy } = useAction();

  /** Runs f. If the vault wants the master password again, asks, then retries. */
  async function guarded(f: (m?: string) => Promise<void>) {
    setError("");
    try {
      await f();
    } catch (x) {
      if (String(x) === NEEDS_CONFIRM) setAsk(() => f);
      else setError(String(x));
    }
  }

  const show = () =>
    guarded(async (m) => {
      const l = await vaultApi.reveal(accountId, m);
      setLogin(l ?? { username: "", password: "", notes: "" });
      if (!l) setNote("No login saved yet.");
    });
  const copy = (f: "username" | "password") =>
    guarded(async (m) => {
      await vaultApi.copy(accountId, f, m);
      setNote(
        f === "password"
          ? "Password copied. It clears in 30 seconds."
          : "Username copied.",
      );
    });

  async function save() {
    if (!edit) return;
    const ok = await run(() => vaultApi.save(accountId, edit));
    if (ok !== undefined) {
      setLogin(edit);
      setEdit(null);
      setNote("Saved.");
    }
  }

  async function remove() {
    if (
      !window.confirm(
        "Delete this saved login? The account stays on your list.",
      )
    )
      return;
    await run(() => vaultApi.remove(accountId));
    setLogin(null);
    setNote("Login deleted.");
  }

  if (ask)
    return (
      <form
        className="space-y-3"
        onSubmit={async (e) => {
          e.preventDefault();
          const f = ask;
          setAsk(null);
          await guarded(() => f(master));
          setMaster("");
        }}
      >
        <p className="text-sm text-slate-300">
          Type your master password to show or copy this.
        </p>
        <input
          type="password"
          className={field}
          value={master}
          onChange={(e) => setMaster(e.target.value)}
          autoFocus
        />
        <Button kind="primary" type="submit">
          Confirm
        </Button>
      </form>
    );

  if (edit)
    return (
      <div className="space-y-3">
        <Field label="Username or email">
          <input
            className={field}
            value={edit.username}
            onChange={(e) => setEdit({ ...edit, username: e.target.value })}
          />
        </Field>
        <Field label="Password">
          <div className="flex gap-2">
            <input
              className={`${field} font-mono`}
              value={edit.password}
              onChange={(e) => setEdit({ ...edit, password: e.target.value })}
            />
            <Button
              onClick={async () =>
                setEdit({
                  ...edit,
                  password: await vaultApi.generate(DEFAULT_GEN),
                })
              }
            >
              New
            </Button>
          </div>
        </Field>
        <Field label="Notes (security answers, PINs)">
          <textarea
            className={field}
            rows={3}
            value={edit.notes}
            onChange={(e) => setEdit({ ...edit, notes: e.target.value })}
          />
        </Field>
        <ErrorText error={error} />
        <div className="flex gap-2">
          <Button kind="primary" onClick={save} disabled={busy}>
            Save
          </Button>
          <Button onClick={() => setEdit(null)}>Cancel</Button>
        </div>
      </div>
    );

  return (
    <div className="space-y-3">
      {login && (
        <dl className="space-y-1 rounded-lg bg-slate-900 p-3 text-sm">
          <div>
            <dt className="text-xs text-slate-500">Username</dt>
            <dd className="select-all">{login.username || "None"}</dd>
          </div>
          <div>
            <dt className="text-xs text-slate-500">Password</dt>
            <dd className="select-all font-mono">{login.password || "None"}</dd>
          </div>
          {login.notes && (
            <div>
              <dt className="text-xs text-slate-500">Notes</dt>
              <dd className="whitespace-pre-wrap">{login.notes}</dd>
            </div>
          )}
        </dl>
      )}
      <div className="flex flex-wrap gap-2">
        {login ? (
          <Button onClick={() => setLogin(null)}>Hide</Button>
        ) : (
          <Button onClick={show}>Show</Button>
        )}
        <Button onClick={() => copy("username")}>Copy username</Button>
        <Button onClick={() => copy("password")}>Copy password</Button>
        <Button
          onClick={() =>
            guarded(async (m) => {
              const l = await vaultApi.reveal(accountId, m);
              setEdit(l ?? { username: "", password: "", notes: "" });
            })
          }
        >
          Edit
        </Button>
        {login && (login.username || login.password) && (
          <Button onClick={remove}>Delete login</Button>
        )}
      </div>
      {note && <p className="text-sm text-slate-400">{note}</p>}
      <ErrorText error={error} />
    </div>
  );
}

const DEFAULT_GEN: GenOptions = {
  length: 20,
  upper: true,
  lower: true,
  digits: true,
  symbols: true,
};

function Generator() {
  const [o, setO] = useState<GenOptions>(DEFAULT_GEN);
  const [pw, setPw] = useState("");
  const { run, error } = useAction();
  const flag = (k: keyof GenOptions, label: string) => (
    <label className="flex items-center gap-1 text-sm">
      <input
        type="checkbox"
        checked={Boolean(o[k])}
        onChange={(e) => setO({ ...o, [k]: e.target.checked })}
      />{" "}
      {label}
    </label>
  );
  return (
    <Section title="Password generator">
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2 text-sm">
          Length
          <input
            type="number"
            min={8}
            max={128}
            className={field.replace("w-full", "w-20")}
            value={o.length}
            onChange={(e) => setO({ ...o, length: Number(e.target.value) })}
          />
        </label>
        {flag("upper", "A-Z")}
        {flag("lower", "a-z")}
        {flag("digits", "0-9")}
        {flag("symbols", "!@#")}
        <Button
          onClick={async () =>
            setPw((await run(() => vaultApi.generate(o))) ?? "")
          }
        >
          Make one
        </Button>
      </div>
      {pw && (
        <p className="select-all rounded-lg bg-slate-900 p-3 font-mono">{pw}</p>
      )}
      <ErrorText error={error} />
    </Section>
  );
}

function ImportCard() {
  const [del, setDel] = useState(true);
  const [msg, setMsg] = useState("");
  const { run, error, busy } = useAction();

  async function pick() {
    const p = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Password export", extensions: ["csv"] }],
    });
    if (typeof p !== "string") return;
    if (
      del &&
      !window.confirm(
        "After importing, the CSV file will be wiped and deleted. Continue?",
      )
    )
      return;
    const r = await run(() => vaultApi.importCsv(p, del));
    if (!r) return;
    const { added, updated, unchanged } = r.result;
    setMsg(
      `${added} added, ${updated} updated, ${unchanged} already saved. ` +
        (r.deleted
          ? "The CSV is deleted. Also empty your Recycle Bin and check Downloads for other copies."
          : "The CSV is still on disk. Delete it soon. It has every password in plain text."),
    );
  }

  return (
    <Section title="Import from Chrome, Google, or Firefox">
      <p className="text-sm text-slate-300">
        Chrome: Settings, Passwords, Export. Google: passwords.google.com,
        Settings, Export. Firefox: about:logins, menu, Export. Then pick the CSV
        here.
      </p>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={del}
          onChange={(e) => setDel(e.target.checked)}
        />{" "}
        Wipe and delete the CSV after import
      </label>
      <Button onClick={pick} disabled={busy}>
        {busy ? "Importing..." : "Pick CSV file"}
      </Button>
      {msg && <p className="text-sm">{msg}</p>}
      <ErrorText error={error} />
    </Section>
  );
}

function ChangeMaster({ onDone }: { onDone: () => void }) {
  const [old, setOld] = useState("");
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const { run, error, setError, busy } = useAction();
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (a.length < MIN_MASTER)
      return setError(`Use at least ${MIN_MASTER} characters.`);
    if (a !== b) return setError("The new passwords don't match.");
    const ok = await run(() => vaultApi.changeMaster(old, a));
    if (ok !== undefined) onDone();
  }
  return (
    <Section title="Change master password">
      <form onSubmit={submit} className="space-y-3">
        <Field label="Current">
          <input
            type="password"
            className={field}
            value={old}
            onChange={(e) => setOld(e.target.value)}
          />
        </Field>
        <Field label="New">
          <input
            type="password"
            className={field}
            value={a}
            onChange={(e) => setA(e.target.value)}
          />
        </Field>
        <Field label="New again">
          <input
            type="password"
            className={field}
            value={b}
            onChange={(e) => setB(e.target.value)}
          />
        </Field>
        <p className="text-xs text-slate-500">
          Your recovery key keeps working.
        </p>
        <ErrorText error={error} />
        <Button kind="primary" type="submit" disabled={busy}>
          Change
        </Button>
      </form>
    </Section>
  );
}

/** On an account's page: login tools if the vault is open, else a pointer. */
export function AccountPanel({ accountId }: { accountId: string }) {
  const s = useVaultStatus().data;
  if (!s) return null;
  if (!s.unlocked)
    return (
      <p className="rounded-lg bg-slate-900 p-3 text-sm text-slate-400">
        {s.exists
          ? "Unlock the vault on the Passwords screen to see this login."
          : "Set up the vault on the Passwords screen to save logins."}
      </p>
    );
  return <LoginCard accountId={accountId} />;
}
