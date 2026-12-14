<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";

const emit = defineEmits<{ done: [] }>();
const launch = ref<HTMLElement>();
const finish = () => emit("done");
let timeout: number;
const events = [
  "pointerdown",
  "keydown",
  "resize",
  "blur",
  "visibilitychange",
] as const;
const media = window.matchMedia("(prefers-reduced-motion: reduce)");

onMounted(() => {
  // Land on the live brand, including the narrow horizontal navigation layout.
  const target = document.querySelector<HTMLElement>(".brand-mark");
  const word = document.querySelector<HTMLElement>(".brand-name");
  if (!launch.value || !target || !word || media.matches) return finish();
  const mark = target.getBoundingClientRect();
  const name = word.getBoundingClientRect();
  const style = launch.value.style;
  style.setProperty("--mark-x", mark.left + mark.width / 2 + "px");
  style.setProperty("--mark-y", mark.top + mark.height / 2 + "px");
  style.setProperty("--mark-scale", String(mark.width / 132));
  style.setProperty("--name-x", name.left + name.width / 2 + "px");
  style.setProperty("--name-y", name.top + name.height / 2 + "px");
  for (const type of events) window.addEventListener(type, finish, true);
  media.addEventListener("change", finish);
  timeout = window.setTimeout(finish, 1150);
});
onUnmounted(() => {
  window.clearTimeout(timeout);
  for (const type of events) window.removeEventListener(type, finish, true);
  media.removeEventListener("change", finish);
});
</script>
<template>
  <div
    ref="launch"
    class="orbit-launch"
    aria-hidden="true"
    @animationend.self="finish"
  >
    <svg viewBox="0 0 256 256" width="132" height="132">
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
</template>

<style>
.orbit-launch {
  position: fixed;
  inset: 0;
  z-index: 20;
  pointer-events: none;
}
.orbit-launch::before {
  content: "";
  position: absolute;
  inset: 0;
  background:
    radial-gradient(
      ellipse at 50% 47%,
      color-mix(in srgb, var(--accent-soft) 57%, var(--page)),
      transparent 56%
    ),
    var(--page);
  animation: orbit-clear 360ms 680ms ease-in-out both;
}
.orbit-launch svg,
.orbit-launch .brand-name {
  position: absolute;
  top: 0;
  left: 0;
  white-space: nowrap;
  animation: orbit-dock 314ms 602ms cubic-bezier(0.42, 0, 0.58, 1) both;
}
.orbit-launch svg {
  color: var(--accent);
}
.orbit-launch path {
  stroke-dasharray: 1;
  animation: orbit-draw 452ms 88ms cubic-bezier(0.25, 0.5, 0.5, 1) both;
}
.orbit-launch circle {
  transform-origin: 128px 128px;
  animation: orbit-trace 486ms 70ms cubic-bezier(0.25, 0.5, 0.5, 1) both;
}
.orbit-launch .brand-name {
  animation-name: orbit-word, orbit-appear;
  animation-delay: 602ms, 398ms;
  animation-duration: 314ms, 185ms;
}
.orbit-launch .brand-name strong {
  font-weight: 650;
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
@keyframes orbit-dock {
  from {
    transform: translate(calc(50vw - 50%), calc(50vh - 50% - 20px)) scale(1);
  }
  to {
    transform: translate(calc(var(--mark-x) - 50%), calc(var(--mark-y) - 50%))
      scale(var(--mark-scale));
  }
}
@keyframes orbit-word {
  from {
    transform: translate(calc(50vw - 50%), calc(50vh + 55px)) scale(1.58);
  }
  to {
    transform: translate(calc(var(--name-x) - 50%), calc(var(--name-y) - 50%))
      scale(1);
  }
}
@keyframes orbit-clear {
  66%,
  to {
    opacity: 0;
  }
}
@keyframes orbit-appear {
  from {
    opacity: 0;
  }
}
</style>
