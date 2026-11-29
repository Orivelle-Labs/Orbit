import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises } from "@vue/test-utils";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { useOrbitStore } from "../../src/stores/orbit";
import { bootstrap, imageModel } from "../fixtures";
import { imagePriceProfiles } from "../../src/shared/image-pricing";
import type { ModelView } from "../../src/shared/contracts";

function priced(
  price: string,
  budget = 30_000,
  origin = Date.now(),
): ModelView {
  const model = imageModel();
  model.sales_price = {
    currency: "CNY",
    source: "sales",
    status: "configured",
    rates: [{ meter: "image", unit_size: 1, unit_price: price }],
  };
  model.image_pricing = [
    {
      scenario: "standard",
      configured: true,
      image_billing_mode: "image_count",
      pricing: model.sales_price,
    },
  ];
  model.pricing_freshness = {
    captured_at: new Date(origin).toISOString(),
    refresh_after_ms: budget,
    expires_at: new Date(origin + budget).toISOString(),
  };
  return model;
}
function price() {
  return useOrbitStore().models[0]?.sales_price?.rates[0]?.unit_price ?? null;
}
function deferred<T>() {
  let resolve!: (result: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { promise, resolve };
}
function reads() {
  return bridge.call.mock.calls.filter(
    ([command]) => command === "list_models",
  );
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

describe("current model price freshness", () => {
  it("hides old estimates before start/end refresh and keeps failed reads unknown until retry", async () => {
    const beginning = deferred<ModelView[]>();
    const store = useOrbitStore();
    bridge.call
      .mockResolvedValueOnce([priced("1", 3000)])
      .mockReturnValueOnce(beginning.promise)
      .mockRejectedValueOnce(new Error("synthetic offline"))
      .mockImplementation(async () => [priced("1")]);
    store.acceptState(bootstrap());
    await flushPromises();
    store.imageDraft.modelId = store.models[0]!.id;
    const capabilities = [...store.models[0]!.capabilities];
    expect(price()).toBe("1");
    await vi.advanceTimersByTimeAsync(2999);
    expect(reads()).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(price()).toBeNull();
    expect(imagePriceProfiles(store.models[0]!)[0]!.status).toBe("unavailable");
    expect(store.models[0]!.capabilities).toEqual(capabilities);
    expect(store.imageDraft.modelId).toBe(store.models[0]!.id);
    beginning.resolve([priced("0.2", 2000)]);
    await flushPromises();
    expect(price()).toBe("0.2");
    await vi.advanceTimersByTimeAsync(2000);
    expect(price()).toBeNull();
    expect(store.notice).toBeNull();
    expect(reads()).toHaveLength(3);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(price()).toBe("1");
    expect(reads()).toHaveLength(4);
  });

  it("discovers edits and unpublishing within the thirty-second refresh cap", async () => {
    const store = useOrbitStore();
    let current = "0.2";
    bridge.call.mockImplementation(async () => [priced(current)]);
    store.acceptState(bootstrap());
    await flushPromises();
    current = "0.3";
    await vi.advanceTimersByTimeAsync(30_000);
    expect(price()).toBe("0.3");
    current = "1";
    await vi.advanceTimersByTimeAsync(30_000);
    expect(price()).toBe("1");
    expect(reads()).toHaveLength(3);
    expect(vi.getTimerCount()).toBe(1);
  });

  it.each(["late IPC", "zero server budget"])(
    "keeps a %s response unknown rather than briefly restoring its old estimate",
    async (kind) => {
      const pending = deferred<ModelView[]>();
      const store = useOrbitStore();
      bridge.call.mockReturnValueOnce(pending.promise);
      store.acceptState(bootstrap());
      await vi.advanceTimersByTimeAsync(4000);
      // Native may begin after IPC queuing. The UI includes the entire IPC time.
      pending.resolve([priced("0.2", kind === "late IPC" ? 3000 : 0)]);
      await flushPromises();
      expect(price()).toBeNull();
      expect(reads()).toHaveLength(1);
      bridge.call.mockImplementation(async () => [priced("1")]);
      await vi.advanceTimersByTimeAsync(1000);
      expect(price()).toBe("1");
    },
  );

  it("fences expired reads and timers across scope changes, including a different Panel origin", async () => {
    const pending = deferred<ModelView[]>();
    const store = useOrbitStore();
    bridge.call
      .mockResolvedValueOnce([priced("0.2", 1000)])
      .mockReturnValueOnce(pending.promise)
      .mockImplementation(async () => [priced("2")]);
    store.acceptState(bootstrap());
    await flushPromises();
    await vi.advanceTimersByTimeAsync(1000);
    const next = bootstrap("synthetic-account-a", 2);
    next.session.panel_origin = "https://other-panel.invalid";
    next.connections[0]!.panel_origin = "https://other-panel.invalid";
    store.acceptState(next);
    await flushPromises();
    expect(price()).toBe("2");
    pending.resolve([priced("0.01", 1000)]);
    await flushPromises();
    expect(price()).toBe("2");
    expect(reads()).toHaveLength(3);
    expect(vi.getTimerCount()).toBe(1);
    const signedOut = bootstrap("synthetic-account-a", 3);
    signedOut.session.status = "logged_out";
    store.acceptState(signedOut);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reads()).toHaveLength(3);
    expect(store.models).toEqual([]);
  });

  it("keeps explicit cached reads local, hides their estimates, and never renews an old timer", async () => {
    const store = useOrbitStore();
    const old = priced("0.2", 2000);
    bridge.call.mockResolvedValue([old]);
    store.acceptState(bootstrap());
    await flushPromises();
    await vi.advanceTimersByTimeAsync(1000);
    await store.loadModels({ cached: true });
    expect(price()).toBeNull();
    expect(reads()[1]).toEqual([
      "list_models",
      { connection_id: "connection-synthetic-account-a", cached: true },
    ]);
    bridge.call.mockImplementation(async () => [priced("1")]);
    await vi.advanceTimersByTimeAsync(999);
    expect(reads()).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(reads()).toHaveLength(3);
    expect(reads()[2]![1]).not.toHaveProperty("cached");
    expect(price()).toBe("1");
  });

  it("does not create network work from a cache-only read or after disposal", async () => {
    const store = useOrbitStore();
    const state = bootstrap();
    state.connections[0]!.node_id = null;
    store.acceptState(state);
    await flushPromises();
    state.connections[0]!.node_id = "node-a";
    bridge.call.mockResolvedValue([priced("0.2")]);
    await store.loadModels({ cached: true });
    expect(price()).toBeNull();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reads()).toHaveLength(1);
    const pending = deferred<ModelView[]>();
    bridge.call.mockReturnValueOnce(pending.promise);
    const request = store.loadModels();
    store.dispose();
    pending.resolve([priced("0.2")]);
    expect(await request).toBe(false);
    expect(await store.loadModels()).toBe(false);
    expect(await store.loadModels({ cached: true })).toBe(false);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reads()).toHaveLength(2);
    expect(vi.getTimerCount()).toBe(0);
  });
});
