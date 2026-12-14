import { onUnmounted, useTemplateRef, shallowRef, watch } from "vue";
import type { HistoryImage } from "../shared/contracts";
import { animateMotion, reducedMotion } from "../shared/motion";

export function useImageZoom() {
  const enlarged = shallowRef<HistoryImage | null>(null);
  const zoomImage = useTemplateRef<HTMLImageElement>("zoomImage");
  let origin: HTMLImageElement | null = null;
  let flight: Animation | undefined;
  let closing = false;

  function reset() {
    flight?.cancel();
    flight = undefined;
    origin = null;
    closing = false;
  }
  function openZoom(image: HistoryImage, from: HTMLImageElement | null) {
    reset();
    origin = from;
    enlarged.value = image;
  }
  function animateZoom(out = false) {
    const image = zoomImage.value;
    const dialog = image?.closest<HTMLElement>(".dialog-content");
    if (!image || !dialog?.animate || !origin?.isConnected || reducedMotion())
      return;
    const start = origin.getBoundingClientRect();
    flight?.cancel();
    const end = image.getBoundingClientRect();
    const box = dialog.getBoundingClientRect();
    if (
      !end.width ||
      !end.height ||
      !start.width ||
      !start.height ||
      start.bottom <= 0 ||
      start.top >= window.innerHeight
    )
      return;
    // Map the image centers, not the modal centers. Captions and button rows
    // contribute to the panel height and may wrap in the narrow layout.
    const scale = Math.min(
      1,
      start.width / end.width,
      start.height / end.height,
    );
    const x = start.left + start.width / 2 - (end.left + end.width / 2);
    const y = start.top + start.height / 2 - (end.top + end.height / 2);
    const center =
      end.left +
      end.width / 2 -
      box.left +
      "px " +
      (end.top + end.height / 2 - box.top) +
      "px";
    const thumb = {
      transformOrigin: center,
      transform:
        "translate(-50%, -50%) translate(" +
        x +
        "px, " +
        y +
        "px) scale(" +
        scale +
        ")",
      opacity: 0.18,
    };
    const full = {
      transformOrigin: center,
      transform: "translate(-50%, -50%)",
      opacity: 1,
    };
    flight = animateMotion(dialog, out ? [full, thumb] : [thumb, full], {
      duration: out ? 280 : 360,
      easing: "cubic-bezier(.32,0,.18,1)",
      fill: out ? "forwards" : "none",
    });
    return flight;
  }
  watch(
    zoomImage,
    (image) => {
      if (image) animateZoom();
    },
    { flush: "post" },
  );
  watch(
    enlarged,
    (image) => {
      if (!image) reset();
    },
    { flush: "sync" },
  );
  function closeZoom() {
    if (closing) return;
    if (!reducedMotion() && flight?.playState === "running") {
      flight.reverse();
    } else if (!animateZoom(true)) {
      enlarged.value = null;
      return;
    }
    closing = true;
    const returning = flight!;
    returning.onfinish = returning.oncancel = () => {
      if (flight === returning) enlarged.value = null;
    };
  }
  onUnmounted(reset);
  return { enlarged, openZoom, closeZoom };
}
