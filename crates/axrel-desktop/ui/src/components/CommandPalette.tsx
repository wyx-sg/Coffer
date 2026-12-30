import { useEffect, useRef, useState } from "react";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { navigate } from "@/lib/hooks";
import { tr } from "@/i18n";

export interface PaletteAction {
  label: string;
  sub: string;
  run: () => Promise<void>;
}

export interface PaletteObject {
  label: string;
  sub: string;
  to: string;
}

export function CommandPalette({
  open,
  onOpenChange,
  actions,
  objects,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  actions: PaletteAction[];
  objects: PaletteObject[];
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [running, setRunning] = useState(false);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const q = query.trim().toLowerCase();
  const filteredActions = actions
    .filter((action) => !q || `${action.label} ${action.sub}`.toLowerCase().includes(q))
    .slice(0, 8);
  const filteredObjects = objects
    .filter((object) => !q || `${object.label} ${object.sub}`.toLowerCase().includes(q))
    .slice(0, 12);
  const flat = [
    ...filteredActions.map((a) => ({ run: a.run })),
    ...filteredObjects.map((o) => ({ run: async () => navigate(o.to) })),
  ];

  useEffect(() => {
    if (!open) return;
    const el = itemRefs.current[index];
    if (el && typeof el.scrollIntoView === "function") {
      el.scrollIntoView({ block: "nearest" });
    }
  }, [index, open]);

  const close = () => {
    onOpenChange(false);
    setQuery("");
    setIndex(0);
    setRunning(false);
  };

  const execute = (fn: () => Promise<void>) => {
    if (running) return;
    setRunning(true);
    void fn().finally(close);
  };

  return (
    <Dialog open={open} onOpenChange={(next) => (next ? onOpenChange(true) : close())}>
      <DialogContent hideClose className="max-w-[560px] p-0">
        <DialogHeader className="sr-only">
          <DialogTitle>{tr("Command palette")}</DialogTitle>
        </DialogHeader>
        <div className="p-3">
          <Input
            autoFocus
            disabled={running}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setIndex(0);
            }}
            placeholder={tr("Search pages, objects and actions…")}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setIndex((i) => (flat.length ? (i + 1) % flat.length : 0));
                return;
              }
              if (event.key === "ArrowUp") {
                event.preventDefault();
                setIndex((i) => (flat.length ? (i - 1 + flat.length) % flat.length : 0));
                return;
              }
              if (event.key !== "Enter") return;
              event.preventDefault();
              const selected = flat[index] ?? flat[0];
              if (selected) execute(selected.run);
            }}
          />
          <div className="mt-2 max-h-[420px] overflow-y-auto">
            {flat.length === 0 ? (
              <div className="px-2 py-6 text-center text-xs text-text-subtle">{tr("No matching results")}</div>
            ) : null}
            {filteredActions.length > 0 ? (
              <div className="mb-2">
                <div className="px-2 py-1 text-[11px] font-label text-text-subtle">{tr("Actions & pages")}</div>
                {filteredActions.map((action, idx) => (
                  <button
                    key={action.label}
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    type="button"
                    disabled={running}
                    onMouseEnter={() => setIndex(idx)}
                    onClick={() => execute(action.run)}
                    className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs ${
                      index === idx ? "bg-surface-selected text-text" : "hover:bg-surface-hover"
                    }`}
                  >
                    <span className="font-label">{action.label}</span>
                    <span className="ml-auto text-2xs text-text-muted">{action.sub}</span>
                  </button>
                ))}
              </div>
            ) : null}
            {filteredObjects.length > 0 ? (
              <div>
                <div className="px-2 py-1 text-[11px] font-label text-text-subtle">{tr("Objects")}</div>
                {filteredObjects.map((object, idx) => {
                  const flatIdx = filteredActions.length + idx;
                  return (
                    <button
                      key={`${object.to}:${object.label}`}
                      ref={(el) => {
                        itemRefs.current[flatIdx] = el;
                      }}
                      type="button"
                      disabled={running}
                      onMouseEnter={() => setIndex(flatIdx)}
                      onClick={() => execute(async () => navigate(object.to))}
                      className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs ${
                        index === flatIdx ? "bg-surface-selected text-text" : "hover:bg-surface-hover"
                      }`}
                    >
                      <span className="truncate font-label">{object.label}</span>
                      <span className="ml-auto text-2xs text-text-muted">{object.sub}</span>
                    </button>
                  );
                })}
              </div>
            ) : null}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
