import { beforeEach, afterEach, describe, it, expect, vi } from "vitest";
import { mount, flushPromises, type VueWrapper } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import UsagePage from "../../src/pages/UsagePage.vue";
import { useOrbitStore } from "../../src/stores/orbit";
import { bootstrap, orbitSelectStub } from "../fixtures";
import { usageSummary, usagePage } from "../usage-fixtures";
import { usageTokenRows, validUsageRange } from "../../src/shared/usage";
import { locale } from "../../src/shared/i18n";
let wrapper: VueWrapper | undefined;
beforeEach(() => {
  locale.value = "zh-CN";
  setActivePinia(createPinia());
  bridge.call
    .mockReset()
    .mockImplementation((command, query) =>
      command === "read_usage_summary"
        ? usageSummary(query)
        : command === "list_usage_records"
          ? usagePage(query)
          : [],
    );
  const state = bootstrap();
  state.connections[0]!.permission_state = "readonly";
  state.session.inference_credential_status = "permission_denied";
  useOrbitStore().acceptState(state);
});
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
});
function show() {
  const content = document.createElement("div");
  content.className = "main-shell";
  wrapper = mount(UsagePage, {
    attachTo: content,
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  return wrapper;
}
function watchRecordsScroll() {
  const scroll = vi.fn();
  const section = wrapper!.get(".usage-history").element;
  const content = section.closest<HTMLElement>(".main-shell")!;
  Object.defineProperty(content, "scrollTo", { value: scroll });
  vi.spyOn(content, "getBoundingClientRect").mockReturnValue({
    top: 50,
  } as DOMRect);
  vi.spyOn(section, "getBoundingClientRect").mockReturnValue({
    top: 900,
  } as DOMRect);
  content.scrollTop = 200;
  return scroll;
}
describe("platform usage", () => {
  it("keeps monthly spending separate from lifetime and reserved budget", async () => {
    const state = bootstrap("synthetic-account-a", 2);
    const account = state.session.account!;
    account.member = true;
    account.wallet = null;
    account.budget = {
      mode: "finite",
      period: "2026-12-01T00:00:00Z",
      limit: { status: "known", currency: "USD", amount: "100.00" },
      available: { status: "known", currency: "USD", amount: "5.00" },
      monthly_spent: "13.50",
    };
    useOrbitStore().acceptState(state);
    const page = show();
    await flushPromises();
    expect(page.get(".usage-budget").text()).toContain("13.5%");
    expect(page.get(".usage-budget").text()).toContain("USD 5");
    const legacy = bootstrap("synthetic-account-a", 3);
    legacy.session.account!.budget = { ...account.budget };
    delete legacy.session.account!.budget.monthly_spent;
    useOrbitStore().acceptState(legacy);
    await flushPromises();
    expect(page.find(".usage-meter").exists()).toBe(false);
  });

  it("reuses the current session's recent usage when returning to the page", async () => {
    show();
    await flushPromises();
    wrapper!.unmount();
    wrapper = undefined;
    show();
    await flushPromises();
    for (const name of ["read_usage_summary", "list_usage_records"])
      expect(
        bridge.call.mock.calls.filter(([command]) => command === name),
      ).toHaveLength(1);
  });
  it("joins a force refresh after leaving and returning while showing its previous snapshot immediately", async () => {
    show();
    await flushPromises();
    const previous = wrapper!
      .findAll(".usage-stat")[0]!
      .get("strong")
      .attributes("title");
    let complete!: (value: ReturnType<typeof usageSummary>) => void;
    bridge.call.mockImplementation((command, query) =>
      command === "read_usage_summary"
        ? new Promise((resolve) => {
            complete = resolve;
          })
        : command === "list_usage_records"
          ? usagePage(query)
          : [],
    );
    await wrapper!
      .findAll("button")
      .find((button) => button.text() === "刷新用量")!
      .trigger("click");
    await flushPromises();
    wrapper!.unmount();
    wrapper = undefined;
    show();
    expect(
      wrapper!.findAll(".usage-stat")[0]!.get("strong").attributes("title"),
    ).toBe(previous);
    await flushPromises();
    expect(
      bridge.call.mock.calls.filter(([name]) => name === "read_usage_summary"),
    ).toHaveLength(2);
    const updated = usageSummary();
    updated.summary.requests = 7_654_321;
    complete(updated);
    await flushPromises();
    expect(
      wrapper!.findAll(".usage-stat")[0]!.get("strong").attributes("title"),
    ).toBe("7,654,321");
  });
  it("restores applied dates, outcome and page, and explicitly refreshes that current cursor", async () => {
    show();
    await flushPromises();
    await wrapper!
      .findAll("button")
      .find((button) => button.text() === "近 7 天")!
      .trigger("click");
    await flushPromises();
    await wrapper!.get("#usage-outcome").setValue("succeeded");
    await flushPromises();
    watchRecordsScroll();
    await wrapper!.findAll(".usage-pagination button")[1]!.trigger("click");
    await flushPromises();
    const from = (wrapper!.get("#usage-from").element as HTMLInputElement)
      .value;
    const before = wrapper!.get(".usage-table tbody").text();
    wrapper!.unmount();
    wrapper = undefined;
    bridge.call.mockClear();
    show();
    await flushPromises();
    expect(
      (wrapper!.get("#usage-from").element as HTMLInputElement).value,
    ).toBe(from);
    expect(
      (wrapper!.get("#usage-outcome").element as HTMLSelectElement).value,
    ).toBe("succeeded");
    expect(wrapper!.get(".usage-table tbody").text()).toBe(before);
    expect(bridge.call).not.toHaveBeenCalled();
    await wrapper!
      .findAll("button")
      .find((button) => button.text() === "刷新用量")!
      .trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledWith(
      "list_usage_records",
      expect.objectContaining({
        cursor: "demo-next",
        outcome: "succeeded",
        date_from: from,
      }),
    );
    expect(
      bridge.call.mock.calls.filter(([name]) => name === "read_usage_summary"),
    ).toHaveLength(1);
  });
  it("retries a failed records refresh over a fresh snapshot using the current cursor", async () => {
    show();
    await flushPromises();
    watchRecordsScroll();
    await wrapper!.findAll(".usage-pagination button")[1]!.trigger("click");
    await flushPromises();
    const previous = wrapper!.get(".usage-table tbody").text();
    bridge.call.mockImplementation((command, query) =>
      command === "list_usage_records"
        ? Promise.reject(new Error("private record failure"))
        : command === "read_usage_summary"
          ? usageSummary(query)
          : [],
    );
    await wrapper!
      .findAll("button")
      .find((button) => button.text() === "刷新用量")!
      .trigger("click");
    await flushPromises();
    expect(wrapper!.get(".usage-table tbody").text()).toBe(previous);
    bridge.call
      .mockClear()
      .mockImplementation((command, query) =>
        command === "list_usage_records" ? usagePage(query) : [],
      );
    await wrapper!.get(".usage-history .usage-error button").trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledTimes(1);
    expect(bridge.call).toHaveBeenCalledWith(
      "list_usage_records",
      expect.objectContaining({ cursor: "demo-next" }),
    );
    expect(wrapper!.find(".usage-history .usage-error").exists()).toBe(false);
  });
  it("keeps large decimal amounts and different currencies separate", async () => {
    const data = usageSummary();
    data.summary.requests = 1000;
    data.summary.usage.tokens.total.value = 1_234_567;
    data.summary.charges = [
      {
        currency: "EUR",
        amount: "2.00000001",
        known_amount: "2.00000001",
        pending_count: 0,
      },
      {
        currency: "USD",
        amount: null,
        known_amount: "9007199254740993.12345678",
        pending_count: 1,
      },
    ];
    bridge.call.mockImplementation((command, query) =>
      command === "read_usage_summary"
        ? data
        : command === "list_usage_records"
          ? usagePage(query)
          : [],
    );
    show();
    await flushPromises();
    const cards = wrapper!.findAll(".usage-stat");
    expect(cards[0]!.get("strong").text()).toBe("1k");
    expect(cards[0]!.get("strong").attributes("title")).toBe("1,000");
    expect(cards[1]!.get("strong").text()).toBe("1.23M");
    const card = cards[2]!;
    expect(card.findAll("strong")).toHaveLength(2);
    expect(card.text()).toContain("EUR 2.00000001");
    expect(card.text()).toContain("USD 9,007,199,254,740,993.12345678");
  });

  it("shows the exact recorded microcharge instead of rounding it into a free call", async () => {
    const summary = usageSummary();
    summary.summary.charges = [
      { currency: "USD", amount: "0.00000001", pending_count: 0 },
      { currency: "EUR", amount: "-0.00000001", pending_count: 0 },
      { currency: "GBP", amount: null, pending_count: 0, unverified_count: 2 },
    ];
    const records = usagePage();
    records.data[0]!.charges = [
      { currency: "USD", amount: "0.00000001", pending_count: 0 },
    ];
    bridge.call.mockImplementation((command) =>
      command === "read_usage_summary"
        ? summary
        : command === "list_usage_records"
          ? records
          : [],
    );
    show();
    await flushPromises();
    expect(wrapper!.findAll(".usage-stat")[2]!.text()).toContain(
      "USD 0.00000001",
    );
    expect(wrapper!.findAll(".usage-stat")[2]!.text()).toContain(
      "EUR -0.00000001",
    );
    expect(wrapper!.findAll(".usage-stat")[2]!.text()).toContain("未知");
    expect(wrapper!.get("[data-financial-unverified]").text()).toContain(
      "2 笔历史调用的费用完整性未核实",
    );
    expect(wrapper!.get(".usage-charge").text()).toBe("USD 0.00000001");
  });

  it("lets read-only accounts query compact usage without inference access and keeps pending charges in records", async () => {
    useOrbitStore().activeConnection!.node_id = null;
    const data = usageSummary();
    data.summary.requests = 12_345;
    data.summary.usage.tokens.total = {
      value: 1_234_567_890,
      status: "partial",
    };
    bridge.call.mockImplementation((command, query) =>
      command === "read_usage_summary"
        ? data
        : command === "list_usage_records"
          ? usagePage(query)
          : [],
    );
    show();
    await flushPromises();
    const cards = wrapper!.findAll(".usage-stat");
    expect(cards).toHaveLength(3);
    expect(cards[0]!.get("strong").text()).toBe("12.35k");
    expect(cards[1]!.get("strong").text()).toBe("1.23B");
    expect(cards[1]!.get("strong").attributes("title")).toBe("1,234,567,890");
    expect(wrapper!.text()).toContain("当前账户 · 全部平台入口");
    expect(wrapper!.get(".usage-stat-grid").text()).not.toContain("费用待确认");
    expect(wrapper!.find(".usage-stat-grid p").exists()).toBe(false);
    expect(wrapper!.text()).not.toContain("部分已知");
    expect(wrapper!.get(".usage-trend .usage-segment").text()).toContain(
      "费用",
    );
    expect(wrapper!.get(".usage-trend .usage-segment").text()).not.toContain(
      "已确认消费",
    );
    expect(bridge.call).toHaveBeenCalledWith(
      "read_usage_summary",
      expect.objectContaining({
        connection_id: "connection-synthetic-account-a",
      }),
    );
    expect(wrapper!.findAll(".usage-table tbody tr").length).toBeGreaterThan(0);
    const table = wrapper!.get(".usage-table");
    expect(table.text()).toContain("USD 0.0182");
    expect(table.text()).toContain("费用待确认");
  });
  it("keeps valid records visible after a load failure and resets cursors when filtering", async () => {
    show();
    await flushPromises();
    await wrapper!.get("#usage-outcome").setValue("failed");
    await flushPromises();
    expect(bridge.call).toHaveBeenLastCalledWith(
      "list_usage_records",
      expect.objectContaining({ outcome: "failed" }),
    );
    const before = wrapper!.get(".usage-table tbody").text();
    bridge.call.mockRejectedValue(new Error("private native body"));
    const refresh = wrapper!
      .findAll("button")
      .find((b) => b.text() === "刷新用量")!;
    await refresh.trigger("click");
    await flushPromises();
    expect(wrapper!.get(".usage-table tbody").text()).toBe(before);
    expect(wrapper!.text()).toContain("加载未完成");
    expect(wrapper!.text()).not.toContain("private native body");
  });
  it("paginates only records, preserves content while loading and scrolls to their section after success", async () => {
    show();
    await flushPromises();
    const scroll = watchRecordsScroll();
    await wrapper!.get(".usage-table .icon-button").trigger("click");
    const statistics = wrapper!.get(".usage-stat-grid").text();
    const trend = wrapper!.get(".usage-trend").text();
    const firstPage = wrapper!.get(".usage-table tbody").text();
    let complete!: (value: ReturnType<typeof usagePage>) => void;
    bridge.call.mockClear().mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          complete = resolve;
        }),
    );
    const buttons = wrapper!.findAll(".usage-pagination button");
    await buttons[1]!.trigger("click");
    expect(bridge.call).toHaveBeenCalledTimes(1);
    expect(bridge.call).toHaveBeenCalledWith(
      "list_usage_records",
      expect.objectContaining({ cursor: "demo-next" }),
    );
    expect(wrapper!.get(".usage-history").attributes("aria-busy")).toBe("true");
    expect(wrapper!.get(".usage-stat-grid").attributes("aria-busy")).toBe(
      "false",
    );
    expect(wrapper!.get(".usage-trend").attributes("aria-busy")).toBe("false");
    expect(wrapper!.get(".usage-table tbody").text()).toBe(firstPage);
    expect(buttons[1]!.attributes("disabled")).toBeDefined();
    expect(scroll).not.toHaveBeenCalled();
    complete(usagePage({ cursor: "demo-next" }));
    await flushPromises();
    expect(wrapper!.get(".usage-table tbody").text()).not.toBe(firstPage);
    expect(wrapper!.find(".usage-detail-row").exists()).toBe(false);
    expect(scroll).toHaveBeenCalledExactlyOnceWith({
      top: 1034,
      behavior: "smooth",
    });
    await buttons[0]!.trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledTimes(2);
    expect(bridge.call).toHaveBeenLastCalledWith(
      "list_usage_records",
      expect.objectContaining({ cursor: "demo-prev" }),
    );
    expect(wrapper!.findAll(".usage-table tbody tr")).toHaveLength(8);
    expect(wrapper!.get(".usage-stat-grid").text()).toBe(statistics);
    expect(wrapper!.get(".usage-trend").text()).toBe(trend);
    expect(scroll).toHaveBeenCalledTimes(2);
  });
  it("keeps the current records and scroll position when pagination fails", async () => {
    show();
    await flushPromises();
    const scroll = watchRecordsScroll();
    const before = wrapper!.get(".usage-table tbody").html();
    bridge.call
      .mockClear()
      .mockRejectedValueOnce(new Error("private native body"));
    await wrapper!.findAll(".usage-pagination button")[1]!.trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledTimes(1);
    expect(wrapper!.get(".usage-table tbody").html()).toBe(before);
    expect(wrapper!.get(".usage-history").attributes("aria-busy")).toBe(
      "false",
    );
    expect(wrapper!.get(".usage-history .usage-error").text()).toContain(
      "加载未完成",
    );
    expect(scroll).not.toHaveBeenCalled();
  });
  it("does not scroll for a late pagination response after switching accounts", async () => {
    show();
    await flushPromises();
    const scroll = watchRecordsScroll();
    let complete!: (value: ReturnType<typeof usagePage>) => void;
    bridge.call.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          complete = resolve;
        }),
    );
    await wrapper!.findAll(".usage-pagination button")[1]!.trigger("click");
    useOrbitStore().acceptState(bootstrap("synthetic-account-b", 2));
    await flushPromises();
    const current = wrapper!.get(".usage-table tbody").html();
    complete(usagePage({ cursor: "demo-next" }));
    await flushPromises();
    expect(wrapper!.get(".usage-table tbody").html()).toBe(current);
    expect(scroll).not.toHaveBeenCalled();
  });
  it("discards late data from an account that has been switched away from", async () => {
    let done!: (value: ReturnType<typeof usageSummary>) => void;
    bridge.call.mockImplementation((command, query) =>
      command === "read_usage_summary"
        ? new Promise((resolve) => {
            done = resolve;
          })
        : command === "list_usage_records"
          ? usagePage(query)
          : [],
    );
    show();
    await flushPromises();
    const old = done;
    useOrbitStore().acceptState(bootstrap("synthetic-account-b", 2));
    const data = usageSummary();
    data.summary.requests = 987654321;
    old(data);
    await flushPromises();
    expect(wrapper!.text()).not.toContain("987,654,321");
    expect(wrapper!.findAll(".usage-stat")[0]!.text()).toContain("—");
  });
  it("validates calendar dates and the 90-day read boundary", () => {
    expect(validUsageRange("2026-02-30", "2026-03-01")).toBe(false);
    expect(validUsageRange("2026-01-01", "2026-04-01")).toBe(false);
    expect(validUsageRange("2026-01-01", "2026-03-31")).toBe(true);
  });
});

it("preserves legacy unspecified writes and shows separate TTL observations without adding their aggregate", () => {
  const metrics = usagePage().data[0]!.usage.tokens;
  const oldRows = usageTokenRows(metrics);
  expect(oldRows.find((row) => row.key === "cacheWrite")?.quantity).toEqual(
    metrics.cache_write,
  );
  expect(oldRows.some((row) => row.key === "cacheWrite30m")).toBe(false);
  const split = usageTokenRows({
    ...metrics,
    cache_write: { value: 7000, status: "known" },
    cache_write_30m: { value: 3000, status: "known" },
    cache_write_12h: { value: 4000, status: "known" },
  });
  expect(
    split.find((row) => row.key === "cacheWrite30m")?.quantity?.value,
  ).toBe(3000);
  expect(
    split.find((row) => row.key === "cacheWrite12h")?.quantity?.value,
  ).toBe(4000);
  expect(split.some((row) => row.key === "cacheWrite")).toBe(false);
  const missing = usageTokenRows({
    ...metrics,
    cache_write_30m: { value: null, status: "unknown" },
    cache_write_12h: { value: null, status: "unknown" },
  });
  expect(
    missing.find((row) => row.key === "cacheWrite30m")?.quantity?.value,
  ).toBeNull();
  expect(missing.some((row) => row.key === "cacheWrite")).toBe(true);
});

it("consumes the frozen package name in actual usage record details without exposing order or period ids", async () => {
  const page = usagePage();
  page.data[0]!.charges = [
    {
      currency: "USD",
      amount: "0.00000000",
      known_amount: "0.00000000",
      pending_count: 0,
    },
  ];
  page.data[0]!.package_consumption = {
    state: "settled",
    order_id: "never-render-original-order-id",
    name: "已购小额 Token 包",
    kind: "tokens",
    tokens: 512,
    amount: "0.00512000",
    currency: "USD",
    wallet_charge: "0.00000000",
    period_id: "never-render-original-period-id",
  };
  bridge.call.mockImplementation((command, query) =>
    command === "read_usage_summary"
      ? usageSummary(query)
      : command === "list_usage_records"
        ? page
        : [],
  );
  show();
  await flushPromises();
  await wrapper!.get(".usage-table .icon-button").trigger("click");
  expect(wrapper!.get(".usage-charge").text()).toBe("USD 0.00");
  expect(wrapper!.get(".usage-charge").findAll("span")).toHaveLength(1);
  const consumption = wrapper!.get("[data-package-consumption]");
  expect(consumption.get("[data-consumption-name]").text()).toContain(
    "已购小额 Token 包",
  );
  expect(consumption.text()).toContain("512 Token");
  expect(consumption.text()).not.toContain("never-render");
  expect(consumption.text()).not.toContain("原订单");
  expect(consumption.text()).not.toContain("钱包实扣");
  expect(consumption.find("a").exists()).toBe(false);
});
