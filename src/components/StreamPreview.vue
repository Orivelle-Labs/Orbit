<script setup lang="ts">
import { ref, watch } from "vue";
import { t } from "../shared/i18n";

const props = defineProps<{ src: string; index: number }>();
// Keep the decoded frame visible until its successor actually loads.
// The parent keys this component to the task, so frames never cross tasks.
const current = ref(props.src);
watch(
  () => [props.src, props.index] as const,
  ([src], _, onCleanup) => {
    const next = new Image();
    next.onload = () => {
      current.value = src;
    };
    onCleanup(() => {
      next.onload = null;
    });
    next.src = src;
  },
);
</script>
<template>
  <figure class="partial-image-preview">
    <div class="preview-layers">
      <Transition
        name="stream-frame"
        @before-leave="(element) => element.setAttribute('aria-hidden', 'true')"
      >
        <img :key="current" :src="current" :alt="t('images.partialPreview')" />
      </Transition>
    </div>
    <figcaption class="field-hint">{{ t("images.partialPreview") }}</figcaption>
  </figure>
</template>
