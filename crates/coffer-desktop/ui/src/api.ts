/// <reference types="vite/client" />
//! Typed Daemon HTTP API client for `Coffer.app` UI (talks to local daemon bridge
//! when available, falling back cleanly to preview state in standalone Vite dev mode).

const BASE_URL = (import.meta.env.VITE_COFFER_API as string | undefined) ?? "";

export async function fetchDaemonJson<T>(path: string, init?: RequestInit): Promise<T | null> {
  if (!BASE_URL) return null;
  try {
    const res = await fetch(`${BASE_URL}${path}`, {
      headers: { "content-type": "application/json", ...(init?.headers ?? {}) },
      ...init,
    });
    if (!res.ok) return null;
    return (await res.json()) as T;
  } catch {
    return null;
  }
}
