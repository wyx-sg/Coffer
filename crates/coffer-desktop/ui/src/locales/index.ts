import { enCore } from "./en";
import { zhCore } from "./zh/core";
import { zhShell } from "./zh/shell";
import { zhUi } from "./zh/ui";
import { zhSettings } from "./zh/settings";
import { zhAgents } from "./zh/agents";
import { zhTools } from "./zh/tools";
import { zhSkills } from "./zh/skills";
import { zhKnowledge } from "./zh/knowledge";
import { zhSecrets } from "./zh/secrets";
import { zhProviders } from "./zh/providers";
import { zhChannels } from "./zh/channels";
import { zhSync } from "./zh/sync";

export const zhLocales: Record<string, string> = {
  ...zhCore,
  ...zhShell,
  ...zhUi,
  ...zhSettings,
  ...zhAgents,
  ...zhTools,
  ...zhSkills,
  ...zhKnowledge,
  ...zhSecrets,
  ...zhProviders,
  ...zhChannels,
  ...zhSync,
};

export { enCore };
export {
  zhCore,
  zhShell,
  zhUi,
  zhSettings,
  zhAgents,
  zhTools,
  zhSkills,
  zhKnowledge,
  zhSecrets,
  zhProviders,
  zhChannels,
  zhSync,
};
