import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { tr } from "@/i18n";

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
  onConfirm: () => Promise<boolean | undefined> | boolean | undefined;
  children?: ReactNode;
}) {
  const [pending, setPending] = useState(false);
  return (
    <Dialog open={open} onOpenChange={(next) => (!pending ? onOpenChange(next) : undefined)}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          {description ? <DialogDescription>{description}</DialogDescription> : null}
        </DialogHeader>
        {children}
        <DialogFooter>
          <Button variant="ghost" disabled={pending} onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button
            variant={destructive ? "danger-solid" : "default"}
            disabled={confirmDisabled || pending}
            loading={pending}
            onClick={() => {
              if (pending) return;
              setPending(true);
              void Promise.resolve(onConfirm())
                .then((result) => {
                  if (result === false || keepOpen) return;
                  onOpenChange(false);
                })
                .catch(() => {})
                .finally(() => setPending(false));
            }}
          >
            {confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
