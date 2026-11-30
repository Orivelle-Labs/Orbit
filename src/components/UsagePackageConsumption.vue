<script setup lang="ts">
import { computed } from "vue";
import { t } from "../shared/i18n";
import { formatUpdatedAt } from "../shared/format";
import type { PackageConsumption } from "../shared/usage";
import type { Money } from "../shared/contracts";
import PackageMoney from "./PackageMoney.vue";
const props = defineProps<{ consumption: PackageConsumption }>();
const supported = computed(
  () =>
    [
      "tokens",
      "amount",
      "rate",
      "periodic_tokens",
      "images",
      "exclusive_account",
    ].includes(props.consumption.kind) &&
    ["settled", "released", "review"].includes(props.consumption.state) &&
    (!props.consumption.budget_basis ||
      (props.consumption.kind === "images" &&
        props.consumption.budget_basis === "image_count_only_v1")),
);
const countOnly = computed(
  () =>
    props.consumption.kind === "images" &&
    props.consumption.budget_basis === "image_count_only_v1",
);
function money(amount: string | null): Money {
  return {
    amount,
    currency: props.consumption.currency,
    status: amount === null ? "unknown" : "known",
  };
}
function number(value: number | null | undefined) {
  return value == null || !Number.isSafeInteger(value) || value < 0
    ? t("common.unknown")
    : value.toLocaleString();
}
</script>
<template>
  <div class="field-hint" data-package-consumption>
    <strong>{{ t("packages.consumption") }}</strong>
    <template v-if="supported">
      <p>
        {{ t("packages.order") }} · {{ consumption.order_id }} ·
        {{
          t(
            consumption.state === "settled"
              ? "packages.settled"
              : consumption.state === "released"
                ? "packages.released"
                : "packages.review",
          )
        }}
      </p>
      <p v-if="consumption.period_id" data-consumption-period>
        {{ t("packages.period") }} · {{ consumption.period_id }}
      </p>
      <p
        v-if="consumption.kind === 'exclusive_account'"
        data-consumption-exclusive
      >
        {{ t("exclusive.order") }} · {{ t("exclusive.assignment") }}
        {{ number(consumption.assignment_revision) }}
      </p>
      <p v-if="countOnly" data-consumption-count-only>
        {{ t("packages.countOnly") }}
      </p>
      <p v-if="consumption.window" data-consumption-window>
        {{ t("packages.window") }} · {{ consumption.window.index + 1 }} ·
        {{ formatUpdatedAt(consumption.window.starts_at) }} —
        {{ formatUpdatedAt(consumption.window.ends_at) }}
      </p>
      <p
        v-if="
          consumption.kind === 'tokens' ||
          consumption.kind === 'periodic_tokens' ||
          consumption.kind === 'exclusive_account'
        "
      >
        {{ t("packages.consumed") }} · {{ number(consumption.tokens) }} Token
      </p>
      <template v-if="consumption.kind === 'images'">
        <p data-consumption-tier>
          {{
            consumption.image_tier === "standard"
              ? t("packages.standard")
              : consumption.image_tier === "advanced"
                ? t("packages.advanced")
                : t("common.unknown")
          }}
        </p>
        <p v-if="consumption.images">
          {{ t("packages.requestedImages") }}
          {{ number(consumption.images.requested) }} ·
          {{ t("packages.deliveredImages") }}
          {{ number(consumption.images.delivered) }} ·
          {{ t("packages.failedImages") }}
          {{ number(consumption.images.failed) }} ·
          {{ t("packages.unknownImages") }}
          {{ number(consumption.images.unknown) }}
        </p>
      </template>
      <p
        v-for="phase in consumption.kind === 'exclusive_account'
          ? []
          : (['reserved', 'released', 'review'] as const)"
        :key="phase"
        :data-consumption-phase="phase"
      >
        {{
          t(
            phase === "reserved"
              ? "packages.reserved"
              : phase === "released"
                ? "packages.released"
                : "packages.review",
          )
        }}
        ·
        <template v-if="consumption[phase]">
          {{
            consumption.kind === "images"
              ? `${number(consumption[phase]!.images)} ${t("packages.images")}`
              : `${number(consumption[phase]!.tokens)} Token`
          }}
          <template v-if="!countOnly">
            · <PackageMoney :value="money(consumption[phase]!.amount)"
          /></template>
        </template>
        <template v-else>{{ t("common.unknown") }}</template>
      </p>
      <p>
        {{ t(countOnly ? "packages.budgetCharge" : "packages.saleValue") }} ·
        <PackageMoney :value="money(consumption.amount)" />
      </p>
      <p>
        {{ t("packages.walletCharge") }} ·
        <PackageMoney :value="money(consumption.wallet_charge)" />
      </p>
    </template>
    <p v-else>{{ t("common.unknown") }}</p>
  </div>
</template>
