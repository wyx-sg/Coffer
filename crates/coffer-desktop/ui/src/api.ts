/// <reference types="vite/client" />

export interface ApiResult<T> {
  ok: boolean;
  status: number;
  data?: T;
  error?: { error_code: string; message: string; next_action?: string };
}

interface TauriInternals {
  invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
}

function tauriInvoke(): TauriInternals["invoke"] | null {
  if (typeof window === "undefined") return null;
  const internals = (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  return internals?.invoke ?? null;
}

export function isTauriRuntime(): boolean {
  return tauriInvoke() !== null;
}

export function newTraceId(): string {
  const bytes = new Uint8Array(8);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  return Array.from(bytes)
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export async function resolveApprovalWithPresence<T = { id: string; approved: boolean; status: string }>(
  id: string,
  approved: boolean,
): Promise<ApiResult<T>> {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const raw = (await invoke("resolve_approval_with_presence", {
        id,
        approved,
      })) as { status?: number; body?: string } | undefined;
      const status = raw?.status ?? 0;
      const text = raw?.body ?? "";
      const parsed = text ? JSON.parse(text) : undefined;
      if (status < 200 || status >= 300) {
        return { ok: false, status, error: parsed };
      }
      return { ok: true, status, data: parsed as T };
    } catch (err) {
      return {
        ok: false,
        status: 0,
        error: {
          error_code: "approval_resolve_failed",
          message: err instanceof Error ? err.message : "Failed to resolve approval",
          next_action: "Retry from the Coffer menu bar",
        },
      };
    }
  }
  return api<T>(`/v1/approvals/${encodeURIComponent(id)}/resolve`, {
    method: "POST",
    body: JSON.stringify({ approved }),
  });
}

export async function api<T>(path: string, init?: RequestInit): Promise<ApiResult<T>> {
  const method = (init?.method ?? "GET").toUpperCase();
  const body = typeof init?.body === "string" ? init.body : undefined;
  const traceId = newTraceId();
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const raw = (await invoke("daemon_request", {
        method,
        path,
        body: body ?? null,
        traceId,
      })) as { status?: number; body?: string } | undefined;
      const status = raw?.status ?? 0;
      const text = raw?.body ?? "";
      const parsed = text ? JSON.parse(text) : undefined;
      if (status < 200 || status >= 300) {
        return { ok: false, status, error: parsed };
      }
      return { ok: true, status, data: parsed as T };
    } catch (err) {
      return {
        ok: false,
        status: 0,
        error: {
          error_code: "daemon_unreachable",
          message: err instanceof Error ? err.message : "Failed to reach Coffer daemon",
          next_action: "Start Coffer.app or run `coffer daemon` first",
        },
      };
    }
  }
  if (!import.meta.env.DEV && !import.meta.env.VITE_E2E) {
    return {
      ok: false,
      status: 0,
      error: {
        error_code: "ipc_bridge_unavailable",
        message: "Tauri IPC bridge is not available",
        next_action: "Launch the signed Coffer.app bundle",
      },
    };
  }
  try {
    const res = await fetch(path, {
      headers: {
        "content-type": "application/json",
        "x-coffer-trace": traceId,
        ...(init?.headers ?? {}),
      },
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
        next_action: "Start Coffer.app or run `coffer daemon` first",
      },
    };
  }
}
