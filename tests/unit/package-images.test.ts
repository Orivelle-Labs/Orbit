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
import type { BootstrapView } from "../../src/shared/contracts";
import { packageMultiImageStreaming } from "../../src/shared/session-packages";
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

it("prevents unproven package multi-image streaming before invocation, preserving multi JSON and single SSE", async () => {
  const { store, page } = await composer(packageSnapshot());
  expect(page.get("[data-package-stream-support]").text()).toContain(
    "流式默认仅支持单张",
  );
  expect(page.get("#image-submit-reason").text()).toContain(
    "请关闭流式或改为单张",
  );
  expect(page.get(".generate-button").attributes("disabled")).toBeDefined();
  await page.get("form").trigger("submit");
  expect(
    bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    ),
  ).toHaveLength(0);
  await page.get("#image-stream").setValue(false);
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  expect(
    bridge.call.mock.calls.find(
      ([command]) => command === "create_image_task",
    )?.[1],
  ).toMatchObject({ parameters: { n: 4, stream: false } });
  await page.get("#image-n").setValue("1");
  await page.get("#image-stream").setValue(true);
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  const requests = bridge.call.mock.calls.filter(
    ([command]) => command === "create_image_task",
  );
  expect(requests).toHaveLength(2);
  expect(requests[1]?.[1]).toMatchObject({
    parameters: { n: 1, stream: true },
  });
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  expect(
    requests.every(
      ([, payload]) =>
        !Object.hasOwn(payload, "package_consumption") &&
        !Object.hasOwn(payload, "price"),
    ),
  ).toBe(true);
  page.unmount();
});

it("uses only fresh matching-model indexed attestation and never infers an effective wallet from continuation settings", async () => {
  const { store, page } = await composer(
    packageSnapshot(1, "indexed-finals-v1"),
  );
  expect(page.get("[data-package-stream-support]").text()).toContain(
    "支持多张流式成品",
  );
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  expect(
    bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    ),
  ).toHaveLength(1);
  const unknown = packageSnapshot(2);
  const row = unknown.session.account!.session_packages![0]!;
  row.models![0]!.image_stream_identity_contract = "future-v9" as never;
  row.state = "expired";
  row.payg_fallback = true;
  store.acceptState(unknown);
  await flushPromises();
  expect(page.get(".generate-button").attributes("disabled")).toBeDefined();
  await page.get("form").trigger("submit");
  expect(
    bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    ),
  ).toHaveLength(1);
  const stale = packageSnapshot(3, "indexed-finals-v1");
  delete stale.session.account!.session_package_freshness;
  store.acceptState(stale);
  await flushPromises();
  expect(page.get(".generate-button").attributes("disabled")).toBeDefined();
  const rows = packageSnapshot().session.account!.session_packages!;
  expect(packageMultiImageStreaming(rows, "bound-key", "another-model")).toBe(
    false,
  );
  expect(packageMultiImageStreaming(rows, undefined, "priced-image")).toBe(
    false,
  );
  page.unmount();
});

it("keeps an unbound wallet Key's multi-image streaming path unchanged despite another account Key having a package", async () => {
  const value = packageSnapshot();
  value.connections[0]!.api_key_id = "wallet-key";
  const { page } = await composer(value);
  expect(page.find("[data-package-stream-support]").exists()).toBe(false);
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  expect(
    bridge.call.mock.calls.find(
      ([command]) => command === "create_image_task",
    )?.[1],
  ).toMatchObject({ parameters: { n: 4, stream: true } });
  page.unmount();
});

it("blocks exclusive-v1 multi-image SSE in the actual composer while retaining multi JSON, single SSE and the same Key", async () => {
  const state = packageSnapshot(1, "indexed-finals-v1");
  const row = state.session.account!.session_packages![0]!;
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
  const { store, page } = await composer(state);
  expect(page.get(".generate-button").attributes("disabled")).toBeDefined();
  expect(page.get("#image-submit-reason").text()).toContain(
    "请关闭流式或改为单张",
  );
  await page.get("form").trigger("submit");
  expect(
    bridge.call.mock.calls.filter(
      ([command]) => command === "create_image_task",
    ),
  ).toHaveLength(0);
  await page.get("#image-stream").setValue(false);
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  const first = bridge.call.mock.calls.filter(
    ([command]) => command === "create_image_task",
  );
  expect(first).toHaveLength(1);
  expect(first[0]![1]).toMatchObject({ parameters: { n: 4, stream: false } });
  await page.get("#image-n").setValue("1");
  await page.get("#image-stream").setValue(true);
  expect(page.get(".generate-button").attributes("disabled")).toBeUndefined();
  await page.get("form").trigger("submit");
  await flushPromises();
  const requests = bridge.call.mock.calls.filter(
    ([command]) => command === "create_image_task",
  );
  expect(requests).toHaveLength(2);
  expect(requests[1]![1]).toMatchObject({ parameters: { n: 1, stream: true } });
  expect(store.activeConnection!.api_key_id).toBe("bound-key");
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  expect(store.sessionPackages[0]!.payg_fallback).toBe(false);
  page.unmount();
});
