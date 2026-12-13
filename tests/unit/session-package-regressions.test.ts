import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises } from "@vue/test-utils";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { useOrbitStore } from "../../src/stores/orbit";
import { useApiKeysStore } from "../../src/stores/api-keys";
import { bootstrap } from "../fixtures";
import type { ConfigResult } from "../../src/shared/contracts";
import type { ApiKeyPage, KeyMutationResult } from "../../src/shared/api-keys";
function snapshot(
  revision: number,
  binding: number,
  capture: number,
  budget = 30_000,
  connection = "connection-a",
) {
  const value = bootstrap("same-account", revision);
  value.connections[0]!.id = connection;
  value.active_connection_id = connection;
  const account = value.session.account!;
  account.session_package_scope = `member:same-account:keys:binding-${binding}`;
  account.session_package_freshness = {
    captured_at: new Date(capture).toISOString(),
    refresh_after_ms: budget,
    expires_at: new Date(capture + budget).toISOString(),
  };
  account.session_packages = [
    {
      api_key_id: "same-key",
      binding_revision: binding,
      order_id: `order-${binding}`,
      name: `Order ${binding}`,
      state: "active",
      kind: "tokens",
      starts_at: "2026-11-28T00:00:00Z",
      ends_at: "2026-11-30T00:00:00Z",
      remaining_tokens: 1000,
      remaining_amount: null,
      reserved_tokens: 0,
      reserved_amount: null,
      concurrency: null,
      rpm: null,
    },
  ];
  return value;
}
beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["Date", "setTimeout", "clearTimeout", "performance"],
  });
  vi.setSystemTime("2026-11-29T00:00:00Z");
  setActivePinia(createPinia());
  bridge.call.mockReset();
  bridge.call.mockImplementation(async () => []);
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.useRealTimers();
});

it("cannot revive an invalidated capture after wall-clock rollback or a connection cache replay", async () => {
  const store = useOrbitStore();
  const start = Date.now();
  const old = snapshot(1, 1, start, 1000);
  bridge.call.mockResolvedValue([]);
  store.acceptState(old);
  await vi.advanceTimersByTimeAsync(1001);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  vi.setSystemTime(start - 60_000);
  const replay = structuredClone(old);
  replay.state_revision = 2;
  replay.connections[0]!.id = "other-cached-connection";
  replay.active_connection_id = replay.connections[0]!.id;
  store.acceptState(replay);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  const refreshed = snapshot(3, 1, start + 1, 1000);
  store.acceptState(refreshed);
  expect(store.sessionPackages[0]!.state).toBe("active");
});

it("keeps the original monotonic expiry when the clock rewinds during a live cached capture", async () => {
  const store = useOrbitStore();
  const start = Date.now();
  const old = snapshot(1, 1, start, 1000);
  bridge.call.mockImplementation(() => new Promise(() => {}));
  store.acceptState(old);
  await vi.advanceTimersByTimeAsync(600);
  vi.setSystemTime(start - 60_000);
  const replay = structuredClone(old);
  replay.state_revision = 2;
  store.acceptState(replay);
  expect(store.sessionPackages[0]!.state).toBe("active");
  await vi.advanceTimersByTimeAsync(400);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});

it("deducts monotonic IPC duration even when wall time rewinds before a native event and reply", async () => {
  const store = useOrbitStore();
  store.observeData("packages");
  const start = Date.now();
  let resolve!: (value: ReturnType<typeof snapshot>) => void;
  const pending = new Promise<ReturnType<typeof snapshot>>((done) => {
    resolve = done;
  });
  bridge.call.mockImplementation((command) =>
    command === "refresh_account" ? pending : Promise.resolve([]),
  );
  store.acceptState(snapshot(1, 1, start, 100));
  await vi.advanceTimersByTimeAsync(100);
  await vi.advanceTimersByTimeAsync(1200);
  vi.setSystemTime(start - 60_000);
  const fresh = snapshot(2, 1, start + 101, 1000);
  store.acceptState(fresh);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  resolve(fresh);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});
it("does not revive an older binding from another connection cache after revision 2 was observed", async () => {
  const store = useOrbitStore();
  const t = Date.now();
  const old = snapshot(1, 1, t);
  store.acceptState(old);
  await flushPromises();
  await vi.advanceTimersByTimeAsync(5000);
  store.acceptState(snapshot(2, 2, Date.now(), 30_000, "connection-b"));
  await flushPromises();
  expect(store.sessionPackages[0]!.binding_revision).toBe(2);
  const cachedA = structuredClone(old);
  cachedA.state_revision = 3;
  store.acceptState(cachedA);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});
it("deducts the whole IPC wait even when a native state event arrives before the invoke response", async () => {
  const store = useOrbitStore();
  store.observeData("packages");
  let resolve!: (value: ReturnType<typeof snapshot>) => void;
  const pending = new Promise<ReturnType<typeof snapshot>>((done) => {
    resolve = done;
  });
  bridge.call.mockImplementation((command) =>
    command === "refresh_account" ? pending : Promise.resolve([]),
  );
  store.acceptState(snapshot(1, 1, Date.now(), 1000));
  await flushPromises();
  await vi.advanceTimersByTimeAsync(1000);
  expect(
    bridge.call.mock.calls.some(([command]) => command === "refresh_account"),
  ).toBe(true);
  await vi.advanceTimersByTimeAsync(4000);
  const next = snapshot(2, 2, Date.now(), 3000);
  store.acceptState(next); // native self.changed()/state subscription
  resolve(next);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});
it("keeps an empty snapshot idle and discovers a later Panel binding on visible demand", async () => {
  const store = useOrbitStore();
  const value = snapshot(1, 1, Date.now());
  value.session.account!.session_packages = [];
  store.acceptState(value);
  await flushPromises();
  const reads = () =>
    bridge.call.mock.calls.filter(([command]) => command === "refresh_account");
  store.observeData("packages");
  await vi.advanceTimersByTimeAsync(90_000);
  expect(reads()).toHaveLength(0);
  bridge.call.mockImplementation(async (command) =>
    command === "refresh_account" ? snapshot(2, 2, Date.now()) : [],
  );
  window.dispatchEvent(new Event("focus"));
  document.dispatchEvent(new Event("visibilitychange"));
  await flushPromises();
  expect(reads()).toHaveLength(1);
  expect(store.sessionPackages[0]!.order_id).toBe("order-2");
});

it("does not restore older quota from another connection even when its binding revision is unchanged", async () => {
  const store = useOrbitStore();
  const old = snapshot(1, 1, Date.now());
  store.acceptState(old);
  await flushPromises();
  await vi.advanceTimersByTimeAsync(5000);
  const fresh = snapshot(2, 1, Date.now(), 30_000, "connection-b");
  fresh.session.account!.session_packages![0]!.remaining_tokens = 500;
  store.acceptState(fresh);
  await flushPromises();
  expect(store.sessionPackages[0]!.remaining_tokens).toBe(500);
  const cachedA = structuredClone(old);
  cachedA.state_revision = 3;
  store.acceptState(cachedA);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(store.sessionPackages[0]!.remaining_tokens).toBeNull();
});
it("fences binding revisions within their Panel origin rather than poisoning a separate Panel with the same account/key IDs", async () => {
  const store = useOrbitStore();
  store.acceptState(snapshot(1, 2, Date.now()));
  await flushPromises();
  const another = snapshot(2, 1, Date.now(), 30_000, "connection-other-origin");
  another.session.panel_origin = "https://other-panel.invalid";
  another.connections[0]!.panel_origin = "https://other-panel.invalid";
  store.acceptState(another);
  await flushPromises();
  expect(store.sessionPackages[0]!.binding_revision).toBe(1);
  expect(store.sessionPackages[0]!.state).toBe("active");
});

it("deducts IPC elapsed for an apply command that internally refreshes the account and emits a package snapshot", async () => {
  const store = useOrbitStore();
  let resolve!: (value: ConfigResult) => void;
  const pending = new Promise<ConfigResult>((done) => {
    resolve = done;
  });
  bridge.call.mockImplementation((command) =>
    command === "apply_client_config" ? pending : Promise.resolve([]),
  );
  store.acceptState(snapshot(1, 1, Date.now()));
  await flushPromises();
  const applying = store.perform("apply", "apply_client_config", {
    preview_id: "4d284ffe-7812-465e-bf08-15dbf6754c77",
    confirmed: true,
  });
  await vi.advanceTimersByTimeAsync(4000);
  const next = snapshot(2, 2, Date.now(), 3000);
  store.acceptState(next); // apply_config calls refresh_account_cache -> self.changed()
  resolve({
    client: "claude",
    state: "saved",
    loaded_state: "restart_required",
    snapshot_id: "synthetic-backup",
  });
  await applying;
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});

it("keeps the original IPC start for Key-operation recovery that refreshes account metadata outside Orbit.perform", async () => {
  const store = useOrbitStore();
  let resolve!: (value: KeyMutationResult) => void;
  const pending = new Promise<KeyMutationResult>((done) => {
    resolve = done;
  });
  const initial = snapshot(1, 1, Date.now());
  let cached = initial;
  const page: ApiKeyPage = {
    items: [],
    page: 1,
    last_page: 1,
    total: 0,
    currency: "CNY",
    can_write: true,
    can_reveal: true,
    selected: null,
    selected_ready: false,
    bindings: [],
    legacy_key: null,
    legacy_cleanup_completed: true,
    cleanup_status: "completed",
    pending_operation: false,
  };
  bridge.call.mockImplementation((command) => {
    if (command === "recover_api_key_operation") return pending;
    if (command === "bootstrap") return Promise.resolve(cached);
    if (command === "list_api_keys") return Promise.resolve(page);
    return Promise.resolve([]);
  });
  store.acceptState(initial);
  await flushPromises();
  const keys = useApiKeysStore();
  const recovery = keys.recover();
  await vi.advanceTimersByTimeAsync(4000);
  const next = snapshot(2, 2, Date.now(), 3000);
  cached = structuredClone(next);
  cached.state_revision = 3;
  store.acceptState(next); // perform_key_mutation calls refresh_account_cache -> self.changed()
  resolve({
    completed: true,
    operation_id: "fe581d36-a730-4b7c-b7df-333c5f38a7fb",
    api_key: null,
  });
  await recovery;
  expect(store.sessionPackages[0]!.state).toBe("unknown");
});

it("recovers an initially redacted unavailable shared order after explicit authorization returns without rebinding the Key", async () => {
  const store = useOrbitStore();
  const redacted = snapshot(1, 2, Date.now());
  redacted.session.account!.session_package_scope =
    "member:same-account:keys:redacted-share";
  Object.assign(redacted.session.account!.session_packages![0]!, {
    state: "unavailable",
    order_id: null,
    name: null,
    kind: null,
    starts_at: null,
    ends_at: null,
    remaining_tokens: null,
  });
  store.acceptState(redacted);
  await flushPromises();
  expect(store.sessionPackages[0]!.state).toBe("unavailable");
  await vi.advanceTimersByTimeAsync(1000);
  store.acceptState(snapshot(2, 2, Date.now()));
  await flushPromises();
  expect(store.sessionPackages[0]!.binding_revision).toBe(2);
  expect(store.sessionPackages[0]!.order_id).toBe("order-2");
  expect(store.sessionPackages[0]!.state).toBe("active");
});

it("expires nonempty snapshots without background polling and only refreshes while needed", async () => {
  const store = useOrbitStore();
  const reads = () =>
    bridge.call.mock.calls.filter(([command]) => command === "refresh_account");
  let revision = 1;
  bridge.call.mockImplementation(async (command) =>
    command === "refresh_account" ? snapshot(++revision, 1, Date.now()) : [],
  );
  store.acceptState(snapshot(1, 1, Date.now(), 1000));
  await vi.advanceTimersByTimeAsync(60_000);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(reads()).toHaveLength(0);
  const stop = store.observeData("packages");
  await flushPromises();
  expect(reads()).toHaveLength(1);
  expect(store.sessionPackages[0]!.state).toBe("active");
  window.dispatchEvent(new Event("blur"));
  await vi.advanceTimersByTimeAsync(60_000);
  expect(store.sessionPackages[0]!.state).toBe("unknown");
  expect(reads()).toHaveLength(1);
  window.dispatchEvent(new Event("focus"));
  window.dispatchEvent(new Event("online"));
  await flushPromises();
  expect(reads()).toHaveLength(2);
  expect(reads()[1]![1]).not.toHaveProperty("reconcile_images");
  stop();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(reads()).toHaveLength(2);
});
