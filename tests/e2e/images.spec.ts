import { expect, test } from "@playwright/test";
import { bootstrap, task } from "../fixtures";
import { apiKeyPage } from "../api-key-fixtures";
import {
  calls,
  fixture,
  pushState,
  type FixtureControl,
} from "./native-fixture";

test("a past request failure is available on demand without taking over the workbench", async ({
  page,
}) => {
  const state = bootstrap();
  const failed = task("failed");
  failed.id = "33333333-3333-4333-8333-333333333333";
  failed.request_id = "past-failed-request";
  failed.charge_state = "unavailable";
  failed.error = {
    code: "image_api_pricing_unavailable",
    message: "",
    retryable: false,
  };
  state.tasks = [task("completed"), failed];
  await fixture(page, { state });
  await page.goto("/#/images");
  const result = page.locator(".image-result");
  const picker = page.locator("#image-task");
  await expect(picker).toHaveText("选择要查看的任务");
  await expect(result).toContainText("结果将在这里预览");
  await expect(result).not.toContainText("请求失败");
  await expect(page.locator(".generate-button")).toHaveText("生成图片");
  await picker.click();
  await page.getByRole("option", { name: /33333333.*请求失败/ }).click();
  await expect(result.locator(".error-text")).toContainText("价格尚未配置完整");
  await expect(result).toContainText(failed.request_id);

  const navigation = page.getByRole("navigation");
  const home = navigation.getByRole("link", { name: "首页", exact: true });
  await home.click();
  await navigation.getByRole("link", { name: "图片工作台" }).click();
  await expect(result).toContainText("结果将在这里预览");
  await expect(result).not.toContainText("请求失败");
  await home.click();
  await page.evaluate((id) => {
    (
      window as unknown as { __ORBIT_TEST__: FixtureControl }
    ).__ORBIT_TEST__.openImageTask(id);
  }, failed.id);
  await expect(result.locator(".task-header")).toContainText("请求失败");
  await page.getByRole("tab", { name: "本地历史" }).click();
  await page.getByRole("tab", { name: "创作", exact: true }).click();
  await expect(result).toContainText("结果将在这里预览");
  expect(await calls(page, "create_image_task")).toBe(0);
});

test("creation previews survive navigation but are empty in a new app session with the same saved history", async ({
  page,
  context,
}) => {
  const state = bootstrap();
  await fixture(page, { state });
  await context.route("http://asset.localhost/**", (route) =>
    route.fulfill({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#cab8a4"/></svg>',
    }),
  );
  await page.goto("/#/images");
  await page.locator("#image-model").click();
  await page
    .getByRole("option", { name: "synthetic-image", exact: true })
    .click();
  const advanced = page.getByRole("button", { name: "高级选项", exact: true });
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  await advanced.click();
  await expect(
    page.getByRole("switch", { name: "透明背景", exact: true }),
  ).not.toBeChecked();
  await advanced.click();
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("#image-parameters")).toHaveCount(0);
  await page.locator("#image-prompt").fill("Current session preview");
  await page.getByRole("button", { name: "生成图片", exact: true }).click();
  await expect(page.locator(".task-header")).toBeVisible();
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { __ORBIT_TEST__: FixtureControl }).__ORBIT_TEST__
          .lastRequests.create_image_task?.parameters,
    ),
  ).toEqual({ background: "opaque" });
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "首页", exact: true })
    .click();

  const completed = { ...task(), image_ids: ["session-image"] };
  state.tasks = [completed];
  state.image_history = [
    {
      id: "session-image",
      task_id: completed.id,
      account_id: completed.account_id,
      created_at: "2026-11-16T03:00:00Z",
      requested_model: completed.requested_model,
      observed_model: null,
      mime: "image/png",
      width: 16,
      height: 16,
      bytes: 100,
      preview_url: "http://asset.localhost/session-image",
    },
  ];
  state.state_revision = 10;
  await pushState(page, state);
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "图片工作台", exact: true })
    .click();
  await expect(page.locator(".result-card img")).toBeVisible();
  await page.getByRole("tab", { name: "本地历史" }).click();
  await expect(page.locator(".history-card")).toHaveCount(1);
  await page.getByRole("tab", { name: "创作", exact: true }).click();
  await expect(page.locator(".result-card img")).toBeVisible();
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "首页", exact: true })
    .click();
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "图片工作台", exact: true })
    .click();
  await expect(page.locator(".result-card img")).toBeVisible();
  state.state_revision++;
  await pushState(page, state);
  await expect(page.locator(".result-card img")).toBeVisible();
  expect(await calls(page, "create_image_task")).toBe(1);

  // A new webview receives the same persisted native payload after app restart.
  const reopened = await context.newPage();
  await fixture(reopened, { state });
  await reopened.goto("/#/images");
  await expect(reopened.locator(".task-header")).toHaveCount(0);
  await expect(reopened.locator(".result-card")).toHaveCount(0);
  await expect(reopened.locator(".image-result")).toContainText(
    "结果将在这里预览",
  );
  await reopened.getByRole("button", { name: "刷新数据", exact: true }).click();
  await expect(reopened.locator(".result-card")).toHaveCount(0);
  await reopened.getByRole("tab", { name: "本地历史" }).click();
  await expect(reopened.locator(".history-card img")).toBeVisible();
  expect(await calls(reopened, "create_image_task")).toBe(0);

  // Interrupted saves can also contain images that were written before shutdown.
  state.tasks = [
    { ...completed, state: "unconfirmed", local_save_available: true },
  ];
  const recovered = await context.newPage();
  await fixture(recovered, { state });
  await recovered.goto("/#/images");
  await expect(recovered.locator(".task-header")).toContainText("结果待确认");
  await expect(recovered.locator(".result-card")).toHaveCount(0);
  await recovered.getByRole("button", { name: "重试本地保存" }).click();
  await expect(recovered.locator(".result-card img")).toBeVisible();
  expect(await calls(recovered, "retry_local_save")).toBe(1);
  expect(await calls(recovered, "create_image_task")).toBe(0);
});

test("local references and history editing work before key selection and keep the draft until submission", async ({
  page,
}) => {
  const state = bootstrap();
  state.session.inference_credential_status = "unavailable";
  state.connections[0]!.credential_revision = null;
  const completed = { ...task(), image_ids: ["saved-image"] };
  state.tasks = [completed];
  state.image_history = [
    {
      id: "saved-image",
      task_id: completed.id,
      account_id: completed.account_id,
      created_at: "2026-11-17T03:00:00Z",
      requested_model: completed.requested_model,
      observed_model: null,
      mime: "image/png",
      width: 1536,
      height: 1024,
      bytes: 1992294,
      preview_url: null,
    },
  ];
  const keys = apiKeyPage();
  keys.selected = null;
  keys.selected_ready = false;
  await fixture(page, {
    state,
    apiKeys: keys,
    imageInputs: [
      {
        id: "reference",
        name: "reference.png",
        mime: "image/png",
        width: 16,
        height: 16,
        bytes: 100,
        preview_url: null,
      },
    ],
  });
  await page.goto("/#/images");
  await page.locator("#image-model").click();
  await page
    .getByRole("option", { name: "synthetic-image", exact: true })
    .click();
  await page
    .locator("#image-prompt")
    .fill("Draft prepared before choosing a key");
  await expect(page.locator("#image-submit-reason")).toContainText(
    "请先选择有效的 API Key",
  );
  await expect(
    page.getByRole("button", { name: "添加参考图", exact: true }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "添加参考图", exact: true }).click();
  await expect(page.locator(".input-images")).toContainText("reference.png");
  await page.getByRole("tab", { name: "本地历史" }).click();
  await page
    .locator(".history-card")
    .getByRole("button", { name: "作为参考", exact: true })
    .click();
  await expect(page.locator(".input-images")).toContainText("saved-image.png");
  await expect(
    page.getByRole("button", { name: "编辑图片", exact: true }),
  ).toBeDisabled();
  expect(await calls(page, "create_image_task")).toBe(0);
  await page
    .getByRole("button", { name: "编辑图片", exact: true })
    .scrollIntoViewIfNeeded();
  await expect(page.locator("#image-submit-reason")).toBeInViewport();
  await page
    .locator("#image-submit-reason")
    .getByRole("link", { name: "选择 API Key" })
    .click();
  await page.getByRole("button", { name: "切换密钥", exact: true }).click();
  await page.getByRole("radio").first().check();
  await page.getByRole("button", { name: "使用此密钥", exact: true }).click();
  await page
    .getByRole("navigation")
    .getByRole("link", { name: "图片工作台", exact: true })
    .click();
  await expect(page.locator("#image-prompt")).toHaveValue(
    "Draft prepared before choosing a key",
  );
  await expect(page.locator(".input-images")).toContainText("saved-image.png");
  await expect(
    page.getByRole("button", { name: "编辑图片", exact: true }),
  ).toBeEnabled();
  expect(await calls(page, "refresh_image_inputs")).toBe(1);
  await page.getByRole("button", { name: "编辑图片", exact: true }).click();
  expect(await calls(page, "create_image_task")).toBe(1);
});

test("tray navigation selects a recovered task by ID, keeps both failures accessible and saves locally", async ({
  page,
}) => {
  const state = bootstrap();
  const newest = task("save_failed");
  newest.id = "11111111-1111-4111-8111-111111111111";
  const older = task("unconfirmed");
  older.id = "22222222-2222-4222-8222-222222222222";
  older.result_state = "confirmed";
  older.outcome = "succeeded";
  older.charge_state = "charged";
  older.local_save_available = true;
  older.image_ids = ["staged-result"];
  state.tasks = [newest, older];
  await fixture(page, { state });
  await page.goto("/#/images");
  await expect(page.locator("#image-task")).toContainText("11111111");
  await page.getByRole("tab", { name: "本地历史" }).click();
  await page.evaluate((id) => {
    (
      window as unknown as { __ORBIT_TEST__: FixtureControl }
    ).__ORBIT_TEST__.openImageTask(id);
  }, older.id);
  await expect(page.locator("#image-task")).toContainText("22222222");
  await expect(page.locator(".image-task-status")).toContainText("0/1");
  await expect(page.locator(".image-task-status")).toContainText(
    "平台结果 · 成功",
  );
  await expect(page.locator(".image-task-status")).toContainText(
    "费用状态 · 已结算",
  );
  await page.getByRole("button", { name: "重试本地保存" }).click();
  await expect(page.locator(".image-task-status")).toContainText("1/1");
  await page.locator("#image-task").click();
  await page.getByRole("option", { name: /11111111/ }).click();
  await expect(page.locator(".task-header")).toContainText("本地保存失败");
  expect(await calls(page, "retry_local_save")).toBe(1);
  expect(await calls(page, "create_image_task")).toBe(0);
});
