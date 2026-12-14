import { expect, test, type Page } from "@playwright/test";
import { bootstrap, task } from "../fixtures";
import { fixture, pushState } from "./native-fixture";

test.use({
  reducedMotion: "no-preference",
  viewport: { width: 1120, height: 780 },
});

async function pauseLaunch(page: Page) {
  // Pause the app's own CSS timeline at a known point. Do not depend on
  // the speed of the CI machine or a screenshot landing between frames.
  await page.addInitScript(() => {
    document.addEventListener("animationstart", (event) => {
      if (event.animationName !== "orbit-trace") return;
      document
        .querySelector(".orbit-launch")
        ?.getAnimations({ subtree: true })
        .forEach((animation) => animation.pause());
    });
  });
  await page.goto("/");
  await page.waitForFunction(() =>
    document
      .querySelector(".orbit-launch circle")
      ?.getAnimations()
      .some((a) => a.playState === "paused"),
  );
}

test("cold start docks on the actual logo and opens a single route without replay", async ({
  page,
}, info) => {
  await fixture(page);
  await pauseLaunch(page);
  const launch = page.locator(".orbit-launch");
  const seek = async (time: number) =>
    launch.evaluate((el, ms) => {
      el.getAnimations({ subtree: true }).forEach((a) => {
        a.currentTime = ms;
      });
    }, time);
  await seek(575);
  await expect(launch.locator("path")).toHaveCSS("stroke-dashoffset", "0px");
  const before = await launch.locator("svg").boundingBox();
  expect(before!.width).toBeCloseTo(132);
  expect(before!.x + before!.width / 2).toBeCloseTo(560);
  await page.screenshot({ path: info.outputPath("orbit-start.png") });
  await seek(958);
  for (const [moving, target] of [
    ["svg", ".brand-mark"],
    [".brand-name", ".brand .brand-name"],
  ] as const) {
    const from = await launch.locator(moving).boundingBox(),
      to = await page.locator(target).boundingBox();
    for (const key of ["x", "y", "width", "height"] as const)
      expect(Math.abs(from![key] - to![key])).toBeLessThan(1);
  }
  await launch.evaluate((el) =>
    el.getAnimations({ subtree: true }).forEach((a) => a.play()),
  );
  await expect(launch).toHaveCount(0);
  await expect(page.locator(".page-heading")).toHaveCSS("opacity", "1");
  await page.screenshot({ path: info.outputPath("orbit-home.png") });
  await page.getByRole("navigation").getByText("用量").click();
  await page.getByRole("navigation").getByText("设置").click();
  await page.getByRole("navigation").getByText("首页").click();
  await expect(page.locator(".account-strip")).toHaveCount(1);
  await expect(launch).toHaveCount(0);
  for (const width of [1120, 690]) {
    await page.setViewportSize({ width, height: 780 });
    await page.getByRole("navigation").getByText("接入").click();
    await expect
      .poll(() =>
        page.locator("nav").evaluate((nav) => {
          const active = nav.querySelector<HTMLElement>(".nav-active")!;
          const style = getComputedStyle(nav, "::before");
          const pos = new DOMMatrix(style.transform);
          return (
            Math.abs(pos.m41 - active.offsetLeft) < 1 &&
            Math.abs(pos.m42 - active.offsetTop) < 1 &&
            Math.abs(parseFloat(style.width) - active.offsetWidth) < 1
          );
        }),
      )
      .toBe(true);
  }
});
test("early keyboard navigation interrupts a cold start; reduced motion skips it", async ({
  page,
}) => {
  await fixture(page);
  await pauseLaunch(page);
  await page.keyboard.press("Control+6");
  await expect(page.locator(".orbit-launch")).toHaveCount(0);
  await expect(page.locator("#setting-theme")).toBeVisible();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await page.reload();
  await expect(page.locator(".account-strip")).toBeVisible();
  await expect(page.locator(".orbit-launch")).toHaveCount(0);
  await page.getByRole("navigation").getByText("用量").click();
  await expect(page.locator(".usage-column").first()).toBeVisible();
  expect(
    await page.evaluate(() => document.getAnimations().map((a) => a.playState)),
  ).toEqual([]);
});
test("usage animates the real series and only draws a comparable account budget", async ({
  page,
}, info) => {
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
  expect(
    await page.locator(".usage-meter").evaluate((el) => {
      const fill = el.querySelector("span")!;
      return (
        parseFloat(getComputedStyle(fill).width) /
        parseFloat(getComputedStyle(el).width)
      );
    }),
  ).toBeCloseTo(0.135, 2);
  await expect(page.locator(".orbit-launch")).toHaveCount(0);
  await page.getByRole("button", { name: "费用", exact: true }).click();
  await page.locator(".usage-line").evaluate(async (el) => {
    await Promise.allSettled(el.getAnimations().map((a) => a.finished));
  });
  await page
    .locator(".usage-budget")
    .evaluate((el) => el.scrollIntoView({ block: "start" }));
  await page.screenshot({ path: info.outputPath("orbit-usage.png") });
  budget.limit.currency = "EUR";
  state.state_revision += 10;
  await pushState(page, state);
  await expect(page.locator(".usage-budget")).toHaveCount(0);
});
test("stream frames hand off on load and the result zoom returns to the same button", async ({
  page,
}, info) => {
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
  await page.screenshot({ path: info.outputPath("orbit-image.png") });
  await page.keyboard.press("Escape");
  await expect(zoom).toHaveCount(0);
  await expect(button).toBeFocused();
});

test("the tray animates the existing panel and never replays the main launch", async ({
  page,
}, info) => {
  const state = bootstrap();
  state.tasks = [task("waiting")];
  state.settings.theme = "dark";
  await fixture(page, { state });
  await page.setViewportSize({ width: 400, height: 820 });
  await page.goto("/#/menubar");
  const tray = page.locator(".menubar-panel");
  await expect(tray).toBeFocused();
  await expect(tray).toHaveCSS("opacity", "1");
  await expect(page.locator(".orbit-launch")).toHaveCount(0);
  const active = state.tasks[0]!;
  state.tasks = [{ ...active, state: "completed", image_ids: ["saved"] }];
  state.state_revision += 10;
  await pushState(page, state);
  await expect(tray.locator(".mb-task-art")).toHaveClass(/task-completed/);
  await page.screenshot({ path: info.outputPath("orbit-panel.png") });
  await page.keyboard.press("Escape");
  await expect(tray).toHaveCSS("opacity", "0");
  await expect(tray).toHaveAttribute("inert", "");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(tray).toHaveCSS("transition-duration", "0s");
});
