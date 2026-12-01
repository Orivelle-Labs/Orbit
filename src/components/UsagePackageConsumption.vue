<script setup lang="ts">
import { computed } from "vue";
import { t } from "../shared/i18n";
import { formatUpdatedAt } from "../shared/format";
import {
  supportedPostpaidConsumption,
  type PackageConsumption,
} from "../shared/usage";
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
    ["settled", "released", "review", "waived_unknown"].includes(
      props.consumption.state,
    ) &&
    supportedPostpaidConsumption(props.consumption) &&
    (props.consumption.kind !== "exclusive_account" ||
      (Number.isSafeInteger(props.consumption.assignment_revision) &&
        props.consumption.assignment_revision! > 0)) &&
    (props.consumption.budget_basis == null ||
      (props.consumption.kind === "images" &&
        props.consumption.budget_basis === "image_count_only_v1")),
);
const postpaid = computed(
  () => props.consumption.accounting_mode === "postpaid_g02",
);
const stateKey = computed(() => {
  if (postpaid.value) {
    if (props.consumption.state === "waived_unknown")
      return "packages.waivedUnknown";
    if (props.consumption.state === "released")
      return "packages.postpaidUncharged";
    if (props.consumption.state === "review") return "packages.postpaidReview";
  }
  return props.consumption.state === "settled"
    ? "packages.settled"
    : props.consumption.state === "released"
      ? "packages.released"
      : "packages.review";
});
const packageName = computed(() => {
  const name = props.consumption.name;
  if (typeof name === "string" && name.trim()) return name;
  const kinds = {
    tokens: "packages.tokenPackage",
    amount: "packages.amountPackage",
    rate: "packages.ratePackage",
    periodic_tokens: "packages.periodicPackage",
    images: "packages.imagePackage",
    exclusive_account: "packages.exclusivePackage",
  } as const;
  const kind = kinds[props.consumption.kind];
  return `${kind ? t(kind) : t("packages.consumption")} · ${t("packages.nameMissing")}`;
});
const countOnly = computed(
  () =>
    props.consumption.kind === "images" &&
    props.consumption.budget_basis === "image_count_only_v1",
);
const phases = computed(() =>
  props.consumption.kind === "exclusive_account" || postpaid.value
    ? []
    : (["reserved", "released", "review"] as const),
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
      <p data-consumption-name>
        {{ packageName }} ·
        {{ t(stateKey) }}
      </p>
      <p
        v-if="consumption.kind === 'exclusive_account'"
        data-consumption-assignment
      >
        {{ t("exclusive.assignmentRevision") }} ·
        {{ consumption.assignment_revision }}
      </p>
      <p v-if="consumption.window" data-consumption-window>
        {{ t("packages.window") }} · {{ consumption.window.index + 1 }} ·
        {{ formatUpdatedAt(consumption.window.starts_at) }} —
        {{ formatUpdatedAt(consumption.window.ends_at) }}
      </p>
      <p
        v-if="
          postpaid ||
          consumption.kind === 'tokens' ||
          consumption.kind === 'periodic_tokens' ||
          consumption.kind === 'exclusive_account'
        "
      >
        {{ t(postpaid ? "packages.actualUsage" : "packages.consumed") }} ·
        {{ number(consumption.tokens) }} Token
      </p>
      <template v-if="consumption.kind === 'images'">
        <p v-if="countOnly" data-consumption-budget-basis>
          {{ t("packages.countOnlyBudget") }}
        </p>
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
      <p v-for="phase in phases" :key="phase" :data-consumption-phase="phase">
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
      <p v-if="!countOnly">
        {{ t("packages.saleValue") }} ·
        <PackageMoney :value="money(consumption.amount)" />
      </p>
      <p v-if="postpaid" data-consumption-charged>
        {{ t("packages.chargedRights") }} ·
        {{ number(consumption.charged_tokens) }} Token ·
        <PackageMoney :value="money(consumption.charged_amount ?? null)" />
      </p>
      <p
        v-if="postpaid && consumption.state === 'waived_unknown'"
        data-consumption-waived
      >
        {{ t("packages.waivedUnknownHint") }}
      </p>
    </template>
    <p v-else>{{ t("common.unknown") }}</p>
  </div>
</template>
