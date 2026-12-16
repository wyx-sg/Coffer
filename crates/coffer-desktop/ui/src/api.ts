/// <reference types="vite/client" />

export interface ApiResult<T> {
  ok: boolean;
  status: number;
  data?: T;
  error?: { error_code: string; message: string; next_action?: string };
}

export async function api<T>(path: string, init?: RequestInit): Promise<ApiResult<T>> {
  try {
    const res = await fetch(path, {
      headers: { "content-type": "application/json", ...(init?.headers ?? {}) },
      ...init,
    });
    const text = await res.text();
    const parsed = text ? JSON.parse(text) : undefined;
    if (!res.ok) {
      return { ok: false, status: res.status, error: parsed };
    }
    return { ok: true, status: res.status, data: parsed as T };
  } catch (err) {
    return {
      ok: false,
      status: 0,
      error: {
        error_code: "daemon_unreachable",
        message: err instanceof Error ? err.message : "Failed to reach Coffer daemon",
        next_action: "Run `cargo run -- daemon --dev-http 127.0.0.1:38479`",
      },
    };
  }
}
