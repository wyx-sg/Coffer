import { useEffect, useState } from "react";
import { Check, Copy, Fingerprint, ShieldCheck } from "lucide-react";
import { resolveApprovalWithPresence } from "@/api";
import { StatusPill } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { useToast } from "@/components/ui/toast";
import { tr, useTranslation } from "@/i18n";
import { copyText } from "@/lib/hooks";
import type { PendingApproval } from "@/types";

function formatDigest(digest: string): string {
  const raw = digest.startsWith("sha256:") ? digest.slice(7) : digest;
  if (raw.length > 18) {
    return `sha256:${raw.slice(0, 10)}…${raw.slice(-6)}`;
  }
  return `sha256:${raw}`;
}

function formatRemainingTtl(expiresAt: number | undefined, nowSecs: number): string | null {
  if (!expiresAt) return null;
  const secs = Math.max(0, Math.floor(expiresAt - nowSecs));
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}:${String(rem).padStart(2, "0")}`;
}

function approvalKindLabel(kind: string): string {
  switch (kind) {
    case "destructive_tool_call":
      return tr("Destructive call");
    case "secret_binding":
    case "secret_destination_binding":
      return tr("Secret binding");
    case "policy_downgrade":
      return tr("Policy downgrade");
    case "secret_reveal":
      return tr("Secret reveal");
    case "external_r3":
      return tr("External approval");
    default:
      return kind;
  }
}

export function ApprovalInbox({
  approvals,
  onResolved,
  compact = false,
}: {
  approvals: PendingApproval[];
  onResolved: () => void;
  compact?: boolean;
}) {
  const { toast } = useToast();
  useTranslation();
  const [busy, setBusy] = useState<{ id: string; approved: boolean } | null>(null);
  const [copiedDigestId, setCopiedDigestId] = useState<string | null>(null);
  const [expandedAll, setExpandedAll] = useState(false);
  const [nowSecs, setNowSecs] = useState(() => Math.floor(Date.now() / 1000));

  useEffect(() => {
    if (approvals.length === 0) return;
    const id = setInterval(() => {
      const next = Math.floor(Date.now() / 1000);
      setNowSecs(next);
      if (approvals.some((a) => a.expires_at && a.expires_at <= next)) {
        onResolved();
      }
    }, 1000);
    return () => clearInterval(id);
  }, [approvals, onResolved]);

  async function resolve(item: PendingApproval, approved: boolean) {
    if (busy !== null) return;
    setBusy({ id: item.id, approved });
    const res = await resolveApprovalWithPresence(item.id, approved);
    setBusy(null);
    if (res.ok) {
      toast.success(approved ? tr("Approved") : tr("Denied"));
      onResolved();
    } else {
      if (res.status === 404 || res.status === 409 || res.status === 410) {
        onResolved();
      }
      toast.error(res.error?.message ?? tr("Failed to resolve approval"), {
        description: res.error?.next_action,
        details: res.error?.error_code,
      });
    }
  }

  if (approvals.length === 0) {
    return (
      <div className="flex items-center gap-2 rounded-xl border border-border-subtle bg-surface-raised px-3 py-2.5 text-[11.5px] text-text-muted">
        <ShieldCheck className="size-4 shrink-0 text-success" />
        <span>{tr("No pending approvals.")}</span>
      </div>
    );
  }
  const limit = expandedAll ? approvals.length : compact ? 3 : 6;
  const shown = approvals.slice(0, limit);
  const remaining = approvals.length - shown.length;
  return (
    <div className="flex flex-col gap-2.5">
      {shown.map((item) => {
        const isLive = item.env?.toLowerCase() === "live" || item.env?.toLowerCase() === "prod";
        const isSecretBinding = item.kind === "secret_destination_binding" || item.kind === "secret_binding";
        const ttl = formatRemainingTtl(item.expires_at, nowSecs);
        const expired = Boolean(item.expires_at && item.expires_at <= nowSecs);
        return (
          <div key={item.id} className="approval-card-focus overflow-hidden">
            <div className={`h-0.5 w-full ${isLive ? "bg-danger" : "bg-accent"}`} aria-hidden />
            <div className="flex items-start gap-2.5 px-3 pt-2.5 pb-2.5">
              <span
                className={`mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg ${
                  isLive ? "bg-danger-soft text-danger" : "bg-accent-soft text-accent-text"
                }`}
              >
                <Fingerprint className="size-4" />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  {isSecretBinding && item.env ? (
                    <span className="mono-wrap text-[12px] font-semibold text-text">
                      secret://{item.env} → {item.tool}
                    </span>
                  ) : (
                    <>
                      <span className="mono-wrap text-[12px] font-semibold text-text">{item.tool}</span>
                      {item.env ? (
                        <StatusPill tone={isLive ? "error" : "pending"} label={item.env.toUpperCase()} />
                      ) : null}
                    </>
                  )}
                </div>
                <div className="mt-1 flex items-center gap-1.5 text-[10px] uppercase tracking-[0.04em] text-text-subtle">
                  <span>{approvalKindLabel(item.kind)}</span>
                  <span aria-hidden>·</span>
                  <span>{item.kind === "external_r3" ? tr("Caller-supplied summary") : tr("Summary")}</span>
                  {ttl ? (
                    <>
                      <span aria-hidden>·</span>
                      <span className="tnum font-mono text-text-muted">{ttl}</span>
                    </>
                  ) : null}
                </div>
              </div>
            </div>

            <div className="border-t border-border-subtle bg-surface-sunken/70 px-3 py-2 text-[11px]">
              <div className="mono-wrap break-words leading-[1.45] text-text">{item.summary}</div>
              {item.business_key ? (
                <div className="mono-wrap mt-1.5 break-all text-[10.5px] text-text-subtle">
                  <span className="font-label text-text-muted">{tr("Business key")}: </span>
                  {item.business_key}
                </div>
              ) : null}
              <div className="mt-1.5 flex items-center gap-1.5 border-t border-border-subtle/80 pt-1.5">
                <div className="mono-wrap tnum min-w-0 flex-1 truncate text-[10.5px] text-text-subtle">
                  <span className="text-text-muted">{tr("Digest")}: </span>
                  {formatDigest(item.target_digest)}
                </div>
                <button
                  type="button"
                  className="shrink-0 rounded p-0.5 text-text-subtle transition-colors hover:bg-surface-hover hover:text-text"
                  title={tr("Copy full digest")}
                  aria-label={tr("Copy full digest")}
                  onClick={() =>
                    void copyText(item.target_digest).then((ok) => {
                      if (ok) {
                        setCopiedDigestId(item.id);
                        setTimeout(() => setCopiedDigestId((cur) => (cur === item.id ? null : cur)), 1600);
                        toast.success(tr("Digest copied"));
                      } else {
                        toast.error(tr("Copy failed"));
                      }
                    })
                  }
                >
                  {copiedDigestId === item.id ? <Check className="size-3 text-success" /> : <Copy className="size-3" />}
                </button>
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-border-subtle bg-surface-raised px-3 py-2">
              <Button
                size="sm"
                variant="outline"
                disabled={busy !== null}
                loading={busy?.id === item.id && !busy.approved}
                onClick={() => void resolve(item, false)}
              >
                {tr("Deny")}
              </Button>
              <Button
                size="sm"
                variant={isLive ? "danger-solid" : "default"}
                disabled={busy !== null || expired}
                loading={busy?.id === item.id && busy.approved}
                onClick={() => void resolve(item, true)}
              >
                <Fingerprint className="size-3.5" /> {expired ? tr("Expired") : tr("Approve with Touch ID")}
              </Button>
            </div>
          </div>
        );
      })}
      {remaining > 0 ? (
        <button
          type="button"
          onClick={() => setExpandedAll(true)}
          className="rounded-lg border border-dashed border-border-subtle px-3 py-1.5 text-center text-[11px] text-text-muted transition-colors hover:border-border-strong hover:bg-surface-hover hover:text-text"
        >
          {tr("+{count} more", { count: remaining })}
        </button>
      ) : null}
    </div>
  );
}
