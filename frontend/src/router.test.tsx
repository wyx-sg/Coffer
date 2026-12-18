// frontend/src/router.test.tsx
// The real route table under a memory router: where the root redirects, that
// every page resolves to a live surface, and that an unknown address is
// "page not found".
// (A memory router rather than a data router: react-router's data-router
// navigation builds a fetch Request, and jsdom's AbortSignal is not the one
// undici's Request accepts.)
import { beforeEach, expect, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, useLocation, useRoutes } from "react-router-dom";

import { acceptance } from "@/test/acceptance";
import { routes } from "@/router";

vi.mock("@/lib/api/client", async (orig) => ({
  ...(await orig<typeof import("@/lib/api/client")>()),
  getApiClient: vi.fn(),
}));
const { getApiClient } = await import("@/lib/api/client");

/** Every GET answers an empty, well-formed body; the calls are recorded. */
function mockApi() {
  const get = vi.fn().mockImplementation(() =>
    Promise.resolve({
      data: {
        resources: [],
        // GET /agents/types, /providers, /fs/editors, /secrets/approvals: the
        // pages the table mounts read these through the request modules.
        types: [],
        install_handoff: null,
        providers: [],
        editors: [],
        approvals: [],
        groups: [],
        agents: [],
        candidates: [],
        entries: [],
        // GET /attention — pages with attention banners read it.
        items: [],
        errors: [],
        status: "ready",
        version: "0.0.0",
        port: 1,
        started_at: "2026-01-01T00:00:00Z",
        features: {},
        totals: { input_tokens: 0, output_tokens: 0 },
        refs: [],
      },
      error: undefined,
    }),
  );
  vi.mocked(getApiClient).mockReturnValue({ GET: get } as unknown as ReturnType<
    typeof getApiClient
  >);
  return get;
}

function renderAt(path: string) {
  const location = { pathname: "" };
  function Probe() {
    location.pathname = useLocation().pathname;
    return null;
  }
  function AppRoutes() {
    return useRoutes(routes);
  }
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <AppRoutes />
        <Probe />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return location;
}

beforeEach(() => {
  vi.clearAllMocks();
});

acceptance("web-ui", "the root opens the Agents page", async () => {
  const get = mockApi();
  const location = renderAt("/");

  // `/` redirects to the first sidebar page, Agents, and marks it current.
  await waitFor(() => expect(location.pathname).toBe("/agents"), { timeout: 5_000 });
  expect(
    await screen.findByRole("heading", { level: 1, name: "Agents" }, { timeout: 5_000 }),
  ).toBeInTheDocument();
  expect(screen.getByRole("link", { name: "Agents" })).toHaveAttribute("aria-current", "page");
  expect(screen.queryByRole("link", { name: "Overview" })).toBeNull();
  expect(screen.queryByText(/page not found/i)).not.toBeInTheDocument();

  // /agents still opens the Agents page.
  cleanup();
  renderAt("/agents");
  expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();

  // The MCP servers surface asks the daemon for MCP servers only.
  cleanup();
  get.mockClear();
  const mcp = renderAt("/mcp-servers");
  await waitFor(() => expect(mcp.pathname).toBe("/mcp-servers"));
  await waitFor(() =>
    expect(get).toHaveBeenCalledWith("/resources", { params: { query: { kind: "mcp_server" } } }),
  );
  const resourceQueries = get.mock.calls.filter((call) => call[0] === "/resources");
  for (const call of resourceQueries) {
    expect(call[1]).toEqual({ params: { query: { kind: "mcp_server" } } });
  }
});

test("an address the app does not answer is page not found", async () => {
  mockApi();
  // /usage is gone: Usage is a tab of Model providers (no redirect); Activity is gone too.
  for (const path of ["/chat", "/resources", "/audit", "/usage", "/activity"]) {
    const location = renderAt(path);
    expect(await screen.findByText("Nothing lives at this address")).toBeInTheDocument();
    expect(location.pathname).toBe(path);
    cleanup();
  }
});

test("the Settings addresses land on a live tab", async () => {
  mockApi();
  for (const [from, to] of [
    ["/settings", "/settings/general"],
    ["/settings/nope", "/settings/general"],
  ] as const) {
    const location = renderAt(from);
    // The Settings modal is code-split; its first load can take a while.
    await waitFor(() => expect(location.pathname).toBe(to), { timeout: 5_000 });
  }
});

test("every page the shell adds resolves to a page of its own", async () => {
  mockApi();
  for (const path of ["/secrets", "/custom-tools"]) {
    const location = renderAt(path);
    // Each page is code-split; wait until it has replaced the fallback.
    await waitFor(() => expect(location.pathname).toBe(path));
    await waitFor(() => expect(screen.getAllByRole("heading").length).toBeGreaterThan(0), {
      timeout: 5_000,
    });
    expect(screen.queryByText(/page not found/i)).not.toBeInTheDocument();
    cleanup();
  }
});

test("the removed Scheduled tasks and CLIs addresses are page not found", async () => {
  mockApi();
  for (const path of ["/scheduled-tasks", "/clis", "/clis/gh"]) {
    const location = renderAt(path);
    expect(await screen.findByText("Nothing lives at this address")).toBeInTheDocument();
    expect(location.pathname).toBe(path);
    cleanup();
  }
});

test("the Custom tools page and a group's address both resolve to the Custom tools page", async () => {
  mockApi();
  renderAt("/custom-tools");
  renderAt("/custom-tools/billing");
  await waitFor(
    () => expect(screen.getAllByRole("heading", { name: "Custom tools" })).toHaveLength(2),
    { timeout: 5_000 },
  );
  expect(screen.queryByText(/page not found/i)).not.toBeInTheDocument();
});
