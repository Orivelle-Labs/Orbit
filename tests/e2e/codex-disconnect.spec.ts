import { expect, test } from "@playwright/test";
import { bootstrap } from "../fixtures";
import { calls, fixture } from "./native-fixture";

test.use({
  userAgent:
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
});

test("Codex disconnect remains single-flight when native state precedes acknowledgement and refresh fails", async ({
  page,
}, info) => {
  const state = bootstrap();
  state.settings.check_updates_on_start = false;
  state.switch_snapshots = [
    {
      id: "codex-disconnect-source",
      client: "codex",
      account_id: state.session.account!.id,
      account_label: state.session.account!.label,
      panel_origin: state.session.panel_origin!,
      installation_id: "synthetic-installation",
      created_at: "2026-12-14T00:00:00Z",
      expires_at: "2099-01-01T00:00:00Z",
      file_count: 2,
      state: "available",
    },
  ];
  await fixture(page, { state });
  await page.goto("/#/access");
  const client = page.locator("#client-codex");
  await expect(
    client.getByRole("button", { name: "取消接入", exact: true }),
  ).toBeEnabled();
  await page.evaluate(() => {
    const target = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke: (
          command: string,
          args?: Record<string, unknown>,
        ) => Promise<unknown>;
      };
      __ORBIT_DISCONNECT__: {
        preview: () => void;
        confirm: () => void;
        refresh: () => void;
        refreshWaiting: boolean;
        errors: string[];
      };
    };
    const invoke = target.__TAURI_INTERNALS__.invoke.bind(
      target.__TAURI_INTERNALS__,
    );
    let preview!: () => void;
    let confirm!: () => void;
    let refresh!: () => void;
    const previewGate = new Promise<void>((resolve) => {
      preview = resolve;
    });
    const confirmGate = new Promise<void>((resolve) => {
      confirm = resolve;
    });
    const refreshGate = new Promise<void>((resolve) => {
      refresh = resolve;
    });
    let restored = false;
    let acknowledged = false;
    target.__ORBIT_DISCONNECT__ = {
      preview,
      confirm() {
        acknowledged = true;
        confirm();
      },
      refresh,
      refreshWaiting: false,
      errors: [],
    };
    new MutationObserver(() => {
      for (const element of document.querySelectorAll(
        '[role="alert"], .toast-error',
      )) {
        if (element.getClientRects().length && element.textContent?.trim())
          target.__ORBIT_DISCONNECT__.errors.push(element.textContent.trim());
      }
    }).observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
    });
    target.__TAURI_INTERNALS__.invoke = async (command, args) => {
      const result = await invoke(command, args);
      if (command === "preview_restore") await previewGate;
      if (command === "restore_client_config") {
        // The fixture emits the consumed-source state before returning here.
        restored = true;
        await confirmGate;
      }
      if (command === "bootstrap" && restored && acknowledged) {
        target.__ORBIT_DISCONNECT__.refreshWaiting = true;
        await refreshGate;
        throw {
          code: "state_unavailable",
          message: "PRIVATE_SYNTHETIC_REFRESH_DETAIL",
        };
      }
      return result;
    };
  });
  const release = async (phase: "preview" | "confirm" | "refresh") =>
    page.evaluate((name) => {
      const target = window as unknown as {
        __ORBIT_DISCONNECT__: Record<string, () => void>;
      };
      target.__ORBIT_DISCONNECT__[name]!();
    }, phase);

  await client.getByRole("button", { name: "取消接入", exact: true }).click();
  const pending = client.getByRole("button", {
    name: "正在核对原配置…",
    exact: true,
  });
  await expect(pending).toBeDisabled();
  await expect(pending).toHaveAttribute("aria-busy", "true");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await release("preview");
  const dialog = page.getByRole("dialog", {
    name: "确认取消接入",
    exact: true,
  });
  const confirm = dialog.getByRole("button", {
    name: "确认取消接入",
    exact: true,
  });
  await confirm.click();
  await expect(dialog.getByRole("status")).toHaveText("正在取消接入，请稍候…");
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  await expect(confirm).toBeDisabled();
  await expect(
    dialog.getByRole("button", { name: "关闭", exact: true }),
  ).toBeDisabled();
  await confirm.dispatchEvent("click");
  expect(await calls(page, "restore_client_config")).toBe(1);
  await page.screenshot({
    path: info.outputPath("disconnect-pending.png"),
    fullPage: true,
  });

  await release("confirm");
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByText("已取消接入，请重启应用。", { exact: true }),
  ).toBeVisible();
  await expect(
    client.getByRole("button", { name: "接入 Orbit", exact: true }),
  ).toBeDisabled();
  await release("refresh");
  await expect(
    client.getByRole("button", { name: "接入 Orbit", exact: true }),
  ).toBeEnabled();
  expect(await calls(page, "restore_client_config")).toBe(1);
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { __ORBIT_DISCONNECT__: { errors: string[] } })
          .__ORBIT_DISCONNECT__.errors,
    ),
  ).toEqual([]);
  await page.screenshot({
    path: info.outputPath("disconnect-complete.png"),
    fullPage: true,
  });
});
