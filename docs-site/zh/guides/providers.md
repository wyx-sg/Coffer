---
title: 模型提供商
description: 把模型接入地址和它的 key 存一次，把 Claude Code、Codex 或 OpenCode 切换过去，整理它的模型，查看经过它的请求花了多少，并选择 Coffer 转写语音所用的模型。
---

# 模型提供商 {#model-providers}

模型提供商是一个带凭据的接入地址——一到两个地址和一个加密的 API 密钥——Coffer 既能把它写进智能体自己的配置，也能用它做自己的工作。本页讲如何添加提供商、它们能给哪些智能体用、把智能体切换过去再切回来、整理它们提供的模型、查看经过它们的请求花了多少，以及把 Coffer 的语音转文字指向其中一个。

## 提供商的用途 {#what-providers-are-for}

Claude Code 从 `settings.json` 读取接入地址，Codex 从 `config.toml` 读取，OpenCode 从 `opencode.json` 读取。手动把智能体换到另一个网关，意味着要逐个编辑文件、以明文粘贴 key，而且改了什么没有任何记录。在 Coffer 里配置提供商后，你可以：

- 把接入地址和 key 加密存一次；
- 一个操作把智能体切换过去，另一个操作切回智能体自己的登录；
- 每次切换都记在审计日志里；
- 让 Coffer 的语音转文字复用同一个 key。

提供商始终是可选的。没有开启任何提供商的智能体使用自己的内置登录，Coffer 的所有功能照常可用。

## 模型提供商页面 {#the-model-providers-page}

<Shot name="providers" alt="“模型提供商”页面。" />

**模型提供商**是一个页面、一个页头——标题、一行说明这个页面是做什么的，以及**添加提供商**——下面有两个 tab，**提供商**和**用量**。页头和它的**添加提供商**按钮在两个 tab 上是同一个。本节讲的是**提供商** tab，一个列表加一个提供商详情；**用量** tab（`/model-providers?tab=usage`）见[用量](/zh/guides/usage)。

- **列表**（左侧）有一个**筛选**框，每个提供商一行，按名字排序：图标、名字、协议和它提供的内容（「9 models」或**全部模型**），以及运行在它上面的智能体的图标。接入地址无法连接或密钥被拒的提供商，会在自己那一行用红字写明——用**无法连接**或**密钥被拒**代替协议和模型——不管你有没有打开过它（见[健康状态](#health)）。标签会标出负责语音转写的提供商（**Coffer 自用 · 语音转写**）；它在**设置 › 通用**里修改。打开页面时会打开第一个提供商。
- 打开的提供商的**头部**显示它的健康状态——打开时通过列出接入地址的模型得出——**可连接**、**密钥被拒**或**无法连接**，API 密钥在等你批准时则是**等待批准**或**已拒绝**，以及哪些智能体能用它（「Claude Code、Codex、OpenCode 可用」）、主机，以及接入地址有应答时用了多久、**测试**、**编辑**，和一个包含**删除提供商**的 **⋯** 菜单。
- **详情**是单栏的，没有 tab：**使用方**、**接入地址**和**模型**。问题只显示在头部的标签和它所属的区块里——接入地址无法连接或密钥被拒在**接入地址**里，等待批准的密钥也在那里并附**打开批准列表**（已拒绝的附**重新申请**，在桌面应用里会要求 Touch ID 并批准），列出失败在**模型**里——不会再逐行出现在**使用方**的每一行上。**使用方**列出运行在该提供商上的每个智能体及其模型，写成**Codex › 更改模型**的链接，打开该智能体的页面并直接弹出它的更改模型表单（见[更改智能体的模型](/zh/guides/agents#change-an-agent-s-model)），以及该提供商承担时的**语音转文字**，它会打开**设置 › 通用**。这个列表是只读的。**接入地址**显示提供商的地址，每个都写明哪个智能体用它（本地提供商显示运行时和它的地址）、**路由**（智能体经由 Coffer 的中转 `127.0.0.1:38471` 访问它）、以所存密钥形式显示的 API 密钥——从不显示 key 本身——附带**更换密钥**和指向**密钥**页面的链接。**模型**是整理后的列表，带每个模型的价格（见[下文](#curate-the-models-a-provider-offers)）。

提供商的地址是 `/model-providers/<uid>`。

还没有提供商时，页面提供三种入口——**Anthropic 或兼容**、**OpenAI 或兼容**、**这台 Mac 上的运行时**——每个都会打开**添加提供商**并选好对应的类型。


### 健康状态 {#health}

Coffer 自己记录每个提供商的健康状态，所以坏掉的提供商不用打开就能看到：

- **自己定期检查。** 守护进程启动时、之后每 30 分钟，Coffer 会列出每个已开启提供商的模型；你编辑提供商之后也会立刻再查一次——换了密钥或改对了 URL，错误马上消失，不用等下一轮。列出模型不消耗 token。密钥还在等你批准的提供商，在你批准之前不会被调用。
- **从智能体的请求里得知。** 智能体经 Coffer 发出的请求被 401 或 403 拒绝，或者根本连不上接入地址时，这个提供商会立刻被标记；请求得到正常应答，又会标回正常。限流或服务端错误说明不了提供商本身的问题，不会改变状态。
- **显示在列表和打开的提供商页里。** 列表会标出每个出问题的行。在提供商页面上，头部显示它的健康状态，**接入地址**区给出修复操作：无法连接的接入地址提供交给智能体的交接，密钥被拒提供**更换密钥…**，等待批准提供**打开批准列表**，被拒绝提供**重新申请**。没人用的提供商只在列表里标出，因为你没启动的本地运行时并不算问题。

## 添加提供商 {#add-a-provider}

打开**模型提供商**，点**添加提供商**。对话框分两步。

<Shot name="add-provider-dialog" alt="“添加提供商”对话框。" />

1. **接入地址。** 从网格里选一个**厂商**，或者为网关或中转选**自定义**。厂商会填好它的地址：
   - **OpenAI 兼容地址**，Codex 和 OpenCode 用；
   - **Anthropic 兼容地址**，Claude Code 用（厂商有的话）。

   比如 **DeepSeek** 会填 `https://api.deepseek.com` 和 `https://api.deepseek.com/anthropic`，一个提供商 Claude Code、Codex 和 OpenCode 都能用。**自定义**两个框都是空的：网关支持哪种就填哪个，同一个地址两种都支持就两个框填一样的。中国大陆地址不同的厂商（**Kimi**、**智谱 GLM**、**MiniMax**、**通义千问**、**硅基流动**）还会问**区域**，因为 API key 只能在创建它的区域使用。

   填一个**名称**，在 **API 密钥**里选一个 Coffer 已存的密钥，或粘贴新的 key；粘贴的 key 会成为这台 Mac 上钥匙串加密存储里的一个新密钥，之后不会再显示。**测试**用这个 key 列出接入地址的模型——「Connected in 180 ms」或「The endpoint rejected the key (401)」——添加提供商之前什么都不会保存。已存的密钥只会发往保存它的那个连接的接入地址，所以拿它测试一个新地址会显示「未测试：这个已存密钥暂时不能发往该接入地址」，并且不发出任何请求：要测试就直接粘贴密钥，或者先添加提供商、批准它的密钥发往该地址，再到提供商页面测试。缺失或格式错误的字段会在各自下方指出。
2. **模型。** 勾选提供商要提供的模型，有搜索和类型筛选。什么都不勾，就表示提供接入地址服务的所有模型。**添加提供商**会保存并打开它。

选择 **Ollama** 或 **LM Studio** 会走本地路径：不需要 key，Coffer 会在这台 Mac 上查找运行时（见[本地模型运行时](#local-model-runtimes)）。检测到运行时之前，下一步保持灰色；选定运行时后才会出现**名称**字段。

可选的厂商：

- Anthropic、OpenAI、Google Gemini
- DeepSeek、OpenRouter、xAI、Mistral、Groq、Together AI、Fireworks AI
- Kimi、智谱 GLM、MiniMax、通义千问、硅基流动、百度千帆、腾讯混元、阶跃星辰
- Ollama、LM Studio（本地运行时）

预设里的地址都取自各厂商自己的文档。文档里没有 Anthropic 兼容地址的厂商（OpenAI、Gemini、Mistral、Groq、Together AI）不能给 Claude Code 用，因为 Coffer 不在两种 API 之间做转换。要用的话，在前面放一个会转换的网关（比如 LiteLLM），再把网关按**自定义**添加。

Coffer 把这些地址存成一种协议加一到两个 URL：

| 协议 | 什么时候存成它 | Key |
| --- | --- | --- |
| `openai` | 有 OpenAI 兼容地址；Anthropic 兼容地址存在它旁边 | 必填 |
| `anthropic` | 只有 Anthropic 兼容地址 | 必填 |
| `unknown` | 无法确定接入地址的协议，两种都试 | 必填 |

在 `ollama` 协议停用之前保存的提供商仍保留这个值：它留在列表里、可以删除，但不对任何智能体生效，也不能再用它创建提供商或把提供商改成它。请改为用本地 Ollama 运行时的 Anthropic 或 OpenAI 协议添加（见[本地模型运行时](#local-model-runtimes)）。

## 提供商能给哪些智能体用 {#which-agents-can-use-a-provider}

提供商有哪个智能体要的地址，就能给哪个智能体用：

- Claude Code 说 Anthropic API，需要 Anthropic 兼容地址。
- Codex 和 OpenCode 说 OpenAI API，需要 OpenAI 兼容地址。

Antigravity 不能切到提供商上：它只用 Google 托管的模型。Claude Code、Codex 和 OpenCode 各自可以使用有自己所需地址的提供商。

提供商的头部会写明（「Claude Code、Codex、OpenCode 可用」），智能体的**更改模型**表单也只列出能给它用的提供商。除此之外没有要设置的：提供商没有生效范围，也没有开关。智能体用哪个提供商由智能体自己选，不想要的提供商直接删除。

Coffer 的中转把 Claude Code 的请求原样发到 Anthropic 兼容地址，把 Codex 和 OpenCode 的请求原样发到 OpenAI 兼容地址。Coffer 不在协议之间做转换。

旧版本保存的提供商会在 Coffer 启动时自动调整：

- 已关闭的提供商上的智能体会切回它自己的登录，提供商的生效范围设置会被清除。
- Claude Code 正在用的 OpenAI 兼容提供商，会把它自己的地址补成 Anthropic 兼容地址，Claude Code 继续能用。
- Codex 没在用的 DeepSeek 提供商，会补上 `https://api.deepseek.com/anthropic`。和任何新地址一样，它的 key 要等你批准后才会发往这个地址。

## 把智能体切换到提供商 {#switch-an-agent-onto-a-provider}

### 从智能体页面 {#from-the-agent-page}

1. 打开**智能体**，选择智能体，在它**总览**里的**模型**下点**更改…**。（从提供商的**使用方**列表点 **Codex › 更改模型**，打开的是同一个表单。）
2. 选一个**提供商**。除了智能体的内置登录，只会列出能给这个智能体用的提供商。
3. 选一个**模型**；Claude Code 还有**各档位的模型**。默认预选接入地址返回的第一个模型，各档位预填建议值。
4. 看**模型**下面那一行：Coffer 会自动用选中的模型测试提供商，显示**连接正常**及用时，或**连接失败**及原因和**重试**。测试通过之前**审阅改动**不可用；内置登录不需要测试。
5. 点**审阅改动**。Coffer 逐个文件列出它将写入的行——Claude Code 是 `settings.json`；Codex 是 `config.toml` 和 Coffer 自己的模型列表文件；OpenCode 是 `opencode.json`。
6. 点**应用**。Coffer 写入这些文件，并一次性把模型和提供商记到智能体上。如果审阅画出之后某个文件变了，什么都不会写，审阅会提供**重新加载预览**。应用成功后会提示：重启该智能体后生效，已打开的会话仍用原来的设置。

选择**内置登录**会把智能体切回它自己的登录；表单这时只问它的**模型**——智能体自己的默认，或它自己的某个模型。表单的细节见[更改智能体的模型](/zh/guides/agents#change-an-agent-s-model)。

**内置默认**在智能体自己报告了默认模型时会写出它，例如**内置默认（GPT-5 Codex）**：Codex 会标出它的默认模型。Claude Code 每轮按你的账号决定默认模型，本机没有任何地方记录它，所以它自己的配置里没写模型时只显示**内置默认**。

切换 Claude Code 只影响 Claude Code 命令行。Claude 桌面 App 从它自己的第三方推理设置读取模型路由，不读 `settings.json`，所以它保持自己的模型。

之后智能体**总览 › 模型**区块会显示提供商、模型和**路径**——经由 Coffer 的中转，带**测试**按钮。**轮换中转令牌**（替换智能体用于 Coffer 中转的本地令牌）在智能体页面的 **⋯** 菜单里，只有智能体运行在提供商上时才提供；内置登录绕过中转。

智能体运行在哪个提供商上，是智能体自己的一个字段（`connection_uid`），所以一个智能体同一时间最多在一个提供商上，这个选择留在本机，不会同步。提供商被删除，或不再有该智能体要的地址时，该智能体回到自己的登录。

智能体运行在哪个提供商上，是智能体自己的设置，所以一个智能体最多只在一个提供商上，切换一个智能体也不会动另一个。把智能体切到一个没有它要的地址的提供商上，会以 `PROVIDER_DOES_NOT_REACH_AGENT` 被拒绝。这个选择按机器设置：它是智能体记录的一部分，不会同步。

模型保存在**智能体**上，而不是提供商上：提供商说明用哪个网关账号，智能体的绑定说明在那里跑哪个模型。没有绑定模型的智能体不会被写入模型键，使用它自己的默认模型。

## 写入了什么 {#what-gets-written}

运行在提供商上的智能体并不直接调用提供商。它调用的是 Coffer 在 `127.0.0.1:38471` 上的**本地模型中转**，中转把每个请求带上真实的 key 转发给提供商，并记录请求的花费（[用量](/zh/guides/usage)）。中转只把智能体的请求发给它所在的那个提供商，不会改发给别的提供商；那个提供商连不上时，智能体会收到错误，并像平时一样自己重试。中转的工作原理见[本地模型中转](/zh/architecture/model-proxy)。因此落到智能体自己文件里的，是中转的地址和一条打印智能体自己的**本地中转令牌**的命令——从不是提供商的接入地址或 key。

Coffer 只把自己的键合并进智能体的文件，其余一切保持原样。写入走的是和[Coffer 对智能体配置的写入](/zh/guides/agents#what-coffer-reads-and-what-it-writes)相同的机制：原子写入，上一版先复制到 `~/.coffer/config-backups`，如果文件在 Coffer 读取之后变了，就以 `CONFIG_FILE_STALE` 拒绝（审计为 `provider_projection_refused`）。

### Claude Code — `<config_dir>/settings.json` {#claude-code-—-config-dir-settings-json}

```json
{
  "apiKeyHelper": "/Users/you/.coffer/bin/coffer proxy token --agent-uid 3f1c0b9a7d2e4c5f8a6b1d0e9f2c3a4b",
  "env": {
    "ANTHROPIC_BASE_URL": "http://127.0.0.1:38471/anthropic",
    "NO_PROXY": "127.0.0.1,localhost",
    "ANTHROPIC_DEFAULT_OPUS_MODEL": "deepseek-pro",
    "ANTHROPIC_DEFAULT_SONNET_MODEL": "deepseek-pro",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL": "deepseek-pro"
  },
  "model": "deepseek-pro",
  "modelPicker": {
    "options": [{ "model": "deepseek-pro", "label": "deepseek-pro", "description": "via Coffer" }],
    "replaceBuiltInOptions": true
  }
}
```

- **从不写入 key。** Claude Code 运行 `apiKeyHelper`，而 `coffer proxy token --agent-uid <uid>` 打印智能体的本地令牌，它只能解锁回环地址上的中转。中转把它换成提供商的 key。`ANTHROPIC_API_KEY` 从不写入，因为它会覆盖 helper。对这台机器上不存在的智能体，helper 什么都不打印，并以退出码 4 退出。
- **文件里写的是中转，不是提供商。** 把 Claude Code 从一个 API 密钥 提供商切到另一个，只改变中转的路由；`settings.json` 保持不变，重命名提供商也不会动任何东西。
- **`NO_PROXY`** 会加上 `127.0.0.1,localhost`，这样公司的 `HTTPS_PROXY` 永远不会截获回环调用。你自己的条目保留，切回时只移除 Coffer 追加的这一对。
- **模型**写在顶层 `model` 键，`/model` 也会保存到这里，所以在 Claude Code 里选别的模型会保留下来。Coffer 不写推理强度的键：智能体按它自己配置里的推理强度运行，早期版本写下的 `effortLevel` 会作为你自己的设置留在文件里。
- **每个档位都被固定。** Claude Code 按档位请求模型——Opus、Sonnet、Haiku（它也负责后台任务）和 Fable；Fable 只在提供商整理的模型里有名字带它的模型时才固定。在不提供 Claude id 的接入地址上，每个档位都是智能体的模型；在提供 Claude id 的网关上，每个档位是名字里带有该档位的模型。在更换模型对话框的**按档位选模型**里可以自己设置某一个。
- **`modelPicker`** 用提供商的模型替换 `/model` 里内置的选项，所以 `/model` 里只有提供商实际提供的模型。不这样做的话，选了一个提供商没有的内置模型，它会被悄悄换成另一个模型。
- **`CLAUDE_CODE_MAX_CONTEXT_TOKENS`** 是智能体所用模型的上下文窗口，在模型不是 Claude 模型、且它的窗口已知时写入（见[上下文窗口](#context-windows)）。否则 Claude Code 对不认识的模型一律假设 200k token，提示它 "isn't described by this version's model catalog"，并在 200k 处压缩。这个值对整个会话生效：之后在 `/model` 里换的模型沿用它，直到 Coffer 再次切换该智能体。

helper 以绝对路径指向 `coffer` CLI（路径含空格时按 shell 规则加引号），因为从 Dock 或 Finder 启动的 Claude Code 拿不到你登录 shell 的 `PATH`。安装在 `~/.coffer/bin` 下时，路径是稳定的 `~/.coffer/bin/coffer`，所以升级不会弄坏它。

### Codex — `<config_dir>/config.toml` {#codex-—-config-dir-config-toml}

```toml
model = "deepseek-flash"
model_provider = "coffer"
model_catalog_json = "/Users/you/.codex/coffer-model-catalog.json"

[model_providers.coffer]
name = "Coffer (deepseek)"
base_url = "http://127.0.0.1:38471/openai/v1"
wire_api = "responses"
supports_websockets = false
requires_openai_auth = false
auth = { command = "/Users/you/.coffer/bin/coffer", args = ["proxy", "token", "--agent-uid", "8e2d…"], timeout_ms = 30000 }
```

文件用 `tomlkit` 编辑，所以你的注释和键顺序都会保留。Codex 自己运行 `auth` 命令获取令牌，所以你在自己终端里启动的 Codex 不需要导出任何变量（`timeout_ms` 把 Codex 默认的 5 秒放宽，冷启动不会被打断），任何 Codex 进程的环境里都没有 key。基于命令的 `auth` 表需要 **Codex 0.155.1 或更高版本**。`supports_websockets = false` 让 Codex 不去先尝试 Responses WebSocket 传输，因为它在除 OpenAI 之外的任何 base URL 上都会卡住。

当提供商整理了模型时，Coffer 会在 `config.toml` 旁边写一份自己的目录，让 Codex 的选择器列出它们。每个条目带有模型的上下文窗口和窗口 90% 处的自动压缩上限，在模型的窗口已知时写入（见[上下文窗口](#context-windows)）。Coffer 不写 `model_reasoning_effort`；早期版本写下的会作为你自己的设置留在文件里。

切回内置登录会精确移除 Coffer 写入的那些键。那里的表单还能设置智能体自己的 `model`（或清除为内置默认）；你之后用 `/model` 改过的 `model` 属于你，会保留，早期版本写下的推理强度键也一样。

### OpenCode — `<config_dir>/opencode.json` {#opencode-—-config-dir-opencode-json}

```json
{
  "model": "coffer/deepseek-flash",
  "provider": {
    "coffer": {
      "npm": "@ai-sdk/openai",
      "name": "Coffer (deepseek)",
      "options": {
        "baseURL": "http://127.0.0.1:38471/openai/v1",
        "apiKey": "{file:/Users/you/.coffer/local/proxy-tokens/opencode}"
      },
      "models": {
        "deepseek-flash": { "name": "deepseek-flash", "limit": { "context": 1000000, "output": 32000 } }
      }
    }
  }
}
```

Coffer 只写一个提供商 `coffer` 和顶层的 `model`，你自己的其他提供商和 key 保持原样。这个提供商列出提供商整理过的模型，知道窗口大小的模型会带上它。OpenCode 不能运行命令取 key，所以 Coffer 把这个智能体的中转令牌放在 `~/.coffer/local/proxy-tokens/opencode`，这个文件只有你能读；`opencode.json` 里只写这个文件的路径，不写令牌本身。OpenCode 启动时读这个文件，轮换令牌后要重启 OpenCode。原因见[决策记录](https://github.com/wyx-sg/Coffer/blob/main/docs/decisions/opencode-reads-its-proxy-token-from-a-file.md)。Coffer 写的是 OpenCode 1.x 文档里的格式，OpenCode 2.x 也能读。

切回它自己的提供商时，Coffer 移除 `provider.coffer` 和以 `coffer/` 开头的 `model`。那里的表单也会设置 OpenCode 自己的 `model`（写成 `provider/model`），或者清掉它。

## 本地模型运行时 {#local-model-runtimes}

提供商可以是这台机器上的模型运行时：**Ollama**（Claude Code 需 ≥ 0.14.0，Codex 需 ≥ 0.13.4）、**LM Studio**（≥ 0.4.1 / ≥ 0.3.29）、**vLLM**（≥ 0.11.1 / ≥ 0.10.0），或 llama.cpp 的 **llama-server**（Codex 支持为实验性）。Coffer 通过中转用每个运行时自己的原生协议与之通信——不做转换——所以只支持 Chat Completions 的 `mlx_lm.server` 不受支持；请用 LM Studio 的 MLX 引擎。

在**添加提供商**里选 **Ollama** 或 **LM Studio**。Coffer 会在每个运行时的默认端口上查找（或在你填写的回环地址上查找，然后点**重新检测**），并列出有响应的——运行时、版本、它提供的协议及其模型。选一个，并选择要用的协议：运行时提供哪个就选哪个：**Anthropic 兼容**或 **OpenAI 兼容**。下一步开始时已勾选能调用工具的模型，每个都显示上下文窗口。

如果没有任何响应，对话框会说明，并提供一段给智能体的提示词（**交给 &lt;Agent&gt;**，菜单里有**复制提示词**），让它在这台机器上装好一个运行时：提示词写明机器、Coffer 探测的运行时和默认端口、同时满足两种智能体协议的版本，优先 Ollama 或 LM Studio，并要求一个适合你内存大小、能调用工具的模型。运行起来后点**重新检测**。自己安装运行时也完全可以——在默认端口上启动它，或填写一个已在运行的运行时地址。

- **检测是只读的。** 它只探测回环地址（每个运行时的默认端口，或你给的 URL），通过指纹识别运行时而不是相信端口，从不拉取、加载或下载模型。vLLM 的默认端口 8000 被许多开发服务器共用，所以默认不探测它：请输入 vLLM 的地址，然后点**重新检测**。
- **本地运行时不需要 key**；Coffer 会整理运行时里能调用工具的模型，每个都带上运行时为它提供的上下文窗口。Ollama 的窗口在模型加载后才知道；在此之前未知，此时 Coffer 不会为该模型写入窗口，也不会去猜一个。
- **Claude Code** 会得到 `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS=1`（本地运行时会拒绝它的 beta 字段），以及设为所提供窗口大小的 `CLAUDE_CODE_MAX_CONTEXT_TOKENS`，每个档位都固定到那一个模型。**Codex** 在它的目录里得到窗口大小。Coffer 从不用 `--oss` 运行 Codex，因为它可能会拉取模型。
- 上下文窗口至少 64k token 时，智能体表现会好得多；本地运行时的 token 计数是近似值，第一个请求可能要等模型冷启动加载。

## 整理提供商提供的模型 {#curate-the-models-a-provider-offers}

一个网关账号往往提供几十个模型，而你只用两三个。提供商整理后的列表说明 Coffer 向下游提供哪些。

1. 打开**模型提供商**，选择提供商。
2. 滚动到**模型**。打开提供商时，Coffer 会列出接入地址的模型，并说明上次列出的时间；区块标题旁的**刷新**会再请求一次。列出失败时，标题会写**列出失败 · 上次列出于 <日期>**，一个方框说明失败了什么，再试只能用**刷新**；你当前的选择保持不变，仍会被提供。接入地址什么都没列出时也会说明：就那样留着，接入地址接受的每个模型都保持可用。
3. 打开要提供的模型；如果猜错了，修正每个模型的**类型**——它显示为带下箭头的纯文字，点开是菜单：**文本 / 对话**、**向量**、**图片**、**视频**或**音频**。搜索和**类型**筛选可以缩小列表；被语音转文字或某个智能体使用的模型会带一个说明标签。列表是一张表格——模型、价格、窗口、类型——可以勾选行（表头的复选框勾选搜索和筛选出的全部模型），这时选择栏取代搜索框，提供**开启**和**关闭**，作用于勾选的模型。

只有打开的模型才会出现在智能体、对话和消息渠道的选择器里，对话选择器只列文本模型。（区块的帮助提示里也这么说。）

### 模型价格 {#model-prices}

**模型**标题下的那一行只说一次大多数价格来自哪里——「随 Coffer 打包，更新于 <日期>」或来自提供商——每行模型显示它每 1M token 的价格（输入 · 输出），只标出例外：

- **你设置**——你在这个提供商上记录的价格；它优先于其他一切。**设置价格…**（或点击价格）打开一个小表单，填输入和输出价格，左下角是**恢复默认**，它会移除自定价格。
- **From `<provider>`**——列出模型时提供商自己的 API 报告了价格（OpenRouter 会）。每次列出或刷新模型时更新，从不按请求更新。
- **Bundled · updated `<date>`**——Coffer 的价格表：pydantic 的 genai-prices，外加 Coffer 自己为最新模型准备的 Anthropic 价格。它知道每个提供商的价格、历史价格和长上下文档位。每个版本随附一份副本，守护进程每天从 genai-prices 更新一次；日期是当前所用数据的获取时间。在防火墙隔离的机器上，**设置 › 通用**里的**刷新模型价格**可以关掉更新。计算请求费用时从不临时查询价格。
- **本地 · 不计费**——这台 Mac 上的模型运行时。
- **—**——没有任何价格来源，附带**设置价格…**。在你设置之前，[用量](/zh/guides/usage)对它显示 `—`。

### 上下文窗口 {#context-windows}

**窗口**一列显示每个模型的上下文窗口（「1M」「128K」）和它的来源。Coffer 会把这个窗口告诉 Claude Code、Codex 和 OpenCode，让它们在合适的位置压缩上下文：

- **你设置**——你在这个提供商上为模型记录的窗口；它优先。点击窗口或**设置窗口…**，打开一个只有一个字段的表单，按 token 数填写（`128000`、`128k` 或 `1m`），左下角是**恢复默认**，它会移除你设的值。
- **来自接口**——列出模型时提供商报告的窗口（Anthropic、OpenRouter、部分网关和本地运行时会报告）。
- **内置**——Coffer 价格表里为这个提供商的该模型记录的窗口。
- **—**——没有任何来源知道，附带**设置窗口…**。这时 Coffer 不写窗口，Claude Code 用它自己的默认值（不认识的模型按 200k）。

空选择表示不作限制：接入地址提供的所有模型。模型 id 原样传给厂商，从不在 Coffer 内部与某个列表做比对。唯一的例外是配置了选择集合的连接：客户端若请求集合之外的模型（Codex 桌面 App 在工作区模型策略下每个新线程都会这样），Coffer 的中转会在这次请求里换成该智能体的默认模型，并记一行日志。

模型选择器为智能体提供什么，在一个地方决定，并提供给所有提供模型选择的界面，例如消息渠道的 `/model` 卡片：

- 当智能体所在的提供商整理了**文本**模型时，就恰好是那些，按你的顺序；
- 否则，是智能体自己的目录（见[智能体](/zh/guides/agents#models)）。

非文本模型从不作为对话模型提供。只整理了非文本模型的提供商不提供任何对话模型。读取这个列表从不访问网络。

## 每个智能体一个提供商 {#one-provider-per-agent}

智能体的请求只会去往它被切换到的那个提供商，经由 Coffer 的中转。中转原样转发请求，并把提供商的回答——包括错误——原样交还，所以暂时性故障由智能体自己的重试处理；如果提供商完全连不上，智能体收到 502。**用量**把每个请求计在该提供商上。细节见[本地模型中转](../architecture/model-proxy.md#one-connection-one-upstream)。

## 编辑、重命名和删除 {#edit-rename-and-delete}

在提供商头部：

- **编辑**修改**名称**（你输入的任何文字，1 到 80 个字符，在提供商之间不区分大小写地唯一）和地址，保存前可以**测试**。重命名只改标签；页面停留在原处。添加或删除 OpenAI 兼容地址会改变提供商的协议，有智能体运行在该提供商上时协议被锁定。key 不在这里编辑。
- **更换密钥…**（在**接入地址**区块的 API 密钥 行上，或在密钥被拒的提示框里）在你粘贴新 key 时就检查它，检查完才保存，然后覆盖同一个密钥背后的值——智能体的配置文件只写密钥名，所以不会变。API 密钥 行按名字显示密钥（链接到它在密钥页面上的页面），旁边是**更换密钥…**；对话框的另一个选项**改用其他密钥**会让这个接入地址改用另一个已存的密钥（旧密钥和它的值保持不变，选中的密钥不会重新测试）。新值立即生效。提供商的**编辑**对话框也能换密钥：点 API Key 那一行的**更换**，就地展开同一套字段，和名称、地址一起保存，**测试**会用你填的新密钥。见[密钥存储](/zh/guides/secret-store)。
- **⋯ › 删除提供商**在确认后删除一个没有任何东西在用的提供商及其密钥。有东西在用的提供商不会被拦住：**删除提供商**会改为打开一个审阅。左边说明每个使用方将发生什么——智能体回到它自己的登录、语音转文字关闭、密钥被删除——右边显示 Coffer 将从每个智能体配置文件里移除的确切行（对 Codex 是它的模型、提供商表和模型列表指针；你自己的行保留）。**删除**才会应用：先把智能体切回它们自己的登录，再删除提供商。如果期间某个智能体的文件变了，删除会停下，提供商仍在。

- **更换** key 会覆盖同一个 ref 下存的密钥；引用它的一切都不变。
- **等待批准。** 为 key 已经发往某处的连接提供新的 base URL，以及选用另一个连接在用的 key，都会被保存，但要等你在 Coffer 应用里批准。在此之前继续使用旧的 URL；替换的 key 不会被挂起。
- **修改协议**（添加或删除 OpenAI 兼容地址）在有智能体运行在该提供商上期间会以 `PROVIDER_PROTOCOL_LOCKED_WHILE_ACTIVE` 被拒绝。把运行在它上面的每个智能体（拒绝信息里会列出）切回**内置登录**，编辑，然后再切换回来。
- **重命名**只改标签。uid、密钥 ref 和智能体的文件都保持不变；Codex 的 `name = "Coffer (<name>)"` 标签在下次切换时更新。
- **删除**先把运行在该提供商上的每个智能体切回它自己的登录，再移除提供商，如果没有其他东西引用它的密钥，也删除密钥。

## 启动自检 {#boot-self-check}

智能体记录的提供商，是关于一个 Coffer 并不拥有的文件的事实：智能体的 CLI、其他工具、你自己，或从备份恢复，都可能改写它。守护进程每次启动时，Coffer 都会检查每个运行在某个提供商上的智能体。如果智能体的配置里已经没有 Coffer 的键，Coffer 会清除该智能体的提供商，让所有界面都显示它在用内置登录。它**不会**把投射写回去：上一个会话遗留的选择，不是把你的智能体重新路由到一个你可能已经不用的网关的理由。反过来——文件里有 Coffer 的键，但智能体没有运行在任何提供商上——Coffer 不动这个文件。

[保险库同步](/zh/guides/vault-sync)的一轮从另一台机器带来提供商改动后，Coffer 会在本机按提供商现在的样子，重新投射每个运行在提供商上的智能体。在另一台机器上做的切换不会同步过来：智能体运行在哪个提供商上按机器设置，从不同步。

## 语音转文字 {#speech-to-text}

Coffer 自己只做一次模型调用：转写通过[消息渠道](/zh/guides/channels)到达的语音消息。它从不对你的知识运行模型；那件事由你按下**整理**或**立即整理**时交给你自己的智能体去做。语音转文字的模型借用某个提供商的接入地址和 key，并指定自己的模型。什么都没配置时，语音消息会以音频文件的形式到达智能体。

**Web 界面：** 打开**设置 › 通用**，找到**语音转文字**一节。先选提供商，再从该提供商的语音模型列表里选模型；**关闭——不做转写**会清除模型。它特意是一个独立的提供商：对话网关往往没有转写接入地址，所以它与你的智能体所用的连接分开选择。

选择一做出就保存；没有保存按钮。选择器下面有一行说明它的状态：

- **未设置**——缺提供商或缺模型，语音消息以音频文件形式到达智能体，没有转写文本。
- **已设置**——两半都已选好，本次访问中还没测试过。
- **正常应答**或**失败**——**测试**的结果。对话请求在语音模型上会失败，所以测试改为询问提供商它提供哪些模型：列表里有你的模型就通过，没有就失败。有响应但不列出任何模型的提供商显示**可以连通**，因为无法检查模型。失败会在那一行显示原因，且不做任何改动：这一对保持你选的样子，直到你选别的。

最多只有一个提供商负责语音转文字；设置它会把标志从原来的位置移过来。一个提供商可以同时被切入智能体并负责语音转文字。语音转文字的提供商变化时，除非新提供商的整理列表包含原模型，否则模型会被清除。语音转文字的提供商没有默认值：要移动标志，就选另一个提供商。

## 故障排查 {#troubleshooting}

| 现象 | 原因 | 解决 |
| --- | --- | --- |
| 切换以 `CONFIG_FILE_STALE` 失败 | 在 Coffer 读和写之间，智能体的配置变了 | 再切换一次。 |
| 切换以 `PROVIDER_DOES_NOT_REACH_AGENT` 失败 | 提供商没有该智能体所说 API 的地址 | 编辑提供商，补上缺的地址（Claude Code 要 Anthropic 兼容地址，Codex 和 OpenCode 要 OpenAI 兼容地址），然后再切换。 |
| 切换以 `PROVIDER_PROTOCOL_RETIRED` 失败 | 你试图把智能体切到一个仍带已停用 `ollama` 协议的提供商上 | 用 Anthropic 或 OpenAI 协议重新添加该运行时，并删除旧提供商。 |
| 智能体从中转收到 `503` "no connection is active" | 智能体所在的提供商不再有它要的地址，或 key 缺失或在等待批准 | 检查提供商的地址和 key。 |
| 智能体从中转收到 `401` | helper 没打印令牌或打印了过期的令牌，或者 OpenCode 的令牌文件不在了 | 自己运行智能体文件里的 `apiKeyHelper` / `auth` 命令，并检查 OpenCode 的令牌文件；智能体页面 **⋯** 菜单里的**轮换中转令牌**会签发新令牌。 |
| `127.0.0.1:38471` 上没有任何响应 | 中转没在运行 | 守护进程会在几秒内重启崩溃的中转；`coffer daemon status` 显示守护进程是否在运行。 |
| Claude Code 每轮都提示 "There's an issue with the selected model (…)" | 提供商返回了 404。通常是 Claude Code 用的那个地址没有 Anthropic 兼容接口（例如 OpenAI 兼容地址 `https://api.deepseek.com`）；否则是它不提供这个模型 ID | `~/.coffer/logs/proxy.log` 里有一行 `model_proxy.upstream_failed … status=404`，写着模型名。编辑提供商，填上它的 **Anthropic 兼容地址**（DeepSeek：`https://api.deepseek.com/anthropic`）。**更改模型**会在 Claude Code 实际用的地址上测试提供商，不能给 Claude Code 用的提供商会在那里测试失败。 |
| 智能体页面显示内置登录 | Coffer 的定期检查发现智能体配置里已经没有投射，于是清除了该智能体的提供商，而不是重新路由它 | 如果你仍想用这个提供商，再切换一次。 |

## 相关 {#related}

- [智能体](/zh/guides/agents)——模型绑定和智能体自己的目录
- [用量](/zh/guides/usage)——经过你的提供商的请求花了多少，本页的用量 tab
- [密钥存储](/zh/guides/secret-store)——提供商 key 存在哪里
- [对话](/zh/guides/chat)和[消息渠道](/zh/guides/channels)——每个对话在哪里选模型
- [LLM Connections Are Projected Into Each Agent's Own Config File](https://github.com/wyx-sg/Coffer/blob/main/docs/decisions/provider-connections-projected-into-agent-config.md)
- 规格：[provider-switching](https://github.com/wyx-sg/Coffer/blob/main/openspec/specs/provider-switching/spec.md)
