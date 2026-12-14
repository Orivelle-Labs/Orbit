import { beforeEach, afterEach, describe, it, expect, vi } from "vitest";
import { mount, flushPromises, type VueWrapper } from "@vue/test-utils";
import type { BootstrapView } from "../../src/shared/contracts";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
  state: undefined as undefined | ((state: BootstrapView) => void),
  opened: undefined as undefined | (() => void),
  hidden: undefined as undefined | (() => void),
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  call: bridge.call,
  nativeAvailable: bridge.nativeAvailable,
  subscribeState: async (callback: (state: BootstrapView) => void) => {
    bridge.state = callback;
    return () => {};
  },
  subscribeMenubarOpened: async (callback: () => void) => {
    bridge.opened = callback;
    return () => {};
  },
  subscribeMenubarHidden: async (callback: () => void) => {
    bridge.hidden = callback;
    return () => {};
  },
  subscribeMenubarLayout: async () => () => {},
}));
import MenubarApp from "../../src/MenubarApp.vue";
import { bootstrap, task } from "../fixtures";
import { usageSummary } from "../usage-fixtures";
import { locale } from "../../src/shared/i18n";

let wrapper: VueWrapper | undefined;
let current: BootstrapView;
let osDark: boolean;
const mediaListeners = new Set<(event: { matches: boolean }) => void>();
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
  vi.setSystemTime(new Date("2026-11-14T06:32:00Z"));
  osDark = false;
  mediaListeners.clear();
  vi.stubGlobal("matchMedia", () => ({
    matches: osDark,
    addEventListener: (_: string, fn: (event: { matches: boolean }) => void) =>
      mediaListeners.add(fn),
    removeEventListener: (
      _: string,
      fn: (event: { matches: boolean }) => void,
    ) => mediaListeners.delete(fn),
  }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  locale.value = "zh-CN";
  current = bootstrap();
  bridge.call.mockReset().mockImplementation(async (command, request) => {
    if (command === "bootstrap" || command === "refresh_account")
      return structuredClone(current);
    if (command === "read_usage_summary") return usageSummary(request);
    if (command === "menubar_control") {
      if (request.action === "ready") bridge.opened?.();
      return null;
    }
    throw new Error("Panel requested an unexpected service");
  });
});
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
  document.documentElement.classList.remove("dark");
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
async function show() {
  wrapper = mount(MenubarApp);
  await flushPromises();
  return wrapper;
}
function push(state: BootstrapView) {
  current = state;
  bridge.state?.(structuredClone(state));
}

describe("macOS menu bar panel", () => {
  it("does not present queued work as already submitted", async () => {
    current.tasks = [task("queued")];
    await show();
    expect(wrapper!.get(".mb-stages").text()).toContain("提交中");
    expect(wrapper!.get(".mb-stages").text()).not.toContain("已提交");
    const waiting = structuredClone(current);
    waiting.state_revision++;
    waiting.tasks[0]!.state = "waiting";
    push(waiting);
    await flushPromises();
    expect(wrapper!.get(".mb-stages").text()).toContain("已提交");
  });
  it("keeps currencies and pending money separate and does not start model or updater work", async () => {
    const data = usageSummary();
    data.summary.charges = [
      {
        currency: "USD",
        amount: null,
        known_amount: "9007199254740993.12345678",
        pending_count: 1,
      },
      { currency: "EUR", amount: "2.00", pending_count: 0 },
    ];
    bridge.call.mockImplementation(async (command, request) => {
      if (command === "bootstrap" || command === "refresh_account")
        return current;
      if (command === "read_usage_summary") return data;
      if (command === "menubar_control" && request.action === "ready")
        bridge.opened?.();
      return null;
    });
    await show();
    expect(wrapper!.get(".mb-spend").text()).toContain(
      "USD9,007,199,254,740,993.1235",
    );
    expect(wrapper!.get(".mb-spend").text()).toContain("EUR2.0000");
    expect(wrapper!.text()).toContain("笔调用等待完整费用记录");
    expect(
      bridge.call.mock.calls.some(([command]) =>
        ["list_models", "check_update", "probe_nodes"].includes(command),
      ),
    ).toBe(false);
  });

  it("rounds recorded microcharges to four decimals and preserves unknown costs", async () => {
    const data = usageSummary();
    data.summary.charges = [
      { currency: "USD", amount: "0.00000001", pending_count: 0 },
      { currency: "EUR", amount: "-0.00000001", pending_count: 0 },
      { currency: "GBP", amount: null, pending_count: 0, unverified_count: 2 },
    ];
    bridge.call.mockImplementation(async (command, request) => {
      if (command === "bootstrap" || command === "refresh_account")
        return current;
      if (command === "read_usage_summary") return data;
      if (command === "menubar_control" && request.action === "ready")
        bridge.opened?.();
      return null;
    });
    await show();
    const amounts = wrapper!.findAll(".mb-spend-money");
    expect(amounts[0]!.get("strong").text()).toBe("0.0000");
    expect(amounts[0]!.get(".mb-currency").text()).toBe("USD");
    expect(amounts[1]!.get("strong").text()).toBe("-0.0000");
    expect(amounts[1]!.get(".mb-currency").text()).toBe("EUR");
    expect(amounts[2]!.get("strong").text()).toBe("未知");
    expect(wrapper!.get("[data-financial-unverified]").text()).toContain(
      "2 笔历史调用的费用完整性未核实",
    );
  });

  it("discards late usage and task data from the previous account", async () => {
    let resolveOld!: (value: ReturnType<typeof usageSummary>) => void;
    current.tasks = [task("waiting")];
    bridge.call.mockImplementation(async (command, request) => {
      if (command === "bootstrap" || command === "refresh_account")
        return structuredClone(current);
      if (command === "menubar_control") {
        if (request.action === "ready") bridge.opened?.();
        return null;
      }
      if (command === "read_usage_summary")
        return request.connection_id.endsWith("account-a")
          ? new Promise((resolve) => {
              resolveOld = resolve;
            })
          : usageSummary(request);
      return null;
    });
    await show();
    push(bootstrap("synthetic-account-b", 10));
    await flushPromises();
    const old = usageSummary();
    old.summary.charges = [
      { currency: "USD", amount: "987654321.00", pending_count: 0 },
    ];
    resolveOld(old);
    await flushPromises();
    expect(wrapper!.text()).not.toContain("987,654,321");
    expect(wrapper!.text()).not.toContain("正在生成图片");
    expect(wrapper!.text()).toContain("synthetic-account-b");
  });

  it("stops hidden polling and exposes only typed navigation actions", async () => {
    await show();
    const before = bridge.call.mock.calls.filter(
      ([command]) => command === "read_usage_summary",
    ).length;
    bridge.hidden?.();
    await vi.advanceTimersByTimeAsync(120000);
    expect(
      bridge.call.mock.calls.filter(
        ([command]) => command === "read_usage_summary",
      ),
    ).toHaveLength(before);
    await wrapper!.get(".mb-open").trigger("click");
    expect(bridge.call).toHaveBeenCalledWith("menubar_control", {
      action: "open",
      destination: "home",
    });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(bridge.call).toHaveBeenCalledWith("menubar_control", {
      action: "hide",
    });
  });
});

it("includes partial deliveries and opens the exact task from the tray", async () => {
  const partial = task("partially_completed");
  Object.assign(partial, {
    id: "37553f74-7344-4dad-b454-183189fb46a0",
    parameters: { n: 2 },
    image_ids: ["one"],
    result_state: "confirmed",
    outcome: "succeeded",
    charge_state: "charged",
  });
  current.tasks = [task(), partial];
  current.image_history = [
    {
      id: "one",
      task_id: partial.id,
      account_id: partial.account_id,
      created_at: new Date().toISOString(),
      requested_model: partial.requested_model,
      observed_model: null,
      mime: "image/png",
      width: 16,
      height: 16,
      bytes: 10,
      preview_url: null,
    },
  ];
  await show();
  const row = wrapper!.get(".mb-task-row");
  expect(row.text()).toContain("已保存成品 1/2");
  expect(row.text()).toContain("平台结果 成功");
  expect(row.text()).toContain("费用状态 已结算");
  await row.trigger("click");
  expect(bridge.call).toHaveBeenCalledWith("menubar_control", {
    action: "open_image_task",
    task_id: partial.id,
  });
});

it("prioritizes a retryable local save over a different failure and preserves separate charge and result states", async () => {
  const retry = task("save_failed");
  Object.assign(retry, {
    id: "266c9b18-9a9f-4726-b677-1af18dcf0b80",
    image_ids: ["staged-only"],
    result_state: "confirmed",
    outcome: "succeeded",
    charge_state: "reconciliation_pending",
  });
  current.tasks = [task("failed"), retry];
  await show();
  const row = wrapper!.get(".mb-task-row");
  expect(row.text()).toContain("本地保存失败");
  expect(row.text()).toContain("已保存成品 0/1");
  expect(row.text()).toContain("平台结果 成功");
  expect(row.text()).toContain("费用状态 待核账");
  await row.trigger("click");
  expect(bridge.call).toHaveBeenCalledWith("menubar_control", {
    action: "open_image_task",
    task_id: retry.id,
  });
});
