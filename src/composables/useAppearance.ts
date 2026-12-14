import { onMounted, onUnmounted, ref, watch, type Ref } from "vue";
import type { SettingsView } from "../shared/contracts";
import { locale } from "../shared/i18n";
import { reducedMotion } from "../shared/motion";

/** Both windows follow Orbit's stored preference and the OS appearance. */
export function useAppearance(settings: Ref<SettingsView>) {
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const systemDark = ref(media.matches);
  let themeTimer: number | undefined;
  const root = document.documentElement;
  function clearThemeTransition() {
    window.clearTimeout(themeTimer);
    root.classList.remove("changing-theme");
  }
  const updateSystem = (event: MediaQueryListEvent) => {
    systemDark.value = event.matches;
  };
  watch(
    () =>
      settings.value.theme === "dark" ||
      (settings.value.theme === "system" && systemDark.value),
    (dark, previous) => {
      if (previous !== undefined && !reducedMotion()) {
        clearThemeTransition();
        root.classList.add("changing-theme");
        themeTimer = window.setTimeout(clearThemeTransition, 300);
      }
      root.classList.toggle("dark", dark);
    },
    { immediate: true },
  );
  watch(locale, (value) => (document.documentElement.lang = value), {
    immediate: true,
  });
  onMounted(() => media.addEventListener("change", updateSystem));
  onUnmounted(() => {
    clearThemeTransition();
    media.removeEventListener("change", updateSystem);
  });
}
