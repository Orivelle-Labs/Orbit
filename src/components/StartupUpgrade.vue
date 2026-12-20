<script setup lang="ts">
import { ref } from "vue";
import { call } from "../shared/bridge";
import type { StartupNotice } from "../shared/contracts";
import { t } from "../shared/i18n";

defineProps<{ notice: StartupNotice }>();
const failed = ref(false);
const busy = ref(false);
async function act(action: "download" | "retry" | "exit") {
  if (busy.value) return;
  failed.value = false;
  busy.value = true;
  try {
    await call("startup_upgrade", action);
  } catch {
    failed.value = true;
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <main class="upgrade" aria-labelledby="upgrade-title">
    <section>
      <span class="brand-mark" aria-hidden="true" />
      <h1 id="upgrade-title">
        {{
          t(notice.reason === "required" ? "upgrade.title" : "upgrade.blocked")
        }}
      </h1>
      <p>
        {{
          t(`upgrade.${notice.reason}`).replace(
            "{version}",
            notice.version ?? "",
          )
        }}
      </p>
      <p class="muted">{{ t("upgrade.unchanged") }}</p>
      <div>
        <button
          v-if="notice.reason === 'required'"
          class="button primary"
          :disabled="busy"
          @click="act('download')"
        >
          {{ t("upgrade.download") }}
        </button>
        <button
          v-if="notice.reason === 'unavailable'"
          class="button primary"
          :disabled="busy"
          @click="act('retry')"
        >
          {{ t("upgrade.retry") }}
        </button>
        <button class="button secondary" :disabled="busy" @click="act('exit')">
          {{ t("upgrade.exit") }}
        </button>
      </div>
      <p v-if="failed" class="error-text" role="alert">
        {{ t("upgrade.failed") }}
      </p>
    </section>
  </main>
</template>

<style scoped>
.upgrade {
  display: grid;
  place-items: center;
  padding: 32px;
  overflow: auto;
}
section {
  max-width: 420px;
  line-height: 1.65;
  text-align: center;
}
.brand-mark {
  margin: 0 auto 20px;
  width: 50px;
  height: 50px;
}
h1 {
  font-size: 22px;
  margin: 0 0 14px;
}
p {
  margin: 8px 0;
}
section > div {
  display: flex;
  justify-content: center;
  flex-wrap: wrap;
  gap: 10px;
  margin-top: 26px;
}
</style>
