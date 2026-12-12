import { expect, test, type Page } from "@playwright/test";
import { readFile } from "node:fs/promises";
import type {
  ImageApiParameters,
  ImageInput,
  HistoryImage,
} from "../../src/shared/contracts";
import catalog from "../contracts/images-api-catalog.json" with { type: "json" };
import { bootstrap, imageModel, task } from "../fixtures";
import {
  calls,
  fixture,
  pushState,
  type FixtureControl,
} from "./native-fixture";

const model = {
  ...imageModel(),
  image_api_parameters: catalog.models[
    "gpt-image-2.6-flare"
  ] as ImageApiParameters,
};
async function choose(page: Page, id: string, name: string) {
  await page.locator(`#${id}`).click();
  await page.getByRole("option", { name, exact: true }).click();
}
async function request(page: Page) {
  return page.evaluate(
    () =>
      (window as unknown as { __ORBIT_TEST__: FixtureControl }).__ORBIT_TEST__
        .lastRequests.create_image_task,
  );
}
function input(id: string): ImageInput {
  return {
    id,
    name: `${id}.png`,
    mime: "image/png",
    width: 16,
    height: 16,
    bytes: 100,
    preview_url: null,
  };
}

test("API catalog exposes advanced controls inside the collapsed section without changing subscription defaults", async ({
  page,
}) => {
  await fixture(page, { models: [model] });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  await expect(page.locator(".image-parameter-summary")).toHaveText("默认");
  const advanced = page.getByRole("button", { name: "高级选项" });
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("#image-parameters")).toHaveCount(0);
  await advanced.click();
  await expect(advanced).toHaveAttribute("aria-expanded", "true");
  await page.locator("#image-n").focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowLeft");
  await choose(page, "image-size", "自动");
  await choose(page, "image-quality", "自动");
  await choose(page, "image-output_format", "PNG");
  await expect(
    page.getByRole("switch", { name: "透明背景", exact: true }),
  ).not.toBeChecked();
  await page.locator("#image-background").check();
  await page.locator("#image-stream").check();
  await expect(page.locator("#image-partials")).toHaveValue("1");
  await expect(page.locator(".image-parameter-summary")).toContainText(
    "流式预览",
  );
  await page.locator("#image-stream").uncheck();
  await expect(page.locator(".image-parameter-summary")).toHaveText("透明背景");
  await advanced.click();
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("#image-parameters")).toHaveCount(0);
  await page.locator("#image-prompt").fill("Synthetic explicit defaults");
  await page.getByRole("button", { name: "生成图片", exact: true }).click();
  expect((await request(page))?.parameters).toEqual({
    background: "transparent",
    n: 1,
    size: "auto",
    quality: "auto",
    output_format: "png",
    stream: false,
    partial_images: 0,
  });
  expect(await calls(page, "create_image_task")).toBe(1);
});

test("quantity sliders honor model limits and incompatible formats clear transparent backgrounds before submission", async ({
  page,
}) => {
  const limited = structuredClone(model);
  limited.image_api_parameters.parameters.max_results = 3;
  await fixture(page, { models: [limited] });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  await page.getByRole("button", { name: "高级选项" }).click();
  const quantity = page.locator("#image-n");
  await expect(quantity).toHaveAttribute("max", "3");
  await quantity.focus();
  await page.keyboard.press("End");
  await expect(quantity).toHaveValue("3");
  await expect(page.locator(".image-count-value")).toHaveText("3 张");
  await page.locator("#image-background").check();
  await choose(page, "image-output_format", "JPEG");
  await expect(page.locator("#image-background")).not.toBeChecked();
  await expect(page.locator("#image-background")).toBeDisabled();
  await expect(page.locator("#image-background-hint")).toContainText(
    "PNG 或 WebP",
  );
  await expect(page.locator(".image-parameter-summary")).not.toContainText(
    /计费|销售价|订阅/,
  );
  await page.locator("#image-prompt").fill("Synthetic limited batch");
  await page.getByRole("button", { name: "生成图片", exact: true }).click();
  expect((await request(page))?.parameters).toMatchObject({
    n: 3,
    background: "opaque",
    output_format: "jpeg",
  });
  expect(await calls(page, "create_image_task")).toBe(1);
});

test("Unicode prompt counts keep the subscription byte boundary and API character limit distinct", async ({
  page,
}) => {
  await fixture(page, { models: [model] });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  const prompt = page.locator("#image-prompt");
  await prompt.fill("中".repeat(10000));
  await expect(page.locator(".image-parameter-summary")).toHaveText("默认");
  await prompt.fill("中".repeat(10923));
  await expect(page.locator(".image-parameter-summary")).toContainText(
    "提示词",
  );
  await expect(
    page.getByRole("button", { name: "生成图片", exact: true }),
  ).toBeEnabled();
  await prompt.fill("中".repeat(32001));
  await expect(
    page.getByRole("button", { name: "生成图片", exact: true }),
  ).toBeDisabled();
  await expect(
    page.getByText("提示词超过当前模型的字符上限。", { exact: true }),
  ).toBeVisible();
  expect(await calls(page, "create_image_task")).toBe(0);
});

test("editing selects scoped PNG mask or markup and clears it when the reference changes", async ({
  page,
}) => {
  await fixture(page, {
    models: [model],
    imageInputs: [input("reference")],
    imageMaterials: { mask: input("mask"), markup: input("markup") },
  });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  await page.getByRole("button", { name: "添加参考图", exact: true }).click();
  await page.getByRole("button", { name: "高级选项" }).click();
  await page.getByRole("button", { name: "选择蒙版 PNG" }).click();
  await expect(page.locator(".image-materials")).toContainText("mask.png");
  await expect(page.locator(".image-parameter-summary")).toContainText(
    "编辑蒙版",
  );
  await page.getByRole("button", { name: "选择标注 PNG" }).click();
  await expect(page.locator(".image-materials")).toContainText("markup.png");
  await expect(page.locator(".image-materials")).not.toContainText("mask.png");
  expect(await lastImageRequest(page, "release_image_inputs")).toMatchObject({
    input_ids: ["mask"],
  });
  await page.locator(".input-images .icon-button").click();
  await expect(page.locator(".image-materials")).toHaveCount(0);
  expect(await calls(page, "release_image_inputs")).toBe(3);
  await expect(page.locator(".image-parameter-summary")).toHaveText("默认");
  await page.getByRole("button", { name: "添加参考图", exact: true }).click();
  await page.getByRole("button", { name: "选择标注 PNG" }).click();
  await page.getByRole("button", { name: "高级选项" }).click();
  await page.locator("#image-prompt").fill("Synthetic edit");
  await page.getByRole("button", { name: "编辑图片", exact: true }).click();
  expect(await request(page)).toMatchObject({
    input_ids: ["reference"],
    markup_input_id: "markup",
  });
  expect(await request(page)).not.toHaveProperty("mask_input_id");
  expect(await calls(page, "select_image_inputs")).toBe(5);
});

function lastImageRequest(page: Page, name: string) {
  return page.evaluate(
    (command) =>
      (window as unknown as { __ORBIT_TEST__: FixtureControl }).__ORBIT_TEST__
        .lastRequests[command],
    name,
  );
}
function drop(page: Page, count: number, revision = 1) {
  return page.evaluate(
    ([count, revision]) =>
      (
        window as unknown as { __ORBIT_TEST__: FixtureControl }
      ).__ORBIT_TEST__.dropImages({
        account_id: "synthetic-account-a",
        connection_id: "connection-synthetic-account-a",
        connection_revision: revision!,
        count: count!,
        drop_id: "pending-drop",
      }),
    [count, revision],
  );
}
function pausePicker(page: Page, paused: boolean) {
  return page.evaluate(
    (pause) =>
      (
        window as unknown as { __ORBIT_TEST__: FixtureControl }
      ).__ORBIT_TEST__.pauseImagePicker(pause),
    paused,
  );
}

test("only the current composer accepts a fitting drop and the retained draft releases the last input", async ({
  page,
}) => {
  await fixture(page, { imageInputs: [input("dropped")] });
  await page.goto("/#/settings");
  const usage = page.locator(".storage-groups");
  await expect(usage).toContainText("170 B");
  await expect(usage).toContainText("1 MiB");
  await expect(usage).toContainText("2 KiB");
  await drop(page, 1);
  const navigate = (name: string) =>
    page
      .getByRole("navigation")
      .getByRole("link", { name, exact: true })
      .click();
  await navigate("图片工作台");
  await page.getByRole("tab", { name: "本地历史" }).click();
  await drop(page, 1);
  await page.getByRole("tab", { name: "创作" }).click();
  await drop(page, 1, 2);
  await drop(page, 6);
  await expect(page.locator(".toast")).toContainText("超过当前模型上限");
  expect(await calls(page, "select_image_inputs")).toBe(0);
  await drop(page, 1);
  await expect(page.locator(".input-images")).toContainText("dropped.png");
  expect(await lastImageRequest(page, "select_image_inputs")).toEqual({
    connection_id: "connection-synthetic-account-a",
    expected_revision: 1,
    remaining: 5,
    drop_id: "pending-drop",
  });
  await drop(page, 5);
  expect(await calls(page, "select_image_inputs")).toBe(1);
  await navigate("设置");
  await expect(usage).toBeVisible();
  await drop(page, 1);
  await navigate("图片工作台");
  await expect(page.locator(".input-images")).toContainText("dropped.png");
  expect(await calls(page, "select_image_inputs")).toBe(1);
  expect(await calls(page, "release_image_inputs")).toBe(0);
  await page.locator(".input-images .icon-button").click();
  expect(await lastImageRequest(page, "release_image_inputs")).toEqual({
    account_id: "synthetic-account-a",
    connection_id: "connection-synthetic-account-a",
    input_ids: ["dropped"],
  });
  await page.getByRole("button", { name: "添加参考图", exact: true }).click();
  await page.locator(".input-images .icon-button").click();
  expect(await calls(page, "release_image_inputs")).toBe(2);
});

test("a late input is released under its original connection after navigation", async ({
  page,
}) => {
  await fixture(page, { imageInputs: [input("late")] });
  await page.goto("/#/images");
  const add = page.getByRole("button", { name: "添加参考图", exact: true });
  await expect(add).toBeEnabled();
  await pausePicker(page, true);
  await add.click();
  await expect(add).toBeDisabled();
  await drop(page, 1);
  expect(await calls(page, "select_image_inputs")).toBe(1);
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "设置", exact: true })
    .click();
  await expect(page.locator(".storage-groups")).toBeVisible();
  await pushState(page, bootstrap("synthetic-account-b", 2));
  await pausePicker(page, false);
  await expect.poll(() => calls(page, "release_image_inputs")).toBe(1);
  expect(await lastImageRequest(page, "release_image_inputs")).toEqual({
    account_id: "synthetic-account-a",
    connection_id: "connection-synthetic-account-a",
    input_ids: ["late"],
  });
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "图片工作台", exact: true })
    .click();
  await expect(add).toBeEnabled();
  await expect(page.locator(".input-images")).toHaveCount(0);
});

test("an incompatible PNG layer is released without touching the reference", async ({
  page,
}) => {
  await fixture(page, {
    models: [model],
    imageInputs: [input("reference")],
    imageMaterials: { mask: { ...input("bad-mask"), height: 30 } },
  });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  await page.getByRole("button", { name: "添加参考图", exact: true }).click();
  await page.getByRole("button", { name: "高级选项" }).click();
  await page.getByRole("button", { name: "选择蒙版 PNG" }).click();
  await expect(page.locator(".toast")).toContainText("尺寸一致");
  expect(await lastImageRequest(page, "select_image_inputs")).toMatchObject({
    purpose: "mask",
    remaining: 1,
    expected_revision: 1,
  });
  expect(await lastImageRequest(page, "release_image_inputs")).toMatchObject({
    input_ids: ["bad-mask"],
  });
  await expect(page.locator(".input-images")).toContainText("reference.png");
});

test("format controls expose custom sizes, compression, SVG and GIF options and validate combinations", async ({
  page,
}) => {
  await fixture(page, { models: [model] });
  await page.goto("/#/images");
  await choose(page, "image-model", "synthetic-image");
  await page.getByRole("button", { name: "高级选项" }).click();
  await choose(page, "image-size", "自定义尺寸");
  await expect(page.locator("#image-custom-width")).toBeVisible();
  await expect(page.locator("#image-custom-height")).toBeVisible();
  await page.locator("#image-custom-width").fill("1536");
  await page.locator("#image-custom-height").fill("864");
  await choose(page, "image-output_format", "JPEG");
  await expect(page.locator("#image-compression")).toHaveValue("100");
  await page.locator("#image-compression").fill("80");
  await choose(page, "image-output_format", "GIF");
  await expect(page.locator("#image-compression")).toHaveCount(0);
  await expect(page.locator("#image-stream")).toHaveCount(0);
  await expect(page.locator("#image-frame-count")).toHaveValue("9");
  await page.locator("#image-frame-count").fill("16");
  await page.locator("#image-frame-duration").fill("200");
  await page.locator("#image-n").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#image-n")).toHaveValue("2");
  await choose(page, "image-output_format", "SVG");
  await expect(page.locator("#image-frame-count")).toHaveCount(0);
  await expect(page.locator("#image-n")).toBeDisabled();
  await expect(page.locator("#image-n")).toHaveValue("1");
  await expect(page.locator("#image-n")).toHaveAttribute("max", "1");
  await page.locator("#image-prompt").fill("Synthetic vector");

  await page.locator("#image-svg-model").fill("synthetic-vector-author");
  await choose(page, "image-svg-reasoning", "高");
  await expect(
    page.getByRole("button", { name: "生成图片", exact: true }),
  ).toBeEnabled();
  expect(await calls(page, "create_image_task")).toBe(0);
});

test("partial stream previews never become saved results and missing-pool errors name only adjusted parameters", async ({
  page,
}) => {
  const state = bootstrap();
  const active = {
    ...task("waiting"),
    parameters: { stream: true, partial_images: 1 },
    partial_preview: {
      id: "partial",
      index: 0,
      preview_url: "http://asset.localhost/partial",
    },
  };
  state.tasks = [active];
  await fixture(page, { state, models: [model] });
  await page.route("http://asset.localhost/**", (route) =>
    route.fulfill({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#cab8a4"/></svg>',
    }),
  );
  await page.goto("/#/images");
  await expect(page.locator(".partial-image-preview img")).toBeVisible();
  await expect(page.locator(".result-card")).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "保存", exact: true }),
  ).toHaveCount(0);
  state.tasks = [
    {
      ...active,
      state: "failed",
      partial_preview: null,
      error: {
        code: "image_parameters_unavailable",
        message: "PRIVATE_PROVIDER_BODY",
        retryable: false,
        unsupported_parameters: ["stream", "partial_images"],
      },
    },
  ];
  state.state_revision++;
  await pushState(page, state);
  await expect(page.locator(".partial-image-preview")).toHaveCount(0);
  const error = page.locator(".image-result .error-text");
  await expect(error).toContainText("流式");
  await expect(error).toContainText("中间");
  await expect(error).not.toContainText(/质量|尺寸|PRIVATE/);
  await page.getByRole("tab", { name: "本地历史" }).click();
  await expect(page.locator(".history-card")).toHaveCount(0);
  expect(await calls(page, "create_image_task")).toBe(0);
});

for (const format of ["svg", "gif"] as const) {
  test(`${format} results keep preview, copy and original save actions with a disabled reference action`, async ({
    page,
  }) => {
    const animated = format === "gif";
    await page.setViewportSize({ width: animated ? 460 : 1280, height: 900 });
    const state = bootstrap();
    state.settings.theme = animated ? "dark" : "light";
    const pending = task("waiting");
    state.tasks = [pending];
    await fixture(page, { state, models: [model] });
    const preview = await readFile(
      new URL(
        `../contracts/images-api-preview.${animated ? "gif" : "png"}`,
        import.meta.url,
      ),
    );
    await page.route("http://asset.localhost/**", (route) =>
      route.fulfill({
        contentType: animated ? "image/gif" : "image/png",
        body: preview,
      }),
    );
    await page.goto("/#/images");
    const image: HistoryImage = {
      id: "api-media",
      task_id: pending.id,
      account_id: pending.account_id,
      requested_model: pending.requested_model,
      observed_model: null,
      created_at: "2026-11-16T03:00:00Z",
      mime: animated ? "image/gif" : "image/svg+xml",
      width: 16,
      height: 16,
      bytes: 467,
      preview_url: `http://asset.localhost/${animated ? "animated.gif" : "vector.png"}`,
    };
    state.tasks = [{ ...pending, state: "completed", image_ids: [image.id] }];
    state.image_history = [image];
    state.state_revision++;
    await pushState(page, state);
    const result = page.locator(".result-card");
    await expect(result.locator("img")).toHaveJSProperty("naturalWidth", 16);
    await expect(result.locator(".image-card-meta")).toContainText(
      format.toUpperCase(),
    );
    await expect(result).not.toContainText("SVG+XML");
    await expect(
      result.getByRole("button", { name: "作为参考", exact: true }),
    ).toBeDisabled();
    const copy = animated ? "复制首帧" : "复制图片";
    await result.getByRole("button", { name: copy, exact: true }).click();
    await result.getByRole("button", { name: "保存", exact: true }).click();
    expect(await calls(page, "copy_image")).toBe(1);
    expect(await calls(page, "save_image_as")).toBe(1);
    await result.locator(".image-preview-button").click();
    await expect(page.locator(".zoom-image")).toHaveJSProperty(
      "naturalWidth",
      16,
    );
    if (animated)
      await expect(
        page.getByText("动图预览经过缩小；另存保留原尺寸及完整动画。", {
          exact: true,
        }),
      ).toBeVisible();
    await page
      .getByRole("dialog")
      .screenshot({ path: `.cache/evidence/images-api-${format}-preview.png` });
    await page.keyboard.press("Escape");
    await page.getByRole("tab", { name: "本地历史" }).click();
    await expect(page.locator(".history-card")).toContainText(
      format.toUpperCase(),
    );
    await expect(
      page
        .locator(".history-card")
        .getByRole("button", { name: "作为参考", exact: true }),
    ).toBeDisabled();
    expect(await calls(page, "use_history_as_input")).toBe(0);
    expect(await calls(page, "create_image_task")).toBe(0);
  });
}
