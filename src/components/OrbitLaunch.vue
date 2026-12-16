<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";

const emit = defineEmits<{ done: [] }>();
const launch = ref<HTMLElement>();
const landingMs = 1720;
const dockMs = 480;
const drawMs = landingMs - dockMs;
const revealMs = 480;
const centerX = (rect: DOMRect) => rect.left + rect.width / 2;
const centerY = (rect: DOMRect) => rect.top + rect.height / 2;
const finish = () => emit("done");
const media = window.matchMedia("(prefers-reduced-motion: reduce)");
const events = ["pointerdown", "keydown", "resize", "blur"] as const;
function onVisibilityChange() {
  if (document.hidden) finish();
}
let app: HTMLElement | null;
const docking: Animation[] = [];
let reveal: Animation | undefined;
let timeout: number;

onMounted(() => {
  app = document.getElementById("app");
  const target = app?.querySelector<HTMLElement>(".brand-mark");
  const targetName = app?.querySelector<HTMLElement>(".brand-name");
  const group = launch.value;
  const logo = group?.querySelector("svg");
  const glow = group?.querySelector<HTMLElement>(".launch-glow");
  const name = group?.querySelector<HTMLElement>(".brand-name");
  if (
    !app?.animate ||
    !group ||
    !logo ||
    !glow ||
    !name ||
    !target ||
    !targetName ||
    media.matches
  )
    return finish();

  // The real page stays mounted and initializes behind the clip. Measure its
  // brand so the same handoff works with the narrow horizontal navigation.
  const bounds = app.getBoundingClientRect();
  const mark = target.getBoundingClientRect();
  const word = targetName.getBoundingClientRect();
  const start = group.getBoundingClientRect();
  const x = centerX(mark) - bounds.left;
  const y = centerY(mark) - bounds.top;
  const nameX = centerX(word) - centerX(mark);
  const nameY = centerY(word) - centerY(mark);
  const timing = {
    delay: drawMs,
    duration: dockMs,
    easing: "cubic-bezier(.45,0,.18,1)",
    fill: "both",
  } as const;
  app.inert = true;
  docking.push(
    group.animate(
      [
        { transform: "none" },
        {
          transform: `translate(${centerX(mark) - centerX(start)}px, ${centerY(mark) - centerY(start)}px)`,
        },
      ],
      timing,
    ),
    // Keep one soft backdrop behind both elements while their layout changes.
    glow.animate(
      [
        { transform: "translateY(24px)" },
        {
          offset: 0.6,
          transform: `translate(${nameX * 0.85}px, 12px) scale(1, .6)`,
        },
        { transform: `translateX(${nameX * 0.7}px) scale(.62, .27)` },
      ],
      timing,
    ),
    logo.animate(
      [
        { transform: "none", filter: "drop-shadow(0 5px 9px #0c2c2221)" },
        { transform: `scale(${mark.width / start.width})`, filter: "none" },
      ],
      timing,
    ),
    // Swing the name around the ring as the stacked brand becomes one row.
    name.animate(
      [
        { transform: "translate(0, 100px) scale(1.9)" },
        {
          offset: 0.6,
          transform: `translate(${nameX * 1.4}px, 44px) scale(1.36)`,
        },
        { transform: `translate(${nameX}px, ${nameY}px)` },
      ],
      timing,
    ),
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
      delay: landingMs,
      duration: revealMs,
      easing: "cubic-bezier(.32,0,.16,1)",
      fill: "both",
    },
  );
  reveal.onfinish = finish;
  for (const type of events) window.addEventListener(type, finish, true);
  document.addEventListener("visibilitychange", onVisibilityChange);
  media.addEventListener("change", finish);
  timeout = window.setTimeout(finish, landingMs + revealMs + 250);
});
onUnmounted(() => {
  window.clearTimeout(timeout);
  for (const type of events) window.removeEventListener(type, finish, true);
  document.removeEventListener("visibilitychange", onVisibilityChange);
  media.removeEventListener("change", finish);
  for (const animation of docking) animation.cancel();
  reveal?.cancel();
  if (app) app.inert = false;
});
</script>
<template>
  <Teleport to="body">
    <div
      ref="launch"
      class="orbit-launch"
      :style="{
        '--orbit-draw-time': `${drawMs}ms`,
        '--orbit-dock-time': `${dockMs}ms`,
      }"
      aria-hidden="true"
    >
      <div class="launch-glow"></div>
      <svg viewBox="0 0 256 256" width="184" height="184">
        <path
          pathLength="1"
          d="M205.274 107.294 A80 80 0 1 1 148.706 50.726"
          stroke="currentColor"
          stroke-width="24"
          fill="none"
        />
        <circle cx="208" cy="128" r="18" fill="currentColor" />
      </svg>
      <span class="brand-name">Orivelle <strong>Orbit</strong></span>
    </div>
  </Teleport>
</template>

<style>
.orbit-launch {
  position: fixed;
  inset: 0 0 48px;
  margin: auto;
  width: max-content;
  height: max-content;
  z-index: 20;
  pointer-events: none;
}
.orbit-launch svg {
  position: relative;
  color: var(--accent);
}
.orbit-launch .brand-name {
  position: absolute;
  inset: 0;
  margin: auto;
  width: max-content;
  height: max-content;
  white-space: nowrap;
  text-shadow: 0 0 3px color-mix(in srgb, var(--page) 75%, transparent);
  animation: orbit-name-in 340ms 180ms ease-out backwards;
}
.orbit-launch .launch-glow {
  position: absolute;
  inset: -35%;
  opacity: 0.66;
  background: radial-gradient(
    closest-side,
    var(--page) 0%,
    color-mix(in srgb, var(--page) 86%, transparent) 41%,
    color-mix(in srgb, var(--page) 56%, transparent) 65%,
    color-mix(in srgb, var(--page) 13%, transparent) 86%,
    transparent
  );
  animation:
    orbit-glow-in 340ms ease-out backwards,
    orbit-glow-out calc(var(--orbit-dock-time) + 120ms) var(--orbit-draw-time)
      cubic-bezier(0.65, 0, 1, 0.6) forwards;
}
@keyframes orbit-name-in {
  from {
    opacity: 0;
  }
}
@keyframes orbit-glow-in {
  from {
    opacity: 0;
    scale: 0.8;
  }
}
@keyframes orbit-glow-out {
  to {
    opacity: 0;
  }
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
