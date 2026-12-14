<script setup lang="ts">
import OrbitIcon from "./OrbitIcon.vue";
withDefaults(
  defineProps<{
    tone?: "neutral" | "success" | "warning" | "error";
    text?: string;
    checked?: boolean;
  }>(),
  { tone: "neutral", text: "" },
);
</script>
<template>
  <span class="badge" :class="`badge-${tone}`"
    ><OrbitIcon
      v-if="checked"
      class="badge-check"
      name="check"
      :size="14"
    /><span v-else class="badge-dot" aria-hidden="true" /><slot>{{
      text
    }}</slot></span
  >
</template>
