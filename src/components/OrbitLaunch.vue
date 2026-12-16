<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";

const emit = defineEmits<{ done: [] }>();
const logo = ref<SVGSVGElement>();
const drawMs = 1720;
const finish = () => emit("done");
const media = window.matchMedia("(prefers-reduced-motion: reduce)");
const events = ["pointerdown", "keydown", "resize", "blur"] as const;
function onVisibilityChange() {
  if (document.hidden) finish();
}
let app: HTMLElement | null;
let dock: Animation | undefined;
let reveal: Animation | undefined;
let timeout: number;

onMounted(() => {
  app = document.getElementById("app");
  const target = app?.querySelector<HTMLElement>(".brand-mark");
  if (!app?.animate || !logo.value || !target || media.matches) return finish();

  // The real page stays mounted and initializes behind the clip. Measure its
  // brand so the same handoff works with the narrow horizontal navigation.
  const bounds = app.getBoundingClientRect();
  const mark = target.getBoundingClientRect();
  const start = logo.value.getBoundingClientRect();
  const x = mark.left + mark.width / 2 - bounds.left;
  const y = mark.top + mark.height / 2 - bounds.top;
  const dockMs = 480;
  const revealMs = 480;
  app.inert = true;
  dock = logo.value.animate(
    [
      { transform: "none" },
      {
        transform: `translate(${x - bounds.width / 2}px, ${y - bounds.height / 2}px) scale(${mark.width / start.width})`,
        filter: "none",
      },
    ],
    {
      delay: drawMs,
      duration: dockMs,
      easing: "cubic-bezier(.45,0,.18,1)",
      fill: "both",
    },
  );
  reveal = app.animate(
    [
      {
        clipPath: `inset(${y}px ${bounds.width - x}px ${bounds.height - y}px ${x}px round 28px)`,
      },
      // Clear the near edges first so the title and navigation settle early.
      {
        offset: 0.4,
        clipPath: `inset(0px ${(bounds.width - x) * 0.6}px ${(bounds.height - y) * 0.6}px 0px round 18px)`,
      },
      { clipPath: "inset(0px 0px 0px 0px round 0px)" },
    ],
    {
      delay: drawMs + dockMs,
      duration: revealMs,
      easing: "cubic-bezier(.32,0,.16,1)",
      fill: "both",
    },
  );
  reveal.onfinish = finish;
  for (const type of events) window.addEventListener(type, finish, true);
  document.addEventListener("visibilitychange", onVisibilityChange);
  media.addEventListener("change", finish);
  timeout = window.setTimeout(finish, drawMs + dockMs + revealMs + 250);
});
onUnmounted(() => {
  window.clearTimeout(timeout);
  for (const type of events) window.removeEventListener(type, finish, true);
  document.removeEventListener("visibilitychange", onVisibilityChange);
  media.removeEventListener("change", finish);
  dock?.cancel();
  reveal?.cancel();
  if (app) app.inert = false;
});
</script>
<template>
  <Teleport to="body">
    <svg
      ref="logo"
      class="orbit-launch"
      :style="{ '--orbit-draw-time': `${drawMs}ms` }"
      aria-hidden="true"
      viewBox="0 0 256 256"
      width="144"
      height="144"
    >
      <path
        pathLength="1"
        d="M205.274 107.294 A80 80 0 1 1 148.706 50.726"
        stroke="currentColor"
        stroke-width="24"
        fill="none"
      />
      <circle cx="208" cy="128" r="18" fill="currentColor" />
    </svg>
  </Teleport>
</template>

<style>
.orbit-launch {
  position: fixed;
  inset: 0;
  margin: auto;
  z-index: 20;
  color: var(--accent);
  filter: drop-shadow(0 0 2px var(--page)) drop-shadow(0 4px 10px #0c2c2240);
  pointer-events: none;
}
.orbit-launch path {
  stroke-dasharray: 1;
  animation: orbit-draw calc(var(--orbit-draw-time) - 80ms) 80ms
    cubic-bezier(0.25, 0.5, 0.5, 1) both;
}
.orbit-launch circle {
  transform-origin: 128px 128px;
  animation: orbit-trace calc(var(--orbit-draw-time) - 48ms) 48ms
    cubic-bezier(0.25, 0.5, 0.5, 1) both;
}
@keyframes orbit-trace {
  from {
    transform: rotate(-15deg);
    opacity: 0;
  }
  12% {
    opacity: 1;
  }
  to {
    transform: rotate(315deg) translateX(10px);
  }
}
@keyframes orbit-draw {
  from {
    stroke-dashoffset: 1;
  }
  to {
    stroke-dashoffset: 0;
  }
}
</style>
