import { useState } from "react";
import type { NavPage } from "../types";

interface Props {
  onSelect: (page: NavPage) => void;
  onClose: () => void;
}

const ITEMS: { label: string; page: NavPage }[] = [
  { label: "Go to Tools", page: "tools" },
  { label: "Go to Skills", page: "skills" },
  { label: "Go to Knowledge", page: "knowledge" },
  { label: "Go to Secrets", page: "secrets" },
  { label: "Go to Providers", page: "providers" },
  { label: "Go to Channels", page: "channels" },
  { label: "Open Settings", page: "settings" },
];

export function CommandPalette({ onSelect, onClose }: Props) {
  const [query, setQuery] = useState("");
  const filtered = ITEMS.filter((item) =>
    item.label.toLowerCase().includes(query.trim().toLowerCase())
  );

  return (
    <div className="cmdk-backdrop" onClick={onClose}>
      <div className="cmdk-modal" onClick={(e) => e.stopPropagation()}>
        <input
          className="cmdk-input"
          autoFocus
          placeholder="Type a command or jump to a page..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <div style={{ padding: 8, display: "flex", flexDirection: "column", gap: 2 }}>
          {filtered.map((item) => (
            <button
              key={item.page}
              className="nav-item"
              onClick={() => {
                onSelect(item.page);
                onClose();
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
