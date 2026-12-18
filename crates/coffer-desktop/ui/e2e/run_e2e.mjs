import { chromium } from "playwright";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

function findChromiumExecutable() {
  if (process.env.COFFER_E2E_CHROMIUM && fs.existsSync(process.env.COFFER_E2E_CHROMIUM)) {
    return process.env.COFFER_E2E_CHROMIUM;
  }
  const cacheRoot = path.join(os.homedir(), "Library", "Caches", "ms-playwright");
  if (fs.existsSync(cacheRoot)) {
    const candidates = [];
    for (const entry of fs.readdirSync(cacheRoot)) {
      if (entry.startsWith("chromium_headless_shell-")) {
        candidates.push(
          path.join(
            cacheRoot,
            entry,
            "chrome-headless-shell-mac-arm64",
            "chrome-headless-shell",
          ),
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

const base = (process.env.COFFER_E2E_URL || "http://127.0.0.1:5173").replace(/\/$/, "");
const consoleErrors = [];
const pageErrors = [];
let step = "start";

function assert(condition, message) {
  if (!condition) throw new Error(`[${step}] ${message}`);
}

async function textVisible(page, text, timeout = 10000) {
  await page.getByText(text, { exact: false }).first().waitFor({ state: "visible", timeout });
}

async function waitNoText(page, text, timeout = 10000) {
  await page.getByText(text, { exact: false }).first().waitFor({ state: "detached", timeout });
}

async function clickNav(page, label) {
  if (label === "Settings") {
    await page.locator(".sidebar-footer .nav-item").first().click();
  } else {
    await page.locator(".nav-list .nav-item", { hasText: label }).first().click();
  }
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

async function main() {
  const executablePath = findChromiumExecutable();
  const browser = await chromium.launch({ headless: true, ...(executablePath ? { executablePath } : {}) });
  const context = await browser.newContext({ viewport: { width: 960, height: 640 } });
  const page = await context.newPage();
  page.on("pageerror", (err) => pageErrors.push(String(err)));
  page.on("console", (msg) => {
    if (msg.type() !== "error") return;
    const text = msg.text();
    // The destructive test intentionally triggers a 403 approval_required response.
    if (text.includes("status of 403")) return;
    consoleErrors.push(text);
  });
  try {
    step = "navigation and boundaries";
    await page.goto(`${base}/`, { waitUntil: "domcontentloaded" });
    await textVisible(page, "Tools");
    const navLabels = await page
      .locator(".nav-list .nav-item .nav-item-left span")
      .evaluateAll((els) => els.map((e) => (e.textContent || "").trim()));
    assert(
      JSON.stringify(navLabels) ===
        JSON.stringify(["Tools", "Skills", "Knowledge", "Secrets", "Providers", "Channels"]),
      `unexpected nav labels: ${JSON.stringify(navLabels)}`,
    );
    const sidebarText = await page.locator(".sidebar").innerText();
    for (const forbidden of ["Overview", "Activity", "Chat", "Price", "Menu Bar"]) {
      assert(!sidebarText.includes(forbidden), `sidebar should not contain ${forbidden}`);
    }

    step = "Tools page";
    await textVisible(page, "demo-mcp");
    await textVisible(page, "demo-tools");
    assert((await page.locator("textarea").count()) === 0, "Tools page should not render textarea");
    await page.getByRole("button", { name: "View TOML" }).first().click();
    const preview = page.locator(".modal pre.code-block").first();
    await preview.waitFor({ state: "visible", timeout: 10000 });
    assert((await preview.innerText()).includes("[group]"), "TOML preview should show group header");
    assert((await page.locator("textarea").count()) === 0, "TOML preview modal must not use textarea");
    await page.getByRole("button", { name: "Close" }).first().click();
    await page.locator(".modal").waitFor({ state: "detached", timeout: 5000 });
    const groupCard = page.locator(".card", { hasText: "demo-tools" }).first();
    const liveButton = groupCard.locator(".env-seg-btn.live").first();
    const [envResponse] = await Promise.all([
      page.waitForResponse(
        (resp) => resp.url().includes("/v1/tools/demo-tools/env") && resp.request().method() === "POST",
        { timeout: 10000 },
      ),
      liveButton.click(),
    ]);
    assert(envResponse.status() === 200, `env switch returned ${envResponse.status()}`);
    await page.waitForTimeout(300);
    await page.reload({ waitUntil: "domcontentloaded" });
    await textVisible(page, "demo-tools");
    await page.waitForFunction(
      () => {
        const btn = document.querySelector(".env-seg-btn.live");
        return !!btn && btn.classList.contains("active");
      },
      null,
      { timeout: 10000 },
    );

    step = "Tools destructive approval";
    const deleteRow = page.locator(".card-row", { hasText: "delete_item" }).first();
    await deleteRow.getByRole("button", { name: /Test/ }).click();
    await page.getByRole("button", { name: /Execute Call/ }).click();
    await page.waitForFunction(
      () => {
        const text = document.body.innerText;
        return text.includes("approval_required") || text.includes("Queued in Touch ID Approval Inbox");
      },
      null,
      { timeout: 10000 },
    );
    await page.getByRole("button", { name: "Close drawer" }).click();

    step = "Menu Bar popover";
    await page.goto(`${base}/#/menubar`, { waitUntil: "domcontentloaded" });
    await textVisible(page, "Coffer Control");
    await textVisible(page, "Approval Inbox (1)");
    await textVisible(page, "delete_item");
    await textVisible(page, "sha256:");
    await textVisible(page, "E2E Review Thread");
    await page.getByRole("button", { name: "Deny" }).first().click();
    await textVisible(page, "Approval Inbox (0)");

    step = "Skills page";
    await page.goto(`${base}/`, { waitUntil: "domcontentloaded" });
    await clickNav(page, "Skills");
    await textVisible(page, "demo-skill");
    await textVisible(page, "Shared Agent Skills");

    step = "Knowledge page";
    await clickNav(page, "Knowledge");
    await textVisible(page, "Knowledge Index");
    await textVisible(page, "Team Guide");
    assert((await page.locator("textarea").count()) === 0, "Knowledge page must not render textarea");
    assert(await page.getByRole("button", { name: "Open in Editor" }).first().isVisible());
    assert(await page.getByRole("button", { name: "Reveal in Finder" }).first().isVisible());
    await page.getByRole("button", { name: /Run Link Check/ }).click();
    await textVisible(page, "Checked");

    step = "Secrets page";
    await clickNav(page, "Secrets");
    await textVisible(page, "Encrypted Vault Secrets");
    await page.getByRole("button", { name: /Add Secret/ }).first().click();
    await page.getByPlaceholder("anthropic-api-key").fill("ui-e2e-secret");
    await page.getByPlaceholder("Paste API key or token...").fill("plain-secret-value-12345");
    await page.getByRole("button", { name: /Encrypt & Store/ }).click();
    await textVisible(page, "secret://ui-e2e-secret");
    assert(
      !(await page.locator("body").innerText()).includes("plain-secret-value-12345"),
      "secret plaintext leaked into DOM",
    );
    await page.locator('[aria-label="Delete ui-e2e-secret"]').click();
    await waitNoText(page, "secret://ui-e2e-secret");

    step = "Providers page";
    await clickNav(page, "Providers");
    await textVisible(page, "Configured Providers");
    await textVisible(page, "E2E");
    await textVisible(page, "cache hit");
    const toggle = page.locator('[aria-label="Toggle E2E"]').first();
    await toggle.click();
    await textVisible(page, "Paused");
    await toggle.click();
    await textVisible(page, "Routing");
    await page.getByRole("button", { name: /Add Provider/ }).first().click();
    await page.locator(".modal").waitFor({ state: "visible" });
    await page.locator(".modal").getByPlaceholder("anthropic").fill("E2E2");
    await page.getByRole("button", { name: "Create New" }).click();
    const modalInputs = page.locator(".modal input.mono");
    await page.locator(".modal").getByPlaceholder("anthropic-api-key").fill("e2e2-key");
    await modalInputs.last().fill("sk-e2e2-dummy");
    await page.getByRole("button", { name: "Save Provider" }).click();
    await textVisible(page, "E2E2");
    await page.locator('[aria-label="Delete E2E2"]').click();
    await waitNoText(page, "E2E2");

    step = "Channels page";
    await clickNav(page, "Channels");
    await textVisible(page, "e2e-seatalk");
    await textVisible(page, "Disabled");
    await textVisible(page, "1 paired owner");
    await page.getByRole("button", { name: /Status & Peers/ }).click();
    await textVisible(page, "Alice");
    await page.getByRole("button", { name: "Close drawer" }).click();
    await page.getByRole("button", { name: /Issue Pairing Code/ }).click();
    await textVisible(page, "Pairing code for e2e-seatalk");

    step = "Settings page";
    await clickNav(page, "Settings");
    await textVisible(page, "Startup & Updates");
    await textVisible(page, "proxy_task_path_routing");
    const expRow = page.locator(".card", { hasText: "proxy_task_path_routing" }).first();
    await expRow.getByRole("button", { name: "Enable" }).click();
    await expRow.getByRole("button", { name: "Disable" }).waitFor({ timeout: 10000 });
    await page.getByRole("button", { name: /Check for Updates/ }).click();
    await textVisible(page, "not_configured");
    assert(
      !(await page.locator("body").innerText()).includes("View Audit Log"),
      "Settings must not include audit log drawer",
    );
    assert(
      !(await page.locator("body").innerText()).includes("Security Audit Log"),
      "Settings must not include audit log drawer",
    );
    await textVisible(page, "LaunchAgent");

    step = "Command palette";
    await page.keyboard.press("Meta+k");
    await page.locator(".palette").waitFor({ state: "visible" });
    await page.locator(".palette input").fill("Knowledge");
    await page.keyboard.press("Enter");
    await page.waitForFunction(
      () => (document.querySelector(".topbar-title")?.textContent || "").trim() === "Knowledge",
      null,
      { timeout: 10000 },
    );

    step = "Theme + overflow guard";
    for (const size of [
      { width: 960, height: 640 },
      { width: 780, height: 520 },
    ]) {
      await page.setViewportSize(size);
      for (const theme of ["light", "dark"]) {
        await clickNav(page, "Settings");
        const themeButton = page.locator(".env-segmented .env-seg-btn", {
          hasText: theme === "dark" ? "Dark" : "Light",
        });
        await themeButton.click();
        await page.waitForFunction(
          (expected) => document.documentElement.dataset.theme === expected,
          theme,
        );
        for (const label of ["Tools", "Skills", "Knowledge", "Secrets", "Providers", "Channels", "Settings"]) {
          await clickNav(page, label);
          await page.waitForTimeout(120);
          await checkOverflow(page, `${label} ${theme} ${size.width}x${size.height}`);
        }
      }
    }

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
