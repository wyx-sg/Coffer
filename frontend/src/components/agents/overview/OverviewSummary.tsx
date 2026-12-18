// src/components/agents/overview/OverviewSummary.tsx — "What this agent can use": two tiles, each opening its tab.
//
// MCP servers and Skills — a grid of cards, each a name with its icon and a
// chevron, the count in big type, one fact line and, when something of the
// agent's own waits for a look, a warning "N to review". Every number comes from
// useAgentCounts, the same queries the tabs read, so the tile and the tab agree.
import { Link } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { ChevronRight, Server, Sparkle, type LucideIcon } from "lucide-react";

import { Section } from "@/components/Section";
import { StatusWord } from "@/components/status/StatusWord";
import { Skeleton } from "@/components/ui/skeleton";
import { abbreviateHomePath } from "@/lib/agents/display";
import { agentHasTab, agentTabPath, type AgentTab } from "@/lib/agents/routes";
import type { AgentOut, AgentTypeOut } from "@/lib/api/agents";
import { useAgentCounts } from "@/lib/hooks/useAgentCounts";

import { SectionLine } from "./OverviewParts";
import { baseName, mcpConfigPath } from "./paths";
import { mcpLine, skillsLine, type SummaryLine } from "./summaryLines";

const K = "agents.overviewTab.summary";

interface Props {
  agent: AgentOut;
  typeRow: AgentTypeOut;
  /** No `coffer` entry yet: the MCP tile says nothing reaches it until connected. */
  notConnected?: boolean;
}

export function OverviewSummary({ agent, typeRow, notConnected = false }: Props) {
  const { t } = useTranslation();
  const counts = useAgentCounts(agent.uid);

  const ctx = {
    notConnected,
    mcpFile: baseName(mcpConfigPath(agent, typeRow)),
    skillDir: abbreviateHomePath(typeRow.default_skill_dir),
  };

  const tiles: { tab: AgentTab; icon: LucideIcon; summary: SummaryLine | undefined }[] = [
    { tab: "mcp-servers", icon: Server, summary: mcpLine(t, counts.mcp, ctx) },
    { tab: "skills", icon: Sparkle, summary: skillsLine(t, counts.skills, ctx) },
  ];

  return (
    <Section title={t(`${K}.heading`)} as="h2">
      <SectionLine>{t(`${K}.description`)}</SectionLine>
      <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        {tiles
          .filter(({ tab }) => agentHasTab(agent, tab))
          .map(({ tab, icon: Icon, summary }) => (
            <li key={tab} className="flex">
              <Link
                to={agentTabPath(agent.type, tab)}
                className="flex min-h-[110px] w-full flex-col gap-1.5 rounded-xl border border-border bg-surface-raised px-4 py-3.5 text-text transition-colors hover:bg-surface-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus-ring"
              >
                <span className="flex items-center gap-2 text-sm font-medium">
                  <Icon aria-hidden className="size-4 shrink-0 text-text-muted" />
                  <span className="grow">{t(`${K}.title.${tab}`)}</span>
                  <ChevronRight aria-hidden className="size-3.5 shrink-0 text-text-subtle" />
                </span>
                {summary ? (
                  <>
                    <span className="text-2xl font-semibold leading-8 tracking-tight">
                      {summary.count}
                    </span>
                    <span className="break-words text-xs text-text-muted">{summary.line}</span>
                    {summary.toReview ? (
                      <StatusWord tone="warn" className="mt-0.5">
                        {t(`${K}.toReview`, { count: summary.toReview })}
                      </StatusWord>
                    ) : null}
                  </>
                ) : (
                  <Skeleton className="mt-2 h-3.5 w-32" />
                )}
              </Link>
            </li>
          ))}
      </ul>
    </Section>
  );
}
