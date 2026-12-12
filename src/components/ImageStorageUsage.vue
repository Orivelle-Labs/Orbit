<script setup lang="ts">
import { ref, watch } from "vue";
import { useOrbitStore } from "../stores/orbit";
import type { ImageStorageUsage } from "../shared/contracts";
import { formatBytes } from "../shared/format";
import { t } from "../shared/i18n";
import OrbitIcon from "./OrbitIcon.vue";

const store = useOrbitStore();
const usage = ref<ImageStorageUsage>();
const loading = ref(false);
const groups = [
  ["output_bytes", "settings.imageOutputs"],
  ["input_bytes", "settings.imageInputs"],
  ["pending_bytes", "settings.imagePending"],
] as const;

async function readUsage() {
  if (loading.value || store.state.maintenance_active) return;
  loading.value = true;
  try {
    usage.value = await store.perform(
      "image-storage",
      "image_storage_usage",
      {},
      { silent: true },
    );
  } finally {
    loading.value = false;
  }
}
watch(
  () => store.state.maintenance_active,
  () => void readUsage(),
  { immediate: true },
);
function size(bytes: number) {
  return bytes < 1024 && bytes >= 0 ? `${bytes} B` : formatBytes(bytes);
}
</script>

<template>
  <div class="settings-row">
    <span>{{ t("settings.imageStorage") }}</span>
    <button
      class="text-button"
      :disabled="loading || store.state.maintenance_active"
      @click="readUsage"
    >
      <OrbitIcon name="refresh" />{{ t("settings.refreshStorage") }}
    </button>
  </div>
  <dl
    v-if="usage"
    class="storage-groups"
    :aria-label="t('settings.imageStorage')"
  >
    <div v-for="[key, label] of groups" :key="key">
      <dt>{{ t(label) }}</dt>
      <dd>{{ size(usage[key]) }}</dd>
    </div>
  </dl>
  <p v-else class="field-hint">
    {{ t(loading ? "common.loading" : "common.unavailable") }}
  </p>
</template>
<style scoped>
.storage-groups {
  display: flex;
  gap: 1rem;
  flex-wrap: wrap;
  padding: 12px 16px;
  border-radius: 8px;
  background: var(--soft);
  font-size: 12px;
}
.storage-groups div {
  flex: 1 1 120px;
}
dt {
  color: var(--muted);
}
dd {
  margin: 5px 0 0;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
</style>
