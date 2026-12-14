import { expect, test } from "@playwright/test";
import { calls, fixture } from "./native-fixture";

test.use({
  locale: "zh-CN",
  timezoneId: "Asia/Shanghai",
  userAgent:
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
});

test("key creation keeps a fixed date format, validates dates and distinguishes the key name in access review", async ({
  page,
}, info) => {
  await fixture(page);
  await page.goto("/#/api-keys");
  await page.getByRole("button", { name: "创建密钥", exact: true }).click();
  const editor = page.getByRole("dialog");
  await editor.getByLabel("密钥名称", { exact: true }).fill("default");
  const expiry = editor.getByLabel("有效期", { exact: true });
  await expect(expiry).toHaveAttribute("placeholder", "yyyy/mm/dd");
  await page.screenshot({ path: info.outputPath("expiry-empty.png") });
  await expiry.fill("2099/02/30");
  await editor.getByRole("button", { name: "创建并使用", exact: true }).click();
  expect(await calls(page, "mutate_api_key")).toBe(0);
  await expect(expiry).toHaveAttribute("aria-invalid", "true");
  await expiry.fill("");
  await editor
    .getByRole("button", { name: "选择有效期日期", exact: true })
    .click();
  await page.keyboard.press("Escape");
  await expect(editor).toBeVisible();
  // Native picker selections emit the same input event as this browser fill.
  await editor.locator(".key-date-native").fill("2096-02-29");
  await expect(expiry).toHaveValue("2096/02/29");
  await editor.getByRole("button", { name: "创建并使用", exact: true }).click();
  await expect(editor).toHaveCount(0);
  expect(await calls(page, "mutate_api_key")).toBe(1);
  expect(
    await page.evaluate(
      () =>
        (
          window as unknown as {
            __ORBIT_TEST__: {
              lastRequests: Record<string, { changes: { expires_at: string } }>;
            };
          }
        ).__ORBIT_TEST__.lastRequests.mutate_api_key!.changes.expires_at,
    ),
  ).toBe("2096-02-29T15:59:59.000Z");
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "接入", exact: true })
    .click();
  await page
    .locator("#client-codex")
    .getByRole("button", { name: "接入 Orbit", exact: true })
    .click();
  const review = page.getByRole("dialog", { name: "确认接入", exact: true });
  const name = review.locator(".preview-context dd span");
  const prefix = review.locator(".preview-context dd small");
  await expect(name).toHaveText("default");
  await expect(prefix).toHaveText(/^orv_sk_.+…$/);
  // Measure both lines at rest, after the dialog's entrance transform.
  await review.evaluate(async (el) => {
    await Promise.allSettled(el.getAnimations().map((a) => a.finished));
  });
  const nameBox = await name.boundingBox();
  const prefixBox = await prefix.boundingBox();
  expect(prefixBox!.y).toBeGreaterThanOrEqual(nameBox!.y + nameBox!.height + 4);
  await page.screenshot({ path: info.outputPath("key-review-light.png") });
});
