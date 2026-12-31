import { AgentBrandIcon } from "@/components/AgentBrandIcon";
import { RiskPill, StatusPill } from "@/components/AppUi";
import { ApprovalInbox } from "@/components/ApprovalInbox";
import { ToastProvider } from "@/components/ui/toast";
import { setLanguage } from "@/i18n";
import { formatSasCode } from "@/pages/sync/PairDeviceDialog";
import type { PendingApproval } from "@/types";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";

function renderApprovalInbox(approvals: PendingApproval[], compact = false): string {
  return renderToStaticMarkup(
    <ToastProvider>
      <ApprovalInbox approvals={approvals} onResolved={() => {}} compact={compact} />
    </ToastProvider>,
  );
}

describe("ApprovalInbox component rendering", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("renders calm empty state when there are no pending approvals", () => {
    const html = renderApprovalInbox([]);
    expect(html).toContain("No pending approvals.");
    setLanguage("zh");
    const zhHtml = renderApprovalInbox([]);
    expect(zhHtml).toContain("没有待处理的审批。");
  });

  it("renders LIVE destructive approval with head+tail digest and red accent", () => {
    const future = Math.floor(Date.now() / 1000) + 180;
    const html = renderApprovalInbox([
      {
        id: "apr-live-1",
        kind: "destructive_tool_call",
        tool: "demo-tools:delete_item",
        env: "live",
        summary: "DELETE https://api.example.com/items/42",
        target_digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        expires_at: future,
      },
    ]);
    expect(html).toContain("demo-tools:delete_item");
    expect(html).toContain("LIVE");
    expect(html).toContain("bg-danger");
    expect(html).toContain("sha256:0123456789…abcdef");
    expect(html).toContain("Approve with Touch ID");
    expect(html).toContain("Deny");
  });

  it("renders secret binding approvals with secret://NAME -> target syntax and disables expired approve", () => {
    const html = renderApprovalInbox([
      {
        id: "apr-bind-1",
        kind: "secret_destination_binding",
        tool: "http:jira@https://jira.example.com:443",
        env: "JIRA_TOKEN",
        summary: "Allow secret://JIRA_TOKEN for jira",
        target_digest: "abcd1234",
        expires_at: 1,
      },
    ]);
    expect(html).toContain("secret://JIRA_TOKEN");
    expect(html).toContain("http:jira@https://jira.example.com:443");
    expect(html).toContain("Secret binding");
    expect(html).toContain("Expired");
    expect(html).toContain("disabled");
  });

  it("collapses overflow cards in compact Menu Bar mode with +N more button", () => {
    const future = Math.floor(Date.now() / 1000) + 300;
    const items: PendingApproval[] = Array.from({ length: 5 }, (_, idx) => ({
      id: `apr-${idx}`,
      kind: "external_r3",
      tool: `deploy-${idx}`,
      env: "test",
      summary: `Release #${idx}`,
      target_digest: `digest-${idx}`,
      expires_at: future,
    }));
    const html = renderApprovalInbox(items, true);
    expect(html).toContain("deploy-0");
    expect(html).toContain("deploy-2");
    expect(html).not.toContain("deploy-3");
    expect(html).toContain("+2 more");
  });
});

describe("StatusPill, RiskPill, and AgentBrandIcon components", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("renders accessible status and localized risk pills", () => {
    const enHtml = renderToStaticMarkup(
      <div>
        <StatusPill tone="ok" label="Healthy" />
        <RiskPill risk="destructive" />
      </div>,
    );
    expect(enHtml).toContain('role="status"');
    expect(enHtml).toContain("Healthy");
    expect(enHtml).toContain("destructive");

    setLanguage("zh");
    const zhHtml = renderToStaticMarkup(<RiskPill risk="destructive" />);
    expect(zhHtml).toContain("破坏性");
  });

  it("renders brand icons for all four supported agent hosts", () => {
    for (const agent of ["claude", "codex", "opencode", "cursor"]) {
      const html = renderToStaticMarkup(<AgentBrandIcon agentId={agent} theme="light" />);
      expect(html).toContain("<img");
    }
  });

  it("formats six-digit pairing SAS codes cleanly for side-by-side verification", () => {
    expect(formatSasCode("123456")).toBe("123 456");
    expect(formatSasCode(" 987 654 ")).toBe("987 654");
    expect(formatSasCode("short")).toBe("short");
  });
});
