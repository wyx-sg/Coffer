import anthropicIvory from "../assets/brand/providers/anthropic-symbol-ivory.svg";
import anthropicSlate from "../assets/brand/providers/anthropic-symbol-slate.svg";
import geminiSvg from "../assets/brand/providers/gemini.svg";
import openaiBlack from "../assets/brand/openai-blossom-black.svg";
import openaiWhite from "../assets/brand/openai-blossom-white.svg";
import claudeSpark from "../assets/brand/claude-spark-clay.svg";
import antigravitySvg from "../assets/brand/agents/antigravity.svg";
import opencodeSvg from "../assets/brand/agents/opencode.svg";
import telegramSvg from "../assets/brand/telegram-logo.svg";
import type { ProviderKind, ThemeMode } from "../types";

export function ProviderBrandIcon({
  kind,
  theme,
  size = 22,
}: {
  kind: ProviderKind;
  theme: ThemeMode;
  size?: number;
}) {
  const src =
    kind === "anthropic"
      ? theme === "dark"
        ? anthropicIvory
        : anthropicSlate
      : kind === "openai"
        ? theme === "dark"
          ? openaiWhite
          : openaiBlack
        : geminiSvg;
  return (
    <img
      src={src}
      alt={kind}
      width={size}
      height={size}
      className="brand-svg"
      draggable={false}
    />
  );
}

export function AgentBrandIcon({
  agentId,
  theme,
  size = 20,
}: {
  agentId: string;
  theme: ThemeMode;
  size?: number;
}) {
  const id = agentId.toLowerCase();
  const src =
    id === "claude"
      ? claudeSpark
      : id === "codex"
        ? theme === "dark"
          ? openaiWhite
          : openaiBlack
        : id === "antigravity"
          ? antigravitySvg
          : id === "opencode"
            ? opencodeSvg
            : geminiSvg;
  return (
    <img
      src={src}
      alt={agentId}
      width={size}
      height={size}
      className={`brand-svg${id === "opencode" && theme === "dark" ? " brand-svg-invert" : ""}`}
      draggable={false}
    />
  );
}

export function TelegramBrandIcon({ size = 24 }: { size?: number }) {
  return (
    <img
      src={telegramSvg}
      alt="Telegram"
      width={size}
      height={size}
      className="brand-svg"
      draggable={false}
    />
  );
}

export function CofferEmblem({ size = 24 }: { size?: number }) {
  return (
    <img
      src="/favicon.svg"
      alt="Coffer"
      width={size}
      height={size}
      className="brand-svg coffer-emblem"
      draggable={false}
    />
  );
}
