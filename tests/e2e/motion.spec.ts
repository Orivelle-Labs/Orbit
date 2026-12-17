import { expect, test } from "@playwright/test";
import { bootstrap, task } from "../fixtures";
import { calls, fixture, pushState } from "./native-fixture";

test.describe("desktop launch", () => {
  test.use({
    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
    reducedMotion: "no-preference",
  });
  test("the floating logo docks before revealing the initialized window", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 700, height: 640 });
    await fixture(page);
    await page.goto("/#/");
    const frame = await page.evaluate(() => {
      const app = document.getElementById("app")!;
      const group = document.querySelector(".orbit-launch")!;
      const logo = group.querySelector("svg")!;
      const halo = group.querySelector(".launch-glow")!;
      const name = group.querySelector(".brand-name")!;
      const dock = group.getAnimations()[0]!;
      const animations = group.getAnimations({ subtree: true });
      const reveal = app.getAnimations()[0]!;
      const movement = dock.effect!.getComputedTiming();
      const landing = Number(movement.endTime);
      const opening = reveal.effect!.getComputedTiming();
      reveal.currentTime = 0;
      const initialClip = getComputedStyle(app).clipPath;
      for (const animation of animations) animation.currentTime = 1000;
      const initialMark = logo.getBoundingClientRect();
      const initialName = name.getBoundingClientRect();
      const glow = getComputedStyle(halo);
      const initialOpacity = Number(glow.opacity);
      const glowWidth = halo.getBoundingClientRect().width;
      for (const animation of animations) animation.currentTime = landing;
      reveal.currentTime = Number(opening.delay);
      const mark = app.querySelector(".brand-mark")!.getBoundingClientRect();
      const word = app.querySelector(".brand-name")!.getBoundingClientRect();
      const landed = logo.getBoundingClientRect();
      const landedName = name.getBoundingClientRect();
      const landingOpacity = Number(glow.opacity);
      for (const animation of halo.getAnimations())
        animation.currentTime = 1900;
      const x = mark.x + mark.width / 2;
      const y = mark.y + mark.height / 2;
      return {
        transparent: [document.documentElement, document.body].every(
          (el) => getComputedStyle(el).backgroundColor === "rgba(0, 0, 0, 0)",
        ),
        inert: app.inert,
        outsideClip: !app.contains(logo),
        brand: name.textContent,
        startSize: initialMark.width,
        stacked: initialName.y > initialMark.y + initialMark.height / 2,
        radialGlow: glow.backgroundImage.includes("radial-gradient"),
        initialOpacity,
        glowWidth,
        glowFading: landingOpacity > 0 && landingOpacity < initialOpacity,
        revealedGlow: glow.opacity,
        sidebarHidden: getComputedStyle(app.querySelector(".brand")!).opacity,
        nameDx: landedName.x - word.x,
        nameDy: landedName.y - word.y,
        nameSizeDelta: landedName.width - word.width,
        collapsed:
          initialClip.startsWith(
            `inset(${y}px ${innerWidth - x}px ${innerHeight - y}px ${x}px`,
          ) && getComputedStyle(app).clipPath === initialClip,
        dx: landed.x - mark.x,
        dy: landed.y - mark.y,
        sizeDelta: landed.width - mark.width,
        drawingEnds: Array.from(logo.querySelectorAll("path, circle"), (part) =>
          Number(part.getAnimations()[0]!.effect!.getComputedTiming().endTime),
        ),
        movementStart: movement.delay,
        landing,
        revealStart: opening.delay,
        duration: Number(opening.endTime),
      };
    });
    expect(frame).toMatchObject({
      transparent: true,
      inert: true,
      outsideClip: true,
      collapsed: true,
      brand: "Orivelle Orbit",
      startSize: 184,
      stacked: true,
      radialGlow: true,
      initialOpacity: 0.66,
      glowFading: true,
      revealedGlow: "0",
      sidebarHidden: "0",
      movementStart: 1240,
      landing: 1720,
      revealStart: 1720,
      duration: 2200,
    });
    expect(frame.glowWidth).toBeCloseTo(frame.startSize * 1.7, 1);
    expect(frame.dx).toBeCloseTo(0);
    expect(frame.dy).toBeCloseTo(0);
    expect(frame.sizeDelta).toBeCloseTo(0);
    expect(frame.nameDx).toBeCloseTo(0);
    expect(frame.nameDy).toBeCloseTo(0);
    expect(frame.nameSizeDelta).toBeCloseTo(0);
    expect(frame.drawingEnds).toHaveLength(2);
    for (const end of frame.drawingEnds) expect(end).toBeCloseTo(1240);
    expect(await calls(page, "refresh_account")).toBe(1);
    await expect(page.locator(".orbit-launch")).toHaveCount(0);
    await expect(page.locator("#app")).toHaveCSS("clip-path", "none");
    await expect(page.locator("#app")).toHaveJSProperty("inert", false);
    await expect(page.locator(".brand")).toHaveCSS("opacity", "1");
    await expect(page.locator(".brand-name")).toHaveText("Orivelle Orbit");
    await expect(
      page.locator(".topbar-windows .window-controls button"),
    ).toHaveCount(3);
    expect(await calls(page, "orbit://launch-finished")).toBe(1);
  });

  test("skipping launch and reduced motion both restore window controls", async ({
    page,
  }) => {
    await fixture(page);
    await page.goto("/");
    await expect(page.locator(".orbit-launch")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(page.locator("#app")).toHaveJSProperty("inert", false);
    expect(await calls(page, "orbit://launch-finished")).toBe(1);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.reload();
    await expect(page.locator(".orbit-launch")).toHaveCount(0);
    await expect(page.locator("#app")).toHaveCSS("clip-path", "none");
    expect(await calls(page, "orbit://launch-finished")).toBe(1);
  });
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
