import { tr } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";

export function PairOwnerDialog({
  open,
  onOpenChange,
  pairCode,
  onRegenerate,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  pairCode: string | null;
  onRegenerate: () => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[400px]">
        <DialogHeader>
          <DialogTitle>{tr("Pair an owner")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3 text-center">
          <div className="rounded-xl border border-border bg-surface-sunken px-4 py-5 font-mono text-2xl font-bold tracking-[0.2em]">
            {pairCode}
          </div>
          <p className="text-xs text-text-muted">
            {tr("Send this code to the bot in a private chat (or")} <span className="font-mono">/start {pairCode}</span>
            {tr("). This dialog closes when a new owner pairs.")}
          </p>
          <Button variant="outline" onClick={onRegenerate}>
            {tr("Generate new code")}
          </Button>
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
