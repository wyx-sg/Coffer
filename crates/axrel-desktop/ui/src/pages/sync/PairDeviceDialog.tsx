import { api, approvePairWithPresence, consumePairWithPresence } from "@/api";
import { FormRow, StatusPill } from "@/components/AppUi";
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
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import type { SyncStatusResponse } from "@/types";

export interface SyncPairCode {
  machine_id: string;
  name: string;
  code: string;
}

export interface SyncPairRequestResponse {
  ok: boolean;
  request_id: string;
  machine_id: string;
  codes: SyncPairCode[];
  status: SyncStatusResponse;
}

export interface SyncPairRequestView {
  request_id: string;
  machine_id: string;
  name: string;
  created_at: number;
  code: string;
}

export interface SyncPairListResponse {
  requests: SyncPairRequestView[];
  self_machine_id: string;
}

export interface SyncPairApproveResponse {
  ok: boolean;
  request_id: string;
  code: string;
  keyshare_path: string;
  status: SyncStatusResponse;
}

export interface SyncPairConsumeResponse {
  ok: boolean;
  consumed: boolean;
  fingerprint?: string | null;
  status: SyncStatusResponse;
}
import { Check, KeyRound, Laptop, RefreshCw, ShieldCheck } from "lucide-react";
import { useEffect, useState } from "react";

export function formatSasCode(code: string): string {
  const digits = code.replace(/\s+/g, "");
  if (digits.length === 6) {
    return `${digits.slice(0, 3)} ${digits.slice(3)}`;
  }
  return code;
}

export interface PairDeviceDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  keyDiffers: boolean;
  requests: SyncPairRequestView[];
  onCompleted: () => Promise<void> | void;
}

export function PairDeviceDialog({
  open,
  onOpenChange,
  keyDiffers,
  requests: initialRequests,
  onCompleted,
}: PairDeviceDialogProps) {
  const { toast } = useToast();
  const [requests, setRequests] = useState<SyncPairRequestView[]>(initialRequests);
  const [generatedCodes, setGeneratedCodes] = useState<SyncPairCode[]>([]);
  const [selectedMachine, setSelectedMachine] = useState<string>("");
  const [expectedCode, setExpectedCode] = useState<string>("");
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    setRequests(initialRequests);
  }, [initialRequests]);

  async function refreshRequests() {
    setBusy("refresh");
    const res = await api<SyncPairListResponse>("/v1/sync/pair");
    setBusy(null);
    if (res.ok && res.data) {
      setRequests(res.data.requests);
    } else if (res.error) {
      toast.error(res.error.message, { description: res.error.next_action });
    }
  }

  async function createRequest() {
    setBusy("request");
    const res = await api<SyncPairRequestResponse>("/v1/sync/pair/request", {
      method: "POST",
      body: "{}",
    });
    setBusy(null);
    if (res.ok && res.data) {
      setGeneratedCodes(res.data.codes);
      if (res.data.codes.length === 1 && res.data.codes[0]) {
        setSelectedMachine(res.data.codes[0].machine_id);
        setExpectedCode(res.data.codes[0].code);
      }
      toast.success(tr("Pairing request created"));
      await onCompleted();
    } else {
      toast.error(res.error?.message ?? tr("Pairing request failed"), {
        description: res.error?.next_action,
      });
    }
  }

  async function approveRequest(req: SyncPairRequestView) {
    setBusy(`approve:${req.request_id}`);
    const res = await approvePairWithPresence<SyncPairApproveResponse>(req.request_id);
    setBusy(null);
    if (res.ok && res.data) {
      toast.success(tr("Pairing approved (code {code})", { code: formatSasCode(res.data.code) }));
      setRequests((prev) => prev.filter((item) => item.request_id !== req.request_id));
      await onCompleted();
    } else {
      toast.error(res.error?.message ?? tr("Pairing approval failed"), {
        description: res.error?.next_action,
      });
    }
  }

  async function completePairing() {
    const cleanCode = expectedCode.replace(/\s+/g, "").trim();
    const machine = selectedMachine.trim();
    setBusy("consume");
    const res = await consumePairWithPresence<SyncPairConsumeResponse>(cleanCode || null, machine || null);
    setBusy(null);
    if (res.ok && res.data) {
      if (res.data.consumed) {
        toast.success(tr("Pairing complete — vault key unlocked"));
        onOpenChange(false);
        await onCompleted();
      } else {
        toast.info(tr("No approved keyshare found yet"), {
          description: tr("Approve the pairing request on your other Mac first, then retry."),
        });
      }
    } else {
      toast.error(res.error?.message ?? tr("Pairing completion failed"), {
        description: res.error?.next_action,
      });
    }
  }

  const incomingSection = (
    <div className="rounded-xl border border-border bg-surface-raised/60 p-3.5">
      <div className="mb-2.5 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ShieldCheck className="size-4 text-accent" />
          <span className="text-xs font-label text-text">{tr("Pending pairing requests")}</span>
          {requests.length > 0 ? <StatusPill tone="warn" label={String(requests.length)} /> : null}
        </div>
        <Button size="sm" variant="ghost" loading={busy === "refresh"} onClick={() => void refreshRequests()}>
          <RefreshCw className="size-3.5" /> {tr("Refresh requests")}
        </Button>
      </div>
      {requests.length === 0 ? (
        <p className="text-xs text-text-muted">{tr("No incoming pairing requests right now.")}</p>
      ) : (
        <div className="grid gap-2">
          {requests.map((req) => (
            <div
              key={req.request_id}
              className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-surface p-3"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <Laptop className="size-3.5 text-text-subtle" />
                  <span className="text-xs font-label text-text">{req.name || req.machine_id}</span>
                  <span className="font-mono text-2xs text-text-subtle">{req.machine_id.slice(0, 12)}</span>
                </div>
                <div className="mt-1 flex items-center gap-2">
                  <span className="rounded bg-accent-soft px-2 py-0.5 font-mono text-sm font-semibold tracking-widest text-accent-text">
                    {formatSasCode(req.code)}
                  </span>
                  <span className="text-2xs text-text-muted">
                    {tr("Verify code {code} matches the other Mac, then approve.", {
                      code: formatSasCode(req.code),
                    })}
                  </span>
                </div>
              </div>
              <Button size="sm" loading={busy === `approve:${req.request_id}`} onClick={() => void approveRequest(req)}>
                <Check className="size-3.5" /> {tr("Approve with Touch ID")}
              </Button>
            </div>
          ))}
        </div>
      )}
    </div>
  );

  const joinSection = (
    <div className="rounded-xl border border-border bg-surface-raised/60 p-3.5">
      <div className="mb-2 flex items-center gap-2">
        <KeyRound className="size-4 text-accent" />
        <span className="text-xs font-label text-text">{tr("Pair this Mac with an existing vault")}</span>
      </div>
      <p className="text-xs text-text-muted">
        {tr("Step 1: create a pairing request and compare the six-digit code on your already-synced Mac.")}
      </p>
      <div className="mt-2.5 flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant={keyDiffers ? "default" : "outline"}
          loading={busy === "request"}
          onClick={() => void createRequest()}
        >
          {tr("Create pairing request")}
        </Button>
      </div>
      {generatedCodes.length > 0 ? (
        <div className="mt-3 rounded-lg border border-border bg-surface p-3">
          <div className="text-2xs text-text-muted">
            {tr("Compare this six-digit code on your other Mac, then approve it there:")}
          </div>
          <div className="mt-2 grid gap-1.5">
            {generatedCodes.map((entry) => {
              const selected = selectedMachine === entry.machine_id;
              return (
                <button
                  key={entry.machine_id}
                  type="button"
                  onClick={() => {
                    setSelectedMachine(entry.machine_id);
                    setExpectedCode(entry.code);
                  }}
                  className={`flex items-center justify-between rounded-lg border px-2.5 py-2 text-left transition-colors ${
                    selected ? "border-accent bg-accent-soft/40" : "border-border-subtle hover:border-border"
                  }`}
                >
                  <span className="text-xs font-label text-text">{entry.name || entry.machine_id}</span>
                  <span className="font-mono text-sm font-semibold tracking-widest text-accent-text">
                    {formatSasCode(entry.code)}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      ) : null}
      <div className="mt-3.5 border-t border-border-subtle pt-3">
        <p className="mb-2 text-xs text-text-muted">
          {tr("Step 2: after approving on your other Mac, enter the six-digit code and confirm with Touch ID.")}
        </p>
        <div className="flex flex-wrap items-end gap-2">
          <div className="min-w-[180px] flex-1">
            <FormRow label={tr("Six-digit verification code")}>
              <Input
                value={expectedCode}
                onChange={(event) => setExpectedCode(event.target.value)}
                placeholder="123 456"
                inputMode="numeric"
                className="font-mono tracking-widest"
              />
            </FormRow>
          </div>
          <Button size="sm" loading={busy === "consume"} onClick={() => void completePairing()}>
            <ShieldCheck className="size-3.5" /> {tr("Complete pairing with Touch ID")}
          </Button>
        </div>
      </div>
    </div>
  );

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] max-w-[580px] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{tr("Pair another Mac")}</DialogTitle>
          <DialogDescription>
            {tr(
              "Verify the six-digit code on both Macs before approving with Touch ID. Pairing keys stay inside macOS Keychain.",
            )}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-3">
          {keyDiffers ? (
            <>
              {joinSection}
              {incomingSection}
            </>
          ) : (
            <>
              {incomingSection}
              {joinSection}
            </>
          )}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Close")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
