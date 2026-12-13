import { expect, test } from "@playwright/test";
import { fixture } from "./native-fixture";

for (const reducedMotion of ["no-preference", "reduce"] as const) {
  test(`usage records loading respects ${reducedMotion} motion preference`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion });
    await fixture(page);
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
      const pending = new Promise<void>((resolve) => (finish = resolve));
      native.invoke = async (command, args) => {
        if (command === "list_usage_records") await pending;
        return invoke(command, args);
      };
      Object.assign(window, { __ORBIT_TEST_FINISH_USAGE_RECORDS__: finish });
    });
    await page.goto("/#/usage");
    const history = page.locator(".usage-history");
    const loading = history.locator(".usage-empty");
    const icon = loading.locator("svg");
    await expect(history).toHaveAttribute("aria-busy", "true");
    await expect(
      loading.getByRole("heading", { name: "正在读取" }),
    ).toBeVisible();
    const before = await icon.evaluate((element) => {
      const style = getComputedStyle(element);
      return { name: style.animationName, transform: style.transform };
    });
    if (reducedMotion === "no-preference") {
      expect(before.name).toBe("spin");
      await expect
        .poll(() =>
          icon.evaluate((element) => getComputedStyle(element).transform),
        )
        .not.toBe(before.transform);
    } else {
      expect(before.name).toBe("none");
      const after = await icon.evaluate(
        (element) =>
          new Promise<string>((resolve) => {
            requestAnimationFrame(() =>
              requestAnimationFrame(() =>
                resolve(getComputedStyle(element).transform),
              ),
            );
          }),
      );
      expect(after).toBe(before.transform);
      expect(
        await icon.evaluate((element) => element.getAnimations().length),
      ).toBe(0);
    }
    await expect(
      loading.getByRole("heading", { name: "正在读取" }),
    ).toBeVisible();
    await page.evaluate(() => {
      (
        window as unknown as { __ORBIT_TEST_FINISH_USAGE_RECORDS__: () => void }
      ).__ORBIT_TEST_FINISH_USAGE_RECORDS__();
    });
    await expect(history).toHaveAttribute("aria-busy", "false");
    await expect(history.locator("tbody tr")).toHaveCount(4);
    await expect(loading).toHaveCount(0);
  });
}
