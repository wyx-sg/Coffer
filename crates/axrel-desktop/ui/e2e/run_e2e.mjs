import { chromium } from "playwright";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

function findChromiumExecutable() {
  if (process.env.AXREL_E2E_CHROMIUM && fs.existsSync(process.env.AXREL_E2E_CHROMIUM)) {
    return process.env.AXREL_E2E_CHROMIUM;
  }
  const cacheRoot = path.join(os.homedir(), "Library", "Caches", "ms-playwright");
  if (fs.existsSync(cacheRoot)) {
    const candidates = [];
    for (const entry of fs.readdirSync(cacheRoot)) {
      if (entry.startsWith("chromium_headless_shell-")) {
        candidates.push(
          path.join(cacheRoot, entry, "chrome-headless-shell-mac-arm64", "chrome-headless-shell"),
        );
      } else if (entry.startsWith("chromium-")) {
        candidates.push(
          path.join(
            cacheRoot,
            entry,
            "chrome-mac-arm64",
            "Google Chrome for Testing.app",
            "Contents",
            "MacOS",
            "Google Chrome for Testing",
          ),
        );
      }
    }
    candidates.sort().reverse();
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) return candidate;
    }
  }
  return undefined;
}

const base = (process.env.AXREL_E2E_URL || "http://127.0.0.1:5173").replace(/\/$/, "");
const consoleErrors = [];
const pageErrors = [];
let step = "start";

function assert(condition, message) {
  if (!condition) throw new Error(`[${step}] ${message}`);
}

async function textVisible(page, text, timeout = 10000) {
  await page.getByText(text, { exact: false }).first().waitFor({ state: "visible", timeout });
}

async function clickNav(page, label) {
  const pattern = new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`);
  const inNav = page.locator("aside nav").getByRole("button", { name: pattern });
  if ((await inNav.count()) > 0) await inNav.first().click();
  else await page.locator("aside").getByRole("button", { name: pattern }).first().click();
  await page.waitForTimeout(160);
}

async function go(page, hash) {
  await page.goto(`${base}/#${hash}`, { waitUntil: "domcontentloaded" });
  await page.waitForTimeout(250);
}

async function checkOverflow(page, label) {
  const overflow = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  }));
  assert(
    overflow.scrollWidth <= overflow.innerWidth + 1,
    `horizontal overflow on ${label}: ${overflow.scrollWidth} > ${overflow.innerWidth}`,
  );
}

async function assertCardHeights(page, label) {
  const heights = await page.locator(".entity-card").evaluateAll((els) =>
    els.map((el) => Math.round(el.getBoundingClientRect().height)),
  );
  assert(heights.length > 0, `${label} should render EntityCards`);
  assert(
    heights.every((height) => height >= 76 && height <= 140),
    `${label} compact card heights out of range ${JSON.stringify(heights)}`,
  );
}

async function main() {
  const executablePath = findChromiumExecutable();
  const browser = await chromium.launch({ headless: true, ...(executablePath ? { executablePath } : {}) });
  const context = await browser.newContext({ viewport: { width: 960, height: 640 } });
  const page = await context.newPage();
  page.on("pageerror", (err) => pageErrors.push(String(err)));
  page.on("console", (msg) => {
    if (msg.type() !== "error") return;
    const text = msg.text();
    // Only allow expected HTTP error statuses at the exact steps that intentionally exercise them.
    if ((step === "Tools" || step === "Command palette") && text.includes("status of 502")) return;
    if (step === "Secrets add/reveal boundary/delete" && text.includes("status of 403")) return;
    consoleErrors.push(text);
  });
  try {
    step = "Agents landing";
    await go(page, "/agents");
    await textVisible(page, "Agents");
    const navLabels = await page
      .locator("aside nav button")
      .evaluateAll((els) => els.map((el) => (el.textContent || "").trim()));
    assert(
      JSON.stringify(navLabels) ===
        JSON.stringify(["Agents", "Tools", "Skills", "Knowledge", "Secrets", "Providers", "Channels", "Sync"]),
      `unexpected nav labels: ${JSON.stringify(navLabels)}`,
    );
    const sidebarText = await page.locator("aside").innerText();
    for (const forbidden of ["Overview", "Activity", "Memory", "Scheduled", "Conversations", "Price"]) {
      assert(!sidebarText.includes(forbidden), `sidebar should not contain ${forbidden}`);
    }
    await assertCardHeights(page, "Agents");
    assert(
      (await page.getByRole("button", { name: "Open", exact: true }).count()) === 0,
      "Agents cards should open directly without a redundant Open button",
    );

    step = "Tools";
    await clickNav(page, "Tools");
    await textVisible(page, "demo-mcp");
    await textVisible(page, "demo-tools");
    await assertCardHeights(page, "Tools");
    assert((await page.locator("textarea").count()) === 0, "Tools list should not render a textarea");
    await go(page, "/tools/http/demo-tools");
    await textVisible(page, "demo-tools");
    await textVisible(page, "Definition");
    await page.getByRole("button", { name: "Show TOML (read-only)" }).click();
    await textVisible(page, "[group]");
    assert((await page.locator("textarea").count()) === 0, "TOML preview must be read-only");
    await go(page, "/tools/mcp/demo-mcp");
    await textVisible(page, "Connection");
    await textVisible(page, "Prompts");
    await textVisible(page, "Resources");

    step = "Skills";
    await clickNav(page, "Skills");
    await textVisible(page, "demo-skill");
    await assertCardHeights(page, "Skills");
    assert((await page.locator("textarea").count()) === 0, "Skills page must not render an embedded editor");
    await go(page, "/skills/demo-skill");
    await textVisible(page, "Requirements");
    assert((await page.locator("textarea").count()) === 0, "Skill detail must not render an editor");

    step = "Knowledge";
    await clickNav(page, "Knowledge");
    await textVisible(page, "Knowledge");
    await textVisible(page, "Global instructions");
    await textVisible(page, "team");
    await go(page, "/knowledge/c/team");
    await textVisible(page, "Documents");
    await textVisible(page, "Sources");
    await textVisible(page, "Problems");
    assert((await page.locator("textarea").count()) === 0, "Knowledge page must not render a textarea");

    step = "Secrets add/reveal boundary/delete";
    await clickNav(page, "Secrets");
    await textVisible(page, "Secrets");
    await page.getByRole("button", { name: "Add secret" }).click();
    await page.getByPlaceholder("JIRA_TOKEN").fill("UI_E2E_SECRET");
    await page.getByPlaceholder("Paste secret value").fill("plain-secret-value-12345");
    await page.getByRole("button", { name: "Save secret" }).click();
    await textVisible(page, "secret://UI_E2E_SECRET");
    assert(
      !(await page.locator("body").innerText()).includes("plain-secret-value-12345"),
      "secret plaintext leaked into DOM",
    );
    await page.getByRole("link").filter({ hasText: "secret://UI_E2E_SECRET" }).first().click();
    await textVisible(page, "Destinations");
    await page.getByRole("button", { name: "Reveal…", exact: true }).click();
    await textVisible(page, "Reveal requires the signed Axrel.app with Touch ID");
    assert(
      !(await page.locator("body").innerText()).includes("plain-secret-value-12345"),
      "secret plaintext leaked after blocked reveal",
    );
    await page.getByRole("button", { name: /Delete secret/ }).click();
    await page.getByPlaceholder("UI_E2E_SECRET").fill("UI_E2E_SECRET");
    await page.getByRole("button", { name: "Delete secret", exact: true }).click();
    await page.getByText("secret://UI_E2E_SECRET", { exact: true }).waitFor({ state: "detached", timeout: 10000 });
    await textVisible(page, "Add secret");
    assert(
      !(await page.locator("body").innerText()).includes("secret://UI_E2E_SECRET"),
      "deleted secret still rendered on Secrets list",
    );

    step = "Providers";
    await clickNav(page, "Providers");
    await textVisible(page, "Today");
    await textVisible(page, "E2E");
    const toggle = page.locator('[aria-label="Enable E2E"]').first();
    await toggle.click();
    await textVisible(page, "Paused");
    await toggle.click();
    await textVisible(page, "E2E");

    step = "Channels";
    await clickNav(page, "Channels");
    await textVisible(page, "e2e-seatalk");
    await assertCardHeights(page, "Channels");
    await page.getByRole("link").filter({ hasText: "e2e-seatalk" }).first().click();
    await textVisible(page, "Owners");
    await page.getByRole("tab", { name: "Settings" }).click();
    await textVisible(page, "Receiving messages");
    await page.getByText("Advanced settings").click();
    await textVisible(page, "Voice transcription");
    await textVisible(page, "Danger zone");

    step = "Sync";
    await page.locator("aside").getByRole("button", { name: /^Sync/ }).click();
    await textVisible(page, "Sync now");
    await textVisible(page, "Machines");
    await textVisible(page, "History");
    await textVisible(page, "Up to date");
    await textVisible(page, "This Mac");
    await assertCardHeights(page, "Sync machines");
    await go(page, "/sync/setup");
    await textVisible(page, "Set up Sync");
    await textVisible(page, "Join a vault you already sync");
    assert(
      !(await page.locator("body").innerText()).includes("Vault Git backup"),
      "legacy Vault Git backup wording must not return",
    );

    step = "Settings";
    await clickNav(page, "Settings");
    await textVisible(page, "Appearance");
    await textVisible(page, "Theme");
    await page.getByRole("group", { name: "Theme" }).getByRole("button", { name: "Dark" }).click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
    await page.getByRole("group", { name: "Theme" }).getByRole("button", { name: "Light" }).click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === "light");
    await page.getByRole("button", { name: "Security", exact: true }).click();
    await textVisible(page, "Security tier");
    await page.getByRole("button", { name: "Service", exact: true }).click();
    await textVisible(page, "Start at login");
    await page.getByRole("button", { name: "About", exact: true }).click();
    await textVisible(page, "Uninstall Axrel");
    assert(
      !(await page.locator("body").innerText()).includes("proxy_task_path_routing"),
      "dead experiment switches must not be shown",
    );
    assert(
      !(await page.locator("body").innerText()).includes("Security Audit Log"),
      "Settings must not include audit log drawer",
    );

    step = "Menu Bar panel";
    await go(page, "/menubar");
    await textVisible(page, "Approval Inbox");
    await textVisible(page, "demo-tools:delete_item");
    await textVisible(page, "sha256:0123456789…abcdef");
    const demoCard = page.locator(".approval-card-focus", { hasText: "demo-tools:delete_item" });
    await demoCard.getByRole("button", { name: "Deny", exact: true }).click();
    await demoCard.waitFor({ state: "detached", timeout: 10000 });
    await textVisible(page, "Today tokens");
    await textVisible(page, "Open console");

    step = "Command palette";
    await go(page, "/agents");
    await page.keyboard.press("Meta+k");
    await page.getByPlaceholder("Search pages, objects and actions…").waitFor({ state: "visible" });
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Escape");
    await page.getByPlaceholder("Search pages, objects and actions…").waitFor({ state: "hidden" });
    await page.keyboard.press("Meta+k");
    await page.getByPlaceholder("Search pages, objects and actions…").waitFor({ state: "visible" });
    await page.getByPlaceholder("Search pages, objects and actions…").fill("zzzz-no-such-item");
    await textVisible(page, "No matching results");
    await page.getByPlaceholder("Search pages, objects and actions…").fill("demo-mcp");
    await page.getByPlaceholder("Search pages, objects and actions…").press("Enter");
    await textVisible(page, "Connection");
    await page.keyboard.press("Meta+k");
    await page.getByPlaceholder("Search pages, objects and actions…").fill("Knowledge");
    await page.getByPlaceholder("Search pages, objects and actions…").press("Enter");
    await textVisible(page, "Global instructions");

    step = "Theme + overflow guard";
    for (const size of [
      { width: 960, height: 640 },
      { width: 780, height: 520 },
    ]) {
      await page.setViewportSize(size);
      for (const theme of ["light", "dark"]) {
        await go(page, "/settings/general");
        await page.getByRole("group", { name: "Theme" }).getByRole("button", { name: theme === "dark" ? "Dark" : "Light" }).click();
        await page.waitForFunction(
          (expected) => document.documentElement.dataset.theme === expected,
          theme,
        );
        for (const [label, hash] of [
          ["Agents", "/agents"],
          ["Tools", "/tools"],
          ["Skills", "/skills"],
          ["Knowledge", "/knowledge"],
          ["Secrets", "/secrets"],
          ["Providers", "/providers"],
          ["Channels", "/channels"],
          ["Sync", "/sync"],
          ["Settings", "/settings/general"],
        ]) {
          await go(page, hash);
          await checkOverflow(page, `${label} ${theme} ${size.width}x${size.height}`);
        }
      }
    }

    step = "Simplified Chinese switch and key pages";
    await go(page, "/settings/general");
    await page.getByRole("group", { name: "Language" }).getByRole("button", { name: "简体中文" }).click();
    await textVisible(page, "外观");
    assert(
      (await page.evaluate(() => document.documentElement.lang)) === "zh-CN",
      "document lang should be zh-CN after switching language",
    );
    const zhNavLabels = await page
      .locator("aside nav button")
      .evaluateAll((els) => els.map((el) => (el.textContent || "").trim()));
    assert(
      JSON.stringify(zhNavLabels) ===
        JSON.stringify(["智能体", "工具", "技能", "知识", "密钥", "模型提供商", "消息渠道", "同步"]),
      `unexpected zh nav labels: ${JSON.stringify(zhNavLabels)}`,
    );
    const zhSidebar = await page.locator("aside").innerText();
    for (const expected of ["同步", "设置"]) {
      assert(zhSidebar.includes(expected), `zh sidebar should include ${expected}`);
    }
    await textVisible(page, "主题");
    await textVisible(page, "语言");
    await textVisible(page, "打开方式");
    await textVisible(page, "通知");
    await page.getByRole("button", { name: "安全", exact: true }).click();
    await textVisible(page, "安全等级");
    await page.getByRole("button", { name: "服务", exact: true }).click();
    await textVisible(page, "登录时启动");
    await page.getByRole("button", { name: "关于", exact: true }).click();
    await textVisible(page, "卸载 Axrel");

    await go(page, "/agents");
    await textVisible(page, "智能体");
    await textVisible(page, "全部同步");
    await textVisible(page, "MCP 网关");

    await go(page, "/tools");
    await textVisible(page, "工具");
    await textVisible(page, "demo-mcp");
    await textVisible(page, "demo-tools");
    await textVisible(page, "添加 MCP 服务器");
    await page.getByPlaceholder("搜索工具…").waitFor({ state: "visible" });
    await go(page, "/tools/http/demo-tools");
    await textVisible(page, "定义");
    await page.getByRole("button", { name: "显示 TOML（只读）" }).click();
    await textVisible(page, "[group]");

    await go(page, "/skills");
    await textVisible(page, "技能");
    await textVisible(page, "demo-skill");
    await textVisible(page, "导入技能");
    await page.getByPlaceholder("搜索技能…").waitFor({ state: "visible" });

    await go(page, "/knowledge");
    await textVisible(page, "全局指令 · 始终加载");
    await textVisible(page, "team");
    await page.getByPlaceholder("搜索知识…").waitFor({ state: "visible" });
    await go(page, "/knowledge/c/team");
    await textVisible(page, "文档");
    await textVisible(page, "来源");
    await textVisible(page, "问题");

    await go(page, "/secrets");
    await textVisible(page, "密钥");
    await page.getByRole("button", { name: "添加密钥" }).waitFor({ state: "visible" });
    await page.getByPlaceholder("搜索密钥…").waitFor({ state: "visible" });

    await go(page, "/providers");
    await textVisible(page, "模型提供商");
    await textVisible(page, "今日");
    await textVisible(page, "E2E");

    await go(page, "/channels");
    await textVisible(page, "消息渠道");
    await textVisible(page, "e2e-seatalk");
    await textVisible(page, "添加渠道");
    await go(page, "/channels/e2e-seatalk");
    await textVisible(page, "所有者");
    await page.getByRole("tab", { name: "设置" }).click();
    await textVisible(page, "接收消息");
    await page.getByText("高级设置").click();
    await textVisible(page, "语音转写");
    await textVisible(page, "危险区域");

    await go(page, "/sync");
    await textVisible(page, "立即同步");
    await textVisible(page, "机器");
    await textVisible(page, "历史");
    await textVisible(page, "已是最新");
    await textVisible(page, "本机");
    await go(page, "/sync/setup");
    await textVisible(page, "设置同步");
    await textVisible(page, "加入已同步的保管库");
    await textVisible(page, "从本机开始同步");

    await go(page, "/menubar");
    await textVisible(page, "审批收件箱");
    await textVisible(page, "今日 Token");
    await textVisible(page, "打开主控台");

    await go(page, "/agents");
    await page.keyboard.press("Meta+k");
    await page.getByPlaceholder("搜索页面、对象和操作…").waitFor({ state: "visible" });
    await page.getByPlaceholder("搜索页面、对象和操作…").fill("知识");
    await page.getByPlaceholder("搜索页面、对象和操作…").press("Enter");
    await textVisible(page, "全局指令 · 始终加载");

    await go(page, "/settings/general");
    await page.reload({ waitUntil: "domcontentloaded" });
    await textVisible(page, "外观");
    assert(
      (await page.evaluate(() => document.documentElement.lang)) === "zh-CN",
      "zh-CN language choice should persist after reload",
    );

    assert(pageErrors.length === 0, `page errors: ${pageErrors.join(" | ")}`);
    assert(consoleErrors.length === 0, `console errors: ${consoleErrors.join(" | ")}`);
    console.log("desktop e2e: all checks passed");
  } finally {
    await context.close();
    await browser.close();
  }
}

main().catch((err) => {
  console.error(`E2E assertion failed at step "${step}": ${err.message}`);
  if (err.stack) console.error(err.stack.split("\n").slice(0, 6).join("\n"));
  if (pageErrors.length) console.error(`pageErrors: ${pageErrors.join(" | ")}`);
  if (consoleErrors.length) console.error(`consoleErrors: ${consoleErrors.join(" | ")}`);
  process.exit(1);
});
