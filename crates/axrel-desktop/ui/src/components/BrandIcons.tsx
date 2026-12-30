import anthropicIvory from "../assets/brand/providers/anthropic-symbol-ivory.svg";
import anthropicSlate from "../assets/brand/providers/anthropic-symbol-slate.svg";
import deepseekSvg from "../assets/brand/providers/deepseek.svg";
import fireworksSvg from "../assets/brand/providers/fireworks.svg";
import geminiSvg from "../assets/brand/providers/gemini.svg";
import groqSvg from "../assets/brand/providers/groq.svg";
import hunyuanSvg from "../assets/brand/providers/hunyuan.svg";
import kimiSvg from "../assets/brand/providers/kimi.svg";
import llamaCppSvg from "../assets/brand/providers/llama-cpp.svg";
import lmstudioSvg from "../assets/brand/providers/lmstudio.svg";
import minimaxSvg from "../assets/brand/providers/minimax.svg";
import mistralSvg from "../assets/brand/providers/mistral.svg";
import ollamaSvg from "../assets/brand/providers/ollama-logo.svg";
import openrouterCloud from "../assets/brand/providers/openrouter-cloud.svg";
import openrouterInk from "../assets/brand/providers/openrouter-ink.svg";
import qianfanSvg from "../assets/brand/providers/qianfan.svg";
import qwenSvg from "../assets/brand/providers/qwen.svg";
import siliconflowSvg from "../assets/brand/providers/siliconflow.svg";
import stepfunSvg from "../assets/brand/providers/stepfun.svg";
import togetherSvg from "../assets/brand/providers/together.svg";
import vllmSvg from "../assets/brand/providers/vllm-logo.svg";
import xaiSvg from "../assets/brand/providers/xai.svg";
import zhipuSvg from "../assets/brand/providers/zhipu.svg";
import openaiBlack from "../assets/brand/openai-blossom-black.svg";
import openaiWhite from "../assets/brand/openai-blossom-white.svg";
import claudeSpark from "../assets/brand/claude-spark-clay.svg";
import antigravitySvg from "../assets/brand/agents/antigravity.svg";
import opencodeSvg from "../assets/brand/agents/opencode.svg";
import telegramSvg from "../assets/brand/telegram-logo.svg";
import { MessageSquare } from "lucide-react";
import { AxrelMark } from "./brand/AxrelMark";
import type { ProviderKind, ThemeMode } from "../types";

function detectVendorSvg(
  kind: ProviderKind,
  theme: ThemeMode,
  name?: string,
  baseUrl?: string,
): { src: string; invertInDark?: boolean } {
  const hay = `${name ?? ""} ${baseUrl ?? ""}`.toLowerCase();
  if (hay.includes("openrouter")) return { src: theme === "dark" ? openrouterCloud : openrouterInk };
  if (hay.includes("deepseek")) return { src: deepseekSvg };
  if (hay.includes("ollama") || hay.includes(":11434")) return { src: ollamaSvg, invertInDark: true };
  if (hay.includes("groq")) return { src: groqSvg };
  if (hay.includes("mistral")) return { src: mistralSvg };
  if (hay.includes("fireworks")) return { src: fireworksSvg };
  if (hay.includes("together")) return { src: togetherSvg };
  if (hay.includes("x.ai") || hay.includes("xai") || hay.includes("grok")) return { src: xaiSvg, invertInDark: true };
  if (hay.includes("dashscope") || hay.includes("qwen")) return { src: qwenSvg };
  if (hay.includes("moonshot") || hay.includes("kimi")) return { src: kimiSvg, invertInDark: true };
  if (hay.includes("zhipu") || hay.includes("bigmodel") || hay.includes("glm")) return { src: zhipuSvg };
  if (hay.includes("minimax")) return { src: minimaxSvg };
  if (hay.includes("siliconflow")) return { src: siliconflowSvg };
  if (hay.includes("stepfun")) return { src: stepfunSvg };
  if (hay.includes("hunyuan")) return { src: hunyuanSvg };
  if (hay.includes("qianfan") || hay.includes("baidubce")) return { src: qianfanSvg };
  if (hay.includes("lmstudio") || hay.includes(":1234")) return { src: lmstudioSvg };
  if (hay.includes("llama.cpp") || hay.includes("llamacpp")) return { src: llamaCppSvg };
  if (hay.includes("vllm")) return { src: vllmSvg };
  if (kind === "anthropic") return { src: theme === "dark" ? anthropicIvory : anthropicSlate };
  if (kind === "openai") return { src: theme === "dark" ? openaiWhite : openaiBlack };
  return { src: geminiSvg };
}

export function ProviderBrandIcon({
  kind,
  theme,
  size = 22,
  name,
  baseUrl,
}: {
  kind: ProviderKind;
  theme: ThemeMode;
  size?: number;
  name?: string;
  baseUrl?: string;
}) {
  const { src, invertInDark } = detectVendorSvg(kind, theme, name, baseUrl);
  return (
    <img
      src={src}
      alt={name ?? kind}
      width={size}
      height={size}
      className={`brand-svg${invertInDark && theme === "dark" ? " brand-svg-invert" : ""}`}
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
  return <img src={telegramSvg} alt="Telegram" width={size} height={size} className="brand-svg" draggable={false} />;
}

export function ChannelBrandIcon({ channelType, size = 18 }: { channelType: string; size?: number }) {
  const kind = channelType.toLowerCase();
  if (kind === "telegram") return <TelegramBrandIcon size={size} />;
  if (kind === "seatalk") {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        aria-label="SeaTalk"
        className="brand-svg text-accent-text"
      >
        <rect x="2" y="2" width="20" height="20" rx="6" fill="currentColor" fillOpacity="0.16" />
        <path
          d="M7.5 13.8c0 1.4 1.3 2.5 3.1 2.5h4.2l2.2 1.7v-2.1c1.1-.6 1.8-1.6 1.8-2.8V9.8c0-2-1.8-3.6-4-3.6h-3.6c-2.1 0-3.7 1.5-3.7 3.5v4.1Z"
          stroke="currentColor"
          strokeWidth="1.75"
          strokeLinejoin="round"
        />
        <circle cx="10.8" cy="11.2" r="1" fill="currentColor" />
        <circle cx="14.2" cy="11.2" r="1" fill="currentColor" />
      </svg>
    );
  }
  return <MessageSquare style={{ width: size, height: size }} className="text-text-muted" />;
}

export function AxrelEmblem({ size = 24 }: { size?: number }) {
  return <AxrelMark size={size} className="axrel-emblem" />;
}
