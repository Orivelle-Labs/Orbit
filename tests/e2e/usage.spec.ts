import { expect, test } from "@playwright/test";
import { bootstrap } from "../fixtures";
import { fixture, calls } from "./native-fixture";
import { usagePage } from "../usage-fixtures";
test("usage shows account-wide statistics, filters and cursors without inference access", async ({
  page,
}) => {
  const state = bootstrap();
  state.connections[0]!.node_id = null;
  state.connections[0]!.permission_state = "readonly";
  state.session.inference_credential_status = "permission_denied";
  await fixture(page, { state });
  await page.setViewportSize({ width: 1280, height: 940 });
  await page.goto("/#/usage");
  await expect(
    page.getByRole("heading", { name: "用量", exact: true }),
  ).toBeVisible();
  const cards = page.locator(".usage-stat");
  await expect(cards).toHaveCount(3);
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(4);
  await expect(cards.nth(2)).toContainText("USD");
  await page.getByRole("button", { name: "费用", exact: true }).click();
  await page.getByRole("button", { name: "下一页", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "上一页", exact: true }),
  ).toBeEnabled();
  await page.locator("#usage-outcome").click();
  await page.getByRole("option", { name: "失败", exact: true }).click();
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(1);
  await page.getByRole("button", { name: "查看详情", exact: true }).click();
  await expect(page.locator(".usage-detail-grid")).toContainText("a1000000-");
  expect(await calls(page, "create_image_task")).toBe(0);
});

test("usage details show both lifetime writes and preserve legacy aggregate records", async ({
  page,
}) => {
  const records = usagePage();
  records.data[0]!.usage.tokens.cache_write = { value: 7000, status: "known" };
  records.data[0]!.usage.tokens.cache_write_30m = {
    value: 3000,
    status: "known",
  };
  records.data[0]!.usage.tokens.cache_write_12h = {
    value: 4000,
    status: "known",
  };
  await fixture(page, { usageRecords: records });
  await page.goto("/#/usage");
  await page
    .getByRole("button", { name: "查看详情", exact: true })
    .first()
    .click();
  const detail = page.locator(".usage-detail-grid");
  await expect(detail).toContainText("30min 缓存写入");
  await expect(detail).toContainText("3k");
  await expect(detail).toContainText("12h 缓存写入");
  await expect(detail).toContainText("4k");
  await expect(detail).not.toContainText("未区分时长");
  await page
    .getByRole("button", { name: "查看详情", exact: true })
    .first()
    .click();
  await expect(page.locator(".usage-detail-grid")).toContainText("未区分时长");
});
