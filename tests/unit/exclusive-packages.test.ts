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
import { useOrbitStore } from "../../src/stores/orbit";
import { bootstrap } from "../fixtures";
import SessionPackageStatus from "../../src/components/SessionPackageStatus.vue";
import UsagePackageConsumption from "../../src/components/UsagePackageConsumption.vue";
import { supportedSessionPackage } from "../../src/shared/session-packages";
import type { SessionPackageStatusView } from "../../src/shared/contracts";
import type { PackageConsumption } from "../../src/shared/usage";
import captured from "../contracts/package-status-v3.json";
import capturedWindows from "../contracts/exclusive-windows.json";
import capturedNames from "../contracts/package-consumption-names.json";
import { imageFailureMessage } from "../../src/shared/image-parameters";

function row(name: keyof typeof captured): SessionPackageStatusView {
  const { remaining, reserved, ...fields } = structuredClone(
    captured[name].session_packages[0]!,
  );
  return {
    ...fields,
    remaining_tokens: remaining.tokens,
    remaining_amount: null,
    reserved_tokens: reserved.tokens,
    reserved_amount: null,
  } as SessionPackageStatusView;
}
function snapshot(
  name: keyof typeof captured,
  revision = 1,
  value = row(name),
) {
  const result = bootstrap("exclusive-member", revision);
  result.session.account!.wallet = {
    amount: "0.00000000",
    currency: "USD",
    status: "known",
  };
  result.connections[0]!.api_key_id = value.api_key_id;
  Object.assign(result.session.account!, {
    session_packages: [value],
    session_package_scope: `member:exclusive-member:${name}`,
    session_package_freshness: {
      captured_at: new Date().toISOString(),
      expires_at: new Date(Date.now() + 30_000).toISOString(),
      refresh_after_ms: 30_000,
    },
  });
  return result;
}
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  vi.setSystemTime("2026-11-30T08:00:06Z");
  setActivePinia(createPinia());
  bridge.call.mockReset();
  bridge.call.mockImplementation(async (command) =>
    command === "list_models" ? [] : new Promise(() => {}),
  );
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

it.each([
  "awaiting_assignment",
  "active",
  "future_handover",
  "awaiting_acceptance",
  "expired",
] as const)(
  "renders authorized exclusive state %s with separate upstream/order facts",
  async (name) => {
    const store = useOrbitStore();
    store.acceptState(snapshot(name));
    await flushPromises();
    expect(store.sessionPackages[0]!.state).not.toBe("unknown");
    const view = mount(SessionPackageStatus);
    expect(view.find("[data-exclusive-upstream-usage]").exists()).toBe(true);
    expect(view.find("[data-exclusive-order-usage]").exists()).toBe(true);
    expect(view.get("[data-exclusive-order-usage]").text()).toContain(
      "0 Token",
    );
    expect(view.get("[data-package-fallback]").text()).toContain("不使用钱包");
    if (name === "active") {
      expect(view.get("[data-exclusive-upstream-usage]").text()).toContain(
        "35%",
      );
      expect(store.ready).toBe(true);
    }
    if (name === "awaiting_assignment")
      expect(view.text()).toContain("等待期间不占连续时长");
    if (name === "future_handover")
      expect(view.text()).toContain("已交付，待生效");
    if (name === "expired") expect(view.text()).toContain("授权期间历史快照");
    if (name !== "active" && name !== "expired")
      expect(view.get("[data-exclusive-upstream-usage]").text()).toContain(
        "暂无数据",
      );
    view.unmount();
  },
);
it("masks all exclusive upstream usage on expiry and rejects older order/assignment revisions", async () => {
  const store = useOrbitStore();
  const active = row("active");
  store.acceptState(snapshot("active", 1, active));
  await flushPromises();
  await vi.advanceTimersByTimeAsync(1000);
  const swapped = structuredClone(active);
  swapped.exclusive!.order_revision += 1;
  swapped.exclusive!.assignment_revision = 2;
  store.acceptState(snapshot("active", 2, swapped));
  await flushPromises();
  await vi.advanceTimersByTimeAsync(1000);
  store.acceptState(snapshot("active", 3, active));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(store.sessionPackages[0]!.exclusive).toBeNull();
  store.acceptState(snapshot("active", 4, swapped));
  await flushPromises();
  await vi.advanceTimersByTimeAsync(30_000);
  expect(store.sessionPackages[0]!.exclusive).toBeNull();
  expect(mount(SessionPackageStatus).text()).not.toContain("35%");
});
it("recognizes only the exact image-count budget basis and preserves the historical image contract", async () => {
  const current = row("image_count_only");
  expect(supportedSessionPackage(current)).toBe(true);
  const wrong = { ...current, budget_basis: null };
  expect(supportedSessionPackage(wrong)).toBe(false);
  const legacy = {
    ...current,
    contract: "session-packages-v2" as const,
    budget_basis: null,
  };
  expect(supportedSessionPackage(legacy)).toBe(true);
  const store = useOrbitStore();
  store.acceptState(snapshot("image_count_only"));
  await flushPromises();
  expect(store.ready).toBe(true);
  expect(
    mount(SessionPackageStatus).get("[data-package-budget-basis]").text(),
  ).toContain("不消耗 Key 或子账户金额预算");
});
it("keeps exclusive assignment and image-count budget facts distinct in actual usage components", () => {
  const common = {
    state: "settled",
    order_id: "order",
    tokens: 31,
    amount: "0.00000000",
    currency: "USD",
    wallet_charge: "0.00000000",
  };
  const exclusive = mount(UsagePackageConsumption, {
    props: {
      consumption: {
        ...common,
        kind: "exclusive_account",
        assignment_revision: 2,
      } as PackageConsumption,
    },
  });
  expect(exclusive.text()).toContain("配号修订 · 2");
  expect(exclusive.text()).toContain("31 Token");
  const images = mount(UsagePackageConsumption, {
    props: {
      consumption: {
        ...common,
        kind: "images",
        budget_basis: "image_count_only_v1",
      } as PackageConsumption,
    },
  });
  expect(images.get("[data-consumption-budget-basis]").text()).toContain(
    "不消耗",
  );
  expect(images.text()).not.toContain("调用计价值");
});
it("distinguishes explicit zero upstream usage from missing readings and incomplete order metering", async () => {
  const active = row("active");
  active.exclusive!.upstream_usage.windows[0]!.used_percent = 0;
  active.exclusive!.upstream_usage.updated_at = null;
  active.exclusive!.order_usage = {
    requests: 1,
    unknown_requests: 1,
    tokens: null,
    input_tokens: null,
    output_tokens: null,
  };
  const store = useOrbitStore();
  store.acceptState(snapshot("active", 1, active));
  await flushPromises();
  const view = mount(SessionPackageStatus);
  expect(view.get('[data-exclusive-window="primary_window"]').text()).toContain(
    "0%",
  );
  expect(view.get("[data-exclusive-upstream-usage]").text()).toContain(
    "读数更新 · 暂无数据",
  );
  expect(view.get("[data-exclusive-order-usage]").text()).toContain(
    "暂无数据 Token",
  );
  expect(view.get("[data-exclusive-order-usage]").text()).toContain(
    "1 次计量待确认",
  );
});
it("explains only known exclusive rejection codes without exposing server text", () => {
  expect(imageFailureMessage("exclusive_account_assignment_changed")).toContain(
    "不会自动换号",
  );
  expect(imageFailureMessage("exclusive_account_unavailable")).toContain(
    "不会切换共享账号或钱包",
  );
  expect(imageFailureMessage("exclusive_image_stream_unavailable")).toContain(
    "完整响应或单张流式",
  );
  expect(
    imageFailureMessage("exclusive_account_sensitive_evidence"),
  ).not.toContain("sensitive");
});

it("shows the frozen package name and a transparent legacy fallback without order ids or a repeated wallet charge", () => {
  const common: PackageConsumption = {
    ...capturedNames.named,
    state: "settled",
    order_id: "long-private-order-id",
    kind: "periodic_tokens",
    tokens: 512,
    amount: "0.00123456",
    currency: "CNY",
    wallet_charge: "0.00000000",
    period_id: "long-private-period-id",
    window: {
      id: "original-window",
      index: 2,
      starts_at: "2026-11-29T00:00:00Z",
      ends_at: "2026-11-29T01:00:00Z",
    },
  };
  const current = mount(UsagePackageConsumption, {
    props: { consumption: common },
  });
  expect(current.get("[data-consumption-name]").text()).toContain(
    capturedNames.named.name,
  );
  expect(current.get("[data-consumption-window]").text()).toContain("3");
  expect(current.text()).not.toContain("原订单");
  expect(current.text()).not.toContain("long-private");
  expect(current.text()).not.toContain("钱包实扣");
  expect(current.find("a").exists()).toBe(false);
  const old = mount(UsagePackageConsumption, {
    props: { consumption: { ...common, name: undefined } },
  });
  expect(old.get("[data-consumption-name]").text()).toContain("周期 Token 包");
  expect(old.get("[data-consumption-name]").text()).toContain("名称未记录");
  current.unmount();
  old.unmount();
});

it("renders all 42 main and feature-specific upstream windows without collapsing labels or treating missing readings as zero", async () => {
  const active = row("active");
  const windows = structuredClone(capturedWindows.upstream_usage.windows);
  active.exclusive!.upstream_usage.windows = windows;
  useOrbitStore().acceptState(snapshot("active", 1, active));
  await flushPromises();
  const view = mount(SessionPackageStatus);
  expect(view.findAll("[data-exclusive-window]")).toHaveLength(42);
  expect(
    view.get(`[data-exclusive-window="${windows[2]!.id}"]`).text(),
  ).toContain("0%");
  expect(
    view.get(`[data-exclusive-window="${windows[3]!.id}"]`).text(),
  ).toContain("暂无数据");
  expect(
    view.get(`[data-exclusive-window="${windows[41]!.id}"]`).text(),
  ).toContain("名称：模型窗口 20 · 功能：功能 20 · 次要窗口");
  expect(view.find("[data-exclusive-order-usage]").text()).toContain("0 Token");
  view.unmount();
});
