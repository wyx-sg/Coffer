// src/components/agents/detail/AgentDetailTabs.tsx — the agent page's tabs, each at its own path.
//
// Overview · Skills · MCP servers · Sessions — no counts. The open tab is the
// path segment (`useDetailTab`); only the open tab is mounted, so a tab reads
// its data when it is opened. There is no Model tab: the model is a section of
// Overview. A tab whose feature the agent's type lacks (the daemon's `features`
// list: no sessions for Antigravity) is not shown at all.
import { useTranslation } from "react-i18next";

import { AgentMcpServersTab } from "@/components/agents/AgentMcpServersTab";
import { AgentOverviewTab } from "@/components/agents/AgentOverviewTab";
import { AgentSkillsTab } from "@/components/agents/AgentSkillsTab";
import type { useAgentRowActions } from "@/components/agents/list/useAgentRowActions";
import { AgentSessionsTab } from "@/components/agents/sessions/AgentSessionsTab";
import { DetailTabsMore, type DetailTab } from "@/components/DetailTabsMore";
import { Tabs, TabsContent } from "@/components/ui/tabs";
import {
  AGENT_TABS,
  agentBasePath,
  agentHasTab,
  DEFAULT_AGENT_TAB,
  type AgentTab,
} from "@/lib/agents/routes";
import type { AgentOut, AgentTypeOut } from "@/lib/api/agents";
import { useDetailTab } from "@/lib/detailTabs";

interface Props {
  agent: AgentOut;
  typeRow: AgentTypeOut;
  rowActions: ReturnType<typeof useAgentRowActions>;
}

const LABEL_KEY: Record<AgentTab, string> = {
  overview: "agents.tabs.overview",
  skills: "agents.tabs.skills",
  "mcp-servers": "agents.tabs.mcpServers",
  sessions: "agents.tabs.sessions",
};

export function AgentDetailTabs({ agent, typeRow, rowActions }: Props) {
  const { t } = useTranslation();
  const [requested, setTab] = useDetailTab(
    AGENT_TABS,
    DEFAULT_AGENT_TAB,
    agentBasePath(agent.type),
  );
  // A tab the type lacks (an old link) opens Overview instead.
  const tab = agentHasTab(agent, requested) ? requested : DEFAULT_AGENT_TAB;
  const entry = (id: AgentTab): DetailTab => ({ id, label: t(LABEL_KEY[id]) });
  const { open } = rowActions;
  const overviewActions = {
    onConnection: (kind: "connect" | "disconnect") => open.change(kind),
    onChangeConfigDir: open.configDir,
    busy: !!rowActions.pending,
  };

  return (
    <Tabs value={tab} onValueChange={setTab} className="flex min-h-0 flex-col">
      <DetailTabsMore
        tabs={AGENT_TABS.filter((id) => agentHasTab(agent, id)).map(entry)}
        more={[]}
        value={tab}
        onSelect={setTab}
        moreLabel={t("agents.tabs.more")}
        className="overflow-x-auto"
      />
      <TabsContent value={tab} className="mt-[18px] min-h-0">
        {tab === "overview" && (
          <AgentOverviewTab agent={agent} typeRow={typeRow} actions={overviewActions} />
        )}
        {tab === "skills" && <AgentSkillsTab agent={agent} />}
        {tab === "mcp-servers" && <AgentMcpServersTab agent={agent} />}
        {tab === "sessions" && <AgentSessionsTab agent={agent} />}
      </TabsContent>
    </Tabs>
  );
}
