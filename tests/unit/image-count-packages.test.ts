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
import { useOrbitStore } from "../../src/stores/orbit";
import { bootstrap } from "../fixtures";
import { pricedImageModel, tariff } from "../image-pricing-fixtures";
import SessionPackageStatus from "../../src/components/SessionPackageStatus.vue";
import UsagePackageConsumption from "../../src/components/UsagePackageConsumption.vue";
import ImagePricingSummary from "../../src/components/ImagePricingSummary.vue";
import {
  packageMultiImageStreaming,
  supportedSessionPackage,
} from "../../src/shared/session-packages";
import type { SessionPackageStatusView } from "../../src/shared/contracts";
import type { PackageConsumption } from "../../src/shared/usage";
import fixture from "../contracts/image-count-packages.json";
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
function row() {
  const projection = structuredClone(
    fixture.projection,
  ) as unknown as SessionPackageStatusView;
  projection.remaining_tokens = null;
  projection.remaining_amount = null;
  projection.reserved_tokens = 0;
  projection.reserved_amount = {
    amount: "0.00000000",
    currency: "USD",
    status: "known",
  };
  return projection;
}
it("shows delivered counts and no monetary-budget spending while retaining actual nonzero public Token prices", async () => {
  const store = useOrbitStore();
  const state = bootstrap();
  const projection = row();
  state.session.account!.session_packages = [projection];
  state.session.account!.session_package_scope = "member:count-fixture";
  state.session.account!.session_package_freshness = {
    captured_at: new Date().toISOString(),
    expires_at: new Date(Date.now() + 30000).toISOString(),
    refresh_after_ms: 30000,
  };
  state.session.account!.wallet = {
    amount: "0.00000000",
    currency: "USD",
    status: "known",
  };
  const model = pricedImageModel();
  state.connections[0]!.api_key_id = projection.api_key_id;
  projection.models = [
    { id: model.id, slug: model.id, display_name: model.label },
  ];
  for (const profile of model.image_pricing) {
    profile.image_billing_mode = "image_tokens_v1";
    profile.pricing = tariff("image_tokens_v1", "8.00");
  }
  const price = structuredClone(model.sales_price);
  bridge.call.mockImplementation(async (command) =>
    command === "list_models" ? [model] : [],
  );
  store.acceptState(state);
  await flushPromises();
  const view = mount(SessionPackageStatus);
  expect(view.get("[data-package-budget-basis]").text()).toContain(
    "不消耗 Key 或子账户金额预算",
  );
  expect(view.text()).toContain("5");
  expect(view.get("[data-package-review]").text()).not.toContain("Token");
  expect(store.models[0]!.image_billing_mode).toBe("image_tokens_v1");
  expect(store.models[0]!.sales_price).toEqual(price);
  expect(store.models[0]!.sales_price!.rates[0]!.unit_price).toBe("8.00");
  const publicPrice = mount(ImagePricingSummary, {
    props: { model: store.models[0]!, scenario: "advanced", count: 4 },
  });
  expect(publicPrice.text()).toContain("Token");
  expect(store.account!.wallet!.amount).toBe("0.00000000");
  view.unmount();
  publicPrice.unmount();
});
it("keeps the count-only contract closed and never borrows indexed image-stream capabilities", () => {
  const projection = row();
  expect(supportedSessionPackage(projection)).toBe(true);
  expect(
    packageMultiImageStreaming(
      [projection],
      projection.api_key_id,
      projection.models![0]!.slug,
    ),
  ).toBe(false);
  projection.models![0]!.image_stream_identity_contract = "indexed-finals-v1";
  expect(
    packageMultiImageStreaming(
      [projection],
      projection.api_key_id,
      projection.models![0]!.slug,
    ),
  ).toBe(true);
  for (const update of [
    { kind: "tokens" },
    { budget_basis: null },
    { contract: "session-packages-v2" },
    { contract: "image-count-packages-v2" },
  ])
    expect(
      supportedSessionPackage({
        ...projection,
        ...update,
      } as SessionPackageStatusView),
    ).toBe(false);
});
it("keeps missing actual Tokens, image slots, zero wallet and no budget debit separate without inventing a sale value", () => {
  const fact: PackageConsumption = {
    state: "review",
    order_id: "original-count-order",
    kind: "images",
    budget_basis: "image_count_only_v1",
    tokens: null,
    amount: "0.00000000",
    currency: "CNY",
    wallet_charge: "0.00000000",
    image_tier: "advanced",
    images: { requested: 4, delivered: 2, failed: 1, unknown: 1 },
    reserved: { tokens: 0, amount: "0.00000000", images: 1 },
  };
  const view = mount(UsagePackageConsumption, { props: { consumption: fact } });
  expect(view.get("[data-consumption-budget-basis]").text()).toContain(
    "不消耗",
  );
  expect(view.text()).not.toContain("调用计价值");
  expect(view.text()).toContain("交付成品 2");
  expect(view.text()).toContain("交付待核对 1");
  expect(view.text()).toContain("钱包实扣 · CNY 0");
  expect(view.get("[data-consumption-phase=reserved]").text()).not.toContain(
    "CNY 0",
  );
  expect(view.text()).toContain("未知");
  view.unmount();
});

it.each(["settled", "review"] as const)(
  "keeps zero released and review image counts in image units for %s observations",
  (state) => {
    const missing = state === "review";
    const fact: PackageConsumption = {
      state,
      order_id: "zero-phase-image-order",
      kind: "images",
      budget_basis: "image_count_only_v1",
      tokens: missing ? null : 60,
      amount: "0.00000000",
      currency: "CNY",
      wallet_charge: "0.00000000",
      image_tier: "advanced",
      images: {
        requested: 1,
        delivered: missing ? 0 : 1,
        failed: 0,
        unknown: missing ? 1 : 0,
      },
      released: { tokens: 0, amount: "0.00000000", images: 0 },
      review: { tokens: 0, amount: "0.00000000", images: 0 },
    };
    const view = mount(UsagePackageConsumption, {
      props: { consumption: fact },
    });
    for (const phase of ["released", "review"]) {
      const text = view.get(`[data-consumption-phase=${phase}]`).text();
      expect(text).toContain("0 张");
      expect(text).not.toContain("Token");
    }
    expect(view.text()).not.toContain("调用计价值");
    expect(view.text()).toContain("钱包实扣 · CNY 0");
    view.unmount();
  },
);

it("retains the recorded sale value for legacy image packages without the count-only basis", () => {
  const consumption: PackageConsumption = {
    state: "settled",
    order_id: "legacy-image-order",
    kind: "images",
    tokens: 60,
    amount: "0.12500000",
    currency: "CNY",
    wallet_charge: "0.00000000",
    image_tier: "standard",
    images: { requested: 1, delivered: 1, failed: 0, unknown: 0 },
  };
  const view = mount(UsagePackageConsumption, { props: { consumption } });
  expect(view.text()).toContain("调用计价值 · CNY 0.125");
  expect(view.text()).toContain("钱包实扣 · CNY 0");
  expect(view.find("[data-consumption-budget-basis]").exists()).toBe(false);
  view.unmount();
});
