// src/components/DetailNotFound.tsx — a detail pane whose object is gone (board 1.1.16).
//
// A page-size EmptyState: the kind's title, the id that was asked for, and a
// button back to the list. One component for every kind; the per-kind copy
// lives in `listStates.kinds.<kind>`.
import { ArrowLeft, SearchX } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { Trans, useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { EmptyState } from "@/components/EmptyState";
import type { ListKind } from "@/components/ListPaneStates";
import { Button } from "@/components/ui/button";

interface Props {
  kind: ListKind;
  /** What the address named (a name or a uid). */
  id: string;
  /** The list this detail belongs to. */
  backTo: string;
  icon?: LucideIcon;
}

export function DetailNotFound({ kind, id, backTo, icon = SearchX }: Props) {
  const { t } = useTranslation();
  const mono = <span className="font-mono text-xs text-text" />;
  return (
    <EmptyState
      size="page"
      icon={icon}
      title={t(`listStates.kinds.${kind}.notFoundTitle`)}
      description={
        <Trans
          i18nKey={`listStates.kinds.${kind}.notFoundBody`}
          values={{ id }}
          components={{ mono }}
        />
      }
      action={
        <Button asChild>
          <Link to={backTo}>
            <ArrowLeft aria-hidden /> {t(`listStates.kinds.${kind}.back`)}
          </Link>
        </Button>
      }
    />
  );
}
