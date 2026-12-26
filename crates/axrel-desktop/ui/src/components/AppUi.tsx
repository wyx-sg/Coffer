import { useEffect, useRef, type ReactNode } from "react";
import { AlertTriangle, ChevronRight, Copy, ExternalLink, Search, X } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import { copyText } from "@/lib/hooks";
import { tr } from "@/i18n";
import { localizeDaemonText } from "@/lib/api/errors";
import type { AgentError } from "@/types";

export type StatusTone = "ok" | "info" | "pending" | "warn" | "error" | "off" | "absent";

const OK_A = ["connected", "healthy", "reachable", "synced", "enabled", "ready", "ok"];
const OK_B = ["linked", "inline", "valid", "running", "active", "completed"];
const INFO_TOKENS = ["connecting", "checking", "starting", "syncing", "loading"];
const WARN_TOKENS = ["warn", "attention", "stale", "drift", "malformed", "unreachable", "degraded", "missing", "needs"];
const ERR_TOKENS = ["error", "failed", "invalid", "rejected", "offline", "refused", "kicked", "stopped"];
const OFF_TOKENS = ["disabled", "off", "paused", "unused", "detected", "stopped", "unknown", "unsupported"];

export function toneForStatus(status: string | undefined | null): StatusTone {
  const value = (status ?? "").toLowerCase();
  if (OK_A.some((s) => value.includes(s)) || OK_B.some((s) => value.includes(s))) return "ok";
  if (INFO_TOKENS.some((s) => value.includes(s))) return "info";
  if (value.includes("pending") || value.includes("approval")) return "pending";
  if (WARN_TOKENS.some((s) => value.includes(s))) return "warn";
  if (ERR_TOKENS.some((s) => value.includes(s))) return "error";
  if (OFF_TOKENS.some((s) => value.includes(s))) return "off";
  return value ? "info" : "off";
}

const toneClasses: Record<StatusTone, string> = {
  ok: "bg-success-soft text-success",
  info: "bg-accent-soft text-accent-text",
  pending: "bg-warning-soft text-warning ring-1 ring-warning/20",
  warn: "bg-warning-soft text-warning",
  error: "bg-danger-soft text-danger",
  off: "bg-chip text-text-muted",
  absent: "border border-dashed border-border bg-transparent text-text-subtle",
};

export function StatusPill({
  tone,
  label,
  title,
  className,
}: {
  tone: StatusTone;
  label: string;
  title?: string;
  className?: string;
}) {
  return (
    <span
      role="status"
      title={title}
      className={cn(
        "inline-flex h-5 shrink-0 items-center gap-1.5 rounded-full px-2 text-[11px] font-medium tracking-[-0.005em] whitespace-nowrap",
        toneClasses[tone],
        className,
      )}
    >
      {tone !== "absent" ? <span className="size-1.5 rounded-full bg-current opacity-70" aria-hidden /> : null}
      {label}
    </span>
  );
}

export function riskDisplayLabel(risk: string): string {
  if (risk === "destructive") return tr("destructive");
  if (risk === "write") return tr("write");
  if (risk === "read") return tr("read");
  return risk;
}

export function RiskPill({ risk }: { risk: string }) {
  const tone: StatusTone = risk === "destructive" ? "error" : risk === "write" ? "warn" : "off";
  return <StatusPill tone={tone} label={riskDisplayLabel(risk)} title={tr("Declared risk: {risk}", { risk })} />;
}

export function EntityGrid({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("entity-grid", className)}>{children}</div>;
}

export function EntityCard({
  icon,
  title,
  subtitle,
  subtitleMono = true,
  pill,
  rows,
  footer,
  footerLeft,
  onClick,
  disabled,
  className,
  titleAttr,
  secondary,
}: {
  icon?: ReactNode;
  title: ReactNode;
  subtitle?: ReactNode;
  subtitleMono?: boolean;
  pill?: ReactNode;
  rows?: { label: string; value: ReactNode }[];
  footer?: ReactNode;
  footerLeft?: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  className?: string;
  titleAttr?: string;
  secondary?: ReactNode;
}) {
  const interactive = !!onClick && !disabled;
  return (
    <div
      role={interactive ? "link" : undefined}
      tabIndex={interactive ? 0 : undefined}
      aria-disabled={disabled ? "true" : undefined}
      title={titleAttr}
      onClick={interactive ? onClick : undefined}
      onKeyDown={
        interactive
          ? (event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                onClick?.();
              }
            }
          : undefined
      }
      className={cn(
        "entity-card group focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus-ring",
        className,
      )}
    >
      <div className="flex min-w-0 items-start gap-2.5">
        {icon ? <span className="icon-tile size-[30px]">{icon}</span> : null}
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-2">
            <div className="min-w-0 flex-1 truncate text-[13px] font-label leading-[18px] text-text">{title}</div>
            {pill ? (
              <span
                className="flex shrink-0 items-center gap-2"
                onClick={(event) => event.stopPropagation()}
                onKeyDown={(event) => event.stopPropagation()}
              >
                {pill}
              </span>
            ) : null}
          </div>
          {subtitle ? (
            <div
              className={cn(
                "mt-0.5 truncate leading-[16px] text-text-muted",
                subtitleMono ? "font-mono text-[11px]" : "text-[12px]",
              )}
              title={typeof subtitle === "string" ? subtitle : undefined}
            >
              {subtitle}
            </div>
          ) : null}
        </div>
      </div>
      {rows && rows.length > 0 ? (
        <div
          className={cn(
            "mt-2.5 grid gap-x-3 gap-y-1 border-t border-border-subtle/70 pt-2",
            rows.length === 3 ? "grid-cols-3" : "grid-cols-2",
          )}
        >
          {rows.slice(0, 4).map((row) => {
            const tri = rows.length === 3;
            return (
              <div
                key={row.label}
                className={cn(
                  "flex min-w-0 leading-[17px]",
                  tri ? "flex-col items-start gap-0.5" : "items-baseline justify-between gap-2",
                )}
              >
                <span className={cn("shrink-0 truncate text-[10.5px] text-text-subtle", tri && "max-w-full")}>
                  {row.label}
                </span>
                <span
                  className={cn(
                    "tnum min-w-0 truncate text-[11.5px] font-medium text-text",
                    tri ? "w-full text-left" : "text-right",
                  )}
                >
                  {row.value}
                </span>
              </div>
            );
          })}
        </div>
      ) : null}
      {secondary ? <div className="mt-2 truncate text-[11.5px] text-text-muted">{secondary}</div> : null}
      {footer || footerLeft ? (
        <div className="mt-2.5 flex min-w-0 shrink-0 items-center justify-between gap-2 border-t border-border-subtle pt-2">
          <div className="min-w-0 truncate text-[11px] text-text-subtle">{footerLeft}</div>
          <div
            className="flex shrink-0 items-center gap-2"
            onClick={(event) => event.stopPropagation()}
            onKeyDown={(event) => event.stopPropagation()}
          >
            {footer}
          </div>
        </div>
      ) : null}
    </div>
  );
}

export function SkeletonCards({ count = 4 }: { count?: number }) {
  return (
    <EntityGrid>
      {Array.from({ length: count }).map((_, index) => (
        <div key={index} className="entity-card pointer-events-none">
          <div className="flex items-center gap-2.5">
            <Skeleton className="size-[30px] rounded-[9px]" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <Skeleton className="h-3.5 w-28" />
              <Skeleton className="h-2.5 w-44" />
            </div>
          </div>
          <div className="mt-3 grid grid-cols-2 gap-x-4 gap-y-2">
            <Skeleton className="h-3" />
            <Skeleton className="h-3" />
            <Skeleton className="h-3" />
            <Skeleton className="h-3" />
          </div>
        </div>
      ))}
    </EntityGrid>
  );
}

export function PageHeader({
  title,
  subtitle,
  actions,
  toolbar,
}: {
  title: string;
  subtitle?: string;
  actions?: ReactNode;
  toolbar?: ReactNode;
}) {
  return (
    <div className="mb-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 max-w-[620px]">
          <h1 className="text-[19px] font-bold leading-[25px] tracking-[-0.02em] text-text">{title}</h1>
          {subtitle ? <p className="mt-0.5 text-[12px] leading-[17px] text-text-muted">{subtitle}</p> : null}
        </div>
        {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
      {toolbar ? <div className="mt-4 flex flex-wrap items-center gap-2">{toolbar}</div> : null}
    </div>
  );
}

export function SearchField({
  value,
  onChange,
  placeholder,
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  className?: string;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f") {
        event.preventDefault();
        ref.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (document.activeElement !== ref.current) return;
      if (event.key === "Escape") {
        if (value) onChange("");
        else ref.current?.blur();
      }
    };
    ref.current?.addEventListener("keydown", onKey);
    return () => ref.current?.removeEventListener("keydown", onKey);
  }, [value, onChange]);
  return (
    <div className={cn("relative w-[220px] max-w-full", className)}>
      <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-text-subtle" />
      <Input
        ref={ref}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder={placeholder}
        aria-label={placeholder}
        className="h-8 w-full rounded-lg pl-8 pr-7 text-xs"
      />
      {value ? (
        <button
          type="button"
          onClick={() => onChange("")}
          aria-label={tr("Clear search")}
          className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-1 text-text-subtle transition-colors hover:bg-surface-hover hover:text-text"
        >
          <X className="size-3" />
        </button>
      ) : null}
    </div>
  );
}

export function SectionHeader({
  title,
  count,
  action,
}: {
  title: string;
  count?: number;
  action?: ReactNode;
}) {
  return (
    <div className="mb-2.5 mt-6 flex items-center justify-between gap-3">
      <div className="flex items-center gap-2 text-[12px] font-label text-text-muted">
        {title}
        {count !== undefined ? (
          <span className="rounded-full bg-chip px-1.5 py-px font-mono text-[10.5px] leading-[15px] text-text-subtle">
            {count}
          </span>
        ) : null}
      </div>
      {action}
    </div>
  );
}

export function EmptyState({
  title,
  description,
  action,
  icon,
  className,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
  icon?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "entity-grid-span flex min-h-[136px] flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-border bg-surface-sunken/40 px-6 py-7 text-center",
        className,
      )}
    >
      {icon ? (
        <div className="mb-0.5 flex size-9 items-center justify-center rounded-xl border border-border-subtle bg-surface-raised text-text-subtle shadow-card">
          {icon}
        </div>
      ) : null}
      <div className="text-[13px] font-label text-text">{title}</div>
      {description ? (
        <div className="max-w-[440px] text-[12px] leading-[17px] text-text-muted">{description}</div>
      ) : null}
      {action ? <div className="mt-1.5 flex items-center gap-2">{action}</div> : null}
    </div>
  );
}

export function ErrorCallout({
  error,
  title,
  onRetry,
  extra,
}: {
  error: AgentError | { error_code: string; message: string; next_action?: string } | null;
  title?: string;
  onRetry?: () => void;
  extra?: ReactNode;
}) {
  if (!error) return null;
  const diagnostics = JSON.stringify(
    {
      error_code: error.error_code,
      message: error.message,
      request_state: (error as { request_state?: string }).request_state,
      route: window.location.hash.replace(/^#/, ""),
      ts: new Date().toISOString(),
    },
    null,
    2,
  );
  return (
    <Alert variant="error" className="mb-4">
      <AlertTriangle aria-hidden />
      <div className="flex flex-wrap items-start justify-between gap-2 pl-[25px]">
        <div className="min-w-0">
          <div className="text-sm font-label text-text">{title ?? tr("Something needs attention")}</div>
          <AlertDescription>
            <div>{localizeDaemonText(error.message)}</div>
            {error.next_action ? (
              <div className="mt-0.5 text-text-muted">
                {tr("Next: {next}", { next: localizeDaemonText(error.next_action) })}
              </div>
            ) : null}
            <div className="mt-1 font-mono text-2xs text-text-subtle">{error.error_code}</div>
          </AlertDescription>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {onRetry ? (
            <Button size="sm" variant="outline" onClick={onRetry}>
              {tr("Retry")}
            </Button>
          ) : null}
          {extra}
          <Button size="sm" variant="ghost" onClick={() => void copyText(diagnostics)} title={tr("Copy diagnostics")}>
            <Copy /> {tr("Diagnostics")}
          </Button>
        </div>
      </div>
    </Alert>
  );
}

export function DetailHeader({
  icon,
  title,
  subtitle,
  subtitleMono = true,
  pill,
  actions,
  toolbar,
  onBack,
}: {
  icon?: ReactNode;
  title: ReactNode;
  subtitle?: ReactNode;
  subtitleMono?: boolean;
  pill?: ReactNode;
  actions?: ReactNode;
  toolbar?: ReactNode;
  onBack?: () => void;
}) {
  return (
    <div className="mb-5">
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <div className="flex min-w-0 flex-1 items-start gap-2.5">
          {onBack ? (
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={onBack}
              aria-label={tr("Back")}
              className="mt-[7px] shrink-0 text-text-muted hover:text-text"
            >
              <ChevronRight className="rotate-180" />
            </Button>
          ) : null}
          {icon ? <div className="icon-tile mt-0.5 size-9 shadow-card">{icon}</div> : null}
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              <h1 className="min-w-0 truncate text-[20px] font-bold leading-[26px] tracking-[-0.02em] text-text">
                {title}
              </h1>
              {pill}
            </div>
            {subtitle ? (
              <div
                className={cn(
                  "mt-0.5 truncate text-[11.5px] leading-[16px] text-text-muted",
                  subtitleMono && "font-mono",
                )}
                title={typeof subtitle === "string" ? subtitle : undefined}
              >
                {subtitle}
              </div>
            ) : null}
          </div>
        </div>
        {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
      {toolbar ? <div className="mt-4 flex flex-wrap items-center gap-2">{toolbar}</div> : null}
    </div>
  );
}

export function DetailSection({
  title,
  action,
  children,
  className,
}: {
  title?: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("mb-5", className)}>
      {title || action ? (
        <div className="mb-2 flex min-h-6 items-center justify-between gap-2">
          <div className="text-[12px] font-label text-text-muted">{title}</div>
          {action}
        </div>
      ) : null}
      {children}
    </section>
  );
}

export function Panel({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("panel", className)}>{children}</div>;
}

export function SectionCard({
  title,
  description,
  action,
  children,
  className,
}: {
  title?: string;
  description?: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("panel mb-4 p-4", className)}>
      {title || action || description ? (
        <div className="mb-3 flex items-start justify-between gap-3">
          <div className="min-w-0">
            {title ? <div className="text-[13px] font-label text-text">{title}</div> : null}
            {description ? (
              <div className="mt-0.5 text-[11.5px] leading-[16px] text-text-muted">{description}</div>
            ) : null}
          </div>
          {action ? <div className="flex shrink-0 items-center gap-2">{action}</div> : null}
        </div>
      ) : null}
      <div className="grid gap-3">{children}</div>
    </section>
  );
}

export function InfoGrid({
  items,
  className,
}: {
  items: { label: string; value: ReactNode; wide?: boolean }[];
  className?: string;
}) {
  return (
    <div className={cn("grid gap-x-6 gap-y-3 sm:grid-cols-2", className)}>
      {items.map((item) => (
        <div key={item.label} className={cn("min-w-0", item.wide && "sm:col-span-2")}>
          <div className="text-[11px] leading-[15px] text-text-subtle">{item.label}</div>
          <div className="mt-0.5 min-w-0 break-words text-[12px] leading-[17px] font-medium text-text">
            {item.value}
          </div>
        </div>
      ))}
    </div>
  );
}

export function SettingRow({
  title,
  hint,
  children,
  className,
}: {
  title: ReactNode;
  hint?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex items-center justify-between gap-4 border-b border-border-subtle py-3 first:pt-0 last:border-b-0 last:pb-0",
        className,
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="text-[12.5px] font-label leading-[17px] text-text">{title}</div>
        {hint ? <div className="mt-0.5 text-[11.5px] leading-[16px] text-text-muted">{hint}</div> : null}
      </div>
      {children ? <div className="flex shrink-0 items-center gap-2">{children}</div> : null}
    </div>
  );
}

export function DangerZone({
  title,
  description,
  action,
  children,
}: {
  title?: string;
  description?: ReactNode;
  action?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <section className="mb-5 rounded-xl border border-danger/25 bg-danger-soft/35 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[12.5px] font-label text-text">{title ?? tr("Danger zone")}</div>
          {description ? (
            <div className="mt-0.5 text-[11.5px] leading-[16px] text-text-muted">{description}</div>
          ) : null}
        </div>
        {action ? <div className="flex shrink-0 flex-wrap items-center gap-2">{action}</div> : null}
      </div>
      {children}
    </section>
  );
}

export function PathLine({ value, className }: { value: string; className?: string }) {
  return (
    <div className={cn("group flex min-w-0 items-center gap-1.5", className)}>
      <span className="mono-wrap min-w-0 flex-1 truncate text-xs text-text-muted" title={value}>
        {value}
      </span>
      <button
        type="button"
        onClick={() => void copyText(value)}
        className="shrink-0 rounded p-1 text-text-subtle opacity-0 transition-opacity hover:bg-surface-hover hover:text-text group-hover:opacity-100 focus-visible:opacity-100"
        aria-label={tr("Copy path")}
        title={tr("Copy")}
      >
        <Copy className="size-3" />
      </button>
    </div>
  );
}

export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  destructive = true,
  confirmDisabled = false,
  keepOpen = false,
  onConfirm,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  confirmLabel: string;
  destructive?: boolean;
  confirmDisabled?: boolean;
  keepOpen?: boolean;
  onConfirm: () => Promise<boolean | void> | boolean | void;
  children?: ReactNode;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          {description ? <DialogDescription>{description}</DialogDescription> : null}
        </DialogHeader>
        {children}
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button
            variant={destructive ? "danger-solid" : "default"}
            disabled={confirmDisabled}
            onClick={() => {
              void Promise.resolve(onConfirm())
                .then((result) => {
                  if (result === false || keepOpen) return;
                  onOpenChange(false);
                })
                .catch(() => {});
            }}
          >
            {confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function FormRow({
  label,
  hint,
  children,
  className,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <label className={cn("grid gap-1.5", className)}>
      <span className="text-xs font-label text-text">{label}</span>
      {children}
      {hint ? <span className="text-2xs text-text-muted">{hint}</span> : null}
    </label>
  );
}

export function OpenFolderButton({ path, label }: { path: string; label?: string }) {
  return (
    <Button variant="ghost" size="sm" onClick={() => void copyText(path)} title={tr("Copy path: {path}", { path })}>
      <ExternalLink /> {label ?? tr("Reveal")}
    </Button>
  );
}
