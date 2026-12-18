import { useEffect, useRef, type ReactNode } from "react";
import {
  AlertTriangle,
  Check,
  ChevronRight,
  Copy,
  ExternalLink,
  Search,
  X,
} from "lucide-react";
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

export function toneForStatus(status: string | undefined | null): StatusTone {
  const value = (status ?? "").toLowerCase();
  if (["connected", "healthy", "reachable", "synced", "enabled", "ready", "ok", "linked", "inline", "valid", "running", "active", "completed"].some((s) => value.includes(s))) return "ok";
  if (["connecting", "checking", "starting", "syncing", "loading"].some((s) => value.includes(s))) return "info";
  if (["pending", "approval"].some((s) => value.includes(s))) return "pending";
  if (["warn", "attention", "stale", "drift", "malformed", "unreachable", "degraded", "missing", "needs"].some((s) => value.includes(s))) return "warn";
  if (["error", "failed", "invalid", "rejected", "offline", "refused", "kicked", "stopped"].some((s) => value.includes(s))) return "error";
  if (["disabled", "off", "paused", "unused", "detected", "stopped", "unknown", "unsupported"].some((s) => value.includes(s))) return "off";
  if (!value) return "off";
  return "info";
}

const toneClasses: Record<StatusTone, string> = {
  ok: "bg-success-soft text-success",
  info: "bg-accent-soft text-accent-text",
  pending: "bg-warning-soft text-warning ring-1 ring-warning/30",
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
        "inline-flex h-5 shrink-0 items-center gap-1 rounded-full px-2 text-2xs font-label",
        toneClasses[tone],
        className,
      )}
    >
      {tone === "ok" ? <Check className="size-2.5" strokeWidth={2.4} aria-hidden /> : null}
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
  return (
    <StatusPill
      tone={tone}
      label={riskDisplayLabel(risk)}
      title={tr("Declared risk: {risk}", { risk })}
    />
  );
}

export function EntityGrid({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("entity-grid", className)}>{children}</div>;
}

export function EntityCard({
  icon,
  title,
  subtitle,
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
      <div className="flex min-w-0 items-center gap-2.5">
        {icon ? (
          <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border-subtle bg-surface-sunken">
            {icon}
          </span>
        ) : null}
        <div className="min-w-0 flex-1 truncate text-sm font-label text-text">{title}</div>
        {pill}
      </div>
      {subtitle ? (
        <div className="truncate font-mono text-xs text-text-muted" title={typeof subtitle === "string" ? subtitle : undefined}>
          {subtitle}
        </div>
      ) : null}
      <div className="min-h-0 flex-1 overflow-hidden">
        {rows ? (
          <div className="grid grid-cols-2 gap-x-4 gap-y-1.5">
            {rows.slice(0, 4).map((row) => (
              <div key={row.label} className="min-w-0">
                <div className="truncate text-2xs text-text-subtle">{row.label}</div>
                <div className="truncate text-xs font-medium text-text">{row.value}</div>
              </div>
            ))}
          </div>
        ) : null}
        {secondary ? <div className="mt-1 truncate text-xs text-text-muted">{secondary}</div> : null}
      </div>
      <div className="flex h-7 min-w-0 shrink-0 items-center justify-between gap-2">
        <div className="min-w-0 truncate text-2xs text-text-subtle">{footerLeft}</div>
        <div
          className="flex shrink-0 items-center gap-2"
          onClick={(event) => event.stopPropagation()}
          onKeyDown={(event) => event.stopPropagation()}
        >
          {footer}
        </div>
      </div>
    </div>
  );
}

export function SkeletonCards({ count = 4 }: { count?: number }) {
  return (
    <EntityGrid>
      {Array.from({ length: count }).map((_, index) => (
        <div key={index} className="entity-card pointer-events-none">
          <div className="flex items-center gap-2.5">
            <Skeleton className="size-7 rounded-md" />
            <Skeleton className="h-4 w-36" />
          </div>
          <Skeleton className="h-3 w-52" />
          <div className="grid grid-cols-2 gap-3">
            <Skeleton className="h-7" />
            <Skeleton className="h-7" />
            <Skeleton className="h-7" />
            <Skeleton className="h-7" />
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
}: {
  title: string;
  subtitle?: string;
  actions?: ReactNode;
}) {
  return (
    <div className="mb-5 flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h1 className="text-lg font-bold tracking-[-0.01em] text-text">{title}</h1>
        {subtitle ? <p className="mt-0.5 text-xs text-text-muted">{subtitle}</p> : null}
      </div>
      {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}

export function SearchField({
  value,
  onChange,
  placeholder,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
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
    <div className="relative w-[240px] max-w-full">
      <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-text-subtle" />
      <Input
        ref={ref}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder={placeholder}
        aria-label={placeholder}
        className="h-control-md w-full pl-8 pr-7 text-xs"
      />
      {value ? (
        <button
          type="button"
          onClick={() => onChange("")}
          aria-label={tr("Clear search")}
          className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-text-subtle hover:bg-surface-hover hover:text-text"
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
    <div className="mb-3 mt-6 flex items-center justify-between gap-3 first:mt-0">
      <div className="flex items-center gap-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
        {title}
        {count !== undefined ? <span className="font-mono normal-case tracking-normal text-text-muted">{count}</span> : null}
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
        "entity-grid-span flex min-h-[152px] flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-border bg-surface-sunken/50 px-6 py-8 text-center",
        className,
      )}
    >
      {icon ? <div className="text-text-subtle">{icon}</div> : null}
      <div className="text-sm font-label text-text">{title}</div>
      {description ? <div className="max-w-[420px] text-xs text-text-muted">{description}</div> : null}
      {action ? <div className="mt-1 flex items-center gap-2">{action}</div> : null}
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
          <Button
            size="sm"
            variant="ghost"
            onClick={() => void copyText(diagnostics)}
            title={tr("Copy diagnostics")}
          >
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
  pill,
  actions,
  onBack,
}: {
  icon?: ReactNode;
  title: ReactNode;
  subtitle?: ReactNode;
  pill?: ReactNode;
  actions?: ReactNode;
  onBack?: () => void;
}) {
  return (
    <div className="mb-5 flex flex-wrap items-start justify-between gap-3">
      <div className="flex min-w-0 items-start gap-3">
        {onBack ? (
          <Button variant="ghost" size="icon-sm" onClick={onBack} aria-label={tr("Back")} className="mt-0.5">
            <ChevronRight className="rotate-180" />
          </Button>
        ) : null}
        {icon ? (
          <div className="flex size-9 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-surface-raised shadow-lifted">
            {icon}
          </div>
        ) : null}
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="truncate text-xl font-bold tracking-[-0.01em] text-text">{title}</h1>
            {pill}
          </div>
          {subtitle ? (
            <div className="mt-0.5 break-all font-mono text-xs text-text-muted">{subtitle}</div>
          ) : null}
        </div>
      </div>
      {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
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
        <div className="mb-2 flex items-center justify-between gap-2">
          <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">{title}</div>
          {action}
        </div>
      ) : null}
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
  onConfirm,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  confirmLabel: string;
  destructive?: boolean;
  onConfirm: () => Promise<void> | void;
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
            onClick={() => {
              void Promise.resolve(onConfirm()).then(() => onOpenChange(false));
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
    <Button
      variant="ghost"
      size="sm"
      onClick={() => void copyText(path)}
      title={tr("Copy path: {path}", { path })}
    >
      <ExternalLink /> {label ?? tr("Reveal")}
    </Button>
  );
}
