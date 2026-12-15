import type { Directive } from "vue";

export function reducedMotion() {
  return (
    window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false
  );
}

// CSS media queries don't stop animations created with the Web Animations API.
export function animateMotion(
  target: Element | undefined,
  frames: Keyframe[],
  options: KeyframeAnimationOptions,
) {
  if (!target?.animate || reducedMotion()) return;
  const media = window.matchMedia("(prefers-reduced-motion: reduce)");
  const animation = target.animate(frames, options);
  const stop = () => animation.cancel();
  media.addEventListener("change", stop, { once: true });
  const dispose = () => media.removeEventListener("change", stop);
  animation.addEventListener("finish", dispose, { once: true });
  animation.addEventListener("cancel", dispose, { once: true });
  return animation;
}

// A refresh can finish at any angle. Ease forward to the next upright position.
const spins = new WeakMap<HTMLElement, Animation>();
function refresh(button: HTMLElement, busy: boolean) {
  const icon = button.querySelector("svg");
  if (!icon?.animate) return;
  const previous = spins.get(button);
  const turn = previous?.effect?.getComputedTiming().progress ?? 0;
  previous?.cancel();
  spins.delete(button);
  if (!busy && !turn) return;
  const animation = animateMotion(
    icon,
    [
      { transform: "rotate(" + (busy ? 0 : turn) + "turn)" },
      { transform: "rotate(1turn)" },
    ],
    busy
      ? { duration: 850, iterations: Infinity }
      : { duration: Math.max(80, (1 - turn) * 270), easing: "ease-out" },
  );
  if (!animation) return;
  spins.set(button, animation);
  animation.onfinish = animation.oncancel = () => {
    if (spins.get(button) === animation) spins.delete(button);
  };
}

export const vRefresh: Directive<HTMLElement, boolean> = {
  mounted(el, { value }) {
    if (value) refresh(el, true);
  },
  updated(el, { value, oldValue }) {
    if (oldValue !== value) refresh(el, value);
  },
  unmounted(el) {
    spins.get(el)?.cancel();
  },
};
