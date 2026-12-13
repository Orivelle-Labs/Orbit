<script setup lang="ts">
import { computed, onMounted, onUnmounted } from "vue";
import { useRouter } from "vue-router";
import { useOrbitStore } from "./stores/orbit";
import { t } from "./shared/i18n";
import { useAppearance } from "./composables/useAppearance";
import OrbitIcon from "./components/OrbitIcon.vue";
import OrbitDialog from "./components/OrbitDialog.vue";
import WindowControls from "./components/WindowControls.vue";
import { subscribeOpenSettings, subscribeOpenPage } from "./shared/bridge";
const store = useOrbitStore();
const router = useRouter();
useAppearance(computed(() => store.state.settings));
const windowChrome = computed(() => {
  if (!store.native) return "";
  if (navigator.userAgent.includes("Windows")) return "windows";
  if (navigator.userAgent.includes("Macintosh")) return "macos";
  return "";
});
const navigation = [
  { path: "/", key: "nav.home", icon: "home" },
  { path: "/images", key: "nav.images", icon: "images" },
  { path: "/access", key: "nav.access", icon: "access" },
  { path: "/api-keys", key: "nav.apiKeys", icon: "key" },
  { path: "/usage", key: "nav.usage", icon: "chart" },
  { path: "/settings", key: "nav.settings", icon: "settings" },
] as const;
let unlistenSettings: (() => void) | undefined;
let unlistenPage: (() => void) | undefined;
let disposed = false;
function keyboard(event: KeyboardEvent) {
  if (
    (!event.metaKey && !event.ctrlKey) ||
    event.altKey ||
    event.shiftKey ||
    event.repeat ||
    store.loginOpen ||
    document.querySelector('[role="dialog"]')
  )
    return;
  const route = navigation[Number(event.key) - 1];
  if (route && /^[1-6]$/.test(event.key)) {
    event.preventDefault();
    void router.push(route.path);
  }
}
async function login() {
  await store.login();
}
onMounted(() => {
  window.addEventListener("keydown", keyboard);
  if (store.native) {
    void subscribeOpenPage((path, taskId) => {
      if (taskId) store.openImageTask(taskId);
      void router.push(path);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlistenPage = stop;
      })
      .catch(() => store.notify(t("app.windowControlFailed"), "error"));
    void subscribeOpenSettings(() => void router.push("/settings"))
      .then((stop) => {
        if (disposed) stop();
        else unlistenSettings = stop;
      })
      .catch(() => store.notify(t("app.windowControlFailed"), "error"));
  }
  void store.initialize();
});
onUnmounted(() => {
  disposed = true;
  unlistenSettings?.();
  unlistenPage?.();
  window.removeEventListener("keydown", keyboard);
  store.dispose();
});
</script>
<template>
  <header
    class="topbar"
    :class="`topbar-${windowChrome || 'web'}`"
    data-tauri-drag-region
  >
    <span class="topbar-subtitle" data-tauri-drag-region>{{
      t("app.subtitle")
    }}</span>
    <div class="topbar-drag" data-tauri-drag-region></div>
    <button
      type="button"
      class="button ghost topbar-refresh"
      :title="t('app.refreshHint')"
      :disabled="!store.native || store.busy.has('refresh')"
      :aria-busy="store.busy.has('refresh')"
      @click="store.refreshData()"
    >
      <OrbitIcon name="refresh" />{{ t("action.refresh") }}
    </button>
    <WindowControls v-if="windowChrome === 'windows'" />
  </header>
  <div class="app-shell">
    <aside class="sidebar">
      <RouterLink to="/" class="brand" aria-label="Orivelle Orbit">
        <span class="brand-mark" aria-hidden="true" />
        <span>Orivelle <strong>Orbit</strong></span>
      </RouterLink>
      <nav :aria-label="t('nav.label')">
        <RouterLink
          v-for="item in navigation"
          :key="item.path"
          :to="item.path"
          class="nav-link"
          :class="{ 'nav-active': $route.path === item.path }"
          ><OrbitIcon :name="item.icon" /><span>{{
            t(item.key)
          }}</span></RouterLink
        >
      </nav>
      <div class="sidebar-bottom">
        <span
          class="connection-dot"
          :class="{ connected: store.state.session.status === 'authenticated' }"
        /><span class="truncate">{{
          store.account?.label ?? t("home.loggedOut")
        }}</span
        ><button
          v-if="store.canLogin"
          class="icon-button"
          :aria-label="t('action.login')"
          @click="store.loginOpen = true"
        >
          <OrbitIcon name="plus" />
        </button>
      </div>
    </aside>
    <div class="main-shell">
      <div
        v-if="store.state.source === 'synthetic'"
        class="context-banner"
        role="status"
      >
        {{ t("app.synthetic") }}
      </div>
      <div v-if="!store.native" class="context-banner">
        {{ t("common.desktopRequired") }}
      </div>
      <main id="main-content" class="page-container" tabindex="-1">
        <p v-if="store.state.maintenance_active" class="info-box" role="status">
          {{ t("common.updateMaintenance") }}
        </p>
        <RouterView />
      </main>
    </div>
    <div
      v-if="store.notice"
      class="toast"
      :class="`toast-${store.notice.tone}`"
      :role="
        store.notice.tone === 'error' || store.notice.tone === 'warning'
          ? 'alert'
          : 'status'
      "
    >
      <span>{{ store.notice.text }}</span
      ><button
        class="icon-button"
        :aria-label="t('action.close')"
        @click="store.clearNotice"
      >
        <OrbitIcon name="close" />
      </button>
    </div>
    <OrbitDialog
      v-model:open="store.loginOpen"
      :title="t('login.title')"
      :description="t('login.description')"
    >
      <form class="dialog-form" @submit.prevent="login">
        <p v-if="store.loginPending" class="info-box" role="status">
          {{ t("login.waiting") }}
        </p>
        <div class="dialog-actions">
          <button
            type="button"
            class="button secondary"
            :disabled="store.busy.has('login-cancel')"
            @click="store.cancelLogin"
          >
            {{ t("action.cancel") }}</button
          ><button
            type="submit"
            class="button primary"
            :disabled="
              !store.native ||
              !store.canLogin ||
              store.busy.has('login') ||
              store.loginPending
            "
          >
            <OrbitIcon name="external" />{{ t("action.continue") }}
          </button>
        </div>
      </form>
    </OrbitDialog>
  </div>
</template>
