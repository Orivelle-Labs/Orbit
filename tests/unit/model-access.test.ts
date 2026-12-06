import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import AccessPage from "../../src/pages/AccessPage.vue";
import { useOrbitStore } from "../../src/stores/orbit";
import { CAPABILITIES, type ModelView } from "../../src/shared/contracts";
import { publicFailure } from "../../src/shared/bridge";
import {
  bootstrap,
  imageModel,
  orbitSelectStub,
  syntheticCodexModel,
} from "../fixtures";

let models: ModelView[];
let wrapper: VueWrapper | undefined;
beforeEach(async () => {
  setActivePinia(createPinia());
  const state = bootstrap();
  models = [];
  bridge.call.mockReset().mockImplementation(async (command) => {
    if (command === "list_models") return models;
    if (command === "bootstrap") return state;
    throw new Error(`Unexpected synthetic IPC: ${command}`);
  });
  useOrbitStore().acceptState(state);
  await flushPromises();
});
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
});
async function showAccess() {
  await useOrbitStore().loadModels();
  wrapper = mount(AccessPage, {
    global: { stubs: { ClientRow: true, OrbitSelect: orbitSelectStub } },
  });
  await flushPromises();
  return wrapper;
}

it("retains the account catalog across providers and exposes only compatible Claude mappings", async () => {
  const deepseek = {
    ...syntheticCodexModel("deepseek-text"),
    provider_id: "deepseek",
  };
  const anthropic = {
    ...syntheticCodexModel("claude-text"),
    provider_id: "anthropic",
    capabilities: [CAPABILITIES.messages],
  };
  const chat = {
    ...deepseek,
    id: "chat-only",
    capabilities: ["openai.chat_completions"],
  };
  const image = {
    ...imageModel("other-image"),
    provider_id: "other-image-provider",
  };
  const imageWithTextCategory = {
    ...imageModel("image-with-text-category"),
    category: "text" as const,
    capabilities: [
      CAPABILITIES.responses,
      CAPABILITIES.messages,
      CAPABILITIES.imageGeneration,
    ],
  };
  const unsupported = {
    ...deepseek,
    id: "unsupported",
    support_status: "unsupported" as const,
  };
  models = [
    deepseek,
    anthropic,
    chat,
    image,
    imageWithTextCategory,
    unsupported,
  ];
  const page = await showAccess();
  expect(useOrbitStore().models.map((model) => model.id)).toEqual(
    models.map((model) => model.id),
  );
  expect(useOrbitStore().imageModels.map((model) => model.id)).toEqual([
    image.id,
  ]);
  const options = page
    .get("#claude-sonnet")
    .findAll("option")
    .map((option) => option.attributes("value"));
  expect(options).toContain(deepseek.id);
  expect(options).toContain(anthropic.id);
  for (const excluded of [
    chat.id,
    image.id,
    imageWithTextCategory.id,
    unsupported.id,
  ])
    expect(options).not.toContain(excluded);
  await page.get("#claude-sonnet").setValue(deepseek.id);
  await page.get("#claude-opus").setValue(anthropic.id);
  await page.get("#claude-haiku").setValue(deepseek.id);
  expect(
    page.get<HTMLButtonElement>("#client-claude .button.primary").element
      .disabled,
  ).toBe(false);
  expect(
    page.get<HTMLButtonElement>("#client-codex .button.primary").element
      .disabled,
  ).toBe(false);
});

it("does not enable conversation access for image models with a stale text category", async () => {
  models = [
    {
      ...imageModel("image-only"),
      category: "text",
      capabilities: [
        CAPABILITIES.responses,
        CAPABILITIES.messages,
        CAPABILITIES.imageGeneration,
      ],
    },
  ];
  const page = await showAccess();
  expect(useOrbitStore().textModels).toEqual([]);
  for (const client of ["codex", "claude"])
    expect(
      page.get<HTMLButtonElement>(`#client-${client} .button.primary`).element
        .disabled,
    ).toBe(true);
});

it("disables Codex access after the account loses its only compatible Responses model", async () => {
  const allowed = {
    ...syntheticCodexModel("authorized-deepseek"),
    provider_id: "deepseek",
  };
  models = [allowed];
  const page = await showAccess();
  const button = page.get<HTMLButtonElement>("#client-codex .button.primary");
  expect(button.element.disabled).toBe(false);
  models = [
    {
      ...allowed,
      id: "messages-only",
      provider_id: "anthropic",
      capabilities: [CAPABILITIES.messages],
    },
  ];
  await useOrbitStore().loadModels();
  await flushPromises();
  expect(useOrbitStore().models.map((model) => model.id)).toEqual([
    "messages-only",
  ]);
  expect(button.element.disabled).toBe(true);
});

it("reports a failed model read without claiming that the account has no compatible models", async () => {
  bridge.call.mockRejectedValue(
    publicFailure({ code: "invalid_panel_response" }),
  );
  const page = await showAccess();
  for (const client of ["codex", "claude"]) {
    const hint = page.get(`#connect-reason-${client}`);
    expect(hint.text()).toBe("模型加载失败，请点击“刷新数据”重试。");
    expect(hint.text()).not.toContain("没有兼容模型");
    expect(
      page.get<HTMLButtonElement>(`#client-${client} .button.primary`).element
        .disabled,
    ).toBe(true);
  }
});

it("blocks stale model access after a failed refresh and recovers on the next successful read", async () => {
  models = [syntheticCodexModel()];
  const page = await showAccess();
  bridge.call.mockRejectedValueOnce(
    publicFailure({ code: "network_unavailable" }),
  );
  await useOrbitStore().loadModels({ silent: true });
  await flushPromises();
  expect(page.get("#connect-reason-codex").text()).toContain("模型加载失败");
  expect(
    page.get<HTMLButtonElement>("#client-codex .button.primary").element
      .disabled,
  ).toBe(true);
  await useOrbitStore().loadModels();
  await flushPromises();
  expect(page.find("#connect-reason-codex").exists()).toBe(false);
  expect(
    page.get<HTMLButtonElement>("#client-codex .button.primary").element
      .disabled,
  ).toBe(false);
});

it("reports no compatible models only after a successful empty catalog read", async () => {
  models = [];
  const page = await showAccess();
  for (const client of ["codex", "claude"])
    expect(page.get(`#connect-reason-${client}`).text()).toContain(
      "没有兼容模型",
    );
});

it("ignores a late catalog error from the previous account", async () => {
  models = [syntheticCodexModel()];
  const page = await showAccess();
  let reject!: (error: unknown) => void;
  bridge.call.mockImplementationOnce(
    () =>
      new Promise((_resolve, fail) => {
        reject = fail;
      }),
  );
  const previous = useOrbitStore().loadModels({ silent: true });
  useOrbitStore().acceptState(bootstrap("synthetic-account-b", 2));
  await flushPromises();
  reject(publicFailure({ code: "invalid_panel_response" }));
  await previous;
  await flushPromises();
  expect(page.find("#connect-reason-codex").exists()).toBe(false);
  expect(
    page.get<HTMLButtonElement>("#client-codex .button.primary").element
      .disabled,
  ).toBe(false);
});
