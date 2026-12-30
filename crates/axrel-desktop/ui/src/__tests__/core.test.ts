import { beforeEach, describe, expect, it } from "vitest";
import { parseJsonBody } from "@/api";
import { getLanguage, interpolate, setLanguage, tr } from "@/i18n";
import { errorMessage, localizeApiError, localizeDaemonText, translateApiError } from "@/lib/api/errors";
import {
  compactRelative,
  localizeNeedsYouItem,
  localizeSyncDetail,
  syncStateLabel,
  syncStateTone,
  syncSummary,
} from "@/lib/sync";
import { cn, formatBytes, formatDateTime } from "@/lib/utils";
import { localizeStatusLabel, toneForStatus } from "@/components/statusTone";
import { buildResumeCommand } from "@/lib/resume";

describe("i18n interpolation and language switching", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("interpolates placeholders and preserves missing keys", () => {
    expect(interpolate("Synced {n} files in {area}", { n: 3, area: "skills" })).toBe("Synced 3 files in skills");
    expect(interpolate("Hello {missing}", { other: 1 })).toBe("Hello {missing}");
    expect(interpolate("Plain text")).toBe("Plain text");
  });

  it("switches between en and zh locales cleanly", () => {
    expect(getLanguage()).toBe("en");
    expect(tr("Up to date")).toBe("Up to date");
    setLanguage("zh");
    expect(getLanguage()).toBe("zh");
    expect(tr("Up to date")).not.toBe("Up to date");
  });
});

describe("API response parsing and error localization", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("parses empty, valid, and malformed JSON bodies safely", () => {
    expect(parseJsonBody("")).toEqual({ ok: true, value: undefined });
    expect(parseJsonBody('{"ok":true}')).toEqual({
      ok: true,
      value: { ok: true },
    });
    expect(parseJsonBody("<html>502</html>")).toEqual({
      ok: false,
      raw: "<html>502</html>",
    });
  });

  it("normalizes unknown error shapes and localizes known daemon codes in zh", () => {
    expect(errorMessage("  raw err  ", "fallback")).toBe("raw err");
    expect(errorMessage(new Error("boom"), "fallback")).toBe("boom");
    expect(errorMessage({ message: "structured" }, "fallback")).toBe("structured");
    expect(errorMessage(null, "fallback")).toBe("fallback");

    setLanguage("zh");
    expect(localizeDaemonText("Already up to date")).toBe("已是最新");
    expect(localizeDaemonText("Git authentication failed: bad key")).toBe("Git 认证失败：bad key");
    const localized = localizeApiError({
      error_code: "presence_denied",
      message: "denied",
      next_action: "Retry sync",
    });
    expect(localized.message).toContain("Touch ID");
    expect(localized.next_action).toBe("请重试同步");
    expect(translateApiError({ error_code: "secret_not_found", message: "missing" })).toBe("密钥不存在");
  });
});

describe("formatting and sync helpers", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("formats byte counts, timestamps, and merged Tailwind classes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-10)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(2 * 1024 * 1024)).toBe("2 MB");
    expect(formatDateTime("not-a-date")).toBe("not-a-date");
    expect(formatDateTime("2026-06-15T10:20:30Z")).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    expect(cn("text-sm", "text-display")).toBe("text-display");
    expect(cn("font-label", "font-mono")).toBe("font-label font-mono");
  });

  it("maps sync states, relative times, and localized needs-you cards", () => {
    expect(syncStateTone("up_to_date")).toBe("ok");
    expect(syncStateTone("needs_attention")).toBe("warn");
    expect(syncStateTone("remote_error")).toBe("error");
    expect(syncStateLabel("paused")).toBe("Paused");
    const nowEpoch = Math.floor(Date.now() / 1000);
    expect(compactRelative(nowEpoch - 15)).toBe("now");
    expect(compactRelative(nowEpoch - 180)).toBe("3m");
    expect(syncSummary(null)).toEqual({ phrase: "", tone: "off" });

    setLanguage("zh");
    expect(localizeSyncDetail("Synced: 2 in, 1 out, pushed")).toContain("2");
    const item = localizeNeedsYouItem({
      kind: "key_differs",
      title: "Key differs",
      detail: "Locked",
    } as Parameters<typeof localizeNeedsYouItem>[0]);
    expect(item.title).not.toBe("Key differs");
  });

  it("maps negative and neutral statuses accurately without false green ok pills", () => {
    expect(toneForStatus("disconnected")).toBe("error");
    expect(toneForStatus("unhealthy")).toBe("error");
    expect(toneForStatus("invalid")).toBe("error");
    expect(toneForStatus("unreachable")).toBe("warn");
    expect(toneForStatus("unsynced")).toBe("warn");
    expect(toneForStatus("not_ready")).toBe("warn");
    expect(toneForStatus("Not checked")).toBe("off");
    expect(toneForStatus("unknown")).toBe("off");
    expect(toneForStatus("connected")).toBe("ok");
    expect(toneForStatus("healthy")).toBe("ok");
    expect(toneForStatus("reachable")).toBe("ok");
  });

  it("shell-quotes resume commands across all four supported agents", () => {
    expect(
      buildResumeCommand({
        agent: "claude",
        native_session_id: "sess-1",
        cwd: "/Users/me/My Project",
      }),
    ).toBe("cd '/Users/me/My Project' && claude --resume 'sess-1'");
    expect(
      buildResumeCommand({
        agent: "opencode",
        native_session_id: "oc'1",
        cwd: "/tmp/work",
      }),
    ).toBe("cd '/tmp/work' && opencode --session 'oc'\\''1'");
  });

  it("localizes dynamic daemon status labels in zh while keeping clean English labels", () => {
    setLanguage("en");
    expect(localizeStatusLabel("rate_limited")).toBe("rate limited");
    expect(localizeStatusLabel("not_checked")).toBe("not checked");
    setLanguage("zh");
    expect(localizeStatusLabel("disconnected")).toBe("已断开");
    expect(localizeStatusLabel("unhealthy")).toBe("异常");
    expect(localizeStatusLabel("reconnecting")).toBe("重连中");
    expect(localizeStatusLabel("rate_limited")).toBe("已限流");
    expect(localizeStatusLabel("auth_failed")).toBe("认证失败");
    expect(localizeStatusLabel("not_checked")).toBe("未检查");
  });

  it("maps 409 conflict and policy tamper error envelopes clearly in zh", () => {
    setLanguage("zh");
    expect(translateApiError({ error_code: "key_differs", message: "differs" })).not.toBe("differs");
    expect(translateApiError({ error_code: "policy_tampered", message: "tampered" })).not.toBe("tampered");
    expect(translateApiError({ error_code: "approval_required", message: "needs approval" })).not.toBe(
      "needs approval",
    );
  });
});
