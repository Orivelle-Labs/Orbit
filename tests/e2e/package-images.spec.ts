import { expect, test, type Page } from "@playwright/test";
import type { SessionPackageStatusView } from "../../src/shared/contracts";
import { bootstrap } from "../fixtures";
import { pricedImageModel } from "../image-pricing-fixtures";
import captured from "../contracts/package-status-v3.json" with { type: "json" };
import { calls, fixture, type FixtureControl } from "./native-fixture";

function state(status: string, fallback: boolean) {
  const value = bootstrap();
  const { remaining, reserved, ...fields } = structuredClone(
    captured.image_count_only.session_packages[0]!,
  );
  const row = {
    ...fields,
    state: status,
    payg_fallback: fallback,
    remaining_tokens: remaining.tokens,
    remaining_amount: null,
    reserved_tokens: reserved.tokens,
    reserved_amount: null,
  } as SessionPackageStatusView;
  value.connections[0]!.api_key_id = row.api_key_id;
  Object.assign(value.session.account!, {
    session_packages: [row],
    session_package_scope: "member:synthetic-account-a:image-bound-key",
    session_package_freshness: {
      captured_at: new Date().toISOString(),
      expires_at: new Date(Date.now() + 30_000).toISOString(),
      refresh_after_ms: 30_000,
    },
  });
  return value;
}

async function compose(page: Page) {
  await page.goto("/#/images");
  await page.locator("#image-model").click();
  await page.getByRole("option", { name: "priced-image", exact: true }).click();
  await page.locator("#image-prompt").fill("Controlled package stream");
  await page.getByRole("button", { name: "高级选项", exact: true }).click();
  await page.locator("#image-n").fill("4");
  await page.locator("#image-stream").check();
  await expect(
    page.getByRole("button", { name: "生成图片", exact: true }),
  ).toBeEnabled();
}

test("expired binding does not prevent the authoritative wallet continuation request", async ({
  page,
}) => {
  await fixture(page, {
    state: state("expired", true),
    models: [pricedImageModel()],
  });
  await compose(page);
  await page.getByRole("button", { name: "生成图片", exact: true }).click();
  await expect.poll(() => calls(page, "create_image_task")).toBe(1);
  const request = await page.evaluate(
    () =>
      (window as unknown as { __ORBIT_TEST__: FixtureControl }).__ORBIT_TEST__
        .lastRequests.create_image_task,
  );
  expect(request?.parameters).toMatchObject({ n: 4, stream: true });
  expect(request).not.toHaveProperty("funding");
  expect(request).not.toHaveProperty("payg_fallback");
  await expect(page.locator("[data-package-stream-support]")).toHaveCount(0);
});

test("active image package reaches the authority and preserves its explicit refusal without retry or parameter changes", async ({
  page,
}) => {
  await fixture(page, {
    state: state("active", false),
    models: [pricedImageModel()],
  });
  await compose(page);
  await page.evaluate(() => {
    const native = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke: (
          command: string,
          args?: Record<string, unknown>,
        ) => Promise<unknown>;
      };
      __ORBIT_TEST__: FixtureControl;
    };
    const invoke = native.__TAURI_INTERNALS__.invoke;
    native.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command !== "create_image_task") return invoke(command, args);
      const control = native.__ORBIT_TEST__;
      control.counts[command] = (control.counts[command] ?? 0) + 1;
      control.lastRequests[command] = structuredClone(
        (args?.request ?? {}) as Record<string, unknown>,
      );
      throw {
        code: "session_package_image_stream_identity_unavailable",
        message: "Controlled authority rejected missing final identities",
        retryable: false,
      };
    };
  });
  await page.getByRole("button", { name: "生成图片", exact: true }).click();
  await expect.poll(() => calls(page, "create_image_task")).toBe(1);
  await expect(page.locator("#image-stream")).toBeChecked();
  await expect(page.locator("#image-n")).toHaveValue("4");
  await expect(
    page.getByRole("button", { name: "生成图片", exact: true }),
  ).toBeEnabled();
  await expect(page.locator("[data-image-partial-results]")).toHaveCount(0);
  expect(await calls(page, "create_image_task")).toBe(1);
});
