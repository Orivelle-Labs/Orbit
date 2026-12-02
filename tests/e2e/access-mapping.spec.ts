import { expect, test } from "@playwright/test";
import { apiKeyPage } from "../api-key-fixtures";
import { bootstrap, syntheticCodexModel } from "../fixtures";
import { calls, fixture } from "./native-fixture";

test("access hints stay beside both client actions across window widths", async ({
  page,
}) => {
  await fixture(page, { models: [] });
  await page.goto("/#/access");
  for (const width of [1280, 800, 640, 390]) {
    await page.setViewportSize({ width, height: 900 });
    for (const client of ["codex", "claude"]) {
      const card = page.locator(`#client-${client}`);
      const hint = card.locator(`#connect-reason-${client}`);
      const button = card.getByRole("button", {
        name: "接入 Orbit",
        exact: true,
      });
      await expect(hint).toContainText("没有兼容模型");
      await expect(button).toBeDisabled();
      const hintBox = await hint.boundingBox();
      const buttonBox = await button.boundingBox();
      expect(hintBox).not.toBeNull();
      expect(buttonBox).not.toBeNull();
      expect(hintBox!.x + hintBox!.width).toBeLessThanOrEqual(buttonBox!.x);
      expect(hintBox!.y).toBeLessThan(buttonBox!.y + buttonBox!.height);
      expect(buttonBox!.y).toBeLessThan(hintBox!.y + hintBox!.height);
      expect(buttonBox!.x + buttonBox!.width).toBeLessThanOrEqual(width);
    }
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
  }
  await page.setViewportSize({ width: 1120, height: 900 });
  await page.screenshot({
    path: ".cache/panel-codex-compatibility/screenshots/access-inline-hints.png",
    fullPage: true,
  });
  expect(await calls(page, "apply_client_config")).toBe(0);
});

test("Claude mapping shows the confirmed binding", async ({ page }) => {
  const state = bootstrap();
  state.clients = state.clients.filter((client) => client.client === "claude");
  state.switch_snapshots = [
    {
      id: "owned-claude",
      client: "claude",
      account_id: state.session.account!.id,
      account_label: state.session.account!.label,
      panel_origin: state.session.panel_origin!,
      installation_id: "synthetic-installation",
      created_at: "2026-11-17T00:00:00Z",
      expires_at: "2099-01-01T00:00:00Z",
      file_count: 3,
      state: "available",
    },
  ];
  const keys = apiKeyPage();
  keys.selected = keys.items[1]!;
  keys.bindings = keys.bindings.map((binding) => ({
    ...binding,
    current: false,
    claude_mapping:
      binding.client === "claude"
        ? {
            sonnet: "bound-sonnet",
            opus: "retired-opus",
            haiku: "bound-haiku",
          }
        : null,
  }));
  const sonnet = syntheticCodexModel("bound-sonnet");
  sonnet.label = "已绑定的 Sonnet 模型";
  const haiku = syntheticCodexModel("bound-haiku");
  haiku.label = "已绑定的 Haiku 模型";
  await fixture(page, { state, models: [sonnet, haiku], apiKeys: keys });
  await page.goto("/#/access");
  const client = page.locator("#client-claude");
  await expect(client.locator(".claude-model-config")).toBeVisible();
  await expect(client.locator(".claude-mapping")).toHaveCount(3);
  for (const [role, label] of [
    ["sonnet", sonnet.label],
    ["opus", "retired-opus"],
    ["haiku", haiku.label],
  ]) {
    await expect(client.locator(`#claude-${role}`)).toContainText(label!);
    await expect(client.locator(`#claude-${role}`)).toBeDisabled();
  }
  await expect(
    client.getByRole("button", { name: "取消接入", exact: true }),
  ).toBeVisible();
  await expect(
    client.getByRole("button", { name: "接入 Orbit", exact: true }),
  ).toHaveCount(0);
  expect(await calls(page, "apply_client_config")).toBe(0);
});

test("Claude mapping does not display a different account's binding", async ({
  page,
}) => {
  const state = bootstrap();
  state.switch_snapshots = [
    {
      id: "foreign-claude",
      client: "claude",
      account_id: "another-account",
      account_label: "Another account",
      panel_origin: state.session.panel_origin!,
      installation_id: "another-installation",
      created_at: "2026-11-17T00:00:00Z",
      expires_at: "2099-01-01T00:00:00Z",
      file_count: 3,
      state: "available",
    },
  ];
  const keys = apiKeyPage();
  keys.bindings = keys.bindings.map((binding) => ({
    ...binding,
    claude_mapping:
      binding.client === "claude"
        ? {
            sonnet: "private-other-model",
            opus: "private-other-model",
            haiku: "private-other-model",
          }
        : null,
  }));
  await fixture(page, { state, apiKeys: keys });
  await page.goto("/#/access");
  for (const role of ["sonnet", "opus", "haiku"]) {
    await expect(page.locator(`#claude-${role}`)).toBeDisabled();
    await expect(page.locator(`#claude-${role}`)).toContainText(
      "选择获准的模型",
    );
  }
  await expect(page.locator("#client-claude")).not.toContainText(
    "private-other-model",
  );
});
