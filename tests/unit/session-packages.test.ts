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
import type { BootstrapView } from "../../src/shared/contracts";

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
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  vi.setSystemTime("2026-11-29T00:00:00Z");
  setActivePinia(createPinia());
  bridge.call.mockReset();
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

describe("read-only package status", () => {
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
    expect(component.text()).toContain("6.90");
    expect(store.ready).toBe(true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(store.sessionPackages[0]!.state).toBe("unknown");
    expect(store.sessionPackages[0]!.remaining_amount).toBeNull();
    expect(component.text()).not.toContain("6.90");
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
    store.acceptState(snapshot());
    await vi.advanceTimersByTimeAsync(1000);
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
