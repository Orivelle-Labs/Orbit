import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
import ExclusiveAccountUsage from "../../src/components/ExclusiveAccountUsage.vue";
import type {
  BootstrapView,
  ExclusiveAccountView,
} from "../../src/shared/contracts";
import exclusiveFixture from "../contracts/exclusive-accounts.json";

function snapshot(
  revision = 1,
  binding = 1,
  budget = 1000,
  actor = "synthetic-account-a",
): BootstrapView {
  const result = bootstrap(actor, revision);
  const account = result.session.account!;
  account.wallet = { amount: "0.00000000", currency: "CNY", status: "known" };
  account.session_package_scope = `member:${actor}:binding:${binding}`;
  account.session_package_freshness = {
    captured_at: new Date().toISOString(),
    refresh_after_ms: budget,
    expires_at: new Date(Date.now() + budget).toISOString(),
  };
  account.session_packages = [
    {
      api_key_id: "synthetic-key",
      binding_revision: binding,
      order_id: `order-${binding}`,
      name: "Synthetic session",
      state: "active",
      kind: "amount",
      starts_at: "2026-11-29T00:00:00Z",
      ends_at: "2026-11-29T01:00:00Z",
      remaining_tokens: null,
      remaining_amount: {
        amount: "6.90000000",
        currency: "CNY",
        status: "known",
      },
      reserved_tokens: 1000,
      reserved_amount: {
        amount: "0.10000000",
        currency: "CNY",
        status: "known",
      },
      concurrency: null,
      rpm: null,
    },
  ];
  return result;
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}
function exclusiveSnapshot(
  revision = 1,
  orderRevision = 3,
  assignment = 1,
  state = "active",
): BootstrapView {
  const result = snapshot(revision, 1, 30_000);
  const row = result.session.account!.session_packages![0]!;
  const exclusive = structuredClone(
    exclusiveFixture.exclusive_projection,
  ) as ExclusiveAccountView;
  Object.assign(exclusive, {
    order_revision: orderRevision,
    assignment_revision: assignment,
    state,
  });
  Object.assign(row, {
    contract: "session-packages-v3",
    order_id: "exclusive-order",
    kind: "exclusive_account",
    state,
    starts_at: exclusive.starts_at,
    ends_at: exclusive.ends_at,
    payg_fallback: false,
    models: [
      { id: "model-one", slug: "model", display_name: "Controlled model" },
    ],
    exclusive,
  });
  return result;
}
beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["Date", "setTimeout", "clearTimeout", "performance"],
  });
  vi.setSystemTime("2026-11-29T00:00:00Z");
  setActivePinia(createPinia());
  bridge.call.mockReset();
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

describe("read-only package status", () => {
  it.each([
    [true, "当前配号已提前交接"],
    [false, "当前配号等待人工交接"],
    [undefined, "当前配号交接状态暂无数据"],
  ] as const)(
    "uses current assignment handoff %s without inferring readiness from the original order delivery",
    (delivered, expected) => {
      const value = structuredClone(
        exclusiveFixture.exclusive_projection,
      ) as ExclusiveAccountView;
      value.state = "reserved";
      value.assignment_delivered = delivered;
      expect(value.delivered_at).not.toBeNull();
      const view = mount(ExclusiveAccountUsage, { props: { value } });
      const handoff = view.get("[data-exclusive-assignment-handoff]").text();
      expect(handoff).toContain(expected);
      expect(handoff.includes("已提前交接")).toBe(delivered === true);
      view.unmount();
    },
  );

  it("renders upstream window history independently of a zero-wallet zero-usage exclusive order and masks expired snapshots", async () => {
    bridge.call.mockImplementation(async (command) =>
      command === "list_models" ? [] : new Promise(() => {}),
    );
    const store = useOrbitStore();
    store.acceptState(exclusiveSnapshot());
    const component = mount(SessionPackageStatus);
    expect(component.find("[data-exclusive-upstream-usage]").text()).toContain(
      "35%",
    );
    expect(component.find("[data-exclusive-order-usage]").text()).toContain(
      "0 次请求",
    );
    expect(component.find("[data-exclusive-order-usage]").text()).toContain(
      "0 Token",
    );
    expect(component.text()).toContain("不使用钱包");
    expect(store.account!.wallet!.amount).toBe("0.00000000");
    expect(store.ready).toBe(true);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(component.find("[data-exclusive-upstream-usage]").exists()).toBe(
      false,
    );
    expect(store.sessionPackages[0]!.exclusive).toBeNull();
    component.unmount();
  });

  it("rejects late assignment and order revision responses even when their capture time and outer state revision are newer", () => {
    bridge.call.mockImplementation(async () => []);
    const store = useOrbitStore();
    store.acceptState(exclusiveSnapshot(1, 3, 1));
    vi.setSystemTime(Date.now() + 10);
    store.acceptState(exclusiveSnapshot(2, 5, 2));
    expect(store.sessionPackages[0]!.exclusive!.assignment_revision).toBe(2);
    vi.setSystemTime(Date.now() + 10);
    store.acceptState(exclusiveSnapshot(3, 4, 1));
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    expect(store.sessionPackages[0]!.exclusive).toBeNull();
  });

  it("keeps missing upstream fields unknown, explicit zero real, and expired orders as historical snapshots", async () => {
    bridge.call.mockImplementation(async () => []);
    const store = useOrbitStore();
    const view = exclusiveSnapshot();
    const exclusive = view.session.account!.session_packages![0]!.exclusive!;
    exclusive.upstream_usage.windows[0]!.used_percent = null;
    exclusive.upstream_usage.updated_at = null;
    exclusive.upstream_usage.windows.push({
      id: "five-hour",
      label: "五小时",
      used_percent: 0,
      resets_at: null,
      window_seconds: 18000,
    });
    store.acceptState(view);
    const component = mount(SessionPackageStatus);
    expect(component.find("[data-exclusive-upstream-usage]").text()).toContain(
      "暂无数据",
    );
    expect(component.find("[data-exclusive-upstream-usage]").text()).toContain(
      "0%",
    );
    vi.setSystemTime(Date.now() + 10);
    const history = exclusiveSnapshot(2, 6, 1, "expired");
    history.session.account!.session_packages![0]!.exclusive!.upstream_usage.status =
      "historical";
    store.acceptState(history);
    await flushPromises();
    expect(component.find("[data-exclusive-upstream-usage]").text()).toContain(
      "授权期间历史快照",
    );
    expect(component.text()).toContain("已到期");
    expect(component.find("[data-exclusive-remaining]").exists()).toBe(false);
    component.unmount();
  });

  it("keeps zero-wallet inference readiness and hides old entitlement before a failed refresh and paced retry", async () => {
    const pending = deferred<BootstrapView>();
    let reads = 0;
    bridge.call.mockImplementation(async (command) => {
      if (command === "list_models") return [];
      if (command === "refresh_account")
        return ++reads === 1 ? pending.promise : snapshot(2, 1, 30_000);
      throw new Error("unexpected command");
    });
    const store = useOrbitStore();
    store.acceptState(snapshot());
    await flushPromises();
    const component = mount(SessionPackageStatus);
    expect(component.text()).toContain("使用中");
    expect(component.text()).toContain("6.9");
    expect(store.ready).toBe(true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    expect(store.sessionPackages[0]!.remaining_amount).toBeNull();
    expect(component.text()).not.toContain("6.9");
    expect(store.ready).toBe(true);
    pending.reject(new Error("synthetic offline"));
    await flushPromises();
    expect(reads).toBe(1);
    await vi.advanceTimersByTimeAsync(29_999);
    expect(reads).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(reads).toBe(2);
    expect(store.sessionPackages[0]!.state).toBe("active");
    expect(store.account!.wallet!.amount).toBe("0.00000000");
    component.unmount();
  });

  it("fences a late success across Key rebinding and account/connection switches", async () => {
    const pending = deferred<BootstrapView>();
    bridge.call.mockImplementation(async (command) =>
      command === "list_models" ? [] : pending.promise,
    );
    const store = useOrbitStore();
    store.observeData("packages");
    store.acceptState(snapshot());
    await vi.advanceTimersByTimeAsync(1000);
    expect(bridge.call).toHaveBeenCalledWith(
      "refresh_account",
      expect.any(Object),
    );
    store.acceptState(snapshot(2, 2, 30_000));
    expect(store.sessionPackages[0]!.order_id).toBe("order-2");
    store.acceptState(snapshot(3, 3, 30_000, "synthetic-account-b"));
    pending.resolve(snapshot(100, 1, 30_000));
    await flushPromises();
    expect(store.account!.id).toBe("synthetic-account-b");
    expect(store.sessionPackages[0]!.order_id).toBe("order-3");
  });

  it("deducts the entire IPC delay and cache replay cannot renew an expired snapshot", async () => {
    const pending = deferred<BootstrapView>();
    bridge.call.mockImplementation(async (command) =>
      command === "list_models" ? [] : pending.promise,
    );
    const store = useOrbitStore();
    const original = snapshot(1, 1, 30_000);
    store.acceptState(original);
    const read = store.refreshPackages();
    await vi.advanceTimersByTimeAsync(4000);
    pending.resolve(snapshot(2, 1, 3000));
    await read;
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    const repeated = structuredClone(original);
    repeated.state_revision = 3;
    store.acceptState(repeated);
    expect(store.sessionPackages[0]!.state).toBe("unknown");
  });

  it("invalidates before page restore and keeps unsupported/legacy status unknown", async () => {
    const pending = deferred<BootstrapView>();
    bridge.call.mockImplementation(async (command) =>
      command === "list_models" ? [] : pending.promise,
    );
    const store = useOrbitStore();
    const view = snapshot(1, 1, 30_000);
    store.acceptState(view);
    store.observeData("packages");
    window.dispatchEvent(new Event("blur"));
    vi.setSystemTime(Date.now() + 31_000);
    window.dispatchEvent(new Event("focus"));
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    pending.resolve(snapshot(2, 1, 30_000));
    await flushPromises();
    const missing = snapshot(3, 1, 30_000);
    delete missing.session.account!.session_package_freshness;
    store.acceptState(missing);
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    store.acceptState(bootstrap("synthetic-account-a", 4));
    expect(store.sessionPackages).toEqual([]);
  });
});

function phase3(kind: "periodic_tokens" | "images", revision = 1) {
  const value = snapshot(revision, 1, 30_000);
  const row = value.session.account!.session_packages![0]!;
  Object.assign(row, {
    contract: "session-packages-v2",
    kind,
    state: "active",
    remaining_amount: null,
    reserved_amount: null,
    payg_fallback: false,
    reason: "package_active",
    next_step: "使用已授权的模型。",
    retry_at: null,
    models: [{ id: "m1", slug: "synthetic-model", display_name: "授权模型甲" }],
    review: { generations: 1, tokens: 23, images: kind === "images" ? 1 : 0 },
    chain: {
      id: "chain-1",
      current_order_id: "order-1",
      pending: [
        {
          order_id: "order-2",
          starts_at: "2026-11-29T01:00:00Z",
          ends_at: "2026-11-29T02:00:00Z",
        },
      ],
    },
    period:
      kind === "periodic_tokens"
        ? {
            id: "order-1",
            index: 0,
            starts_at: row.starts_at!,
            ends_at: row.ends_at!,
            limit: 1000,
            consumed: 700,
            reserved: 23,
            remaining: 277,
          }
        : null,
    window:
      kind === "periodic_tokens"
        ? {
            id: "window-1",
            index: 0,
            starts_at: row.starts_at!,
            ends_at: "2026-11-29T00:10:00Z",
            limit: 100,
            consumed: 77,
            reserved: 23,
            remaining: 0,
            next_recovery_at: "2026-11-29T00:10:00Z",
          }
        : null,
    images:
      kind === "images"
        ? {
            standard: { limit: 20, consumed: 3, reserved: 1, remaining: 16 },
            advanced: { limit: 4, consumed: 3, reserved: 1, remaining: 0 },
          }
        : null,
  });
  return value;
}

it("renders all periodic specifications with zero distinct from inapplicable and never adds the two windows", async () => {
  bridge.call.mockResolvedValue([]);
  const store = useOrbitStore();
  let revision = 1;
  for (const mode of ["total", "window", "both"] as const) {
    const value = phase3("periodic_tokens", revision++);
    const row = value.session.account!.session_packages![0]!;
    if (mode === "total") row.window = null;
    if (mode === "window") {
      row.period!.limit = null;
      row.period!.remaining = null;
    }
    store.acceptState(value);
    await flushPromises();
    const card = mount(SessionPackageStatus);
    expect(card.get("[data-package-period]").text()).toContain(
      mode === "window" ? "不适用" : "277 Token",
    );
    expect(card.get("[data-package-window]").text()).toContain(
      mode === "total" ? "不适用" : "0 Token",
    );
    expect(card.get("[data-package-period-holds]").text()).toContain(
      "23 Token",
    );
    expect(card.get("[data-package-recovery]").text()).toContain(
      mode === "total" ? "无自动恢复" : "2026",
    );
    expect(card.get("[data-package-models]").text()).toContain("授权模型甲");
    expect(card.get("[data-package-fallback]").text()).toContain("未开启");
    expect(card.get("[data-package-pending]").text()).toContain("待生效续期");
    expect(card.get("[data-package-review]").text()).toContain(
      "23 Token 待核对",
    );
    expect(card.text()).not.toContain("300 Token");
    expect(store.account!.wallet!.amount).toBe("0.00000000");
    expect(store.ready).toBe(true);
    card.unmount();
  }
});

it("renders standard-only, advanced-only and independent image tiers without exchanging exhausted counts", async () => {
  bridge.call.mockResolvedValue([]);
  const store = useOrbitStore();
  let revision = 1;
  for (const absent of [null, "standard", "advanced"] as const) {
    const value = phase3("images", revision++);
    if (absent)
      value.session.account!.session_packages![0]!.images![absent] = null;
    store.acceptState(value);
    await flushPromises();
    const card = mount(SessionPackageStatus);
    expect(card.get('[data-package-image-tier="standard"]').text()).toContain(
      absent === "standard" ? "不适用" : "16 张",
    );
    expect(card.get('[data-package-image-tier="advanced"]').text()).toContain(
      absent === "advanced" ? "不适用" : "0 张",
    );
    card.unmount();
  }
});

it("masks v2 windows, image tiers, model scope and continuation before offline refresh and prevents late cross-account refill", async () => {
  const pending = deferred<BootstrapView>();
  bridge.call.mockImplementation((command) =>
    command === "list_models" ? [] : pending.promise,
  );
  const store = useOrbitStore();
  const value = phase3("periodic_tokens");
  value.session.account!.session_package_freshness!.refresh_after_ms = 1000;
  value.session.account!.session_package_freshness!.expires_at = new Date(
    Date.now() + 1000,
  ).toISOString();
  store.acceptState(value);
  const card = mount(SessionPackageStatus);
  expect(card.text()).toContain("277 Token");
  await vi.advanceTimersByTimeAsync(1000);
  expect(store.sessionPackages[0]!.period).toBeNull();
  expect(store.sessionPackages[0]!.window).toBeNull();
  expect(store.sessionPackages[0]!.payg_fallback).toBeNull();
  expect(card.text()).not.toContain("授权模型甲");
  expect(card.text()).not.toContain("未开启");
  expect(card.text()).not.toContain("277 Token");
  const other = snapshot(2, 2, 30_000, "account-other");
  store.acceptState(other);
  pending.resolve(phase3("images", 100));
  await flushPromises();
  expect(store.account!.id).toBe("account-other");
  expect(store.sessionPackages[0]!.order_id).toBe("order-2");
  card.unmount();
});

it("keeps unknown contracts masked and distinguishes sharing and model unavailability with explicit no recovery", async () => {
  bridge.call.mockResolvedValue([]);
  const store = useOrbitStore();
  const value = phase3("images");
  value.session.account!.session_packages![0]!.contract = "future-v9" as never;
  store.acceptState(value);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  const card = mount(SessionPackageStatus);
  expect(card.find("[data-package-image-tier]").exists()).toBe(false);
  let revision = 2;
  for (const state of ["unavailable", "model_unavailable"]) {
    const view = snapshot(revision++, 1, 30_000);
    Object.assign(view.session.account!.session_packages![0]!, {
      state,
      next_step: "请核对授权。",
      retry_at: null,
      payg_fallback: false,
    });
    store.acceptState(view);
    await flushPromises();
    expect(card.text()).toContain(
      state === "unavailable" ? "套餐授权不可用" : "适用模型当前不可用",
    );
    expect(card.text()).toContain("无自动恢复");
  }
  card.unmount();
});

it("advances an authorized renewal chain without rebinding while fencing old periods and old short windows", async () => {
  bridge.call.mockResolvedValue([]);
  const store = useOrbitStore();
  store.acceptState(phase3("periodic_tokens"));
  await flushPromises();
  await vi.advanceTimersByTimeAsync(10);
  const next = phase3("periodic_tokens", 2);
  const row = next.session.account!.session_packages![0]!;
  row.order_id = "order-2";
  row.starts_at = "2026-11-29T01:00:00Z";
  row.ends_at = "2026-11-29T02:00:00Z";
  row.period = {
    ...row.period!,
    id: "order-2",
    index: 1,
    starts_at: row.starts_at,
    ends_at: row.ends_at,
  };
  row.window = {
    ...row.window!,
    starts_at: row.starts_at,
    ends_at: "2026-11-29T01:10:00Z",
    next_recovery_at: "2026-11-29T01:10:00Z",
  };
  row.chain = { id: "chain-1", current_order_id: "order-2", pending: [] };
  store.acceptState(next);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  expect(store.sessionPackages[0]!.binding_revision).toBe(1);
  expect(store.sessionPackages[0]!.order_id).toBe("order-2");
  await vi.advanceTimersByTimeAsync(10);
  const oldPeriod = phase3("periodic_tokens", 3);
  store.acceptState(oldPeriod);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  const newWindow = structuredClone(next);
  newWindow.state_revision = 4;
  newWindow.session.account!.session_package_freshness!.captured_at =
    new Date().toISOString();
  newWindow.session.account!.session_packages![0]!.window!.index = 2;
  store.acceptState(newWindow);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("active");
  await vi.advanceTimersByTimeAsync(10);
  const oldWindow = structuredClone(next);
  oldWindow.state_revision = 5;
  oldWindow.session.account!.session_package_freshness!.captured_at =
    new Date().toISOString();
  store.acceptState(oldWindow);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});

it("shows a consumed short window with only its authorized recovery and explicitly no recovery for the last window", async () => {
  bridge.call.mockResolvedValue([]);
  const store = useOrbitStore();
  const value = phase3("periodic_tokens");
  const row = value.session.account!.session_packages![0]!;
  row.state = "window_exhausted";
  row.reason = "window_exhausted";
  row.next_step = "等待已列明的下一短窗恢复。";
  row.retry_at = row.window!.next_recovery_at;
  store.acceptState(value);
  const card = mount(SessionPackageStatus);
  expect(card.text()).toContain("当前短窗已用尽");
  expect(card.text()).toContain("等待已列明的下一短窗恢复。");
  expect(card.get("[data-package-recovery]").text()).not.toContain(
    "无自动恢复",
  );
  const last = phase3("periodic_tokens", 2);
  last.session.account!.session_packages![0]!.state = "window_exhausted";
  last.session.account!.session_packages![0]!.window!.next_recovery_at = null;
  last.session.account!.session_packages![0]!.retry_at = null;
  store.acceptState(last);
  await flushPromises();
  expect(card.get("[data-package-recovery]").text()).toContain("无自动恢复");
  card.unmount();
});
