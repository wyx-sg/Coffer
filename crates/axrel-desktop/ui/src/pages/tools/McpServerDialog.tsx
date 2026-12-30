import { useEffect, useState } from "react";
import { api } from "@/api";
import { FormRow } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Textarea } from "@/components/ui/textarea";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import { errorMessage } from "@/lib/api/errors";
import type { McpServerConfig } from "@/types";

function parseKeyValues(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const index = trimmed.indexOf("=");
    if (index <= 0) continue;
    out[trimmed.slice(0, index).trim()] = trimmed.slice(index + 1).trim();
  }
  return out;
}

function keyValuesText(map: Record<string, string>): string {
  return Object.entries(map)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

export function McpServerDialog({
  open,
  onOpenChange,
  initial,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initial?: McpServerConfig;
  onSaved: () => void;
}) {
  const { toast } = useToast();
  const [name, setName] = useState(initial?.name ?? "");
  const [transport, setTransport] = useState<"stdio" | "http">(initial?.transport ?? "stdio");
  const [command, setCommand] = useState(initial?.transport === "stdio" ? initial.command : "");
  const [argsText, setArgsText] = useState(initial?.transport === "stdio" ? initial.args.join("\n") : "");
  const [envText, setEnvText] = useState(initial?.transport === "stdio" ? keyValuesText(initial.env) : "");
  const [url, setUrl] = useState(initial?.transport === "http" ? initial.url : "");
  const [headersText, setHeadersText] = useState(initial?.transport === "http" ? keyValuesText(initial.headers) : "");
  const [paste, setPaste] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setTransport(initial?.transport ?? "stdio");
    setCommand(initial?.transport === "stdio" ? initial.command : "");
    setArgsText(initial?.transport === "stdio" ? initial.args.join("\n") : "");
    setEnvText(initial?.transport === "stdio" ? keyValuesText(initial.env) : "");
    setUrl(initial?.transport === "http" ? initial.url : "");
    setHeadersText(initial?.transport === "http" ? keyValuesText(initial.headers) : "");
    setPaste("");
    setBusy(false);
  }, [open, initial]);

  function loadPaste() {
    try {
      const parsed = JSON.parse(paste);
      const key = parsed.mcpServers ? Object.keys(parsed.mcpServers)[0] : parsed.name;
      const entry = parsed.mcpServers ? parsed.mcpServers[key] : parsed;
      if (!key || !entry) throw new Error(tr("No MCP server entry found"));
      setName(key);
      if (entry.url) {
        setTransport("http");
        setUrl(entry.url);
        setHeadersText(keyValuesText(entry.headers ?? {}));
      } else {
        setTransport("stdio");
        setCommand(entry.command ?? "");
        setArgsText((entry.args ?? []).join("\n"));
        setEnvText(keyValuesText(entry.env ?? {}));
      }
      toast.success(tr("Parsed MCP config"));
    } catch (err) {
      toast.error(tr("Could not parse JSON"), { description: errorMessage(err, tr("Could not parse JSON")) });
    }
  }

  async function save() {
    if (!name.trim()) {
      toast.error(tr("Name is required"));
      return;
    }
    const payload: McpServerConfig =
      transport === "stdio"
        ? {
            name: name.trim(),
            transport: "stdio",
            command: command.trim(),
            args: argsText
              .split(/\r?\n/)
              .map((v) => v.trim())
              .filter(Boolean),
            env: parseKeyValues(envText),
          }
        : { name: name.trim(), transport: "http", url: url.trim(), headers: parseKeyValues(headersText) };
    setBusy(true);
    const res = await api("/v1/mcp", { method: "POST", body: JSON.stringify(payload) });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("MCP server saved"));
      onOpenChange(false);
      onSaved();
    } else {
      toast.error(res.error?.message ?? tr("Save failed"), { description: res.error?.next_action });
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[86vh] max-w-[560px] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{initial ? tr("Edit {name}", { name: initial.name }) : tr("Add MCP server")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <div className="grid gap-1.5">
            <FormRow label={tr("Paste MCP JSON config (optional)")}>
              <Textarea
                value={paste}
                onChange={(e) => setPaste(e.target.value)}
                placeholder='{"mcpServers":{"github":{"command":"npx","args":["-y","@modelcontextprotocol/server-github"]}}}'
                className="min-h-[72px] font-mono text-xs"
              />
            </FormRow>
            <Button size="sm" variant="outline" type="button" className="w-fit" onClick={loadPaste}>
              {tr("Fill form")}
            </Button>
          </div>
          <FormRow label={tr("Name")}>
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="github"
              disabled={Boolean(initial)}
            />
          </FormRow>
          <FormRow label={tr("Transport")}>
            <Segmented
              label={tr("Transport")}
              value={transport}
              options={[
                { value: "stdio", label: "stdio" },
                { value: "http", label: "Streamable HTTP" },
              ]}
              onChange={(value) => setTransport(value as "stdio" | "http")}
            />
          </FormRow>
          {transport === "stdio" ? (
            <>
              <FormRow label={tr("Command")}>
                <Input value={command} onChange={(e) => setCommand(e.target.value)} placeholder="npx" />
              </FormRow>
              <FormRow label={tr("Args (one per line)")}>
                <Textarea
                  value={argsText}
                  onChange={(e) => setArgsText(e.target.value)}
                  className="min-h-[70px] font-mono text-xs"
                />
              </FormRow>
              <FormRow label={tr("Environment (KEY=VALUE per line)")}>
                <Textarea
                  value={envText}
                  onChange={(e) => setEnvText(e.target.value)}
                  placeholder="GITHUB_TOKEN=secret://GITHUB_TOKEN"
                  className="min-h-[70px] font-mono text-xs"
                />
              </FormRow>
            </>
          ) : (
            <>
              <FormRow label={tr("URL")}>
                <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://mcp.example.com/mcp" />
              </FormRow>
              <FormRow label={tr("Headers (KEY=VALUE per line)")}>
                <Textarea
                  value={headersText}
                  onChange={(e) => setHeadersText(e.target.value)}
                  placeholder="Authorization=Bearer secret://TOKEN"
                  className="min-h-[70px] font-mono text-xs"
                />
              </FormRow>
            </>
          )}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void save()}>
            {tr("Save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
