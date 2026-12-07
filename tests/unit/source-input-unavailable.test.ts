import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises, mount } from "@vue/test-utils";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { bootstrap } from "../fixtures";
import { useOrbitStore } from "../../src/stores/orbit";
import SessionPackageStatus from "../../src/components/SessionPackageStatus.vue";
import { supportedSessionPackage } from "../../src/shared/session-packages";
import type { SessionPackageStatusView } from "../../src/shared/contracts";
import mapped from "../contracts/source-input-unavailable-mapped.json";

// These native DTOs were produced by the real Rust mapper from captured Panel
// keyProjection rows. No hand-written TS mapper substitutes for that boundary.
const cases = mapped as unknown as Record<string, SessionPackageStatusView>;

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["Date", "setTimeout", "clearTimeout", "performance"],
  });
  vi.setSystemTime("2026-12-02T10:00:00Z");
  setActivePinia(createPinia());
  bridge.call.mockReset();
  bridge.call.mockImplementation(() => new Promise(() => {}));
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

function snapshot(
  row: SessionPackageStatusView,
  revision = 1,
  budget = 30_000,
) {
  const value = bootstrap("source-compatibility-account", revision);
  value.connections[0]!.api_key_id = row.api_key_id;
  Object.assign(value.session.account!, {
    wallet: { amount: "0.00000000", currency: "USD", status: "known" },
    session_packages: [structuredClone(row)],
    session_package_scope: "member:source-compatibility",
    session_package_freshness: {
      captured_at: new Date().toISOString(),
      refresh_after_ms: budget,
      expires_at: new Date(Date.now() + budget).toISOString(),
    },
  });
  return value;
}

it.each(Object.keys(cases))(
  "preserves the real Panel/Rust unavailable reason and paid quota in the existing %s card",
  async (name) => {
    const row = cases[name]!;
    expect(supportedSessionPackage(row)).toBe(true);
    const store = useOrbitStore();
    store.acceptState(snapshot(row));
    await flushPromises();
    expect(store.sessionPackages[0]!.state).toBe("unavailable");
    expect(store.sessionPackages[0]!.reason).toBe("source_input_incompatible");
    expect(store.sessionPackages[0]!.remaining_tokens).toEqual(
      row.remaining_tokens,
    );
    expect(store.sessionPackages[0]!.period).toEqual(row.period);
    expect(store.sessionPackages[0]!.window).toEqual(row.window);
    const card = mount(SessionPackageStatus);
    expect(
      card.get('[data-package-reason="source_input_incompatible"]').text(),
    ).toBe(row.next_step);
    expect(card.text()).toContain("套餐授权不可用");
    expect(card.text()).not.toContain("使用当前套餐");
    expect(row.retry_at).toBeNull();
    if (row.kind === "periodic_tokens") {
      const reset = card.get("[data-package-recovery]").text();
      expect(reset).toContain("短窗重置");
      expect(reset).not.toContain("下次恢复");
      expect(reset).toContain("2026");
      expect(card.text()).toContain("短窗重置不会恢复当前执行路径。");
      expect(card.get("[data-package-window]").text()).toContain("250,000");
      expect(store.sessionPackages[0]!.window!.next_recovery_at).toBe(
        row.window!.next_recovery_at,
      );
    } else {
      expect(card.text()).toContain("无自动恢复");
    }
    expect(store.account!.wallet!.amount).toBe("0.00000000");
    expect(store.ready).toBe(true);
    card.unmount();
  },
);

it("masks unavailable explanations and real quotas on stale cache and never promotes an unknown contract", async () => {
  const store = useOrbitStore();
  store.acceptState(snapshot(cases.periodic_tokens!, 1, 1000));
  const card = mount(SessionPackageStatus);
  expect(card.text()).toContain("冻结来源与输入规格");
  await vi.advanceTimersByTimeAsync(1000);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(store.sessionPackages[0]!.next_step).toBeNull();
  expect(store.sessionPackages[0]!.period).toBeNull();
  expect(card.text()).not.toContain("冻结来源与输入规格");
  const future = structuredClone(cases.postpaid_tokens!);
  future.contract = "future-status-v9" as never;
  expect(supportedSessionPackage(future)).toBe(false);
  store.acceptState(snapshot(future, 2));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(card.find("[data-package-reason]").exists()).toBe(false);
  card.unmount();
});

it("continues to label a compatible exhausted short window by its actual recovery time", () => {
  const row = structuredClone(cases.periodic_tokens!);
  row.state = "window_exhausted";
  row.reason = "window_exhausted";
  row.next_step = "当前短窗已用尽，请等待下次恢复。";
  row.retry_at = row.window!.next_recovery_at;
  useOrbitStore().acceptState(snapshot(row));
  const card = mount(SessionPackageStatus);
  expect(card.get("[data-package-recovery]").text()).toContain("下次恢复");
  expect(card.text()).not.toContain("短窗重置不会恢复当前执行路径。");
  card.unmount();
});
