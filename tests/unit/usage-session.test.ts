import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { useOrbitStore } from "../../src/stores/orbit";
import {
  useUsageSessionStore,
  USAGE_CACHE_TTL_MS,
  USAGE_RECORDS_CACHE_LIMIT,
} from "../../src/stores/usage-session";
import { dateRange, type UsageQuery } from "../../src/shared/usage";
import { bootstrap } from "../fixtures";
import { usagePage, usageSummary } from "../usage-fixtures";

function query(): UsageQuery {
  const connection = useOrbitStore().activeConnection!;
  return {
    connection_id: connection.id,
    expected_revision: connection.revision,
    ...dateRange(30),
    timezone: "UTC",
  };
}
function count(command: string) {
  return bridge.call.mock.calls.filter(([name]) => name === command).length;
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
beforeEach(() => {
  setActivePinia(createPinia());
  bridge.call
    .mockReset()
    .mockImplementation((command, request) =>
      command === "read_usage_summary"
        ? usageSummary(request)
        : command === "list_usage_records"
          ? usagePage(request)
          : [],
    );
  const state = bootstrap();
  state.connections[0]!.permission_state = "readonly";
  useOrbitStore().acceptState(state);
});
afterEach(() => {
  useOrbitStore().dispose();
  vi.restoreAllMocks();
});

it("shares identical pending reads, including a force refresh over an existing fresh snapshot", async () => {
  const cache = useUsageSessionStore();
  const request = query();
  await cache.readRecords(request);
  const pending = deferred<ReturnType<typeof usagePage>>();
  bridge.call.mockImplementation((command) =>
    command === "list_usage_records" ? pending.promise : [],
  );
  const first = cache.readRecords(request, true);
  const second = cache.readRecords(request);
  await flushPromises();
  expect(count("list_usage_records")).toBe(2);
  const updated = usagePage(request);
  updated.data[0]!.result_label = "updated pending snapshot";
  pending.resolve(updated);
  expect(await first).toBe(updated);
  expect(await second).toBe(updated);
});

it("expires from request start without renewing hits, using either elapsed clock", async () => {
  let wall = 1000,
    monotonic = 1000;
  vi.spyOn(Date, "now").mockImplementation(() => wall);
  vi.spyOn(performance, "now").mockImplementation(() => monotonic);
  const cache = useUsageSessionStore();
  const request = query();
  const pending = deferred<ReturnType<typeof usagePage>>();
  bridge.call.mockImplementationOnce(() => pending.promise);
  const first = cache.readRecords(request);
  await flushPromises();
  wall += 20_000;
  monotonic += 20_000;
  pending.resolve(usagePage(request));
  await first;
  wall += 9000;
  monotonic += 9000;
  await cache.readRecords(request);
  expect(count("list_usage_records")).toBe(1);
  wall += 1001;
  monotonic += 1001;
  await cache.readRecords(request);
  expect(count("list_usage_records")).toBe(2);
  wall -= 60_000;
  monotonic += USAGE_CACHE_TTL_MS + 1;
  await cache.readRecords(request);
  expect(count("list_usage_records")).toBe(3);
  wall += USAGE_CACHE_TTL_MS + 1;
  await cache.readRecords(request);
  expect(count("list_usage_records")).toBe(4);
});

it("isolates record query dimensions while summary ignores native-unsupported outcome and cursor", async () => {
  const cache = useUsageSessionStore();
  const request = query();
  const variants = [
    request,
    { ...request, api_key_id: "A".repeat(26) },
    { ...request, ...dateRange(7) },
    { ...request, timezone: "Asia/Shanghai" },
    { ...request, outcome: "failed" },
    { ...request, cursor: "demo-next" },
  ];
  for (const variant of variants) await cache.readRecords(variant);
  await cache.readRecords(request);
  expect(count("list_usage_records")).toBe(6);
  await cache.readSummary(request);
  await cache.readSummary({
    ...request,
    outcome: "failed",
    cursor: "demo-next",
  });
  expect(count("read_usage_summary")).toBe(1);
  const changed = bootstrap("synthetic-account-a", 2);
  changed.connections[0]!.revision++;
  useOrbitStore().acceptState(changed);
  expect(await cache.readRecords(request)).toBeUndefined();
  await cache.readRecords(query());
  expect(count("list_usage_records")).toBe(7);
});

it("does not cache failed reads and preserves the last success when a force refresh fails", async () => {
  const cache = useUsageSessionStore();
  const request = query();
  bridge.call.mockRejectedValueOnce(new Error("private failure"));
  await expect(cache.readRecords(request)).rejects.toThrow();
  expect(cache.peekRecords(request)).toBeUndefined();
  const previous = await cache.readRecords(request);
  bridge.call.mockRejectedValueOnce(new Error("another private failure"));
  await expect(cache.readRecords(request, true)).rejects.toThrow();
  expect(cache.peekRecords(request)).toBe(previous);
  expect(count("list_usage_records")).toBe(3);
});

it.each(["expired", "logged_out", "account", "source"] as const)(
  "clears completed and pending data after %s even if the old account returns",
  async (change) => {
    const cache = useUsageSessionStore();
    const request = query();
    await cache.readRecords(request);
    const pending = deferred<ReturnType<typeof usagePage>>();
    bridge.call.mockImplementationOnce(() => pending.promise);
    const reading = cache.readRecords(request, true);
    await flushPromises();
    const state = bootstrap(
      change === "account" ? "other-account" : "synthetic-account-a",
      2,
    );
    if (change === "expired" || change === "logged_out")
      state.session.status = change;
    if (change === "source")
      state.source = state.source === "synthetic" ? "local" : "synthetic";
    useOrbitStore().acceptState(state);
    useOrbitStore().acceptState(bootstrap("synthetic-account-a", 3));
    pending.resolve(usagePage(request));
    expect(await reading).toBeUndefined();
    expect(cache.peekRecords(query())).toBeUndefined();
    await cache.readRecords(query());
    expect(count("list_usage_records")).toBe(3);
  },
);

it("retains the same actor's data through refreshing while pausing new network reads", async () => {
  const cache = useUsageSessionStore();
  const request = query();
  const previous = await cache.readRecords(request);
  const refreshing = bootstrap("synthetic-account-a", 2);
  refreshing.session.status = "refreshing";
  useOrbitStore().acceptState(refreshing);
  expect(cache.peekRecords(request)).toBe(previous);
  expect(await cache.readRecords(request, true)).toBeUndefined();
  expect(count("list_usage_records")).toBe(1);
  useOrbitStore().acceptState(bootstrap("synthetic-account-a", 3));
  expect(await cache.readRecords(request)).toBe(previous);
  expect(count("list_usage_records")).toBe(1);
});

it("bounds record pages independently from summary snapshots and serializable Pinia state", async () => {
  const cache = useUsageSessionStore();
  const request = query();
  await cache.readSummary(request);
  for (let page = 0; page <= USAGE_RECORDS_CACHE_LIMIT; page++)
    await cache.readRecords({ ...request, cursor: `page-${page}` });
  expect(cache.peekRecords({ ...request, cursor: "page-0" })).toBeUndefined();
  expect(
    cache.peekRecords({
      ...request,
      cursor: `page-${USAGE_RECORDS_CACHE_LIMIT}`,
    }),
  ).toBeDefined();
  expect(cache.peekSummary(request)).toBeDefined();
  expect(JSON.stringify(cache.$state)).toBe("{}");
});
