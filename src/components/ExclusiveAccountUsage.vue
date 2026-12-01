<script setup lang="ts">
import type { ExclusiveAccountView } from "../shared/contracts";
import { t } from "../shared/i18n";
import { formatUpdatedAt } from "../shared/format";

defineProps<{ value: ExclusiveAccountView }>();
function count(value: number | null) {
  return value === null ? t("exclusive.noData") : value.toLocaleString();
}
function remaining(seconds: number) {
  return `${Math.floor(seconds / 3600)} ${t("exclusive.hours")} ${Math.floor((seconds % 3600) / 60)} ${t("exclusive.minutes")} ${seconds % 60} ${t("exclusive.seconds")}`;
}
function windowDuration(seconds: number) {
  return seconds % 86400 === 0
    ? `${seconds / 86400} ${t("exclusive.days")}`
    : seconds % 3600 === 0
      ? `${seconds / 3600} ${t("exclusive.hours")}`
      : remaining(seconds);
}
function sourceLabel(state: string) {
  switch (state) {
    case "current":
      return t("exclusive.sourceCurrent");
    case "stale":
      return t("exclusive.sourceStale");
    case "historical":
      return t("exclusive.sourceHistorical");
    case "failed":
      return t("exclusive.sourceFailed");
    default:
      return t("exclusive.noData");
  }
}
</script>

<template>
  <div class="exclusive-usage" data-exclusive-account>
    <p
      v-if="value.state === 'reserved'"
      class="field-hint"
      data-exclusive-assignment-handoff
    >
      {{
        t(
          value.assignment_delivered === true
            ? "exclusive.assignmentPrepared"
            : value.assignment_delivered === false
              ? "exclusive.assignmentPending"
              : "exclusive.assignmentUnknown",
        )
      }}
    </p>
    <p v-if="value.delivered_at" class="field-hint">
      {{ t("exclusive.deliveredAt") }} ·
      {{ formatUpdatedAt(value.delivered_at) }}
    </p>
    <p v-else class="field-hint">{{ t("exclusive.waitingDelivery") }}</p>
    <p
      v-if="
        value.remaining_seconds !== null &&
        ['active', 'reserved', 'awaiting_acceptance'].includes(value.state)
      "
      class="field-hint"
      data-exclusive-remaining
    >
      {{ t("exclusive.remainingTime") }} ·
      {{ remaining(value.remaining_seconds) }}
    </p>
    <div class="exclusive-usage-grid">
      <section class="exclusive-usage-region" data-exclusive-upstream-usage>
        <h3>{{ t("exclusive.upstreamUsage") }}</h3>
        <p class="field-hint">{{ sourceLabel(value.upstream_usage.status) }}</p>
        <p v-if="!value.upstream_usage.windows.length">
          {{ t("exclusive.noData") }}
        </p>
        <div
          v-for="window in value.upstream_usage.windows"
          :key="window.id"
          :data-exclusive-window="window.id"
        >
          <p>
            {{ window.label
            }}<template v-if="window.window_seconds !== null">
              ({{ windowDuration(window.window_seconds) }})</template
            >
            ·
            {{
              window.used_percent === null
                ? t("exclusive.noData")
                : `${window.used_percent}%`
            }}
          </p>
          <p v-if="window.resets_at" class="field-hint">
            {{ t("exclusive.resetAt") }} ·
            {{ formatUpdatedAt(window.resets_at) }}
          </p>
        </div>
        <p class="field-hint">
          {{ t("exclusive.readingUpdated") }} ·
          {{
            value.upstream_usage.updated_at
              ? formatUpdatedAt(value.upstream_usage.updated_at)
              : t("exclusive.noData")
          }}
        </p>
        <p class="field-hint">
          {{ t("exclusive.readAt") }} ·
          {{
            value.upstream_usage.read_at
              ? formatUpdatedAt(value.upstream_usage.read_at)
              : t("exclusive.noData")
          }}
        </p>
      </section>
      <section class="exclusive-usage-region" data-exclusive-order-usage>
        <h3>{{ t("exclusive.orderUsage") }}</h3>
        <p>
          {{ count(value.order_usage.requests) }} {{ t("exclusive.requests") }}
        </p>
        <p>{{ count(value.order_usage.tokens) }} Token</p>
        <p class="field-hint">
          {{ t("exclusive.input") }}
          {{ count(value.order_usage.input_tokens) }} ·
          {{ t("exclusive.output") }}
          {{ count(value.order_usage.output_tokens) }}
        </p>
        <p v-if="value.order_usage.unknown_requests" class="field-hint">
          {{ count(value.order_usage.unknown_requests) }}
          {{ t("exclusive.unknownRequests") }}
        </p>
        <p class="field-hint">{{ t("exclusive.orderUsageHint") }}</p>
      </section>
    </div>
    <details
      v-if="value.segments.length"
      class="field-hint"
      data-exclusive-segments
    >
      <summary>{{ t("exclusive.segments") }}</summary>
      <div v-for="segment in value.segments" :key="segment.assignment_revision">
        <p>
          {{ t("exclusive.assignmentRevision") }}
          {{ segment.assignment_revision }} ·
          {{ formatUpdatedAt(segment.starts_at)
          }}<template v-if="segment.ends_at">
            — {{ formatUpdatedAt(segment.ends_at) }}</template
          >
        </p>
        <p>
          {{ count(segment.requests) }} {{ t("exclusive.requests") }} ·
          {{ count(segment.tokens) }} Token
        </p>
      </div>
    </details>
  </div>
</template>

<style scoped>
.exclusive-usage {
  display: grid;
  gap: 10px;
}
.exclusive-usage-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}
.exclusive-usage-region {
  display: grid;
  align-content: start;
  gap: 7px;
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 12px;
  min-width: 0;
  overflow-wrap: anywhere;
}
.exclusive-usage-region h3 {
  font-size: 13px;
}
@media (max-width: 650px) {
  .exclusive-usage-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
