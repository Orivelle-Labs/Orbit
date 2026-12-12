import { createRouter, createWebHashHistory } from "vue-router";
import HomePage from "./pages/HomePage.vue";

const scrollPositions = new Map<string, { left: number; top: number }>();
export const router = createRouter({
  history: createWebHashHistory(),
  scrollBehavior(to, _from, saved) {
    const content = document.querySelector<HTMLElement>(".main-shell");
    if (!content) return false;
    const previous = saved && scrollPositions.get(to.fullPath);
    const target = /^#client-(codex|claude)$/.test(to.hash)
      ? document.getElementById(to.hash.slice(1))
      : null;
    content.scrollTo(
      previous || {
        left: 0,
        top: target
          ? Math.max(
              0,
              target.getBoundingClientRect().top -
                content.getBoundingClientRect().top +
                content.scrollTop -
                16,
            )
          : 0,
      },
    );
    return false;
  },
  routes: [
    { path: "/", name: "home", component: HomePage },
    {
      path: "/images",
      name: "images",
      component: () => import("./pages/ImagesPage.vue"),
    },
    {
      path: "/access",
      name: "access",
      component: () => import("./pages/AccessPage.vue"),
    },
    {
      path: "/api-keys",
      name: "api-keys",
      component: () => import("./pages/ApiKeysPage.vue"),
    },
    {
      path: "/usage",
      name: "usage",
      component: () => import("./pages/UsagePage.vue"),
    },
    {
      path: "/settings",
      name: "settings",
      component: () => import("./pages/SettingsPage.vue"),
    },
    { path: "/:pathMatch(.*)*", redirect: "/" },
  ],
});
router.beforeEach((_to, from) => {
  const content = document.querySelector<HTMLElement>(".main-shell");
  if (content)
    scrollPositions.set(from.fullPath, {
      left: content.scrollLeft,
      top: content.scrollTop,
    });
});
