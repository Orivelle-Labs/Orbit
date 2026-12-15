import { expect, test } from "@playwright/test";
import { bootstrap, task } from "../fixtures";
import { fixture, pushState } from "./native-fixture";

test("usage shows only a comparable account budget", async ({ page }) => {
  const state = bootstrap();
  const budget = {
    mode: "monthly",
    period: null,
    limit: { status: "known" as const, currency: "USD", amount: "100.00" },
    monthly_spent: "13.50",
    available: { status: "known" as const, currency: "USD", amount: "86.50" },
  };
  state.session.account!.budget = budget;
  await fixture(page, { state });
  await page.goto("/#/usage");
  await expect(page.locator(".usage-line")).toBeVisible();
  await expect(page.locator(".usage-budget")).toContainText("13.5%");
  budget.limit.currency = "EUR";
  state.state_revision += 10;
  await pushState(page, state);
  await expect(page.locator(".usage-budget")).toHaveCount(0);
});
test("stream frames hand off on load and the result zoom returns to the same button", async ({
  page,
}) => {
  const state = bootstrap();
  const pending = task("waiting");
  const preview = (index: number) => ({
    id: "frame-" + index,
    index,
    preview_url: "http://asset.localhost/partial-" + index,
  });
  state.tasks = [{ ...pending, partial_preview: preview(0) }];
  await fixture(page, { state });
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("http://asset.localhost/**", async (route) => {
    if (route.request().url().endsWith("partial-1")) await gate;
    await route.fulfill({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="960" height="640"><rect width="960" height="640" fill="#c5dfcf"/><circle cx="480" cy="320" r="150" fill="#326b58"/></svg>',
    });
  });
  await page.goto("/#/images");
  const picture = page.locator(".partial-image-preview img");
  await expect(picture).toHaveJSProperty("naturalWidth", 960);
  const request = page.waitForRequest("http://asset.localhost/partial-1");
  state.tasks[0]!.partial_preview = preview(1);
  state.state_revision += 10;
  await pushState(page, state);
  await request;
  await expect(picture).toHaveAttribute("src", preview(0).preview_url);
  release();
  await expect(
    page.locator('.partial-image-preview img[src$="partial-1"]'),
  ).toHaveCount(1);
  await expect(picture).toHaveCount(1);
  await expect(picture).toHaveAttribute("src", preview(1).preview_url);
  state.tasks = [{ ...pending, state: "completed", image_ids: ["final"] }];
  state.image_history = [
    {
      id: "final",
      task_id: pending.id,
      account_id: pending.account_id,
      requested_model: pending.requested_model,
      observed_model: null,
      created_at: "2026-11-16T03:00:00Z",
      mime: "image/png",
      width: 960,
      height: 640,
      bytes: 1920,
      preview_url: "http://asset.localhost/final",
    },
  ];
  state.state_revision++;
  await pushState(page, state);
  const button = page.locator(".result-card .image-preview-button");
  await expect(button.locator("img")).toHaveClass(/result-loaded/);
  await button.click();
  const zoom = page.locator(".image-zoom-dialog");
  await expect(zoom).toBeVisible();
  await zoom.evaluate(async (el) => {
    await Promise.allSettled(el.getAnimations().map((a) => a.finished));
  });
  await page.keyboard.press("Escape");
  await expect(zoom).toHaveCount(0);
  await expect(button).toBeFocused();
});
