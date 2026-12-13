import { expect, test } from "@playwright/test";
import { calls, fixture } from "./native-fixture";
import { usagePage } from "../usage-fixtures";

test("returning to usage restores its recent range and page without rereading, and manual refresh bypasses the cache", async ({
  page,
}) => {
  const records = usagePage();
  records.data = records.data.slice(0, 6);
  await fixture(page, { usageRecords: records });
  await page.goto("/#/usage");
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(4);
  await page.getByRole("button", { name: "近 7 天", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "近 7 天", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "下一页", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "上一页", exact: true }),
  ).toBeEnabled();
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(2);
  const summaryReads = await calls(page, "read_usage_summary");
  const recordReads = await calls(page, "list_usage_records");
  const navigation = page.getByRole("navigation");
  await navigation.getByRole("link", { name: "首页", exact: true }).click();
  await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("用量");
  await navigation.getByRole("link", { name: "用量", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "近 7 天", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await expect(
    page.getByRole("button", { name: "上一页", exact: true }),
  ).toBeEnabled();
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(2);
  expect(await calls(page, "read_usage_summary")).toBe(summaryReads);
  expect(await calls(page, "list_usage_records")).toBe(recordReads);
  await page.getByRole("button", { name: "刷新用量", exact: true }).click();
  await expect
    .poll(() => calls(page, "read_usage_summary"))
    .toBe(summaryReads + 1);
  await expect
    .poll(() => calls(page, "list_usage_records"))
    .toBe(recordReads + 1);
  await expect(
    page.getByRole("button", { name: "上一页", exact: true }),
  ).toBeEnabled();
  await expect(page.locator(".usage-table tbody tr")).toHaveCount(2);
});
