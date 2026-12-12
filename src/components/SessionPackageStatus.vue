<script setup lang="ts">
import { onScopeDispose } from "vue";
import { useOrbitStore } from "../stores/orbit";
import { t } from "../shared/i18n";
import { formatUpdatedAt } from "../shared/format";
import type { SessionPackageStatusView } from "../shared/contracts";
import PackageMoney from "./PackageMoney.vue";
import ExclusiveAccountUsage from "./ExclusiveAccountUsage.vue";
const store = useOrbitStore();
onScopeDispose(store.observeData("packages"));
function sourceInputUnavailable(row: SessionPackageStatusView) {
  return (
    row.state === "unavailable" && row.reason === "source_input_incompatible"
  );
}
function tokens(value: number | null | undefined) {
  return value == null
    ? t("common.unknown")
    : `${value.toLocaleString()} Token`;
}
function stateLabel(state: string) {
  switch (state) {
    case "awaiting_assignment":
      return t("exclusive.awaitingAssignment");
    case "reserved":
      return t("exclusive.reserved");
    case "awaiting_acceptance":
      return t("exclusive.awaitingAcceptance");
    case "closing":
      return t("exclusive.closing");
    case "active":
      return t("packages.active");
    case "upcoming":
      return t("packages.upcoming");
    case "expired":
      return t("packages.expired");
    case "exhausted":
      return t("packages.exhausted");
    case "window_exhausted":
      return t("packages.windowExhausted");
    case "refunded":
      return t("packages.refunded");
    case "review":
      return t("packages.review");
    case "unavailable":
      return t("packages.unavailable");
    case "model_unavailable":
      return t("packages.modelUnavailable");
    default:
      return t("common.unknown");
  }
}
</script>
<template>
  <section
    v-if="store.sessionPackages.length"
    class="settings-card"
    :aria-label="t('packages.title')"
    data-session-packages
  >
    <h2>{{ t("packages.title") }}</h2>
    <article
      v-for="row in store.sessionPackages"
      :key="`${row.api_key_id}/${row.binding_revision}/${row.order_id}/${row.exclusive?.assignment_revision ?? ''}`"
      class="info-box"
    >
      <div class="package-content">
        <strong
          >{{ row.name ?? t("packages.title") }} ·
          {{
            row.state === "reserved" && row.exclusive?.assignment_delivered
              ? t("exclusive.deliveredUpcoming")
              : stateLabel(row.state)
          }}</strong
        >
        <p class="field-hint">Key {{ row.api_key_id.slice(-8) }}</p>
        <template v-if="row.state !== 'unknown'">
          <p v-if="row.g02_postpaid" class="field-hint" data-package-postpaid>
            {{ t("packages.postpaidFacts") }}
          </p>
          <p
            v-if="row.next_step"
            class="field-hint"
            :data-package-reason="row.reason"
          >
            {{ row.next_step }}
          </p>
          <ExclusiveAccountUsage
            v-if="row.kind === 'exclusive_account' && row.exclusive"
            :value="row.exclusive"
          />
          <template v-else-if="row.kind === 'periodic_tokens' && row.period">
            <p data-package-period>
              {{ t("packages.period") }} · {{ t("packages.remaining") }}
              {{
                row.period.limit === null
                  ? t("packages.notApplicable")
                  : tokens(row.period.remaining)
              }}
            </p>
            <p class="field-hint" data-package-period-holds>
              {{ t("packages.consumed") }} {{ tokens(row.period.consumed) }} ·
              {{ t("packages.reserved") }} {{ tokens(row.period.reserved) }}
            </p>
            <p data-package-window>
              {{ t("packages.window") }} · {{ t("packages.remaining") }}
              {{
                row.window
                  ? tokens(row.window.remaining)
                  : t("packages.notApplicable")
              }}
            </p>
            <p v-if="row.window" class="field-hint">
              {{ t("packages.consumed") }} {{ tokens(row.window.consumed) }} ·
              {{ t("packages.reserved") }} {{ tokens(row.window.reserved) }}
            </p>
            <p class="field-hint" data-package-recovery>
              {{
                t(
                  sourceInputUnavailable(row)
                    ? "packages.windowReset"
                    : "packages.recovery",
                )
              }}
              ·
              {{
                row.window?.next_recovery_at
                  ? formatUpdatedAt(row.window.next_recovery_at)
                  : t("packages.noRecovery")
              }}
            </p>
            <p v-if="sourceInputUnavailable(row)" class="field-hint">
              {{ t("packages.windowResetDoesNotRestorePath") }}
            </p>
            <p class="field-hint">
              {{ t("packages.expiry") }} ·
              {{ formatUpdatedAt(row.period.ends_at) }}
            </p>
          </template>
          <template v-else-if="row.kind === 'images' && row.images">
            <p
              v-if="row.budget_basis === 'image_count_only_v1'"
              data-package-budget-basis
            >
              {{ t("packages.countOnlyBudget") }}
            </p>
            <div
              v-for="tier in ['standard', 'advanced'] as const"
              :key="tier"
              :data-package-image-tier="tier"
            >
              <p>
                {{
                  t(
                    tier === "standard"
                      ? "packages.standard"
                      : "packages.advanced",
                  )
                }}
                · {{ t("packages.remaining") }}
                {{
                  row.images[tier]
                    ? `${row.images[tier]!.remaining.toLocaleString()} ${t("packages.images")}`
                    : t("packages.notApplicable")
                }}
              </p>
              <p v-if="row.images[tier]" class="field-hint">
                {{ t("packages.consumed") }}
                {{ row.images[tier]!.consumed.toLocaleString() }} ·
                {{ t("packages.reserved") }}
                {{ row.images[tier]!.reserved.toLocaleString() }}
                {{ t("packages.images") }}
              </p>
            </div>
          </template>
          <p v-else-if="row.kind === 'tokens'">
            {{ t("packages.remaining") }} {{ tokens(row.remaining_tokens) }}
          </p>
          <p v-else-if="row.kind === 'amount'">
            {{ t("packages.remaining") }}
            <PackageMoney :value="row.remaining_amount" />
          </p>
          <template v-else-if="row.kind === 'rate'">
            <p>
              {{ t("packages.remaining") }}
              {{
                row.available_concurrency == null
                  ? t("common.unknown")
                  : `${row.available_concurrency}/${row.concurrency} ${t("packages.lanes")} · ${row.remaining_rpm}/${row.rpm} ${t("packages.perMinute")}`
              }}
            </p>
            <p class="field-hint">
              {{ t("packages.reserved") }}
              {{
                row.reserved_generations == null
                  ? t("common.unknown")
                  : `${row.reserved_generations} ${t("packages.lanes")}`
              }}
            </p>
          </template>
          <p
            v-if="
              row.kind &&
              !['periodic_tokens', 'images', 'exclusive_account'].includes(
                row.kind,
              )
            "
            class="field-hint"
          >
            {{ t("packages.reserved") }} {{ tokens(row.reserved_tokens) }} ·
            <PackageMoney :value="row.reserved_amount" />
          </p>
          <p
            v-if="
              row.review &&
              (row.review.generations || row.review.tokens || row.review.images)
            "
            class="field-hint"
            data-package-review
          >
            {{
              t(
                row.g02_postpaid
                  ? "packages.postpaidReview"
                  : "packages.review",
              )
            }}
            · {{ row.review.generations }}
            <template v-if="!row.g02_postpaid">
              ·
              <template v-if="row.budget_basis !== 'image_count_only_v1'">
                {{ row.review.tokens.toLocaleString() }}
                {{ t("packages.reviewTokens") }} ·
              </template>
              {{ row.review.images.toLocaleString() }}
              {{ t("packages.reviewImages") }}
            </template>
          </p>
          <p v-if="row.retry_at" class="field-hint">
            {{ t("packages.recovery") }} · {{ formatUpdatedAt(row.retry_at) }}
          </p>
          <p
            v-else-if="
              [
                'expired',
                'exhausted',
                'review',
                'unavailable',
                'model_unavailable',
              ].includes(row.state) && !row.window?.next_recovery_at
            "
            class="field-hint"
          >
            {{ t("packages.noRecovery") }}
          </p>
          <p v-if="row.models?.length" class="field-hint" data-package-models>
            {{ t("packages.models") }} ·
            {{ row.models.map((model) => model.display_name).join("、") }}
          </p>
          <p class="field-hint" data-package-fallback>
            <template v-if="row.kind === 'exclusive_account'">{{
              t("exclusive.exclusiveFallback")
            }}</template>
            <template v-else
              >{{
                t(
                  row.g02_postpaid
                    ? "packages.boundedFallback"
                    : "packages.fallback",
                )
              }}
              ·
              {{
                row.payg_fallback === true
                  ? t("packages.fallbackEnabled")
                  : row.payg_fallback === false
                    ? t("packages.fallbackDisabled")
                    : t("common.unknown")
              }}</template
            >
          </p>
          <div
            v-for="period in row.chain?.pending ?? []"
            :key="period.order_id"
            class="field-hint"
            data-package-pending
          >
            {{ t("packages.pending") }} ·
            {{ formatUpdatedAt(period.starts_at) }} —
            {{ formatUpdatedAt(period.ends_at) }}
          </div>
        </template>
        <p v-if="row.starts_at && row.ends_at" class="field-hint">
          {{ formatUpdatedAt(row.starts_at) }} —
          {{ formatUpdatedAt(row.ends_at) }}
        </p>
      </div>
    </article>
    <p class="field-hint">{{ t("packages.hint") }}</p>
  </section>
</template>

<style scoped>
.package-content {
  min-width: 0;
  width: 100%;
}
</style>
