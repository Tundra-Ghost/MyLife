// Weather and "nothing happened" rules, plus plain-English rules with the
// optional local AI. Every AI rule is shown to you before it's saved.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api, type Rule } from "./api";
import { aiApi } from "./ai";
import { Button, ErrorText, field, Section, useAction } from "./ui";

const KINDS = [
  { id: "freeze", label: "Low drops to (°F)", def: 28, type: "weather" },
  {
    id: "snow_in",
    label: "Snow of at least (inches)",
    def: 6,
    type: "weather",
  },
  { id: "heat", label: "High reaches (°F)", def: 80, type: "weather" },
  { id: "workout", label: "No workout for (days)", def: 7, type: "pattern" },
  { id: "chore", label: "No chores done for (days)", def: 4, type: "pattern" },
  { id: "habit", label: "No habit checks for (days)", def: 3, type: "pattern" },
];

/** Plain words for a rule's trigger. */
export function triggerText(r: Rule): string {
  const t = r.trigger as Record<string, unknown>;
  if (t.type === "weather") {
    const n = t.threshold ?? "";
    return t.condition === "snow_in"
      ? `When ${n || 6}+ inches of snow is forecast`
      : t.condition === "heat"
        ? `When the high reaches ${n || 80}°F`
        : `When the low drops to ${n || 28}°F`;
  }
  if (t.type === "pattern")
    return `When no ${t.item_type} for ${t.absent_days} days`;
  if (t.type === "time")
    return `On a schedule (${String(t.rrule ?? t.at ?? "")})`;
  return String(t.type);
}

function actionText(r: Rule): string {
  return r.actions
    .map((a) =>
      a.type === "create_task"
        ? `make task "${String(a.title ?? r.name)}"`
        : `remind "${String(a.text ?? r.name)}"`,
    )
    .join(", then ");
}

export function SmartRules() {
  const ai = useQuery({ queryKey: ["ai"], queryFn: aiApi.get });
  const [kind, setKind] = useState(KINDS[0]);
  const [n, setN] = useState(String(KINDS[0].def));
  const [text, setText] = useState("");
  const [task, setTask] = useState(false);
  const [sentence, setSentence] = useState("");
  const [draft, setDraft] = useState<Rule | null>(null);
  const { run, error, setError, busy } = useAction();

  async function add() {
    const v = Number(n);
    if (!text.trim()) return setError("Say what to remind you.");
    if (!Number.isFinite(v) || v <= 0) return setError("Use a number above 0.");
    const trigger =
      kind.type === "weather"
        ? { type: "weather", condition: kind.id, threshold: v }
        : { type: "pattern", item_type: kind.id, absent_days: Math.round(v) };
    const action = task
      ? { type: "create_task", title: text.trim() }
      : { type: "notify", text: text.trim() };
    const ok = await run(() =>
      api.createRule({
        name: text.trim(),
        trigger,
        conditions: [],
        actions: [action],
        max_ladder: 2,
      }),
    );
    if (ok) setText("");
  }

  async function ask() {
    if (!sentence.trim()) return;
    const r = await run(() => aiApi.rule(sentence));
    if (r) setDraft(r);
  }

  return (
    <>
      <Section title="When something happens">
        <div className="space-y-2">
          <div className="flex flex-wrap gap-2">
            <select
              className={field.replace("w-full", "w-auto")}
              value={kind.id}
              onChange={(e) => {
                const k =
                  KINDS.find((x) => x.id === e.target.value) ?? KINDS[0];
                setKind(k);
                setN(String(k.def));
              }}
            >
              {KINDS.map((k) => (
                <option key={k.id} value={k.id}>
                  {k.label}
                </option>
              ))}
            </select>
            <input
              className={field.replace("w-full", "w-20")}
              type="number"
              value={n}
              onChange={(e) => setN(e.target.value)}
            />
          </div>
          <input
            className={field}
            placeholder="Then remind me to... (Plug in the truck)"
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
          <label className="flex items-center gap-2 text-sm text-slate-400">
            <input
              type="checkbox"
              checked={task}
              onChange={(e) => setTask(e.target.checked)}
            />{" "}
            Make it a task instead
          </label>
          <Button onClick={add}>Add rule</Button>
          <p className="text-xs text-slate-500">
            Weather rules need weather turned on in Settings.
          </p>
        </div>
      </Section>

      {ai.data?.on && (
        <Section title="Say it in plain English">
          <div className="flex gap-2">
            <input
              className={field}
              placeholder="Remind me to take out the trash every Tuesday at 7 PM"
              value={sentence}
              onChange={(e) => setSentence(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && ask()}
            />
            <Button onClick={ask} disabled={busy}>
              {busy ? "Thinking..." : "Make rule"}
            </Button>
          </div>
          {draft && (
            <div className="space-y-2 rounded-lg bg-slate-900 p-3 text-sm">
              <p className="font-medium">{draft.name}</p>
              <p className="text-slate-400">
                {triggerText(draft)}: {actionText(draft)}.
              </p>
              <div className="flex gap-2">
                <Button
                  kind="primary"
                  onClick={async () => {
                    if (
                      await run(() =>
                        api.createRule({ ...draft, conditions: [] }),
                      )
                    ) {
                      setDraft(null);
                      setSentence("");
                    }
                  }}
                >
                  Save it
                </Button>
                <Button onClick={() => setDraft(null)}>Not right</Button>
              </div>
            </div>
          )}
        </Section>
      )}
      <ErrorText error={error} />
    </>
  );
}
