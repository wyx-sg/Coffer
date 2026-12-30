import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, isTauriRuntime, listenAppEvent } from "@/api";
import { getLanguage, tr } from "@/i18n";

export interface ApiState<T> {
  data: T | null;
  error: { error_code: string; message: string; next_action?: string } | null;
  loading: boolean;
  reload: () => Promise<void>;
}

export function useApi<T>(path: string | null, deps: unknown[] = []): ApiState<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<ApiState<T>["error"]>(null);
  const [loading, setLoading] = useState<boolean>(!!path);
  const [tick, setTick] = useState(0);
  const reload = useCallback(async () => {
    setTick((value) => value + 1);
  }, []);
  useEffect(() => {
    if (!path) {
      setData(null);
      setError(null);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    api<T>(path)
      .then((res) => {
        if (cancelled) return;
        if (res.ok) {
          setData(res.data ?? null);
          setError(null);
        } else {
          setError(res.error ?? { error_code: "unknown_error", message: tr("Request failed") });
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, tick, ...deps]);
  return useMemo(() => ({ data, error, loading, reload }), [data, error, loading, reload]);
}

function readHashLocation(): { pathname: string; search: URLSearchParams; hash: string } {
  const raw = window.location.hash.replace(/^#/, "") || "/agents";
  const [pathname, query = ""] = raw.split("?");
  return {
    pathname: pathname || "/agents",
    search: new URLSearchParams(query),
    hash: raw,
  };
}

export function useHashLocation(): { pathname: string; search: URLSearchParams; hash: string } {
  const [state, setState] = useState(readHashLocation);
  useEffect(() => {
    const onChange = () => setState(readHashLocation());
    window.addEventListener("hashchange", onChange);
    return () => window.removeEventListener("hashchange", onChange);
  }, []);
  return state;
}

export function navigate(to: string, replace = false): void {
  const target = `#${to.startsWith("/") ? to : `/${to}`}`;
  if (replace) {
    window.history.replaceState(null, "", target);
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  } else {
    window.location.hash = target;
  }
}

export function useQueryState(key: string): [string, (next: string) => void] {
  const { pathname, search } = useHashLocation();
  const value = search.get(key) ?? "";
  const setValue = useCallback(
    (next: string) => {
      const params = new URLSearchParams(search);
      if (next) params.set(key, next);
      else params.delete(key);
      const query = params.toString();
      navigate(`${pathname}${query ? `?${query}` : ""}`, true);
    },
    [pathname, search, key],
  );
  return [value, setValue];
}

export function useDebounced<T>(value: T, delay = 150): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(value), delay);
    return () => clearTimeout(timer);
  }, [value, delay]);
  return debounced;
}

function localeTag(): string {
  return getLanguage() === "zh" ? "zh-CN" : "en-US";
}

export function formatNumber(value: number | undefined | null): string {
  if (value === undefined || value === null || Number.isNaN(value)) return "0";
  return new Intl.NumberFormat(localeTag(), { maximumFractionDigits: 1 }).format(value);
}

export function formatEpoch(epoch?: number | null): string {
  if (!epoch) return "—";
  const date = new Date(epoch * 1000);
  if (Number.isNaN(date.getTime())) return "—";
  return date.toLocaleString(localeTag());
}

export function formatRelative(epoch?: number | null): string {
  if (!epoch) return "—";
  const seconds = Math.floor(Date.now() / 1000) - epoch;
  if (seconds < 60) return tr("just now");
  if (seconds < 3600) return tr("{count}m ago", { count: Math.floor(seconds / 60) });
  if (seconds < 86400) return tr("{count}h ago", { count: Math.floor(seconds / 3600) });
  return tr("{count}d ago", { count: Math.floor(seconds / 86400) });
}

export function humanizeSecretName(name: string): string {
  const words = name
    .replace(/[._-]+/g, " ")
    .trim()
    .split(/\s+/);
  if (words.length === 0) return name;
  return words
    .map((word) =>
      word.length <= 3 && word === word.toUpperCase()
        ? word
        : word.charAt(0).toUpperCase() + word.slice(1).toLowerCase(),
    )
    .join(" ");
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

export function useFilter<T>(items: T[], query: string, pick: (item: T) => string[]): T[] {
  return useMemo(() => {
    const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (terms.length === 0) return items;
    return items.filter((item) => {
      const haystack = pick(item).join(" ").toLowerCase();
      return terms.every((term) => haystack.includes(term));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [items, query]);
}

export function errorText(error: { error_code: string; message: string; next_action?: string } | null): string {
  if (!error) return "";
  return error.next_action ? `${error.message} — ${error.next_action}` : error.message;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? String(Math.round(value)) : value.toFixed(1).replace(/\.0$/, "")} ${units[unit]}`;
}

export function useKnowledgeChanged(onChange: () => void): void {
  const handlerRef = useRef(onChange);
  useEffect(() => {
    handlerRef.current = onChange;
  }, [onChange]);
  useEffect(() => {
    let timer: number | undefined;
    const fire = () => {
      if (timer !== undefined) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        timer = undefined;
        handlerRef.current();
      }, 150);
    };
    const clearTimer = () => {
      if (timer !== undefined) {
        window.clearTimeout(timer);
        timer = undefined;
      }
    };
    if (isTauriRuntime()) {
      const unlisten = listenAppEvent("knowledge.changed", fire);
      return () => {
        clearTimer();
        unlisten();
      };
    }
    if (typeof EventSource === "undefined") return clearTimer;
    const source = new EventSource("/v1/events");
    const onEvent = () => fire();
    source.addEventListener("knowledge.changed", onEvent);
    return () => {
      clearTimer();
      source.removeEventListener("knowledge.changed", onEvent);
      source.close();
    };
  }, []);
}

export function openApprovalInbox(): void {
  window.dispatchEvent(new CustomEvent("axrel:open-approvals"));
}
