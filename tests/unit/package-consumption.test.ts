import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import PackageMoney from "../../src/components/PackageMoney.vue";
import UsagePackageConsumption from "../../src/components/UsagePackageConsumption.vue";
import { packageMoney } from "../../src/shared/session-packages";
import type { Money } from "../../src/shared/contracts";
import type { PackageConsumption } from "../../src/shared/usage";

function money(amount: string | null): Money {
  return {
    amount,
    currency: "CNY",
    status: amount === null ? "unknown" : "known",
  };
}
describe("package money component", () => {
  it.each([
    ["10.00000000", "CNY 10"],
    ["6.90000000", "CNY 6.9"],
    ["6.12345678", "≈CNY 6.1235"],
    ["0.00000001", "CNY <0.0001"],
    ["0.00010000", "CNY 0.0001"],
    ["0.00000000", "CNY 0"],
    ["-0.00000000", "CNY 0"],
    ["9007199254740993.12345678", "≈CNY 9,007,199,254,740,993.1235"],
  ])(
    "renders %s with four decimals at most while preserving its exact source string",
    async (raw, expected) => {
      const value = money(raw);
      const card = mount(PackageMoney, { props: { value } });
      expect(card.text()).toContain(expected);
      expect(card.attributes("title")).toBe(`CNY ${raw}`);
      expect(card.props("value")!.amount).toBe(raw);
      if (packageMoney(value).approximate) {
        await card.get("button").trigger("click");
        expect(card.get("[data-package-exact]").text()).toBe(`CNY ${raw}`);
      }
      card.unmount();
    },
  );
  it("keeps unknown and invalid amounts unknown", () => {
    for (const value of [null, money(null), money("NaN")]) {
      const card = mount(PackageMoney, { props: { value } });
      expect(card.text()).toBe("未知");
      expect(card.find("button").exists()).toBe(false);
      card.unmount();
    }
  });
});
function consumption(): PackageConsumption {
  return {
    state: "settled",
    order_id: "original-order",
    name: "已购周期 Token 包",
    kind: "periodic_tokens",
    tokens: 31,
    amount: "0.12345678",
    currency: "CNY",
    wallet_charge: "0.00000000",
    period_id: "original-period",
    window: {
      id: "original-window",
      index: 1,
      starts_at: "2026-11-29T00:10:00Z",
      ends_at: "2026-11-29T00:20:00Z",
    },
    reserved: { tokens: 100, amount: "1.00000000", images: 0 },
    released: { tokens: 69, amount: "0.87654322", images: 0 },
    review: { tokens: 0, amount: "0.00000000", images: 0 },
  };
}
describe("actual package usage component", () => {
  it("shows frozen exclusive name and assignment facts without exposing order ids, duplicating wallet charges or inventing reservations", () => {
    const fact: PackageConsumption = {
      state: "settled",
      order_id: "original-exclusive-order",
      name: "已购限时独享账号",
      kind: "exclusive_account",
      assignment_revision: 2,
      tokens: 150,
      amount: "0.15000000",
      currency: "USD",
      wallet_charge: "0.00000000",
    };
    const card = mount(UsagePackageConsumption, {
      props: { consumption: fact },
    });
    expect(card.text()).not.toContain("original-exclusive-order");
    expect(card.get("[data-consumption-name]").text()).toContain(
      "已购限时独享账号",
    );
    expect(card.get("[data-consumption-assignment]").text()).toContain("2");
    expect(card.text()).toContain("150 Token");
    expect(card.text()).toContain("USD 0.15");
    expect(card.text()).not.toContain("钱包实扣");
    expect(card.props("consumption").wallet_charge).toBe("0.00000000");
    expect(card.find("[data-consumption-phase]").exists()).toBe(false);
    card.unmount();
    const unverified = mount(UsagePackageConsumption, {
      props: { consumption: { ...fact, assignment_revision: undefined } },
    });
    expect(unverified.text()).not.toContain("original-exclusive-order");
    expect(unverified.text()).toContain("未知");
    unverified.unmount();
  });
  it("keeps original period attribution internal while showing its frozen name, friendly window and actual usage once", () => {
    const card = mount(UsagePackageConsumption, {
      props: { consumption: consumption() },
    });
    expect(card.text()).not.toContain("original-period");
    expect(card.props("consumption").period_id).toBe("original-period");
    expect(card.get("[data-consumption-name]").text()).toContain(
      "已购周期 Token 包",
    );
    expect(card.get("[data-consumption-window]").text()).toContain(
      "短窗 Token · 2",
    );
    expect(card.text()).toContain("31 Token");
    expect(card.text()).not.toContain("62 Token");
    expect(card.text()).not.toContain("钱包实扣");
    expect(card.props("consumption").wallet_charge).toBe("0.00000000");
    expect(card.text()).toContain("≈CNY 0.1235");
    expect(card.get('[data-consumption-phase="released"]').text()).toContain(
      "69 Token",
    );
    card.unmount();
  });
  it("shows mixed delivered, confirmed failures and unknown image slots with independent hold release and review", () => {
    const fact = consumption();
    Object.assign(fact, {
      kind: "images",
      state: "review",
      period_id: null,
      window: null,
      image_tier: "advanced",
      tokens: null,
      images: { requested: 4, delivered: 2, failed: 1, unknown: 1 },
      reserved: { tokens: 0, amount: "0.4", images: 4 },
      released: { tokens: 0, amount: "0.1", images: 1 },
      review: { tokens: 0, amount: "0.1", images: 1 },
    });
    const card = mount(UsagePackageConsumption, {
      props: { consumption: fact },
    });
    expect(card.get("[data-consumption-tier]").text()).toBe("高级档图片");
    expect(card.text()).toContain("交付成品 2");
    expect(card.text()).toContain("已确认失败 1");
    expect(card.text()).toContain("交付待核对 1");
    expect(card.get('[data-consumption-phase="review"]').text()).toContain(
      "1 张",
    );
    card.unmount();
  });
  it("does not invent a legacy reservation or expose unknown future package variants", () => {
    const legacy = consumption();
    delete legacy.reserved;
    const card = mount(UsagePackageConsumption, {
      props: { consumption: legacy },
    });
    expect(card.get('[data-consumption-phase="reserved"]').text()).toContain(
      "未知",
    );
    card.unmount();
    const unknown = mount(UsagePackageConsumption, {
      props: { consumption: { ...consumption(), kind: "future" as never } },
    });
    expect(unknown.text()).not.toContain("original-order");
    expect(unknown.text()).toContain("未知");
    unknown.unmount();
  });
});
