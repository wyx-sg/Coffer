// src/components/sessions/DeleteSessionDialog.tsx — the confirmation before a
// conversation is deleted (spec chat "Rename and delete a conversation through
// its agent"). It names the row and says what Delete does: the conversation
// goes from the agent as well and cannot be recovered; the files the agent
// changed stay. It closes only when the delete has succeeded.
import { useTranslation } from "react-i18next";

import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import type { SessionRowData } from "@/lib/sessions/rows";

interface Props {
  /** The row being deleted; null keeps the dialog closed. */
  row: SessionRowData | null;
  pending: boolean;
  onCancel: () => void;
  onConfirm: (row: SessionRowData) => Promise<unknown>;
}

export function DeleteSessionDialog({ row, pending, onCancel, onConfirm }: Props) {
  const { t } = useTranslation();
  // The title stays through the close animation, so the question does not go blank.
  const title = row?.title ?? "";
  return (
    <ConfirmDialog
      open={row !== null}
      onOpenChange={(open) => !open && onCancel()}
      title={t("sessions.delete.title", { title })}
      description={t("sessions.delete.conversationBody")}
      confirmLabel={t("sessions.delete.conversationConfirm")}
      pendingLabel={t("common.deleting")}
      errorTitle={t("sessions.delete.failed")}
      pending={pending}
      onConfirm={() => (row ? onConfirm(row) : undefined)}
    />
  );
}
