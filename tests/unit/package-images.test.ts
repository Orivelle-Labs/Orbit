import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises, mount } from "@vue/test-utils";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
  subscribeImageInputs: vi.fn(async () => () => {}),
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import { useOrbitStore } from "../../src/stores/orbit";
import ImagesPage from "../../src/pages/ImagesPage.vue";
import { bootstrap, imageModel, orbitSelectStub, task } from "../fixtures";
beforeEach(() => {
  setActivePinia(createPinia());
  bridge.call
    .mockReset()
    .mockImplementation(async (command) =>
      command === "list_models" ? [imageModel()] : [],
    );
});
afterEach(() => useOrbitStore().dispose());
it("shows three saved final images from a four-image generation without claiming a fourth result, changing balance or replaying", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  state.session.account!.wallet = {
    amount: "0.00000000",
    currency: "CNY",
    status: "known",
  };
  const partial = task("partially_completed");
  partial.parameters.n = 4;
  partial.image_ids = ["final-1", "final-2", "final-3"];
  state.tasks = [partial];
  state.image_history = partial.image_ids.map((id) => ({
    id,
    task_id: partial.id,
    account_id: partial.account_id,
    created_at: "2026-11-29T00:00:00Z",
    requested_model: partial.requested_model,
    observed_model: null,
    mime: "image/png",
    width: 16,
    height: 16,
    bytes: 100,
    preview_url: null,
  }));
  store.acceptState(state);
  store.imagePreviewTaskId = partial.id;
  await flushPromises();
  const page = mount(ImagesPage, {
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  await flushPromises();
  expect(page.get("[data-image-partial-results]").text()).toContain("3/4");
  expect(page.text()).toContain("已保存部分结果，其余以平台记录为准");
  expect(page.findAll(".result-card")).toHaveLength(3);
  expect(store.ready).toBe(true);
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  expect(
    bridge.call.mock.calls.some(([command]) => command === "create_image_task"),
  ).toBe(false);
  store.acceptState(bootstrap("different-account", 2));
  store.acceptTask(partial);
  await flushPromises();
  expect(page.findAll(".result-card")).toHaveLength(0);
  page.unmount();
});

import { pricedImageModel } from "../image-pricing-fixtures";
import type { BootstrapView, HistoryImage } from "../../src/shared/contracts";
import capturedExclusive from "../contracts/package-status-v3.json";
import type { ExclusiveAccountView } from "../../src/shared/contracts";

function packageSnapshot(revision = 1, contract?: "indexed-finals-v1") {
  const value = bootstrap("synthetic-account-a", revision);
  value.connections[0]!.api_key_id = "bound-key";
  const account = value.session.account!;
  account.wallet = { amount: "0.00000000", currency: "CNY", status: "known" };
  account.session_package_scope =
    "member:synthetic-account-a:keys:bound-package";
  account.session_package_freshness = {
    captured_at: new Date().toISOString(),
    expires_at: new Date(Date.now() + 30_000).toISOString(),
    refresh_after_ms: 30_000,
  };
  account.session_packages = [
    {
      contract: "session-packages-v2",
      api_key_id: "bound-key",
      binding_revision: 1,
      order_id: "image-package",
      name: "Synthetic image package",
      state: "active",
      kind: "images",
      starts_at: "2026-11-29T00:00:00Z",
      ends_at: "2026-12-01T00:00:00Z",
      remaining_tokens: null,
      remaining_amount: null,
      reserved_tokens: 0,
      reserved_amount: null,
      concurrency: null,
      rpm: null,
      payg_fallback: false,
      reason: "active",
      next_step: "使用所购档位。",
      retry_at: null,
      models: [
        {
          id: "model-1",
          slug: "priced-image",
          display_name: "Synthetic image model",
          image_stream_identity_contract: contract,
        },
      ],
      images: {
        standard: { limit: 20, consumed: 0, reserved: 0, remaining: 20 },
        advanced: { limit: 20, consumed: 0, reserved: 0, remaining: 20 },
      },
      review: { generations: 0, tokens: 0, images: 0 },
      chain: {
        id: "image-package",
        current_order_id: "image-package",
        pending: [],
      },
    },
  ];
  return value;
}
async function composer(value: BootstrapView) {
  bridge.call.mockImplementation(async (command) =>
    command === "list_models" ? [pricedImageModel()] : null,
  );
  const store = useOrbitStore();
  store.acceptState(value);
  await flushPromises();
  const page = mount(ImagesPage, {
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  await flushPromises();
  await page.get("#image-model").setValue("priced-image");
  await page.get("#image-prompt").setValue("Synthetic package stream request");
  await page.get(".advanced-trigger").trigger("click");
  await page.get("#image-n").setValue("4");
  await page.get("#image-stream").setValue(true);
  return { store, page };
}

// Funding is chosen by the server. Exercise opposite fallback preferences
// and both identity formats here, plus active and expired orders in E2E.
it.each([
  ["active with indexed finals", "active", false, "indexed-finals-v1"],
  ["exhausted with continuation", "exhausted", true, undefined],
  ["sharing revoked", "unavailable", false, undefined],
] as const)(
  "submits %s for authoritative per-request funding and streaming admission",
  async (_label, state, fallback, identity) => {
    const value = packageSnapshot(1, identity);
    const row = value.session.account!.session_packages![0]!;
    row.state = state;
    row.payg_fallback = fallback;
    const { page } = await composer(value);
    expect(page.find("[data-package-stream-support]").exists()).toBe(false);
    expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
    await page.get("form").trigger("submit");
    await flushPromises();
    const requests = bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    );
    expect(requests).toHaveLength(1);
    expect(requests[0]?.[1]).toMatchObject({
      parameters: { n: 4, stream: true },
    });
    for (const field of [
      "package_consumption",
      "package_id",
      "funding",
      "payg_fallback",
      "price",
    ])
      expect(Object.hasOwn(requests[0]![1], field)).toBe(false);
    page.unmount();
  },
);

it("keeps wallet, exclusive, multi JSON and single SSE parameters on the actual server-authorized path", async () => {
  const value = packageSnapshot();
  value.connections[0]!.api_key_id = "wallet-key";
  const { store, page } = await composer(value);
  await page.get("form").trigger("submit");
  await flushPromises();
  const exclusive = packageSnapshot(2);
  const row = exclusive.session.account!.session_packages![0]!;
  const captured = capturedExclusive.active.session_packages[0]!;
  Object.assign(row, {
    contract: "session-packages-v3",
    kind: "exclusive_account",
    starts_at: captured.starts_at,
    ends_at: captured.ends_at,
    images: null,
    review: null,
    chain: null,
    exclusive: structuredClone(captured.exclusive) as ExclusiveAccountView,
  });
  store.acceptState(exclusive);
  await flushPromises();
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  await page.get("#image-stream").setValue(false);
  await page.get("form").trigger("submit");
  await flushPromises();
  await page.get("#image-n").setValue("1");
  await page.get("#image-stream").setValue(true);
  await page.get("form").trigger("submit");
  await flushPromises();
  const requests = bridge.call.mock.calls.filter(
    ([command]) => command === "create_image_task",
  );
  expect(requests).toHaveLength(4);
  expect(requests.map(([, payload]) => payload.parameters)).toEqual([
    expect.objectContaining({ n: 4, stream: true }),
    expect.objectContaining({ n: 4, stream: true }),
    expect.objectContaining({ n: 4, stream: false }),
    expect.objectContaining({ n: 1, stream: true }),
  ]);
  expect(store.activeConnection!.api_key_id).toBe("bound-key");
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  expect(store.sessionPackages[0]!.payg_fallback).toBe(false);
  page.unmount();
});

it("retains authoritative rejection without changing stream parameters, switching funding or resending", async () => {
  const { store, page } = await composer(packageSnapshot());
  bridge.call.mockImplementation(async (command) => {
    if (command === "create_image_task")
      throw {
        code: "session_package_image_stream_identity_unavailable",
        message: "Identity unavailable",
        recoverable: false,
      };
    return null;
  });
  await page.get("form").trigger("submit");
  await flushPromises();
  expect(
    bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    ),
  ).toHaveLength(1);
  expect(page.get("#image-stream").element).toHaveProperty("checked", true);
  expect(page.get("#image-n").element).toHaveProperty("value", "4");
  expect(store.state.tasks).toHaveLength(0);
  expect(store.activeConnection!.api_key_id).toBe("bound-key");
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  page.unmount();
});

it.each(["key", "account"])(
  "ignores a delayed task acknowledgement after a %s switch",
  async (change) => {
    const { store, page } = await composer(packageSnapshot());
    let finish!: (value: ReturnType<typeof task>) => void;
    bridge.call.mockImplementation(async (command) =>
      command === "create_image_task"
        ? await new Promise<ReturnType<typeof task>>((resolve) => {
            finish = resolve;
          })
        : command === "list_models"
          ? [pricedImageModel()]
          : null,
    );
    await page.get("form").trigger("submit");
    await flushPromises();
    const actor =
      change === "account" ? "different-account" : "synthetic-account-a";
    const changed = bootstrap(actor, 2);
    changed.connections[0]!.api_key_id = "different-wallet-key";
    changed.connections[0]!.revision = 2;
    changed.connections[0]!.credential_revision = "different-credential";
    store.acceptState(changed);
    await flushPromises();
    finish(task("waiting"));
    await flushPromises();
    expect(store.activeConnection!.api_key_id).toBe("different-wallet-key");
    expect(store.account!.id).toBe(actor);
    expect(store.sessionPackages).toHaveLength(0);
    expect(store.state.tasks).toHaveLength(0);
    expect(store.imagePreviewTaskId).toBeNull();
    expect(
      bridge.call.mock.calls.filter(
        ([command]) => command === "create_image_task",
      ),
    ).toHaveLength(1);
    page.unmount();
  },
);

it("loads task and gallery pages independently without double-counting related rows or resetting on unrelated state", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  const older = {
    ...task("partially_completed"),
    id: "older",
    image_ids: ["one", "two"],
    parameters: { n: 3 },
  };
  const image = (id: string): HistoryImage => ({
    id,
    task_id: older.id,
    account_id: older.account_id,
    created_at: "2026-12-16T12:00:00Z",
    requested_model: older.requested_model,
    observed_model: null,
    mime: "image/png",
    width: 16,
    height: 16,
    bytes: 100,
    preview_url: null,
  });
  state.tasks = [task("failed")];
  state.image_history = [image("one")];
  state.image_page = {
    key: "version",
    next_tasks: "30",
    next_images: "20",
    related_tasks: [older],
    related_images: [image("two")],
  };
  store.acceptState(state);
  bridge.call.mockImplementation(async (name, request) => {
    if (name !== "list_image_history") return [];
    expect(request.key).toBe("version");
    const tasks = request.kind === "tasks";
    expect(request.cursor).toBe(tasks ? "30" : "20");
    return {
      tasks: tasks ? [older, { ...task("failed"), id: "last" }] : [],
      image_history: tasks ? [] : [image("two")],
      image_page: {
        key: "version",
        next_tasks: null,
        next_images: null,
        related_tasks: tasks ? [] : [older],
        related_images: [image("one")],
      },
    };
  });
  const page = mount(ImagesPage, {
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  await flushPromises();
  expect(store.imagePreviewTask).toBeNull();
  expect(store.history.map((row) => row.id)).toEqual(["one"]);
  await page.get(".image-result .image-page-more").trigger("click");
  await flushPromises();
  expect(store.tasks.map((row) => row.id)).toEqual([
    "synthetic-task",
    "older",
    "last",
  ]);
  expect(store.nextTasks).toBeNull();
  expect(store.nextImages).toBe("20");
  await page.get("#image-task").setValue(older.id);
  expect(page.get("[data-image-partial-results]").text()).toContain("2/3");
  expect(page.findAll(".result-card")).toHaveLength(2);
  await page.findAll('[role="tab"]')[1]!.trigger("mousedown", { button: 0 });
  await flushPromises();
  await page.get(".history-content .image-page-more").trigger("click");
  await flushPromises();
  expect(page.findAll(".history-card")).toHaveLength(2);
  expect(store.nextImages).toBeNull();
  expect(store.taskImages).toHaveLength(2);
  store.acceptState({ ...state, state_revision: 2 });
  expect(store.history.map((row) => row.id)).toEqual(["one", "two"]);
  store.acceptState({
    ...state,
    state_revision: 3,
    image_page: { ...state.image_page, key: "changed" },
  });
  expect(store.history.map((row) => row.id)).toEqual(["one"]);
  expect(store.nextTasks).toBe("30");
  page.unmount();
});

it("discards late pages after an account switch and coalesces overlapping loads", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  state.image_page.key = "initial";
  state.image_page.next_tasks = "99";
  store.acceptState(state);
  let finish!: (value: unknown) => void;
  bridge.call.mockImplementation((name) =>
    name === "list_image_history"
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : Promise.resolve([]),
  );
  const pending = store.loadImagePage("tasks");
  await store.loadImagePage("tasks");
  expect(
    bridge.call.mock.calls.filter(([name]) => name === "list_image_history"),
  ).toHaveLength(1);
  store.acceptState(bootstrap("other", 2));
  store.acceptState({ ...state, state_revision: 3 });
  finish({
    tasks: [task("failed")],
    image_history: [],
    image_page: { ...state.image_page, next_tasks: null },
  });
  await pending;
  expect(store.tasks).toHaveLength(0);
  expect(store.nextTasks).toBe("99");
});

it("keeps failed requests selectable while restoring only work that needs recovery", () => {
  const store = useOrbitStore();
  const failed = task("failed");
  const pending = { ...task("unconfirmed"), id: "pending" };
  const save = { ...task("save_failed"), id: "save" };
  const running = { ...task("waiting"), id: "running" };
  const state = bootstrap();
  state.tasks = [failed];
  store.acceptState(structuredClone(state));
  expect(store.imagePreviewTask).toBeNull();
  expect(store.imageTasksToReview).toEqual([failed]);
  for (const next of [pending, save, running]) {
    state.tasks.push(next);
    state.state_revision++;
    store.acceptState(structuredClone(state));
    expect(store.imagePreviewTask?.id).toBe(next.id);
  }
  expect(store.imageTasksToReview).toContainEqual(failed);
});

it("shows a platform success without inventing a local image or retaining the unconfirmed warning", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  const unresolved = task("unconfirmed");
  unresolved.error = {
    code: "result_unconfirmed",
    message: "",
    retryable: false,
  };
  state.tasks = [unresolved];
  store.acceptState(state);
  const page = mount(ImagesPage, {
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  await flushPromises();
  expect(page.get(".task-header").text()).toContain("结果待确认");
  const updated = structuredClone(state);
  updated.state_revision++;
  Object.assign(updated.tasks[0]!, {
    result_state: "confirmed",
    outcome: "succeeded",
    charge_state: "charged",
  });
  store.acceptState(updated);
  await flushPromises();
  expect(page.get(".task-header").text()).toContain("本机没有成品");
  expect(page.get(".image-task-status").text()).toContain("已保存成品 · 0/1");
  expect(page.get(".image-task-status").text()).toContain("平台结果 · 成功");
  expect(page.get(".image-task-status").text()).toContain("费用状态 · 已结算");
  expect(page.text()).not.toContain("结果待确认");
  expect(page.text()).not.toContain("取消本地等待");
  expect(page.text()).not.toContain("重试本地保存");
  expect(page.findAll(".result-card")).toHaveLength(0);
  page.unmount();
});

it("opens either failed save by ID and never resubmits a paid request to recover a staged file", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  const recent = task("save_failed");
  const old = task("unconfirmed");
  Object.assign(old, {
    id: "bfe13537-d5a3-418c-a953-a94e463930f3",
    local_save_available: true,
    image_ids: ["staged"],
    result_state: "confirmed",
    outcome: "succeeded",
    charge_state: "recorded",
  });
  state.tasks = [recent, old];
  store.acceptState(state);
  store.imagePreviewTaskId = recent.id;
  await flushPromises();
  const page = mount(ImagesPage, {
    global: { stubs: { OrbitSelect: orbitSelectStub } },
  });
  const finished = structuredClone(state);
  finished.state_revision++;
  Object.assign(finished.tasks[1]!, {
    state: "completed",
    local_save_available: false,
  });
  finished.image_history.push({
    id: "staged",
    task_id: old.id,
    account_id: old.account_id,
    created_at: new Date().toISOString(),
    requested_model: old.requested_model,
    observed_model: null,
    mime: "image/png",
    width: 16,
    height: 16,
    bytes: 10,
    preview_url: null,
  });
  bridge.call.mockImplementation(async (command) => {
    if (command === "retry_local_save") return finished.tasks[1]!;
    if (command === "bootstrap") return finished;
    throw new Error("Unexpected network request");
  });
  await page.get("#image-task").setValue(old.id);
  await flushPromises();
  expect(store.imagePreviewTask?.id).toBe(old.id);
  expect(page.get(".image-task-status").text()).toContain("0/1");
  expect(page.get(".image-task-status").text()).toContain("已记录费用分项");
  expect(page.get(".task-header").text()).toContain("等待本地保存");
  expect(page.get(".generate-button").text()).toContain("新请求");
  await page.get(".task-actions .primary").trigger("click");
  await flushPromises();
  expect(bridge.call).toHaveBeenCalledWith("retry_local_save", {
    task_id: old.id,
  });
  expect(bridge.call.mock.calls.map(([command]) => command)).toEqual([
    "list_models",
    "retry_local_save",
    "bootstrap",
  ]);
  expect(page.get(".image-task-status").text()).toContain("1/1");
  expect(page.get(".task-header").text()).toContain("本地结果已保存");
  expect(page.findAll(".result-card")).toHaveLength(1);
  store.openImageTask(recent.id);
  await flushPromises();
  expect(store.imagePreviewTask?.id).toBe(recent.id);
  store.acceptState(bootstrap("unrelated-actor", 3));
  store.openImageTask(old.id);
  expect(store.imagePreviewTask).toBeNull();
  page.unmount();
});
