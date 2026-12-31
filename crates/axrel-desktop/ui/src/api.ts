/// <reference types="vite/client" />
import { tr } from "@/i18n";
import { errorMessage, localizeApiError } from "@/lib/api/errors";

export interface ApiResult<T> {
  ok: boolean;
  status: number;
  data?: T;
  error?: { error_code: string; message: string; next_action?: string };
}

interface TauriInternals {
  invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
  transformCallback?: (callback: (message: unknown) => void, once?: boolean) => number;
  unregisterCallback?: (id: number) => void;
}

interface TauriEventInternals {
  unregisterListener?: (event: string, eventId: number) => void;
}

function tauriInvoke(): TauriInternals["invoke"] | null {
  if (typeof window === "undefined") return null;
  const internals = (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  return internals?.invoke ?? null;
}

export function isTauriRuntime(): boolean {
  return tauriInvoke() !== null;
}

export function parseJsonBody(text: string): { ok: true; value: unknown } | { ok: false; raw: string } {
  if (!text) return { ok: true, value: undefined };
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch {
    return { ok: false, raw: text };
  }
}

function nonJsonError(status: number, raw: string): { error_code: string; message: string; next_action?: string } {
  const snippet = raw.trim().slice(0, 300);
  return {
    error_code: status >= 500 || status === 0 ? "invalid_daemon_response" : `http_${status}`,
    message: snippet
      ? tr("Unexpected non-JSON response (HTTP {status}): {snippet}", { status, snippet })
      : tr("Empty response (HTTP {status})", { status }),
    next_action:
      status >= 500 || status === 0 ? tr("Check the Axrel daemon log and retry") : tr("Review the request and retry"),
  };
}

function newTraceId(): string {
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

async function invokeDaemonCommand<T>(
  cmd: string,
  args: Record<string, unknown>,
  fallbackCode: string,
  fallbackMsg: string,
  fallbackAction: string,
  unavailableMsg?: string,
  unavailableAction?: string,
): Promise<ApiResult<T>> {
  const invoke = tauriInvoke();
  if (!invoke) {
    return {
      ok: false,
      status: 0,
      error: {
        error_code: "presence_unavailable",
        message: unavailableMsg ?? tr("This action requires the signed Axrel.app with Touch ID"),
        next_action: unavailableAction ?? tr("Open Axrel.app and retry"),
      },
    };
  }
  try {
    const raw = (await invoke(cmd, args)) as
      | { status?: number; body?: string; body_base64?: string | null }
      | undefined;
    const status = raw?.status ?? 0;
    let text = raw?.body ?? "";
    if (!text && raw?.body_base64) {
      const bin = atob(raw.body_base64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i += 1) bytes[i] = bin.charCodeAt(i);
      text = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
    }
    const parsed = parseJsonBody(text);
    if (!parsed.ok) {
      return { ok: false, status, error: nonJsonError(status, parsed.raw) };
    }
    if (status < 200 || status >= 300) {
      return {
        ok: false,
        status,
        error:
          parsed.value && typeof parsed.value === "object"
            ? localizeApiError(parsed.value as { error_code: string; message: string; next_action?: string })
            : nonJsonError(status, text),
      };
    }
    return { ok: true, status, data: parsed.value as T };
  } catch (err) {
    return {
      ok: false,
      status: 0,
      error: {
        error_code: fallbackCode,
        message: errorMessage(err, fallbackMsg),
        next_action: fallbackAction,
      },
    };
  }
}

export async function resolveApprovalWithPresence<T = { id: string; approved: boolean; status: string }>(
  id: string,
  approved: boolean,
): Promise<ApiResult<T>> {
  if (tauriInvoke()) {
    return invokeDaemonCommand<T>(
      "resolve_approval_with_presence",
      { id, approved },
      "approval_resolve_failed",
      tr("Failed to resolve approval"),
      tr("Retry from the Axrel menu bar"),
    );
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
      })) as { status?: number; body?: string; body_base64?: string | null } | undefined;
      const status = raw?.status ?? 0;
      let text = raw?.body ?? "";
      if (!text && raw?.body_base64) {
        const bin = atob(raw.body_base64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i += 1) bytes[i] = bin.charCodeAt(i);
        text = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
      }
      const parsed = parseJsonBody(text);
      if (!parsed.ok) {
        return { ok: false, status, error: nonJsonError(status, parsed.raw) };
      }
      if (status < 200 || status >= 300) {
        return {
          ok: false,
          status,
          error:
            parsed.value && typeof parsed.value === "object"
              ? localizeApiError(parsed.value as { error_code: string; message: string; next_action?: string })
              : nonJsonError(status, text),
        };
      }
      return { ok: true, status, data: parsed.value as T };
    } catch (err) {
      return {
        ok: false,
        status: 0,
        error: {
          error_code: "daemon_unreachable",
          message: errorMessage(err, tr("Failed to reach Axrel daemon")),
          next_action: tr("Start Axrel.app or run `axrel daemon` first"),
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
        message: tr("Tauri IPC bridge is not available"),
        next_action: tr("Launch the signed Axrel.app bundle"),
      },
    };
  }
  try {
    const res = await fetch(path, {
      headers: {
        "content-type": "application/json",
        "x-axrel-trace": traceId,
        ...(init?.headers ?? {}),
      },
      ...init,
    });
    const text = await res.text();
    const parsed = parseJsonBody(text);
    if (!parsed.ok) {
      return { ok: false, status: res.status, error: nonJsonError(res.status, parsed.raw) };
    }
    if (!res.ok) {
      return {
        ok: false,
        status: res.status,
        error:
          parsed.value && typeof parsed.value === "object"
            ? localizeApiError(parsed.value as { error_code: string; message: string; next_action?: string })
            : nonJsonError(res.status, text),
      };
    }
    return { ok: true, status: res.status, data: parsed.value as T };
  } catch (err) {
    return {
      ok: false,
      status: 0,
      error: {
        error_code: "daemon_unreachable",
        message: errorMessage(err, tr("Failed to reach Axrel daemon")),
        next_action: tr("Start Axrel.app or run `axrel daemon` first"),
      },
    };
  }
}

export async function revealSecretWithPresence<T = { name: string; value: string; expires_in_seconds: number }>(
  name: string,
): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "reveal_secret_with_presence",
    { name },
    "reveal_failed",
    tr("Failed to reveal secret"),
    tr("Retry from Axrel.app"),
    tr("Reveal requires the signed Axrel.app with Touch ID"),
    tr("Open Axrel.app and retry"),
  );
}

export async function exportKeyWithPresence<
  T = { ok?: boolean; backup?: string; fingerprint?: string; written_path?: string },
>(passphrase: string, out: string | null, force = false): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "export_key_with_presence",
    { passphrase, out, force },
    "export_failed",
    tr("Export failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function importKeyWithPresence<
  T = { fingerprint?: string; replaced?: boolean; readable_count?: number; locked_refs?: string[] },
>(passphrase: string, backup: string): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "import_key_with_presence",
    { passphrase, backup },
    "import_failed",
    tr("Import failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function rotateKeyWithPresence<T = { fingerprint?: string; reencrypted_count?: number }>(
  allowPeerRePair = false,
): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "rotate_key_with_presence",
    { allowPeerRePair },
    "rotate_failed",
    tr("Key rotation failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function recoverRotationWithPresence<T = { recovered?: boolean; detail?: string }>(): Promise<
  ApiResult<T>
> {
  return invokeDaemonCommand<T>(
    "recover_rotation_with_presence",
    {},
    "recover_rotation_failed",
    tr("Rotation recovery failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function approvePairWithPresence<T = Record<string, unknown>>(id: string): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "approve_pair_with_presence",
    { id },
    "pair_approve_failed",
    tr("Pairing approval failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function consumePairWithPresence<T = Record<string, unknown>>(
  expectedCode?: string | null,
  fromMachine?: string | null,
): Promise<ApiResult<T>> {
  return invokeDaemonCommand<T>(
    "consume_pair_with_presence",
    { expectedCode: expectedCode ?? null, fromMachine: fromMachine ?? null },
    "pair_consume_failed",
    tr("Pairing completion failed"),
    tr("Retry from Axrel.app"),
  );
}

export async function invokeTauri<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const invoke = tauriInvoke();
  if (!invoke) {
    throw new Error(tr("Tauri IPC bridge is not available in this build"));
  }
  return (await invoke(cmd, args)) as T;
}

export function listenAppEvent(event: string, handler: (payload: unknown) => void): () => void {
  if (typeof window === "undefined") return () => {};
  const internals = (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  const invoke = internals?.invoke;
  if (!invoke || typeof internals?.transformCallback !== "function") return () => {};
  const callbackId = internals.transformCallback((message) => {
    const payload = message && typeof message === "object" ? (message as { payload?: unknown }).payload : undefined;
    handler(payload);
  });
  let disposed = false;
  let eventId: number | null = null;
  const remove = () => {
    if (eventId === null) return;
    const current = eventId;
    eventId = null;
    const eventInternals = (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__?: TauriEventInternals })
      .__TAURI_EVENT_PLUGIN_INTERNALS__;
    eventInternals?.unregisterListener?.(event, current);
    void invoke("plugin:event|unlisten", { event, eventId: current }).catch(() => {});
  };
  void invoke("plugin:event|listen", {
    event,
    target: { kind: "Any" },
    handler: callbackId,
  })
    .then((id) => {
      if (typeof id === "number") {
        eventId = id;
        if (disposed) remove();
      }
    })
    .catch(() => {});
  return () => {
    disposed = true;
    if (eventId !== null) remove();
    else internals.unregisterCallback?.(callbackId);
  };
}
