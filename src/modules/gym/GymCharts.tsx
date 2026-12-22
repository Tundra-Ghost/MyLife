// Progress you can see (spec): attendance per week and lift numbers.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Bar, BarChart, CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Section, field } from "../../core/ui";
import { formatDay } from "../../core/time";
import { gymApi } from "./api";

const axis = { stroke: "#64748b", fontSize: 12 };
const tip = { contentStyle: { background: "#0f172a", border: "1px solid #334155", borderRadius: 8 }, labelStyle: { color: "#cbd5e1" } };

export function GymCharts() {
  const stats = useQuery({ queryKey: ["gym-stats"], queryFn: gymApi.stats });
  const [ex, setEx] = useState("");
  const pick = ex || stats.data?.exercises[0]?.id || "";
  const lift = useQuery({ queryKey: ["gym-lift", pick], queryFn: () => gymApi.liftHistory(pick), enabled: !!pick });
  if (!stats.data) return null;
  const att = stats.data.attendance.map((a) => ({ ...a, label: formatDay(a.week).replace(/^\w+, /, "") }));

  return (
    <Section title="Progress">
      <div className="rounded-xl bg-slate-900 p-4">
        <div className="mb-2 text-sm text-slate-400">Visits per week (last 12 weeks)</div>
        <div className="h-40">
          <ResponsiveContainer>
            <BarChart data={att}>
              <CartesianGrid stroke="#1e293b" vertical={false} />
              <XAxis dataKey="label" {...axis} />
              <YAxis allowDecimals={false} width={24} {...axis} />
              <Tooltip {...tip} cursor={{ fill: "#1e293b" }} />
              <Bar dataKey="done" name="Visits" fill="#14b8a6" radius={[4, 4, 0, 0]} />
            </BarChart>
          </ResponsiveContainer>
        </div>
      </div>
      {stats.data.exercises.length > 0 && (
        <div className="space-y-2 rounded-xl bg-slate-900 p-4">
          <select className={field} value={pick} onChange={(e) => setEx(e.target.value)}>
            {stats.data.exercises.map((e) => (
              <option key={e.id} value={e.id}>
                {e.name}
              </option>
            ))}
          </select>
          <div className="h-40">
            <ResponsiveContainer>
              <LineChart data={(lift.data ?? []).map((p) => ({ ...p, label: formatDay(p.date).replace(/^\w+, /, "") }))}>
                <CartesianGrid stroke="#1e293b" vertical={false} />
                <XAxis dataKey="label" {...axis} />
                <YAxis width={36} {...axis} />
                <Tooltip {...tip} />
                <Line type="monotone" dataKey="top_weight" name="Top weight (lb)" stroke="#14b8a6" strokeWidth={2} dot />
              </LineChart>
            </ResponsiveContainer>
          </div>
        </div>
      )}
    </Section>
  );
}
