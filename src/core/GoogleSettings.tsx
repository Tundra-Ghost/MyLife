// Settings section: connect Google Calendar (two-way sync).
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { errorText } from "./api";
import { googleApi } from "./googleApi";
import { formatDay, formatTime } from "./time";
import { localDate } from "./capture/parse";
import { Button, Section, useRefresh } from "./ui";

const input = "w-full rounded-lg bg-slate-950 px-3 py-2 text-sm outline-none ring-1 ring-slate-700 focus:ring-brand";

export function GoogleSettings() {
  // While sign-in is open in the browser, check every 2 seconds.
  const info = useQuery({
    queryKey: ["google"],
    queryFn: googleApi.info,
    refetchInterval: (q) => (q.state.data?.connect.state === "waiting" ? 2000 : false),
  });
  const refresh = useRefresh();
  const [id, setId] = useState("");
  const [secret, setSecret] = useState("");
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  async function run(f: () => Promise<unknown>) {
    setError("");
    setNote("");
    try {
      await f();
      refresh();
    } catch (e) {
      setError(errorText(e));
    }
  }

  const d = info.data;
  if (!d) return null;
  const showClient = !d.has_client || editing;

  return (
    <Section title="Google Calendar">
      <p className="text-sm text-slate-400">Two-way sync with your main Google calendar. Runs every 5 minutes.</p>
      {showClient && (
        <div className="space-y-2 rounded-lg bg-slate-900 p-3 text-sm">
          <p className="text-slate-300">One-time setup. Google needs a free login key for apps like MyLife.</p>
          <ol className="list-decimal space-y-1 pl-5 text-slate-400">
            <li>Go to console.cloud.google.com and make a project.</li>
            <li>Turn on the Google Calendar API (and Gmail API for email).</li>
            <li>Under Google Auth Platform, set it up as External and add yourself as a test user.</li>
            <li>Under Clients, create a client of type Desktop app.</li>
            <li>Paste its client ID and secret here.</li>
          </ol>
          <input className={input} placeholder="Client ID" value={id} onChange={(e) => setId(e.target.value)} />
          <input className={input} type="password" placeholder="Client secret" value={secret} onChange={(e) => setSecret(e.target.value)} />
          <p className="text-xs text-slate-500">Saved in Windows Credential Manager, not in MyLife's files.</p>
          <div className="flex gap-2">
            <Button
              kind="primary"
              disabled={!id || !secret}
              onClick={() =>
                run(async () => {
                  await googleApi.saveClient(id, secret);
                  setId("");
                  setSecret("");
                  setEditing(false);
                })
              }
            >
              Save
            </Button>
            {editing && <Button onClick={() => setEditing(false)}>Cancel</Button>}
          </div>
        </div>
      )}
      {d.has_client && !editing && (
        <div className="space-y-2 text-sm">
          <div>
            <span className="text-slate-500">Status: </span>
            {d.connect.state === "waiting"
              ? "Waiting for you to sign in in the browser..."
              : d.connected && d.calendar
                ? "Connected"
                : "Not connected"}
          </div>
          {d.connected && (
            <div>
              <span className="text-slate-500">Last sync: </span>
              {d.last_sync_at ? `${formatDay(localDate(new Date(d.last_sync_at)))} ${formatTime(d.last_sync_at)}` : "Not yet"}
            </div>
          )}
          {d.last_error && <p className="text-accent">{d.last_error}</p>}
          {d.connect.state === "failed" && <p className="text-accent">{d.connect.message}</p>}
          <div className="flex flex-wrap gap-2">
            {(!d.connected || !d.calendar) && (
              <Button kind="primary" onClick={() => run(() => googleApi.connect(false))} disabled={d.connect.state === "waiting"}>
                Connect
              </Button>
            )}
            {d.connected && d.calendar && (
              <>
                <Button
                  kind="primary"
                  onClick={() =>
                    run(async () => {
                      const r = await googleApi.syncNow();
                      setNote(`Synced. Sent ${r.pushed}, got ${r.pulled}.`);
                    })
                  }
                >
                  Sync now
                </Button>
                <Button
                  onClick={() => {
                    if (window.confirm("Disconnect Google? Events already synced stay in MyLife.")) run(googleApi.disconnect);
                  }}
                >
                  Disconnect
                </Button>
              </>
            )}
            <Button onClick={() => setEditing(true)}>Change login key</Button>
          </div>
          {note && <p className="text-slate-400">{note}</p>}
        </div>
      )}
      {error && <p className="text-sm text-accent">{error}</p>}
    </Section>
  );
}
