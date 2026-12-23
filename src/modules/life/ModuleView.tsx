// One screen per life module (Home, Vehicles, Health...). The catalog says
// what kinds of items it has. Some modules get extra boards on top.
import { useEffect, useState } from "react";
import { useUi } from "../../core/store";
import { useQuery } from "@tanstack/react-query";
import { Button, Section } from "../../core/ui";
import { formatDay } from "../../core/time";
import { lifeApi, type LifeItem, type ModuleDef, type TypeDef } from "./api";
import { ItemEditor, useCatalog } from "./Fields";
import { ItemDetail } from "./ItemDetail";
import {
  AwayBanner,
  CheckInCard,
  HabitsBoard,
  MealPlanCard,
  MedsToday,
  NudgesCard,
  RentBoard,
  ShoppingCard,
} from "./Sections";
import { UpkeepEditor, UpkeepList } from "./Upkeep";
import { daysText, num, subtitle } from "./life";

function ItemCard({
  item,
  type,
  onOpen,
}: {
  item: LifeItem;
  type: TypeDef;
  onOpen: () => void;
}) {
  const next = item.dates[0];
  const sub = subtitle(item, type.fields);
  return (
    <button
      onClick={onOpen}
      className="rounded-xl bg-slate-900 p-4 text-left hover:bg-slate-800"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="font-medium">{item.title}</div>
        {item.due > 0 && (
          <span className="rounded bg-accent/15 px-2 py-0.5 text-xs text-accent">
            {item.due} due
          </span>
        )}
      </div>
      {sub && <div className="truncate text-sm text-slate-400">{sub}</div>}
      {item.meter && (
        <div className="text-xs text-slate-500">
          {num(item.meter.value)} {item.meter.unit} on{" "}
          {formatDay(item.meter.on)}
        </div>
      )}
      {next && (
        <div
          className={`text-xs ${next.days_left < 0 || next.soon ? "text-accent" : "text-slate-500"}`}
        >
          {next.label} {daysText(next.days_left)}
        </div>
      )}
    </button>
  );
}

function TypeSection({
  mod,
  type,
  onOpen,
}: {
  mod: ModuleDef;
  type: TypeDef;
  onOpen: (id: string) => void;
}) {
  const q = useQuery({
    queryKey: ["life-items", mod.id, type.id],
    queryFn: () => lifeApi.items(mod.id, type.id),
  });
  const [adding, setAdding] = useState(false);
  const [all, setAll] = useState(false);
  const list = q.data ?? [];
  const shown = all ? list : list.slice(0, 7);
  return (
    <Section
      title={type.plural}
      right={<Button onClick={() => setAdding(true)}>+ {type.name}</Button>}
    >
      {list.length === 0 ? (
        <p className="text-sm text-slate-500">
          {type.hint ?? `No ${type.plural.toLowerCase()} yet.`}
        </p>
      ) : (
        <div className="grid grid-cols-1 gap-2 md:grid-cols-2 xl:grid-cols-3">
          {shown.map((i) => (
            <ItemCard
              key={i.id}
              item={i}
              type={type}
              onOpen={() => onOpen(i.id)}
            />
          ))}
        </div>
      )}
      {!all && list.length > 7 && (
        <button
          className="text-sm text-slate-400 hover:text-slate-200"
          onClick={() => setAll(true)}
        >
          Show {list.length - 7} more
        </button>
      )}
      {adding && (
        <ItemEditor
          module={mod.id}
          type={type}
          onClose={() => setAdding(false)}
          onSaved={(i) => onOpen(i.id)}
        />
      )}
    </Section>
  );
}

function Archived({
  mod,
  onOpen,
}: {
  mod: ModuleDef;
  onOpen: (id: string) => void;
}) {
  const [show, setShow] = useState(false);
  const q = useQuery({
    queryKey: ["life-items", mod.id, "archived"],
    queryFn: () => lifeApi.items(mod.id, null, true),
    enabled: show,
  });
  return (
    <div>
      <button
        className="text-sm text-slate-500 hover:text-slate-300"
        onClick={() => setShow((s) => !s)}
      >
        {show ? "Hide archived" : "Show archived"}
      </button>
      {show && (
        <div className="mt-2 space-y-1 text-sm">
          {(q.data ?? []).length === 0 && (
            <p className="text-slate-500">Nothing archived.</p>
          )}
          {(q.data ?? []).map((i) => (
            <button
              key={i.id}
              className="block text-slate-400 hover:text-slate-200"
              onClick={() => onOpen(i.id)}
            >
              {i.title}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function ModuleView({ moduleId }: { moduleId: string }) {
  const catalog = useCatalog();
  const [open, setOpen] = useState<string | null>(null);
  // Search can ask for an item to open when this section loads.
  const { openItem, setOpenItem } = useUi();
  useEffect(() => {
    if (openItem) {
      setOpen(openItem);
      setOpenItem(null);
    }
  }, [openItem, setOpenItem]);
  const [addJob, setAddJob] = useState(false);
  const jobs = useQuery({
    queryKey: ["upkeep", moduleId],
    queryFn: () => lifeApi.upkeep(moduleId),
  });
  const recipes = useQuery({
    queryKey: ["life-items", "meals", "recipe"],
    queryFn: () => lifeApi.items("meals", "recipe"),
    enabled: moduleId === "meals",
  });
  const away = useQuery({ queryKey: ["away"], queryFn: lifeApi.away });
  const mod = catalog?.modules.find((m) => m.id === moduleId);
  if (!catalog || !mod)
    return <p className="text-sm text-slate-500">Loading...</p>;

  // Jobs that aren't tied to one item, plus anything due soon.
  const list = (jobs.data ?? []).filter((u) => !u.item_id || u.status !== "ok");

  return (
    <div className="mx-auto max-w-5xl space-y-8">
      <div>
        <h1 className="text-2xl font-semibold">{mod.name}</h1>
        <p className="text-sm text-slate-400">
          {mod.blurb}
          {mod.private && " Private: never sent to the AI."}
        </p>
      </div>
      {(moduleId === "home" || moduleId === "travel") && (
        <AwayBanner away={away.data} />
      )}
      {moduleId === "health" && (
        <>
          <MedsToday />
          <CheckInCard />
        </>
      )}
      {moduleId === "people" && <NudgesCard />}
      {moduleId === "goals" && <HabitsBoard />}
      {moduleId === "meals" && (
        <>
          <ShoppingCard />
          <MealPlanCard recipes={recipes.data ?? []} />
        </>
      )}
      {moduleId === "rentals" && <RentBoard />}

      <Section
        title="Upkeep"
        right={<Button onClick={() => setAddJob(true)}>+ Job</Button>}
      >
        <UpkeepList
          list={list}
          empty="Nothing due. Jobs tied to one item show on its page. Turn on ready-made jobs in the Reminder library."
        />
      </Section>

      {mod.types.map((t) => (
        <TypeSection key={t.id} mod={mod} type={t} onOpen={setOpen} />
      ))}

      <Archived mod={mod} onOpen={setOpen} />

      {open && (
        <ItemDetail id={open} catalog={catalog} onClose={() => setOpen(null)} />
      )}
      {addJob && (
        <UpkeepEditor
          module={mod.id}
          itemId={null}
          onClose={() => setAddJob(false)}
        />
      )}
    </div>
  );
}
