// src/components/skills/SkillRequiresTab.test.tsx — a skill's Requires tab lists what its SKILL.md declares, in three groups.
//
// Secrets · Tools · Skills. Each row is name · state · a link to the
// page that owns the thing; no action in a row. Real
// QueryClientProvider; only the api module is mocked.
import { afterEach, describe, expect, test, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";

import { acceptance } from "@/test/acceptance";
import type { SkillOut } from "@/lib/api/skills";

import { SkillRequiresTab } from "./SkillRequiresTab";

vi.mock("@/lib/api/secret", () => ({ secretsApi: { list: vi.fn() } }));
const { secretsApi } = await import("@/lib/api/secret");

function Where() {
  return <div data-testid="where">{useLocation().pathname}</div>;
}

function renderTab(
  skillUid = "sk-gh-triage",
  requiresSecrets: SkillOut["requires_secrets"] = [],
  more: Partial<SkillOut> = {},
) {
  const skill = {
    uid: skillUid,
    requires_declared: true,
    requires_secrets: requiresSecrets,
    requires_tools: [],
    requires_skills: [],
    ...more,
  } as SkillOut;
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={["/skills/gh-triage/requires"]}>
        <Routes>
          <Route path="/skills/:name/:tab" element={<SkillRequiresTab skill={skill} />} />
          <Route path="*" element={null} />
        </Routes>
        <Where />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.clearAllMocks());

describe("SkillRequiresTab", () => {
  acceptance(
    "web-ui",
    "the requires tab lists a skill's secrets and opens Secrets for a missing one",
    async () => {
      renderTab("sk-gh-triage", [
        { name: "GITHUB_TOKEN", is_set: true },
        { name: "NPM_TOKEN", is_set: false },
      ]);
      await screen.findByText("secret NPM_TOKEN is not set");
      const section = screen.getByTestId("skill-requires-secrets");
      const [set, missing] = within(section).getAllByRole("listitem");
      expect(within(set).getByText("GITHUB_TOKEN")).toBeInTheDocument();
      expect(within(set).getByText("Set")).toBeInTheDocument();
      expect(within(set).getByRole("link", { name: "View in Secrets" })).toBeInTheDocument();
      expect(within(missing).getByText("secret NPM_TOKEN is not set")).toBeInTheDocument();
      // A person's task: a link to Secrets, no hand-off prompt, no command.
      expect(within(section).queryByRole("button", { name: "Copy prompt" })).toBeNull();
      expect(within(section).queryByText(/coffer /)).toBeNull();
      fireEvent.click(within(missing).getByRole("link", { name: "View in Secrets" }));
      expect(screen.getByTestId("where")).toHaveTextContent("/secrets/secret%2FNPM_TOKEN");
    },
  );

  acceptance("web-ui", "the requires tab names a secret by its label", async () => {
    vi.mocked(secretsApi.list).mockResolvedValue({
      refs: [{ ref: "secret/s-1a2b", label: "Shopee account" }],
    } as never);
    renderTab("sk-named", [{ name: "s-1a2b", is_set: true }]);
    expect(await screen.findByText("Shopee account")).toBeInTheDocument();
    expect(screen.queryByText("s-1a2b")).toBeNull();
    fireEvent.click(screen.getByRole("link", { name: "View in Secrets" }));
    expect(screen.getByTestId("where")).toHaveTextContent("/secrets/secret%2Fs-1a2b");
  });

  test("a skill that declares only secrets lists them without an empty state", async () => {
    renderTab("sk-secrets-only", [{ name: "API_KEY", is_set: false }]);
    expect(await screen.findByText("secret API_KEY is not set")).toBeInTheDocument();
    expect(screen.queryByText("Nothing required")).toBeNull();
  });

  test("tools show their kind and state, with a link to the page that owns them", async () => {
    renderTab("sk-tools", [], {
      requires_tools: [
        {
          name: "github",
          uid: "t-1",
          kind: "mcp_server",
          status: "off",
          why: null,
          missing_agent_names: [],
        },
        {
          name: "billing-api",
          uid: "t-2",
          kind: "custom_tools",
          status: "failing",
          why: "401",
          missing_agent_names: [],
        },
        {
          name: "linear",
          uid: "t-3",
          kind: "mcp_server",
          status: "healthy",
          why: null,
          missing_agent_names: [],
        },
      ],
    });
    const section = await screen.findByTestId("skill-requires-tools");
    const [off, failing, healthy] = within(section).getAllByRole("listitem");
    expect(off).toHaveTextContent("githubMCP serverOff");
    expect(within(off).getByRole("link", { name: "View in MCP servers" })).toHaveAttribute(
      "href",
      "/mcp-servers/github",
    );
    expect(failing).toHaveTextContent("Custom tools");
    expect(failing).toHaveTextContent("Failing");
    expect(within(failing).getByRole("link", { name: "View in Custom tools" })).toHaveAttribute(
      "href",
      "/custom-tools/billing-api",
    );
    expect(healthy).toHaveTextContent("Healthy");
  });

  test("skills it loads say whether they reach the same agents", async () => {
    renderTab("sk-skills", [], {
      requires_skills: [
        {
          name: "coffer-evidence",
          uid: "s-1",
          found: true,
          delivered_to_same_agents: true,
          missing_agent_names: [],
        },
        {
          name: "writer",
          uid: "s-2",
          found: true,
          delivered_to_same_agents: false,
          missing_agent_names: ["Codex"],
        },
        {
          name: "ghost",
          uid: null,
          found: false,
          delivered_to_same_agents: false,
          missing_agent_names: [],
        },
      ],
    });
    const section = await screen.findByTestId("skill-requires-skills");
    const [ok, partial, gone] = within(section).getAllByRole("listitem");
    expect(ok).toHaveTextContent("Delivered to the same agents");
    expect(within(ok).getByRole("link", { name: "View in Skills" })).toHaveAttribute(
      "href",
      "/skills/coffer-evidence",
    );
    expect(partial).toHaveTextContent("Not delivered to Codex");
    expect(gone).toHaveTextContent("Not in your library");
    expect(within(gone).queryByRole("link")).toBeNull();
  });

  test("a skill that declares nothing says so", async () => {
    renderTab("sk-nothing", []);
    expect(await screen.findByText("Nothing required")).toBeInTheDocument();
  });
});
