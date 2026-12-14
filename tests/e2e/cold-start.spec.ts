import { expect, test } from "@playwright/test";
import { bootstrap } from "../fixtures";
import { calls, fixture } from "./native-fixture";

test("an early account connection waits for startup and can be cancelled before authorization", async ({
  page,
}) => {
  const state = bootstrap();
  state.session.status = "logged_out";
  state.session.account = null;
  state.session.inference_credential_status = "unavailable";
  state.connections = [];
  state.active_connection_id = null;
  state.in_app_updates = false;
  await fixture(page, { state });
  await page.addInitScript(() => {
    const native = (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke: (
            command: string,
            args?: Record<string, unknown>,
          ) => Promise<unknown>;
        };
      }
    ).__TAURI_INTERNALS__;
    const invoke = native.invoke;
    let finish!: () => void;
    const ready = new Promise<void>((resolve) => (finish = resolve));
    native.invoke = async (command, args) => {
      if (command === "bootstrap") await ready;
      return invoke(command, args);
    };
    Object.assign(window, { __ORBIT_TEST_FINISH_STARTUP__: finish });
  });
  await page.goto("/");
  const account = page.locator(".account-strip");
  await expect(account).toHaveAttribute("aria-busy", "true");
  await expect(account.locator(".account-placeholder")).toHaveCount(2);
  await expect(account.getByRole("heading")).toHaveCount(0);
  await page
    .getByRole("button", { name: "连接账户", exact: true })
    .last()
    .click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "继续", exact: true }).click();
  expect(await calls(page, "start_login")).toBe(0);
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await page.evaluate(() => {
    (
      window as unknown as { __ORBIT_TEST_FINISH_STARTUP__: () => void }
    ).__ORBIT_TEST_FINISH_STARTUP__();
  });
  await expect.poll(() => calls(page, "bootstrap")).toBe(1);
  await expect(account).toHaveAttribute("aria-busy", "false");
  await expect(account.locator(".account-placeholder")).toHaveCount(0);
  await expect(dialog).toHaveCount(0);
  expect(await calls(page, "start_login")).toBe(0);
  await page
    .getByRole("button", { name: "连接账户", exact: true })
    .last()
    .click();
  await dialog.getByRole("button", { name: "继续", exact: true }).click();
  await expect.poll(() => calls(page, "start_login")).toBe(1);
});
