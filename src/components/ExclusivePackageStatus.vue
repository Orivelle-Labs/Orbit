<script setup lang="ts">
import type { ExclusivePackageView } from "../shared/contracts";
import { formatUpdatedAt } from "../shared/format";
import { t } from "../shared/i18n";
defineProps<{ value: ExclusivePackageView }>();
function quantity(value: number | null | undefined) {
  return value == null ? t("exclusive.noData") : value.toLocaleString();
}
function instant(value: string | null | undefined) {
  return value ? formatUpdatedAt(value) : t("exclusive.noData");
}
function duration(seconds: number | null | undefined) {
  if (seconds == null) return t("exclusive.noData");
  if (seconds % 86400 === 0 && seconds > 0)
    return `${seconds / 86400} ${t("exclusive.days")}`;
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return `${hours} ${t("exclusive.hours")} ${minutes} ${t("exclusive.minutes")} ${seconds % 60} ${t("exclusive.seconds")}`;
}
</script>
<template>
  <div data-exclusive-package>
    <p v-if="!value.delivered_at && !value.starts_at" class="field-hint">
      {{ t("exclusive.waitingDuration") }}
    </p>
    <p data-exclusive-delivery>
      {{ t("exclusive.delivered") }} · {{ instant(value.delivered_at) }}
    </p>
    <p v-if="value.remaining_seconds !== null">
      {{ t("exclusive.remaining") }} · {{ duration(value.remaining_seconds) }}
    </p>
    <div class="exclusive-usage-grid">
      <section class="exclusive-usage-section" data-exclusive-upstream>
        <h3>{{ t("exclusive.upstream") }}</h3>
        <p class="field-hint">
          {{ t(`exclusive.reading.${value.upstream_usage.status}`) }}
        </p>
        <p v-if="!value.upstream_usage.windows.length">
          {{ t("exclusive.noData") }}
        </p>
        <div
          v-for="window in value.upstream_usage.windows"
          :key="window.id"
          class="exclusive-window"
          :data-exclusive-window="window.id"
        >
          <strong
            >{{ window.label
            }}<template v-if="window.window_seconds">
              · {{ duration(window.window_seconds) }}</template
            ></strong
          >
          <p>
            {{ t("exclusive.used") }} ·
            {{
              window.used_percent === null
                ? t("exclusive.noData")
                : `${window.used_percent.toLocaleString()}%`
            }}
          </p>
          <p class="field-hint">
            {{ t("exclusive.reset") }} · {{ instant(window.resets_at) }}
          </p>
        </div>
        <p class="field-hint">
          {{ t("exclusive.readAt") }} ·
          {{ instant(value.upstream_usage.read_at) }}
        </p>
        <p class="field-hint">
          {{ t("exclusive.updatedAt") }} ·
          {{ instant(value.upstream_usage.updated_at) }}
        </p>
      </section>
      <section class="exclusive-usage-section" data-exclusive-order>
        <h3>{{ t("exclusive.order") }}</h3>
        <p class="exclusive-metric">
          {{ t("exclusive.requests") }} ·
          {{ quantity(value.order_usage.requests) }}
        </p>
        <p class="exclusive-metric">
          Token · {{ quantity(value.order_usage.tokens) }}
        </p>
        <p class="field-hint">
          {{ t("exclusive.input") }} ·
          {{ quantity(value.order_usage.input_tokens) }} Token ·
          {{ t("exclusive.output") }} ·
          {{ quantity(value.order_usage.output_tokens) }} Token
        </p>
        <p v-if="value.order_usage.unknown_requests" class="field-hint">
          {{ t("exclusive.unknownRequests") }} ·
          {{ value.order_usage.unknown_requests.toLocaleString() }}
        </p>
        <p class="field-hint">{{ t("exclusive.orderHint") }}</p>
      </section>
    </div>
    <details v-if="value.segments.length > 1" data-exclusive-handover>
      <summary>{{ t("exclusive.handover") }}</summary>
      <p
        v-for="segment in value.segments"
        :key="segment.assignment_revision"
        class="field-hint"
      >
        {{ t("exclusive.assignment") }} {{ segment.assignment_revision }} ·
        {{ instant(segment.starts_at) }} — {{ instant(segment.ends_at) }} ·
        {{ quantity(segment.requests) }} {{ t("exclusive.requests") }} ·
        {{ quantity(segment.tokens) }} Token
      </p>
    </details>
    <p class="field-hint" data-exclusive-fallback>
      {{ t("exclusive.noFallback") }}
    </p>
  </div>
</template>

<style scoped>
[data-exclusive-package] {
  min-width: 0;
  width: 100%;
}
.exclusive-usage-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  align-items: start;
  gap: 12px;
  margin: 14px 0;
}
.exclusive-usage-section {
  min-width: 0;
  padding: 14px 16px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--surface);
  overflow-wrap: anywhere;
}
.exclusive-usage-section h3 {
  margin: 0 0 8px;
  color: var(--text);
  font-size: 13px;
  font-weight: 600;
}
.exclusive-window {
  margin: 10px 0;
  padding-top: 10px;
  border-top: 1px solid var(--line);
}
.exclusive-window strong {
  color: var(--text);
}
.exclusive-metric {
  color: var(--text);
  font-size: 15px;
  font-weight: 600;
}
@media (max-width: 760px) {
  .exclusive-usage-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
