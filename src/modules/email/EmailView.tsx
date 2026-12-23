// Email (Gmail): things found in your mail, three-pile triage, replies
// you're waiting on, and newsletter cleanup. Reads headers and previews only.
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  ErrorText,
  Section,
  ShortList,
  useAction,
} from "../../core/ui";
import { googleApi } from "../../core/googleApi";
import { formatDay } from "../../core/time";
import { usd } from "../money/money";

interface Mail {
  id: string;
  thread_id: string;
  from: string;
  subject: string;
  snippet: string;
  date: string;
  unread: boolean;
}
interface Find {
  msg_id: string;
  kind: string;
  sender: string;
  subject: string;
  amount_cents: number | null;
  date_on: string | null;
}
interface Sender {
  name: string;
  address: string;
  count: number;
  can_unsubscribe: boolean;
}
interface Waiting {
  thread_id: string;
  subject: string;
  since: string;
}

const emailApi = {
  status: () =>
    invoke<{ connected: boolean; error: string | null }>("email_status"),
  inbox: () => invoke<Mail[]>("email_inbox"),
  triage: (m: Mail, pile: "act" | "later" | "archive" | "wait") =>
    invoke<void>("email_triage", {
      id: m.id,
      threadId: m.thread_id,
      subject: m.subject,
      pile,
    }),
  finds: () => invoke<Find[]>("email_finds"),
  addFind: (msgId: string) => invoke<string>("email_find_add", { msgId }),
  dismissFind: (msgId: string) => invoke<void>("email_find_dismiss", { msgId }),
  waiting: () => invoke<Waiting[]>("email_waiting"),
  stopWaiting: (threadId: string) =>
    invoke<void>("email_stop_waiting", { threadId }),
  senders: () => invoke<Sender[]>("email_senders"),
  unsubscribe: (address: string) =>
    invoke<string>("email_unsubscribe", { address }),
  archiveFrom: (address: string) =>
    invoke<number>("email_archive_from", { address }),
  checkNow: () => invoke<number>("email_check_now"),
  open: (url: string) => invoke<void>("open_link", { url }),
};

const KIND: Record<string, string> = {
  bill: "Bill",
  receipt: "Receipt",
  shipping: "Package",
  booking: "Booking",
};
const TABS = ["Found", "Inbox", "Waiting", "Newsletters"] as const;

export function EmailView() {
  const status = useQuery({
    queryKey: ["email-status"],
    queryFn: emailApi.status,
  });
  const [tab, setTab] = useState<(typeof TABS)[number]>("Found");
  const { run, error } = useAction();
  const s = status.data;
  if (!s) return null;

  if (!s.connected)
    return (
      <div className="mx-auto max-w-2xl space-y-4">
        <h1 className="text-2xl font-semibold">Email</h1>
        <p className="text-sm text-slate-300">
          Connect Gmail to pull bills, receipts, packages, and bookings into
          MyLife, sort your inbox into three piles, and clean up newsletters.
          MyLife reads senders, subjects, and Gmail's short preview. It never
          sends or deletes mail.
        </p>
        <p className="text-sm text-slate-400">
          Set up Google in Settings first (the same login key as Calendar, with
          the Gmail API turned on).
        </p>
        <Button
          kind="primary"
          onClick={() => run(() => googleApi.connect(true))}
        >
          Connect Gmail
        </Button>
        <ErrorText error={error} />
      </div>
    );

  return (
    <div className="mx-auto max-w-2xl space-y-6">
      <div className="flex items-center gap-2">
        <h1 className="mr-auto text-2xl font-semibold">Email</h1>
        <Button onClick={() => run(emailApi.checkNow)}>Check now</Button>
      </div>
      {s.error && <p className="text-sm text-accent">{s.error}</p>}
      <ErrorText error={error} />
      <div className="flex gap-1">
        {TABS.map((t) => (
          <button
            key={t}
            onClick={() => setTab(t)}
            className={`rounded-lg px-3 py-1.5 text-sm ${tab === t ? "bg-slate-800" : "text-slate-400 hover:bg-slate-900"}`}
          >
            {t}
          </button>
        ))}
      </div>
      {tab === "Found" && <Finds />}
      {tab === "Inbox" && <Inbox />}
      {tab === "Waiting" && <WaitingList />}
      {tab === "Newsletters" && <Newsletters />}
    </div>
  );
}

function Finds() {
  const finds = useQuery({
    queryKey: ["email-finds"],
    queryFn: emailApi.finds,
  });
  const [msg, setMsg] = useState("");
  const { run, error } = useAction();
  return (
    <Section title="Found in your email">
      <p className="text-sm text-slate-400">
        Checked every 30 minutes. Add what's real, dismiss the rest.
      </p>
      {msg && <p className="text-sm">{msg}</p>}
      <ErrorText error={error} />
      <ShortList
        items={finds.data ?? []}
        empty={<p className="text-sm text-slate-500">Nothing new.</p>}
        render={(f) => (
          <div
            key={f.msg_id}
            className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2"
          >
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm font-medium">
                <span className="mr-2 text-xs text-slate-500">
                  {KIND[f.kind] ?? f.kind}
                </span>
                {f.sender}
                {f.amount_cents != null && ` · ${usd(f.amount_cents)}`}
                {f.date_on && ` · ${formatDay(f.date_on)}`}
              </div>
              <div className="truncate text-xs text-slate-400">{f.subject}</div>
            </div>
            <Button
              onClick={async () =>
                setMsg((await run(() => emailApi.addFind(f.msg_id))) ?? "")
              }
            >
              Add
            </Button>
            <Button onClick={() => run(() => emailApi.dismissFind(f.msg_id))}>
              Dismiss
            </Button>
          </div>
        )}
      />
    </Section>
  );
}

function Inbox() {
  const inbox = useQuery({
    queryKey: ["email-inbox"],
    queryFn: emailApi.inbox,
  });
  const { run, error, busy } = useAction();
  const pile = (m: Mail, p: "act" | "later" | "archive" | "wait") =>
    run(() => emailApi.triage(m, p));
  if (inbox.isLoading)
    return <p className="text-sm text-slate-400">Loading your inbox...</p>;
  if (inbox.error) return <ErrorText error={String(inbox.error)} />;
  return (
    <Section title="Sort your inbox">
      <p className="text-sm text-slate-400">
        Act makes a task. Waiting watches for a reply. Both then archive the
        email. Nothing is deleted.
      </p>
      <ErrorText error={error} />
      <ShortList
        items={inbox.data ?? []}
        empty={<p className="text-sm text-slate-500">Inbox is clear.</p>}
        render={(m) => (
          <div
            key={m.id}
            className="space-y-1 rounded-lg bg-slate-900 px-3 py-2"
          >
            <div className="flex items-baseline gap-2">
              <span
                className={`truncate text-sm ${m.unread ? "font-semibold" : ""}`}
              >
                {m.subject}
              </span>
            </div>
            <div className="truncate text-xs text-slate-500">
              {m.from} · {m.snippet}
            </div>
            <div className="flex flex-wrap gap-3 text-xs text-slate-400">
              {(["act", "wait", "later", "archive"] as const).map((p) => (
                <button
                  key={p}
                  disabled={busy}
                  className="hover:text-slate-100"
                  onClick={() => pile(m, p)}
                >
                  {
                    {
                      act: "Act",
                      wait: "Waiting on reply",
                      later: "Read later",
                      archive: "Archive",
                    }[p]
                  }
                </button>
              ))}
              <button
                className="hover:text-slate-100"
                onClick={() =>
                  run(() =>
                    emailApi.open(
                      `https://mail.google.com/mail/u/0/#all/${m.id}`,
                    ),
                  )
                }
              >
                Open
              </button>
            </div>
          </div>
        )}
      />
    </Section>
  );
}

function WaitingList() {
  const w = useQuery({
    queryKey: ["email-waiting"],
    queryFn: emailApi.waiting,
  });
  const { run } = useAction();
  return (
    <Section title="Waiting on a reply">
      <p className="text-sm text-slate-400">
        If nobody answers in 3 days, you get a reminder. A reply clears it.
      </p>
      <ShortList
        items={w.data ?? []}
        empty={<p className="text-sm text-slate-500">Nothing waiting.</p>}
        render={(x) => (
          <div
            key={x.thread_id}
            className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2 text-sm"
          >
            <span className="flex-1 truncate">{x.subject}</span>
            <span className="text-xs text-slate-500">
              since {formatDay(x.since.slice(0, 10))}
            </span>
            <Button
              onClick={() => run(() => emailApi.stopWaiting(x.thread_id))}
            >
              Stop
            </Button>
          </div>
        )}
      />
    </Section>
  );
}

function Newsletters() {
  const [list, setList] = useState<Sender[] | null>(null);
  const [msg, setMsg] = useState("");
  const { run, error, busy } = useAction();
  return (
    <Section title="Newsletters and lists">
      <p className="text-sm text-slate-400">
        Senders from the last 60 days, most mail first. Unsubscribe uses the
        sender's own link.
      </p>
      <Button
        onClick={async () => setList((await run(emailApi.senders)) ?? null)}
        disabled={busy}
      >
        {busy && !list ? "Scanning..." : list ? "Scan again" : "Scan senders"}
      </Button>
      {msg && <p className="text-sm">{msg}</p>}
      <ErrorText error={error} />
      {list && (
        <ShortList
          items={list}
          empty={
            <p className="text-sm text-slate-500">No newsletters found.</p>
          }
          render={(s) => (
            <div
              key={s.address}
              className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2 text-sm"
            >
              <div className="min-w-0 flex-1">
                <div className="truncate">{s.name}</div>
                <div className="truncate text-xs text-slate-500">
                  {s.count} emails · {s.address}
                </div>
              </div>
              {s.can_unsubscribe && (
                <Button
                  onClick={async () =>
                    setMsg(
                      (await run(() => emailApi.unsubscribe(s.address))) ?? "",
                    )
                  }
                >
                  Unsubscribe
                </Button>
              )}
              <Button
                onClick={async () => {
                  if (
                    !window.confirm(
                      `Archive every email from ${s.address} in your inbox? They stay in All Mail.`,
                    )
                  )
                    return;
                  const n = await run(() => emailApi.archiveFrom(s.address));
                  if (n !== undefined) setMsg(`Archived ${n}.`);
                }}
              >
                Archive all
              </Button>
            </div>
          )}
        />
      )}
    </Section>
  );
}
