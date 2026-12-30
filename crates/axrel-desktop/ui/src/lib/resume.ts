import type { RemoteSessionItem } from "@/types";

export function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

export function buildResumeCommand(session: Pick<RemoteSessionItem, "agent" | "native_session_id" | "cwd">): string {
  const nativeId = shellQuote(session.native_session_id);
  const cmd =
    session.agent === "claude"
      ? `claude --resume ${nativeId}`
      : session.agent === "codex"
        ? `codex resume ${nativeId}`
        : session.agent === "opencode"
          ? `opencode --session ${nativeId}`
          : `gemini --resume ${nativeId}`;
  return `cd ${shellQuote(session.cwd)} && ${cmd}`;
}
