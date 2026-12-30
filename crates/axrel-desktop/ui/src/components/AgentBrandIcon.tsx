import antigravitySvg from "../assets/brand/agents/antigravity.svg";
import opencodeSvg from "../assets/brand/agents/opencode.svg";
import claudeSpark from "../assets/brand/claude-spark-clay.svg";
import openaiBlack from "../assets/brand/openai-blossom-black.svg";
import openaiWhite from "../assets/brand/openai-blossom-white.svg";
import geminiSvg from "../assets/brand/providers/gemini.svg";
import type { ThemeMode } from "../types";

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
