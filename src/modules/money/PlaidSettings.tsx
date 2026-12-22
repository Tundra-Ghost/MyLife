// Bank links through Plaid. You bring your own free Plaid keys; they stay
// in Windows Credential Manager. Manual and CSV keep working either way.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, ErrorText, Field, Section, field, useAction } from "../../core/ui";
import { formatTime } from "../../core/time";
import { plaidApi, type PlaidEnv } from "./api";

export function PlaidSettings() {
  const s = useQuery({
    queryKey: ["plaid"],
    queryFn: plaidApi.status,
    // Check often while the browser step is open.
    refetchInterval: (q) => (q.state.data?.link.state === "waiting" ? 2000 : false),
  }).data;
  const [id, setId] = useState("");
  const [secret, setSecret] = useState("");
  const [env, setEnv] = useState<PlaidEnv>("production");
  const [editKeys, setEditKeys] = useState(false);
  const [confirm, setConfirm] = useState("");
  const { run, error, busy } = useAction();
  if (!s) return null;
  return (
    <Section title="Bank links (Plaid)">
      <div className="space-y-3 rounded-xl bg-slate-900 p-4 text-sm">
        {(!s.configured || editKeys) && (
          <>
            <ol className="list-decimal space-y-1 pl-5 text-slate-400">
              <li>Make a free account at dashboard.plaid.com (the Trial plan allows 10 banks).</li>
              <li>Open Developers, then Keys. Copy your client ID and secret.</li>
              <li>Paste them here. They are saved in Windows Credential Manager, not in MyLife's files.</li>
            </ol>
            <div className="grid grid-cols-3 gap-3">
              <Field label="Client ID">
                <input className={field} value={id} onChange={(e) => setId(e.target.value)} />
              </Field>
              <Field label="Secret">
                <input className={field} type="password" value={secret} onChange={(e) => setSecret(e.target.value)} />
              </Field>
              <Field label="Mode">
                <select className={field} value={env} onChange={(e) => setEnv(e.target.value as PlaidEnv)}>
                  <option value="production">Real banks</option>
                  <option value="sandbox">Test (sandbox)</option>
                </select>
              </Field>
            </div>
            <Button
              kind="primary"
              onClick={() =>
                run(() => plaidApi.saveKeys(id, secret, env)).then(() => {
                  setSecret("");
                  setEditKeys(false);
                })
              }
            >
              Save keys
            </Button>
          </>
        )}
        {s.configured && !editKeys && (
          <>
            {s.items.length === 0 && <p className="text-slate-400">No banks connected yet.</p>}
            {s.items.map((i) => (
              <div key={i.item_id} className="flex items-center justify-between gap-2">
                <span>{i.institution}</span>
                <div className="flex gap-2">
                  <Button onClick={() => run(() => plaidApi.connect(i.item_id))}>Reconnect</Button>
                  {confirm === i.item_id ? (
                    <Button kind="action" onClick={() => run(() => plaidApi.disconnect(i.item_id)).then(() => setConfirm(""))}>
                      Yes, disconnect
                    </Button>
                  ) : (
                    <Button onClick={() => setConfirm(i.item_id)}>Disconnect</Button>
                  )}
                </div>
              </div>
            ))}
            {confirm && <p className="text-xs text-slate-500">Its accounts switch to manual. Balances and transactions are kept.</p>}
            <div className="flex flex-wrap gap-2">
              <Button kind="primary" disabled={busy || s.link.state === "waiting"} onClick={() => run(() => plaidApi.connect(null))}>
                Connect a bank
              </Button>
              {s.items.length > 0 && <Button onClick={() => run(() => plaidApi.syncNow())}>Sync now</Button>}
              <Button onClick={() => setEditKeys(true)}>Change keys</Button>
            </div>
            {s.link.state === "waiting" && <p className="text-brand">Finish in your browser. MyLife is waiting for Plaid.</p>}
            {s.link.state === "done" && <p className="text-brand">Connected {s.link.institution}.</p>}
            {s.link.state === "failed" && <p className="text-accent">{s.link.message}</p>}
            <p className="text-xs text-slate-500">
              Syncs every 5 minutes while MyLife runs.
              {s.last_sync_at && ` Last sync ${formatTime(s.last_sync_at)}.`} APR, minimum, and due day may need typing in once from your statement.
            </p>
            {s.last_error && <p className="text-xs text-accent">{s.last_error}</p>}
          </>
        )}
        <ErrorText error={error} />
      </div>
    </Section>
  );
}
