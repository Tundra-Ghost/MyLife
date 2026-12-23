// Settings for weather (NWS) and phone push (ntfy).
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useQuery } from "@tanstack/react-query";
import { getTheme, setTheme, type Theme } from "./theme";
import { Button, ErrorText, Field, field, Section, useAction } from "./ui";

export interface Period {
  name: string;
  start: string;
  day: boolean;
  temp_f: number;
  short: string;
  detail: string;
}

export interface Forecast {
  settings: {
    on: boolean;
    lat: number;
    lon: number;
    fetched_at: string | null;
    error: string | null;
  };
  periods: Period[];
  line: string | null;
}

export const weatherApi = {
  get: () => invoke<Forecast>("weather_get"),
  save: (on: boolean, lat: number, lon: number) =>
    invoke<void>("weather_save", { on, lat, lon }),
  refresh: () => invoke<number>("weather_refresh"),
};

/** One line of weather for Today and the daily brief. Hidden when off. */
export function WeatherLine() {
  const w = useQuery({ queryKey: ["weather"], queryFn: weatherApi.get });
  if (!w.data?.settings.on || !w.data.line) return null;
  return <p className="text-sm text-slate-400">{w.data.line}</p>;
}

export function WeatherSettings() {
  const w = useQuery({ queryKey: ["weather"], queryFn: weatherApi.get });
  const [lat, setLat] = useState("");
  const [lon, setLon] = useState("");
  const { run, error, setError, busy } = useAction();
  const s = w.data?.settings;
  useEffect(() => {
    if (s) {
      setLat(String(s.lat));
      setLon(String(s.lon));
    }
  }, [s]);
  if (!s) return null;

  async function save(on: boolean) {
    const a = Number(lat);
    const b = Number(lon);
    if (!Number.isFinite(a) || !Number.isFinite(b))
      return setError("Use numbers like 61.2181 and -149.9003.");
    await run(() => weatherApi.save(on, a, b));
    if (on) await run(weatherApi.refresh);
  }

  return (
    <Section title="Weather">
      <p className="text-sm text-slate-400">
        From the National Weather Service. Warns about the first hard freeze
        (with a Winterize task), heavy snow, and heat. Only your location is
        sent.
      </p>
      <div className="flex gap-2">
        <Field label="Latitude">
          <input
            className={field}
            value={lat}
            onChange={(e) => setLat(e.target.value)}
          />
        </Field>
        <Field label="Longitude">
          <input
            className={field}
            value={lon}
            onChange={(e) => setLon(e.target.value)}
          />
        </Field>
      </div>
      {w.data?.line && <p className="text-sm">{w.data.line}</p>}
      {s.error && <p className="text-sm text-accent">{s.error}</p>}
      <ErrorText error={error} />
      <div className="flex gap-2">
        {s.on ? (
          <>
            <Button onClick={() => save(true)} disabled={busy}>
              {busy ? "Checking..." : "Save and refresh"}
            </Button>
            <Button onClick={() => save(false)}>Turn off</Button>
          </>
        ) : (
          <Button onClick={() => save(true)}>Turn on</Button>
        )}
      </div>
    </Section>
  );
}

/** US holidays on the calendar, from Nager.Date. On by default. */
export function HolidaysCard() {
  const h = useQuery({
    queryKey: ["holidays"],
    queryFn: () => invoke<boolean>("holidays_get"),
  });
  const { run, error, busy } = useAction();
  if (h.data === undefined) return null;
  async function set(on: boolean) {
    await run(() => invoke<number>("holidays_set", { on }));
    void h.refetch();
  }
  return (
    <Section title="Holidays">
      <p className="text-sm text-slate-400">
        US holidays show on your calendar. They stay in MyLife and are not
        sent to Google.
      </p>
      <ErrorText error={error} />
      <Button onClick={() => set(!h.data)} disabled={busy}>
        {h.data ? "Turn off" : "Turn on"}
      </Button>
    </Section>
  );
}

interface PushSettings {
  on: boolean;
  server: string;
  topic: string | null;
  error: string | null;
}

export function PushSettingsCard() {
  const p = useQuery({
    queryKey: ["push"],
    queryFn: () => invoke<PushSettings>("push_get"),
  });
  const [server, setServer] = useState("");
  const [msg, setMsg] = useState("");
  const { run, error, busy } = useAction();
  const s = p.data;
  useEffect(() => {
    if (s) setServer(s.server);
  }, [s]);
  if (!s) return null;

  return (
    <Section title="Phone alerts">
      <p className="text-sm text-slate-400">
        Get reminders on your phone with the free ntfy app. Health and account
        reminders show only "Health reminder" on the phone.
      </p>
      {s.on && s.topic && (
        <div className="rounded-lg bg-slate-900 p-3 text-sm">
          In the ntfy app, tap +, then subscribe to this topic:
          <p className="mt-1 select-all font-mono text-base">{s.topic}</p>
          <p className="mt-1 text-xs text-slate-500">
            Treat it like a password. Anyone with it can read your alerts.
          </p>
        </div>
      )}
      <Field label="Server">
        <input
          className={field}
          value={server}
          onChange={(e) => setServer(e.target.value)}
        />
      </Field>
      {s.error && <p className="text-sm text-accent">{s.error}</p>}
      {msg && <p className="text-sm">{msg}</p>}
      <ErrorText error={error} />
      <div className="flex flex-wrap gap-2">
        {s.on ? (
          <>
            <Button
              onClick={async () =>
                (await run(() => invoke("push_test"))) !== undefined &&
                setMsg("Test sent. Check your phone.")
              }
              disabled={busy}
            >
              Send a test
            </Button>
            <Button
              onClick={() =>
                run(() => invoke("push_save", { on: true, server }))
              }
            >
              Save
            </Button>
            <Button
              onClick={() =>
                window.confirm(
                  "Make a new topic? Your phone stops getting alerts until you subscribe to the new one.",
                ) && run(() => invoke("push_new_topic"))
              }
            >
              New topic
            </Button>
            <Button
              onClick={() =>
                run(() => invoke("push_save", { on: false, server }))
              }
            >
              Turn off
            </Button>
          </>
        ) : (
          <Button
            onClick={() => run(() => invoke("push_save", { on: true, server }))}
          >
            Turn on
          </Button>
        )}
      </div>
    </Section>
  );
}

export function AiSettingsCard() {
  const a = useQuery({
    queryKey: ["ai"],
    queryFn: () =>
      invoke<{ on: boolean; url: string; model: string }>("ai_get"),
  });
  const [url, setUrl] = useState("");
  const [model, setModel] = useState("");
  const { run, error } = useAction();
  const s = a.data;
  useEffect(() => {
    if (s) {
      setUrl(s.url);
      setModel(s.model);
    }
  }, [s]);
  if (!s) return null;
  const save = (on: boolean) =>
    run(() => invoke("ai_save", { on, url, model }));
  return (
    <Section title="Local AI (optional)">
      <p className="text-sm text-slate-400">
        Uses Ollama on this PC for "Break it down", plain-English rules, and a
        weekly note. It never sees health, money, passwords, or accounts. Needs
        about 8 GB of free RAM.
      </p>
      <div className="flex gap-2">
        <Field label="Ollama address">
          <input
            className={field}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
          />
        </Field>
        <Field label="Model">
          <input
            className={field}
            value={model}
            onChange={(e) => setModel(e.target.value)}
          />
        </Field>
      </div>
      <ErrorText error={error} />
      <div className="flex gap-2">
        {s.on ? (
          <>
            <Button onClick={() => save(true)}>Save</Button>
            <Button onClick={() => save(false)}>Turn off</Button>
          </>
        ) : (
          <Button onClick={() => save(true)}>Turn on</Button>
        )}
      </div>
    </Section>
  );
}

export function ThemeCard() {
  const [t, setT] = useState<Theme>(getTheme());
  return (
    <Section title="Look">
      <div className="flex gap-2">
        {(["dark", "light"] as Theme[]).map((x) => (
          <button
            key={x}
            onClick={() => {
              setTheme(x);
              setT(x);
            }}
            className={`rounded-lg px-4 py-2 text-sm ${t === x ? "bg-brand text-slate-950" : "bg-slate-800"}`}
          >
            {x === "dark" ? "Dark" : "Light"}
          </button>
        ))}
      </div>
    </Section>
  );
}
