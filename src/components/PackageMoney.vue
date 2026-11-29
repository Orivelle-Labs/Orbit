<script setup lang="ts">
import { computed, ref } from "vue";
import type { Money } from "../shared/contracts";
import { packageMoney } from "../shared/session-packages";
import { t } from "../shared/i18n";
const props = defineProps<{ value: Money | null | undefined }>();
const amount = computed(() => packageMoney(props.value));
const inspect = ref(false);
</script>
<template>
  <span :title="amount.exact ?? undefined" data-package-money>
    {{ amount.display }}
    <button
      v-if="amount.approximate"
      type="button"
      class="text-button"
      :aria-expanded="inspect"
      @click="inspect = !inspect"
    >
      {{ t("packages.exactAmount") }}
    </button>
    <span v-if="inspect && amount.approximate" data-package-exact>{{
      amount.exact
    }}</span>
  </span>
</template>
