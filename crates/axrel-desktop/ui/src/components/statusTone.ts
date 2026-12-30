import { getLanguage } from "@/i18n";

export type StatusTone = "ok" | "info" | "pending" | "warn" | "error" | "off" | "absent";

const ZH_DYNAMIC_STATUS: Record<string, string> = {
  connected: "已连接",
  disconnected: "已断开",
  connecting: "连接中",
  reconnecting: "重连中",
  healthy: "健康",
  unhealthy: "异常",
  degraded: "降级",
  running: "运行中",
  stopped: "已停止",
  starting: "启动中",
  offline: "离线",
  unreachable: "不可达",
  "rate limited": "已限流",
  "auth failed": "认证失败",
  invalid: "无效",
  disabled: "已禁用",
  paused: "已暂停",
  unknown: "未知",
  "not checked": "未检查",
  error: "错误",
  warning: "警告",
  ready: "就绪",
  ok: "正常",
  rejected: "已拒绝",
  kicked: "已被踢出",
  "network error": "网络错误",
  "sdk missing": "缺少 SDK",
  "secret pending approval": "密钥等待审批",
  "secret refused": "密钥被拒",
  "key rejected": "密钥被拒",
  "pending approval": "待审批",
  denied: "已拒绝",
  timeout: "超时",
  unsupported: "不支持",
};

export function localizeStatusLabel(raw: string | undefined | null): string {
  const normalized = (raw ?? "").trim().replace(/_/g, " ");
  if (!normalized) return "";
  if (getLanguage() === "zh") {
    const mapped = ZH_DYNAMIC_STATUS[normalized.toLowerCase()];
    if (mapped) return mapped;
  }
  return normalized;
}

const ERR_TOKENS = [
  "error",
  "failed",
  "invalid",
  "rejected",
  "offline",
  "refused",
  "kicked",
  "disconnected",
  "unhealthy",
  "broken",
  "tampered",
];
const WARN_TOKENS = [
  "warn",
  "attention",
  "stale",
  "drift",
  "malformed",
  "unreachable",
  "degraded",
  "missing",
  "needs",
  "unsynced",
  "not_ready",
  "not ready",
  "rate_limited",
  "rate limited",
];
const OFF_TOKENS = [
  "disabled",
  "off",
  "paused",
  "unused",
  "detected",
  "stopped",
  "unknown",
  "unsupported",
  "not checked",
  "not_checked",
  "not set up",
];
const INFO_TOKENS = ["connecting", "reconnecting", "checking", "starting", "syncing", "loading"];
const OK_TOKENS = [
  "connected",
  "healthy",
  "reachable",
  "synced",
  "enabled",
  "ready",
  "ok",
  "linked",
  "inline",
  "valid",
  "running",
  "active",
  "completed",
  "fresh",
];

function hasWordToken(value: string, token: string): boolean {
  if (value === token) return true;
  const escaped = token.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(^|[\\s_:/-])${escaped}($|[\\s_:/-])`).test(value);
}

export function toneForStatus(status: string | undefined | null): StatusTone {
  const value = (status ?? "").trim().toLowerCase();
  if (!value) return "off";
  if (ERR_TOKENS.some((s) => hasWordToken(value, s))) return "error";
  if (value.includes("pending") || value.includes("approval")) return "pending";
  if (WARN_TOKENS.some((s) => hasWordToken(value, s))) return "warn";
  if (OFF_TOKENS.some((s) => hasWordToken(value, s))) return "off";
  if (INFO_TOKENS.some((s) => hasWordToken(value, s))) return "info";
  if (OK_TOKENS.some((s) => hasWordToken(value, s))) return "ok";
  return "info";
}
