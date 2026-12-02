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
import UsagePackageConsumption from "../../src/components/UsagePackageConsumption.vue";
import { supportedSessionPackage } from "../../src/shared/session-packages";
import type { SessionPackageStatusView } from "../../src/shared/contracts";
import type { PackageConsumption } from "../../src/shared/usage";
import fixture from "../contracts/session-packages-postpaid-v1.json";

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["Date", "setTimeout", "clearTimeout", "performance"],
  });
  setActivePinia(createPinia());
  bridge.call.mockImplementation(() => new Promise(() => {}));
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

function status(kind: keyof typeof fixture.statuses): SessionPackageStatusView {
  const raw = structuredClone(fixture.statuses[kind]);
  const money = (amount: string | null) =>
    amount === null
      ? null
      : { amount, currency: raw.currency, status: "known" };
  return {
    ...raw,
    remaining_tokens: raw.remaining.tokens,
    remaining_amount: money(raw.remaining.amount),
    reserved_tokens: raw.reserved.tokens,
    reserved_amount: money(raw.reserved.amount),
    available_concurrency: raw.remaining.concurrency,
    remaining_rpm: raw.remaining.rpm,
    reserved_generations: raw.reserved.generations,
  } as unknown as SessionPackageStatusView;
}
function snapshot(row: SessionPackageStatusView) {
  const state = bootstrap();
  state.connections[0]!.api_key_id = row.api_key_id;
  Object.assign(state.session.account!, {
    wallet: { amount: "0.00000000", currency: "CNY", status: "known" },
    session_packages: [row],
    session_package_scope: "member:postpaid",
    session_package_freshness: {
      captured_at: new Date().toISOString(),
      refresh_after_ms: 30000,
      expires_at: new Date(Date.now() + 30000).toISOString(),
    },
  });
  return state;
}
function consumption(
  name: keyof typeof fixture.consumptions,
): PackageConsumption {
  return structuredClone(fixture.consumptions[name]) as PackageConsumption;
}

function renewalSnapshot(index: number, revision: number) {
  const row = status("periodic_tokens");
  const order = `postpaid-period-${index}`;
  const starts = new Date(Date.UTC(2026, 11, 1, index)).toISOString();
  const ends = new Date(Date.UTC(2026, 11, 1, index + 1)).toISOString();
  Object.assign(row, {
    order_id: order,
    starts_at: starts,
    ends_at: ends,
    remaining_tokens: row.period!.limit,
    reserved_tokens: 0,
    reserved_generations: 0,
  });
  Object.assign(row.period!, {
    id: order,
    index,
    starts_at: starts,
    ends_at: ends,
    consumed: 0,
    reserved: 0,
    remaining: row.period!.limit,
  });
  Object.assign(row.window!, {
    id: `postpaid-window-${index}`,
    index: 0,
    starts_at: starts,
    ends_at: ends,
    consumed: 0,
    reserved: 0,
    remaining: row.window!.limit,
    next_recovery_at: null,
  });
  row.chain = { id: "postpaid-chain", current_order_id: order, pending: [] };
  const value = snapshot(row);
  value.state_revision = revision;
  return value;
}

it("advances a postpaid periodic renewal without rebinding and still rejects a replayed older period", async () => {
  vi.setSystemTime(new Date("2026-12-01T00:59:59Z"));
  const store = useOrbitStore();
  store.acceptState(renewalSnapshot(0, 1));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  const binding = store.sessionPackages[0]!.binding_revision;
  await vi.advanceTimersByTimeAsync(1001);
  store.acceptState(renewalSnapshot(1, 2));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  expect(store.sessionPackages[0]!.order_id).toBe("postpaid-period-1");
  expect(store.sessionPackages[0]!.binding_revision).toBe(binding);
  expect(store.sessionPackages[0]!.g02_postpaid!.contract).toBe(
    "session-packages-postpaid-v1",
  );
  await vi.advanceTimersByTimeAsync(10);
  store.acceptState(renewalSnapshot(0, 3));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  await vi.advanceTimersByTimeAsync(10);
  store.acceptState(renewalSnapshot(1, 4));
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  expect(store.sessionPackages[0]!.order_id).toBe("postpaid-period-1");
});

it.each([
  "different chain",
  "non-increasing period",
  "overlapping period",
  "replayed capture",
  "downgraded contract",
  "unknown contract",
] as const)("rejects a postpaid renewal with %s", async (invalid) => {
  vi.setSystemTime(new Date("2026-12-01T00:59:59Z"));
  const store = useOrbitStore();
  const previous = renewalSnapshot(0, 1);
  store.acceptState(previous);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  await vi.advanceTimersByTimeAsync(1001);
  const next = renewalSnapshot(1, 2);
  const row = next.session.account!.session_packages![0]!;
  if (invalid === "different chain") row.chain!.id = "other-chain";
  if (invalid === "non-increasing period") row.period!.index = 0;
  if (invalid === "overlapping period")
    row.period!.starts_at = "2026-12-01T00:59:59.999Z";
  if (invalid === "replayed capture")
    next.session.account!.session_package_freshness!.captured_at =
      previous.session.account!.session_package_freshness!.captured_at;
  if (invalid === "downgraded contract") row.contract = "session-packages-v2";
  if (invalid === "unknown contract")
    row.contract = "future-contract" as SessionPackageStatusView["contract"];
  store.acceptState(next);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});

it.each(["tokens", "amount", "rate", "periodic_tokens"] as const)(
  "shows explicit %s opt-in facts inside the existing status card, retaining ordinary bounds",
  async (kind) => {
    const row = status(kind);
    const store = useOrbitStore();
    store.acceptState(snapshot(row));
    await flushPromises();
    const card = mount(SessionPackageStatus);
    expect(card.get("[data-package-postpaid]").text()).toContain(
      "每单同时一个任务",
    );
    expect(card.text()).toContain("普通请求仍按原上界预占");
    expect(card.get("[data-package-fallback]").text()).toContain(
      "普通请求按量接续",
    );
    expect(store.account!.wallet!.amount).toBe("0.00000000");
    if (kind === "periodic_tokens") {
      expect(card.get("[data-package-period-holds]").text()).toContain(
        "150 Token",
      );
      expect(card.get("[data-package-period]").text()).toContain("0 Token");
      expect(card.get("[data-package-window]").text()).toContain("0 Token");
      expect(store.sessionPackages[0]!.period!.limit).toBe(100);
      expect(store.sessionPackages[0]!.window!.limit).toBe(50);
    }
    card.unmount();
  },
);

it("keeps a physically ended review available without turning absent financial holds into zero unknown usage", async () => {
  const row = status("periodic_tokens");
  row.review = { generations: 1, tokens: 0, images: 0 };
  row.reserved_generations = 1;
  useOrbitStore().acceptState(snapshot(row));
  await flushPromises();
  const card = mount(SessionPackageStatus);
  expect(useOrbitStore().sessionPackages[0]!.state).toBe("active");
  const review = card.get("[data-package-review]").text();
  expect(review).toContain("待核对，扣除总量未确认 · 1");
  expect(review).not.toContain("0 Token");
  expect(review).not.toContain("0 张");
  card.unmount();
});

it("never infers opt-in from a legacy contract, a partial scope or a stale snapshot", async () => {
  for (const mutate of [
    (row: SessionPackageStatusView) => {
      row.contract = "session-packages-v1";
    },
    (row: SessionPackageStatusView) => {
      row.g02_postpaid = null;
    },
    (row: SessionPackageStatusView) => {
      row.g02_postpaid!.features = ["hosted_tools"] as never;
    },
    (row: SessionPackageStatusView) => {
      Object.assign(row.g02_postpaid!, { future: true });
    },
  ]) {
    const row = status("tokens");
    mutate(row);
    expect(supportedSessionPackage(row)).toBe(false);
  }
  const state = snapshot(status("tokens"));
  state.session.account!.session_package_freshness!.expires_at = new Date(
    Date.now() - 1,
  ).toISOString();
  useOrbitStore().acceptState(state);
  await flushPromises();
  const card = mount(SessionPackageStatus);
  expect(card.find("[data-package-postpaid]").exists()).toBe(false);
  expect(useOrbitStore().sessionPackages[0]!.g02_postpaid).toBeNull();
  card.unmount();
});

it("shows failed actual model use separately from zero charged rights without claiming released resources", () => {
  const fact = consumption("failed");
  const card = mount(UsagePackageConsumption, { props: { consumption: fact } });
  expect(card.text()).toContain("实际用量 · 150 Token");
  expect(card.text()).toContain("调用计价值 · CNY 0.15");
  expect(card.get("[data-consumption-charged]").text()).toContain("0 Token");
  expect(card.get("[data-consumption-charged]").text()).toContain("CNY 0");
  expect(card.text()).toContain("未扣除权益");
  expect(card.text()).not.toContain("已释放");
  expect(card.find("[data-consumption-phase]").exists()).toBe(false);
  expect(card.text()).not.toContain("钱包实扣");
  expect(fact.wallet_charge).toBe("0.00000000");
  card.unmount();
});

it.each(["pending", "waived_unknown"] as const)(
  "keeps unknown actual usage truthful for %s with distinct charge facts",
  (name) => {
    const card = mount(UsagePackageConsumption, {
      props: { consumption: consumption(name) },
    });
    expect(card.text()).toContain("实际用量 · 未知 Token");
    expect(card.text()).toContain("调用计价值 · 未知");
    expect(card.get("[data-consumption-charged]").text()).toContain(
      name === "pending" ? "未知 Token" : "0 Token",
    );
    expect(card.text()).toContain(
      name === "pending" ? "待核对，扣除总量未确认" : "已免扣，不再追扣",
    );
    expect(card.find("[data-consumption-waived]").exists()).toBe(
      name === "waived_unknown",
    );
    card.unmount();
  },
);

it("retains original window attribution and immutable waiver after later actual evidence", () => {
  const fact = consumption("waived_unknown");
  Object.assign(fact, {
    tokens: 150,
    amount: "0.15000000",
    period_id: "never-render-original-period",
    window: {
      ...fixture.statuses.periodic_tokens.window,
      id: "never-render-original-window",
    },
  });
  const card = mount(UsagePackageConsumption, { props: { consumption: fact } });
  expect(card.text()).toContain("实际用量 · 150 Token");
  expect(card.get("[data-consumption-charged]").text()).toContain("0 Token");
  expect(card.text()).toContain("已免扣，不再追扣");
  expect(card.get("[data-consumption-window]").text()).toContain(
    "短窗 Token · 1",
  );
  expect(card.text()).not.toContain("never-render");
  card.unmount();
});

it("consumes aggregate actual and charged facts independently for mixed successful and failed tasks", () => {
  for (const actual of [200, null]) {
    const fact = consumption("settled");
    Object.assign(fact, {
      tokens: actual,
      amount: actual === null ? null : "0.20000000",
    });
    const card = mount(UsagePackageConsumption, {
      props: { consumption: fact },
    });
    expect(card.text()).toContain(`实际用量 · ${actual ?? "未知"} Token`);
    expect(card.get("[data-consumption-charged]").text()).toContain(
      "150 Token",
    );
    expect(card.get("[data-consumption-charged]").text()).toContain("CNY 0.15");
    card.unmount();
  }
  const reviewing = consumption("pending");
  Object.assign(reviewing, { tokens: 200, amount: "0.20000000" });
  const card = mount(UsagePackageConsumption, {
    props: { consumption: reviewing },
  });
  expect(card.text()).toContain("实际用量 · 200 Token");
  expect(card.get("[data-consumption-charged]").text()).toContain("未知 Token");
  expect(card.text()).toContain("待核对，扣除总量未确认");
  expect(card.text()).not.toContain("尚未扣除权益");
  card.unmount();
});

it("keeps new charge fields and waiver out of unscoped or contradictory receipts", () => {
  const invalid: PackageConsumption[] = [];
  const noMode = consumption("settled");
  delete noMode.accounting_mode;
  invalid.push(noMode);
  const noCharge = consumption("settled");
  delete noCharge.charged_amount;
  invalid.push(noCharge);
  invalid.push({ ...consumption("settled"), charged_tokens: -1 });
  invalid.push({
    ...consumption("pending"),
    charged_tokens: 0,
    charged_amount: "0.00000000",
  });
  invalid.push({ ...consumption("waived_unknown"), charged_amount: "0.01" });
  invalid.push({ ...consumption("settled"), kind: "images" });
  for (const fact of invalid) {
    const card = mount(UsagePackageConsumption, {
      props: { consumption: fact },
    });
    expect(card.text()).toContain("未知");
    expect(card.find("[data-consumption-charged]").exists()).toBe(false);
    expect(card.find("[data-consumption-name]").exists()).toBe(false);
    card.unmount();
  }
});
