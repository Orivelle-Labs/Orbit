<script setup lang="ts">
import { useOrbitStore } from "../stores/orbit";
import { t } from "../shared/i18n";
import { formatMoney, formatUpdatedAt } from "../shared/format";
const store = useOrbitStore();
function stateLabel(state: string) {
  switch (state) {
    case "active":
      return t("packages.active");
    case "upcoming":
      return t("packages.upcoming");
    case "expired":
      return t("packages.expired");
    case "exhausted":
      return t("packages.exhausted");
    case "refunded":
      return t("packages.refunded");
    case "review":
      return t("packages.review");
    case "unavailable":
    case "model_unavailable":
      return t("common.unavailable");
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
      :key="`${row.api_key_id}/${row.binding_revision}`"
      class="info-box"
    >
      <div>
        <strong
          >{{ row.name ?? t("packages.title") }} ·
          {{ stateLabel(row.state) }}</strong
        >
        <p class="field-hint">Key {{ row.api_key_id.slice(-8) }}</p>
        <p v-if="row.kind === 'tokens'">
          {{ t("packages.remaining") }}
          {{
            row.remaining_tokens === null
              ? t("common.unknown")
              : `${row.remaining_tokens.toLocaleString()} Token`
          }}
        </p>
        <p v-else-if="row.kind === 'amount'">
          {{ t("packages.remaining") }}
          {{
            row.remaining_amount
              ? formatMoney(row.remaining_amount)
              : t("common.unknown")
          }}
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
        <p v-if="row.state !== 'unknown'" class="field-hint">
          {{ t("packages.reserved") }}
          {{
            row.reserved_tokens === null
              ? t("common.unknown")
              : `${row.reserved_tokens.toLocaleString()} Token`
          }}
          ·
          {{
            row.reserved_amount
              ? formatMoney(row.reserved_amount)
              : t("common.unknown")
          }}
        </p>
        <p v-if="row.starts_at && row.ends_at" class="field-hint">
          {{ formatUpdatedAt(row.starts_at) }} —
          {{ formatUpdatedAt(row.ends_at) }}
        </p>
      </div>
    </article>
    <p class="field-hint">{{ t("packages.hint") }}</p>
  </section>
</template>
