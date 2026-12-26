<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { emitTo } from "@tauri-apps/api/event";
import { useOrbitStore } from "./stores/orbit";
import { t } from "./shared/i18n";
import { useAppearance } from "./composables/useAppearance";
import OrbitIcon from "./components/OrbitIcon.vue";
import OrbitDialog from "./components/OrbitDialog.vue";
import WindowControls from "./components/WindowControls.vue";
import StartupUpgrade from "./components/StartupUpgrade.vue";
import OrbitLaunch from "./components/OrbitLaunch.vue";
import { animateMotion, reducedMotion, vRefresh } from "./shared/motion";
import { subscribeOpenSettings, subscribeOpenPage } from "./shared/bridge";
const store = useOrbitStore();
const router = useRouter();
const route = useRoute();
const opening = ref(store.native);
const waitingForStartup = computed(() => opening.value && !store.initialized);
const launching = ref(
  store.native && !reducedMotion() && ["", "#/"].includes(window.location.hash),
);
watch(
  launching,
  (active) => {
    if (!active && store.native) {
      // The native window also restores its controls on a timeout.
      void emitTo("main", "orbit://launch-finished").catch(() => {});
    }
  },
  { immediate: true, flush: "post" },
);
const menu = ref<HTMLElement>();
const content = ref<HTMLElement>();
let observer: ResizeObserver | undefined;
let pageMotion: Animation | undefined;
function alignSelection() {
  const current = menu.value?.querySelector<HTMLElement>(".nav-active");
  if (!current || !menu.value) return;
  const { style } = menu.value;
  style.setProperty("--nav-x", current.offsetLeft + "px");
  style.setProperty("--nav-y", current.offsetTop + "px");
  style.setProperty("--nav-width", current.offsetWidth + "px");
  style.setProperty("--nav-height", current.offsetHeight + "px");
}
watch(
  () => route.name,
  (_, from) => {
    alignSelection();
    pageMotion?.cancel();
    if (!from || launching.value) return;
    // Keep the outlet mounted. Hash anchors, scroll restoration and live dialogs
    // must not be delayed by an outgoing page or duplicate route tree.
    pageMotion = animateMotion(
      content.value,
      [
        { opacity: 0.12, transform: "translateY(6px)" },
        { opacity: 1, transform: "none" },
      ],
      { duration: 202, easing: "cubic-bezier(.2,.75,.25,1)" },
    );
  },
  { flush: "post" },
);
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
    waitingForStartup.value ||
    store.startupNotice ||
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
  alignSelection();
  if (menu.value && typeof ResizeObserver !== "undefined") {
    observer = new ResizeObserver(alignSelection);
    observer.observe(menu.value);
    menu.value
      .querySelectorAll(".nav-link")
      .forEach((link) => observer!.observe(link));
  }
  window.addEventListener("keydown", keyboard);
  if (store.native) {
    void subscribeOpenPage((path, taskId) => {
      launching.value = false;
      if (taskId) store.openImageTask(taskId);
      void router.push(path);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlistenPage = stop;
      })
      .catch(() => store.notify(t("app.windowControlFailed"), "error"));
    void subscribeOpenSettings(() => {
      launching.value = false;
      void router.push("/settings");
    })
      .then((stop) => {
        if (disposed) stop();
        else unlistenSettings = stop;
      })
      .catch(() => store.notify(t("app.windowControlFailed"), "error"));
  }
  void store.initialize().finally(() => {
    opening.value = false;
    if (store.startupNotice) launching.value = false;
  });
});
onUnmounted(() => {
  observer?.disconnect();
  pageMotion?.cancel();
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
      v-if="!store.startupNotice"
      v-refresh="store.busy.has('refresh')"
      type="button"
      class="button ghost topbar-refresh"
      :title="t('app.refreshHint')"
      :disabled="
        !store.native || waitingForStartup || store.busy.has('refresh')
      "
      :aria-busy="store.busy.has('refresh')"
      @click="store.refreshData()"
    >
      <OrbitIcon name="refresh" />{{ t("action.refresh") }}
    </button>
    <WindowControls v-if="windowChrome === 'windows'" />
  </header>
  <StartupUpgrade v-if="store.startupNotice" :notice="store.startupNotice" />
  <div v-else class="app-shell" :class="{ launching }">
    <aside class="sidebar" :inert="waitingForStartup">
      <RouterLink to="/" class="brand" aria-label="Orivelle Orbit">
        <span class="brand-mark" aria-hidden="true" />
        <span class="brand-name">Orivelle <strong>Orbit</strong></span>
      </RouterLink>
      <nav ref="menu" :aria-label="t('nav.label')">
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
        /><span
          v-if="store.detecting && !store.initialized"
          class="account-placeholder"
          aria-hidden="true"
        />
        <span v-else class="truncate">{{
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
    <div ref="content" class="main-shell">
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
        <p v-if="waitingForStartup" class="muted" role="status">
          {{ t("upgrade.checking") }}
        </p>
        <RouterView v-else />
      </main>
    </div>
    <Transition name="toast">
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
    </Transition>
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
  <OrbitLaunch v-if="launching" @done="launching = false" />
</template>
