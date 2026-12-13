import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises } from "@vue/test-utils";

const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
  subscribeState: vi.fn(async () => () => undefined),
  subscribeErrors: vi.fn(async () => () => undefined),
  subscribeAuthorization: vi.fn(async () => () => undefined),
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { emptyState, useOrbitStore } from "../../src/stores/orbit";
import { publicFailure } from "../../src/shared/bridge";
import type { BootstrapView } from "../../src/shared/contracts";
import { bootstrap } from "../fixtures";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { promise, resolve };
}
beforeEach(() => {
  setActivePinia(createPinia());
  bridge.call.mockReset();
});
afterEach(() => useOrbitStore().dispose());

it("waits for the local startup snapshot before starting account authorization", async () => {
  const startup = deferred<BootstrapView>();
  bridge.call.mockImplementation(async (command) => {
    if (command === "bootstrap") return startup.promise;
    if (command === "start_login")
      return {
        request_id: "synthetic-login",
        expires_at: new Date(Date.now() + 60_000).toISOString(),
      };
    return [];
  });
  const store = useOrbitStore();
  const initializing = store.initialize();
  const login = store.login();
  await flushPromises();
  expect(bridge.call).not.toHaveBeenCalledWith("start_login", {});
  startup.resolve({ ...emptyState(), state_revision: 1 });
  await Promise.all([initializing, login]);
  expect(bridge.call).toHaveBeenCalledWith("start_login", {});
  expect(store.notice).toBeNull();
});

it("rechecks the restored session before authorizing an early login click", async () => {
  const startup = deferred<BootstrapView>();
  const state = bootstrap();
  bridge.call.mockImplementation(async (command) => {
    if (command === "bootstrap") return startup.promise;
    if (command === "refresh_account") return state;
    return [];
  });
  const store = useOrbitStore();
  const initializing = store.initialize();
  const login = store.login();
  await flushPromises();
  startup.resolve(state);
  await Promise.all([initializing, login]);
  expect(bridge.call).not.toHaveBeenCalledWith("start_login", {});
});

it("does not open authorization after cancelling a login that is waiting on startup", async () => {
  const startup = deferred<BootstrapView>();
  bridge.call.mockReturnValue(startup.promise);
  const store = useOrbitStore();
  const initializing = store.initialize();
  const login = store.login();
  await flushPromises();
  await store.cancelLogin();
  startup.resolve({ ...emptyState(), state_revision: 1 });
  await Promise.all([initializing, login]);
  expect(bridge.call).not.toHaveBeenCalledWith("start_login", {});
});

it("retries local initialization when connecting again after a failed cold start", async () => {
  let first = true;
  bridge.call.mockImplementation(async (command) => {
    if (command === "bootstrap") {
      if (first) {
        first = false;
        throw publicFailure({ code: "state_unavailable" });
      }
      return { ...emptyState(), state_revision: 1 };
    }
    if (command === "start_login")
      return {
        request_id: "synthetic-retry",
        expires_at: new Date(Date.now() + 60_000).toISOString(),
      };
    return [];
  });
  const store = useOrbitStore();
  await store.initialize();
  expect(store.initialized).toBe(false);
  expect(store.notice?.text).toContain("state_unavailable");
  store.clearNotice();
  await store.login();
  expect(store.initialized).toBe(true);
  expect(bridge.call).toHaveBeenCalledWith("start_login", {});
  expect(store.notice).toBeNull();
});

it("does not issue account or model network reads for an unconnected cold start", async () => {
  bridge.call.mockResolvedValue(emptyState());
  await useOrbitStore().initialize();
  expect(bridge.call.mock.calls.map(([command]) => command)).toEqual([
    "bootstrap",
  ]);
  expect(useOrbitStore().notice).toBeNull();
});

it("keeps an automatic model refresh failure out of unrelated page notifications", async () => {
  const state = bootstrap();
  bridge.call.mockImplementation(async (command) => {
    if (command === "bootstrap" || command === "refresh_account") return state;
    throw publicFailure({ code: "network_unavailable" });
  });
  const store = useOrbitStore();
  await store.initialize();
  await flushPromises();
  expect(store.modelsStatus).toBe("error");
  expect(store.notice).toBeNull();
  await store.loadModels();
  expect(store.notice?.text).toContain("network_unavailable");
});

it("keeps model refreshes triggered by state events silent", async () => {
  bridge.call.mockRejectedValue(publicFailure({ code: "network_unavailable" }));
  const store = useOrbitStore();
  store.acceptState(bootstrap());
  await flushPromises();
  expect(store.modelsStatus).toBe("error");
  expect(store.notice).toBeNull();
});
