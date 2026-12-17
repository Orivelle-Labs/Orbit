<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, toRefs, watch } from "vue";
import { TabsContent, TabsList, TabsRoot, TabsTrigger } from "reka-ui";
import { useOrbitStore } from "../stores/orbit";
import { subscribeImageInputs, subscribeImageDrag } from "../shared/bridge";
import { useImageZoom } from "../composables/useImageZoom";
import StreamPreview from "../components/StreamPreview.vue";
import type {
  HistoryImage,
  ImageInput,
  ImageInputsEvent,
  ImageParameters,
  TaskView,
} from "../shared/contracts";
import { CAPABILITIES } from "../shared/contracts";
import {
  formatBytes,
  formatUpdatedAt,
  nodeName,
  safePreviewUrl,
  utf8Bytes,
} from "../shared/format";
import { locale, t, type MessageKey } from "../shared/i18n";
import OrbitIcon from "../components/OrbitIcon.vue";
import OrbitDialog from "../components/OrbitDialog.vue";
import OrbitSelect from "../components/OrbitSelect.vue";
import ImageHistoryDetails from "../components/ImageHistoryDetails.vue";
import ImagePricingSummary from "../components/ImagePricingSummary.vue";
import { imagePriceProfiles } from "../shared/image-pricing";
import StatusBadge from "../components/StatusBadge.vue";
import {
  imageTaskStatus,
  localImageLabel,
  canRetryImageSave,
  imageInProgress,
  needsImageAttention,
} from "../shared/image-task";
import {
  imageParameterFields,
  imageParameterLabel,
  supportedImageParameters,
  imageFailureMessage,
  imageAdjustedLabels,
  IMAGE_ADJUSTED_LABELS,
  imageCountLabel,
  type ImageSelectParameter,
} from "../shared/image-parameters";
import {
  workbenchConstraints,
  workbenchParameterError,
  adjustedImageParameters,
} from "../shared/image-api";
const store = useOrbitStore();
const composer = ref<HTMLFormElement | null>(null);
const tab = ref("create");
const { prompt, modelId, inputs, mask, markup, parameters, advanced } = toRefs(
  store.imageDraft,
);
watch(
  [tab, modelId],
  ([currentTab, selected], _, onCleanup) => {
    if (currentTab === "create")
      onCleanup(store.observeData(selected ? "prices" : "catalog"));
  },
  { immediate: true },
);
const { enlarged, openZoom, closeZoom } = useImageZoom();
const dragging = ref(false);
let stopDrag: (() => void) | undefined;
const detailImageId = ref<string | null>(null);
const detailImage = computed(
  () =>
    store.taskImages.find((image) => image.id === detailImageId.value) ?? null,
);
const detailTask = computed(() =>
  detailImage.value ? historyTask(detailImage.value) : null,
);
const deleteImageIds = ref<string[]>([]);
const renamingImage = ref<HistoryImage | null>(null);
const imageTitle = ref("");
const titleValid = computed(
  () =>
    [...imageTitle.value.trim()].length <= 120 &&
    !/[\u0000-\u001f\u007f-\u009f]/u.test(imageTitle.value.trim()),
);
const now = ref(Date.now());
let timer: number | undefined;
let unsubscribe: (() => void) | undefined;
let alive = true;
const model = computed(
  () => store.imageModels.find((item) => item.id === modelId.value) ?? null,
);
const constraints = computed(() =>
  workbenchConstraints(
    model.value?.image_parameters ?? null,
    model.value?.image_api_parameters,
  ),
);
const currentNode = computed(() => {
  const index = store.state.nodes.findIndex(
    (node) => node.id === store.activeConnection?.node_id,
  );
  const node = store.state.nodes[index];
  return node
    ? nodeName(node, index)
    : t(store.account ? "access.noNode" : "access.noConnection");
});
const apiCaps = computed(() => model.value?.image_api_parameters ?? null);
const parameterFields = computed(() => {
  const fields = imageParameterFields(constraints.value);
  if (apiCaps.value?.moderations.length)
    fields.push({
      key: "moderation",
      label: "images.moderation",
      values: apiCaps.value.moderations,
    });
  if (inputs.value.length && apiCaps.value?.input_fidelities.length)
    fields.push({
      key: "input_fidelity",
      label: "images.inputFidelity",
      values: apiCaps.value.input_fidelities,
    });
  return fields;
});
const selectFields = computed(() =>
  parameterFields.value.filter(
    (field) => !["n", "background"].includes(field.key),
  ),
);
const resultLimit = computed(() =>
  parameters.value.output_format === "svg"
    ? 1
    : Math.max(1, constraints.value?.max_results ?? 1),
);
const backgroundHint = computed<MessageKey>(() => {
  if (!["png", "webp"].includes(parameters.value.output_format ?? "png"))
    return "images.transparentFormat";
  if (!constraints.value?.backgrounds.includes("transparent"))
    return "images.transparentUnavailable";
  if (!constraints.value.backgrounds.includes("opaque"))
    return "images.opaqueUnavailable";
  return parameters.value.background === "transparent"
    ? "images.transparentBackgroundHint"
    : "images.opaqueBackgroundHint";
});
const canToggleBackground = computed(() =>
  ["images.transparentBackgroundHint", "images.opaqueBackgroundHint"].includes(
    backgroundHint.value,
  ),
);
const adjustedParameters = computed(() =>
  adjustedImageParameters(
    parameters.value,
    inputs.value.length,
    prompt.value,
    !!mask.value,
    !!markup.value,
  ),
);
const pricingScenario = computed(() =>
  adjustedParameters.value.length
    ? ("advanced" as const)
    : ("standard" as const),
);
const priceUnavailable = computed(
  () =>
    imagePriceProfiles(model.value).find(
      (profile) => profile.scenario === pricingScenario.value,
    )?.status === "unconfigured",
);
const parameterLabels = computed(() => {
  const adjusted = new Set(adjustedParameters.value);
  if (parameters.value.background === "transparent") adjusted.add("background");
  return Object.keys(IMAGE_ADJUSTED_LABELS)
    .filter((key) => adjusted.has(key))
    .flatMap((key) =>
      key === "background"
        ? [t("images.transparentBackground")]
        : imageAdjustedLabels([key]),
    );
});
const parameterSummaryShort = computed(() =>
  parameterLabels.value.length
    ? parameterLabels.value.join(locale.value === "zh-CN" ? "、" : ", ")
    : t("images.defaultParametersShort"),
);
const parameterSummary = computed(() =>
  parameterLabels.value.length
    ? t("images.adjustedParameters") + " " + parameterSummaryShort.value
    : t("images.defaultParameters"),
);
const customSize = computed(
  () =>
    !!parameters.value.size &&
    parameters.value.size !== "auto" &&
    !constraints.value?.sizes.includes(parameters.value.size),
);
function fieldValue(key: ImageSelectParameter): string {
  const value = parameters.value[key];
  if (key === "size" && customSize.value) return "__custom__";
  return value === undefined
    ? key === "n"
      ? "1"
      : key === "output_format"
        ? "png"
        : key === "input_fidelity"
          ? "low"
          : key === "complexity"
            ? "__default__"
            : "auto"
    : String(value);
}
function fieldOptions(field: ReturnType<typeof imageParameterFields>[number]) {
  const values = field.values.map((value) => ({
    value,
    label: imageParameterLabel(value),
  }));
  if (field.key === "size" && constraints.value?.custom_size)
    values.push({ value: "__custom__", label: t("images.customSize") });
  if (field.key === "complexity")
    values.unshift({ value: "__default__", label: t("images.serviceDefault") });
  return values;
}
function setDimension(axis: number, event: Event) {
  const size = (parameters.value.size ?? "1536x864").split("x");
  size[axis] = (event.target as HTMLInputElement).value;
  parameters.value = { ...parameters.value, size: size.join("x") };
}
function setNumeric(
  key:
    | "output_compression"
    | "partial_images"
    | "frame_count"
    | "frame_duration_ms",
  event: Event,
) {
  const value = (event.target as HTMLInputElement).value;
  if (!value) {
    const next = { ...parameters.value };
    delete next[key];
    parameters.value = next;
    return;
  }
  parameters.value = { ...parameters.value, [key]: Number(value) };
}
function setStream(event: Event) {
  const stream = (event.target as HTMLInputElement).checked;
  parameters.value = {
    ...parameters.value,
    stream,
    partial_images: stream ? (parameters.value.partial_images ?? 1) : 0,
  };
}
function setBackground(event: Event) {
  if (!canToggleBackground.value) return;
  parameters.value = {
    ...parameters.value,
    background: (event.target as HTMLInputElement).checked
      ? "transparent"
      : "opaque",
  };
}
function setResultCount(event: Event) {
  const count = Number((event.target as HTMLInputElement).value);
  if (Number.isInteger(count) && count >= 1 && count <= resultLimit.value)
    parameters.value = { ...parameters.value, n: count };
}
function setSvgModel(event: Event) {
  const value = (event.target as HTMLInputElement).value;
  const next = { ...parameters.value };
  if (!value) delete next.svg;
  else next.svg = { ...next.svg, model: value };
  parameters.value = next;
}
function setSvgEffort(value: string) {
  const next = { ...parameters.value };
  if (value === "__default__") {
    if (next.svg) next.svg = { model: next.svg.model };
  } else
    next.svg = { model: next.svg?.model ?? "", reasoning: { effort: value } };
  parameters.value = next;
}
function supportedParameters(values: ImageParameters): ImageParameters {
  const supported = supportedImageParameters(values, constraints.value);
  const backgrounds = constraints.value?.backgrounds ?? [];
  const background =
    supported.background ??
    (backgrounds.includes("opaque") ? "opaque" : backgrounds[0]);
  return background ? { ...supported, background } : supported;
}
const currentParameters = computed(() => parameters.value);
const parameterError = computed(() =>
  model.value
    ? workbenchParameterError(
        parameters.value,
        constraints.value,
        apiCaps.value,
        inputs.value.length,
        !!mask.value,
        !!markup.value,
      )
    : null,
);
const promptBytes = computed(() =>
  apiCaps.value ? [...prompt.value].length : utf8Bytes(prompt.value),
);
const promptLimit = computed(() =>
  apiCaps.value
    ? Math.min(32000, apiCaps.value.prompt_maximum_characters)
    : Math.min(constraints.value?.prompt_maximum_bytes ?? 32768, 32768),
);
const activeTask = computed(() => store.imagePreviewTask);
const taskStatus = computed(
  () => activeTask.value && imageTaskStatus(activeTask.value, store.taskImages),
);
const retryAvailable = computed(
  () => !!activeTask.value && canRetryImageSave(activeTask.value),
);
const anotherRequest = computed(
  () => !!activeTask.value && needsImageAttention(activeTask.value),
);
const taskOptions = computed(() =>
  store.imageTasksToReview.map((task) => ({
    value: task.id,
    label: `${task.id.slice(0, 8)} · ${localImageLabel(task)}`,
    detail: task.started_at ? formatUpdatedAt(task.started_at) : undefined,
  })),
);
// A failed selection belongs to this visit. The tray can explicitly target
// a task before the router mounts this page or while History is selected.
watch(
  tab,
  (current) => {
    if (
      current === "create" &&
      !store.imageTaskOpenRequested &&
      activeTask.value?.state === "failed"
    )
      store.imagePreviewTaskId = null;
  },
  { immediate: true, flush: "sync" },
);
watch(
  () => store.imageTaskOpenRequested,
  (requested) => {
    if (!requested) return;
    tab.value = "create";
    store.imageTaskOpenRequested = false;
  },
  { immediate: true },
);
const requestedModelLabel = computed(
  () =>
    activeTask.value?.requested_model_label ??
    store.models.find((item) => item.id === activeTask.value?.requested_model)
      ?.label ??
    null,
);
const resultImages = computed(() =>
  store.taskImages.filter(
    (image) =>
      (activeTask.value?.id === store.imagePreviewTaskId ||
        activeTask.value?.state === "partially_completed") &&
      activeTask.value?.id === image.task_id &&
      activeTask.value.image_ids.includes(image.id),
  ),
);
const active = computed(
  () => !!activeTask.value && imageInProgress(activeTask.value),
);
const inputLimit = computed(() => constraints.value?.max_inputs ?? 5);
const remainingInputs = computed(() => inputLimit.value - inputs.value.length);
const preparing = computed(
  () =>
    store.busy.has("image-inputs") ||
    store.busy.has("image-reedit") ||
    store.imageDraftRefreshing,
);
const draftLocked = computed(
  () =>
    store.busy.has("image-submit") ||
    store.imageTasksToReview.some(imageInProgress),
);
const canManageHistory = computed(
  () =>
    !!store.account &&
    !!store.activeConnection &&
    !store.state.maintenance_active,
);
const canPrepare = computed(
  () => canManageHistory.value && !preparing.value && !draftLocked.value,
);
const submitReason = computed<MessageKey | null>(() => {
  if (!store.initialized) return "access.waitDetection";
  if (!store.account) return "access.connectAccountFirst";
  if (store.state.maintenance_active) return "access.waitMaintenance";
  if (
    store.state.session.status === "refreshing" ||
    store.busy.has("refresh-account")
  )
    return "access.waitConnection";
  if (store.state.session.inference_credential_status === "permission_denied")
    return "images.noPermission";
  if (store.state.session.inference_credential_status === "revoked")
    return "images.keyRevoked";
  if (store.state.session.inference_credential_status !== "ready")
    return "images.chooseKeyFirst";
  if (store.activeConnection?.permission_state !== "allowed")
    return "images.noPermission";
  if (
    !store.activeConnection.node_id ||
    !store.state.nodes.some(
      (node) => node.id === store.activeConnection?.node_id && node.available,
    )
  )
    return "access.chooseNodeFirst";
  if (!store.ready) return "access.waitConnection";
  if (preparing.value) return "images.preparingInputs";
  if (store.imageDraftInputsError && inputs.value.length)
    return "images.prepareInputsFailed";
  if (store.imageTasksToReview.some(imageInProgress))
    return "images.generationInProgress";
  if (store.busy.has("image-submit")) return "images.submitting";
  if (store.modelsLoading) return "access.waitModels";
  if (!store.imageModels.length) return "images.noModels";
  if (!model.value) return "images.chooseModel";
  if (priceUnavailable.value) return "images.priceUnavailable";
  if (!prompt.value.trim()) return "images.enterPrompt";
  if (promptBytes.value > promptLimit.value) return "images.fixPrompt";
  if (parameterError.value) return "images.fixParameters";
  if (remainingInputs.value < 0) return "images.inputLimit";
  if (
    !model.value.capabilities.includes(
      inputs.value.length
        ? CAPABILITIES.imageEdit
        : CAPABILITIES.imageGeneration,
    )
  )
    return inputs.value.length
      ? "images.editUnsupported"
      : "images.generationUnsupported";
  return null;
});
const canSubmit = computed(() => !submitReason.value);
const elapsed = computed(() =>
  activeTask.value?.started_at
    ? Math.max(
        0,
        Math.floor(
          (now.value - Date.parse(activeTask.value.started_at)) / 1000,
        ),
      )
    : 0,
);
function taskTone(task: TaskView) {
  return task.state === "completed"
    ? task.image_ids.length
      ? ("success" as const)
      : ("neutral" as const)
    : task.state === "failed" || task.state === "save_failed"
      ? ("error" as const)
      : task.state === "unconfirmed" ||
          task.state === "partially_completed" ||
          task.state === "cancelled"
        ? ("warning" as const)
        : ("neutral" as const);
}
watch(detailImage, (image, previous) => {
  if (image || !previous) return;
  if (enlarged.value?.id === previous.id) enlarged.value = null;
  if (renamingImage.value?.id === previous.id) renamingImage.value = null;
  detailImageId.value = null;
});
watch(
  () => store.imageDraftScope,
  () => {
    enlarged.value = null;
    detailImageId.value = null;
    deleteImageIds.value = [];
    renamingImage.value = null;
  },
);
watch(modelId, () => {
  mask.value = null;
  markup.value = null;
  parameters.value = supportedParameters({});
  advanced.value = false;
});
watch(
  () => inputs.value[0]?.id,
  () => {
    mask.value = null;
    markup.value = null;
    if (!inputs.value.length) {
      const next = { ...parameters.value };
      delete next.input_fidelity;
      parameters.value = next;
    }
  },
);
watch(constraints, (value) => {
  if (value) parameters.value = supportedParameters(parameters.value);
});
watch(
  () => [store.imageModels, store.modelsLoading],
  () => {
    if (
      !store.modelsLoading &&
      !store.imageModels.some((item) => item.id === modelId.value)
    )
      modelId.value = "";
  },
);
// A picker can return after navigation, a credential change or a draft reset.
// Even switching back to the original tab must not revive that request.
let inputContext = 0;
watch(
  [tab, modelId, () => store.scope, () => inputs.value[0]?.id],
  () => {
    inputContext++;
  },
  { flush: "sync" },
);
onMounted(async () => {
  void subscribeImageDrag((over) => {
    dragging.value =
      over &&
      tab.value === "create" &&
      canPrepare.value &&
      remainingInputs.value > 0 &&
      !document.querySelector('[role="dialog"]');
  }).then((stop) => {
    if (alive) stopDrag = stop;
    else stop();
  });
  timer = window.setInterval(() => {
    now.value = Date.now();
  }, 1000);
  const stop = await subscribeImageInputs((event) => {
    dragging.value = false;
    const connection = store.activeConnection;
    if (
      alive &&
      tab.value === "create" &&
      document.visibilityState === "visible" &&
      !document.querySelector('[role="dialog"]') &&
      connection &&
      event.drop_id &&
      Number.isSafeInteger(event.count) &&
      event.count > 0 &&
      event.account_id === connection.account_id &&
      event.connection_id === connection.id &&
      event.connection_revision === connection.revision
    )
      void chooseInputs({ drop: event });
  });
  if (alive) unsubscribe = stop;
  else stop();
});
onUnmounted(() => {
  alive = false;
  if (timer) window.clearInterval(timer);
  unsubscribe?.();
  stopDrag?.();
});
async function chooseInputs(
  selection: { drop?: ImageInputsEvent; purpose?: "mask" | "markup" } = {},
) {
  const { drop, purpose } = selection;
  const connection = store.activeConnection;
  if (!alive || !connection || !canPrepare.value || tab.value !== "create")
    return;
  const remaining = purpose ? 1 : remainingInputs.value;
  if ((drop?.count ?? 1) > remaining) {
    store.notify(t("images.inputLimit"), "error");
    return;
  }
  const context = inputContext;
  const result = await store.perform("image-inputs", "select_image_inputs", {
    connection_id: connection.id,
    expected_revision: connection.revision,
    remaining,
    ...(drop && { drop_id: drop.drop_id }),
    ...(purpose && { purpose }),
  });
  if (!result?.length) return;
  const release = () =>
    store.releaseImageInputs(
      connection,
      result.map(({ id }) => id),
    );
  if (!alive || context !== inputContext || !canPrepare.value) return release();
  if (!purpose) {
    const seen = new Set(inputs.value.map(({ id }) => id));
    const added = result.filter(({ id }) => !seen.has(id));
    if (added.length > remainingInputs.value) {
      store.notify(t("images.inputLimit"), "error");
      return release();
    }
    inputs.value.push(...added);
    return;
  }
  const item = result[0]!;
  const first = inputs.value[0];
  if (
    result.length !== 1 ||
    item.mime !== "image/png" ||
    !first ||
    item.width !== first.width ||
    item.height !== first.height ||
    !apiCaps.value?.[purpose] ||
    (purpose === "mask" && parameters.value.output_format === "gif")
  ) {
    store.notify(t("images.invalidMaterial"), "error");
    return release();
  }
  if (purpose === "mask") {
    mask.value = item;
    markup.value = null;
  } else {
    markup.value = item;
    mask.value = null;
  }
}
async function submit() {
  const connection = store.activeConnection;
  const captured = store.scope;
  if (!connection || !canSubmit.value) return;
  composer.value?.closest(".main-shell")?.scrollTo({
    top: 0,
    behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches
      ? "auto"
      : "smooth",
  });
  const result = await store.perform("image-submit", "create_image_task", {
    connection_id: connection.id,
    expected_revision: connection.revision,
    model_id: modelId.value,
    prompt: prompt.value,
    parameters: { ...currentParameters.value },
    input_ids: inputs.value.map((input) => input.id),
    ...(mask.value ? { mask_input_id: mask.value.id } : {}),
    ...(markup.value ? { markup_input_id: markup.value.id } : {}),
  });
  if (result && captured === store.scope) {
    store.acceptTask(result);
  }
  if (result) await store.refresh();
}
async function cancel() {
  if (!activeTask.value) return;
  const result = await store.perform("image-cancel", "cancel_image_task", {
    task_id: activeTask.value.id,
  });
  if (result) {
    store.acceptTask(result);
    await store.refresh();
  }
}
async function retrySave() {
  if (!activeTask.value || !retryAvailable.value) return;
  const id = activeTask.value.id;
  const scope = store.scope;
  const result = await store.perform("image-save", "retry_local_save", {
    task_id: id,
  });
  if (result?.id === id && scope === store.scope) {
    if (!store.imagePreviewTaskId || store.imagePreviewTaskId === id)
      store.acceptTask(result);
    await store.refresh();
  }
}
async function save(image: HistoryImage) {
  const result = await store.perform(`save-${image.id}`, "save_image_as", {
    image_id: image.id,
  });
  if (result?.saved) store.notify(t("common.saved"), "success");
}
async function copy(image: HistoryImage) {
  const result = await store.perform(`copy-${image.id}`, "copy_image", {
    image_id: image.id,
  });
  if (result?.copied) store.notify(t("common.copied"), "success");
}
async function edit(image: HistoryImage) {
  if (!referenceAllowed(image)) {
    store.notify(t("images.rasterReferenceOnly"), "error");
    return;
  }
  const connection = store.activeConnection;
  const context = inputContext;
  if (!connection || !canPrepare.value) return;
  const result = await store.perform("image-reedit", "use_history_as_input", {
    image_id: image.id,
    connection_id: connection.id,
    expected_revision: connection.revision,
  });
  if (result) {
    if (!alive || context !== inputContext || !canPrepare.value)
      return store.releaseImageInputs(connection, [result.id]);
    inputs.value = [result];
    if (store.imageModels.some((item) => item.id === image.requested_model))
      modelId.value = image.requested_model;
    store.imagePreviewTaskId = null;
    tab.value = "create";
    enlarged.value = null;
    detailImageId.value = null;
  }
}
function historyTask(image: HistoryImage) {
  const task = store.tasksById.get(image.task_id);
  return task?.account_id === image.account_id ? task : null;
}
function historyRequestId(image: HistoryImage) {
  return historyTask(image)?.request_id ?? image.id;
}
function historyTitle(image: HistoryImage) {
  return image.title || historyRequestId(image);
}
function rename(image: HistoryImage) {
  imageTitle.value = historyTitle(image);
  renamingImage.value = image;
}
async function saveTitle() {
  const image = renamingImage.value;
  const captured = store.imageDraftScope;
  if (!image || !titleValid.value) return;
  const result = await store.perform("image-rename", "rename_history_image", {
    image_id: image.id,
    title: imageTitle.value.trim(),
  });
  if (result && captured === store.imageDraftScope) {
    renamingImage.value = null;
    await store.refresh();
  }
}
async function deleteHistory() {
  const result = await store.perform("history-delete", "delete_history", {
    image_ids: [...deleteImageIds.value],
    confirmed: true,
  });
  if (result) {
    deleteImageIds.value = [];
    enlarged.value = null;
    detailImageId.value = null;
    await store.refresh();
    store.notify(t("common.deleted"), "success");
  }
}
function setParameter(key: ImageSelectParameter, value: string) {
  const next = { ...parameters.value };
  if (value === "__default__") {
    delete next[key];
    parameters.value = next;
    return;
  }
  if (key === "size" && value === "__custom__") {
    parameters.value = { ...next, size: "1536x864" };
    return;
  }
  if (key === "output_format") {
    if (!["png", "webp"].includes(value) && next.background === "transparent") {
      if (constraints.value?.backgrounds.includes("opaque"))
        next.background = "opaque";
      else delete next.background;
    }
    if (value === "svg") next.n = 1;
    if (!["jpeg", "webp"].includes(value)) delete next.output_compression;
    if (value !== "svg") delete next.svg;
    if (value !== "gif") {
      delete next.frame_count;
      delete next.frame_duration_ms;
    }
    if (["svg", "gif"].includes(value)) {
      delete next.stream;
      delete next.partial_images;
    }
  }
  parameters.value = { ...next, [key]: key === "n" ? Number(value) : value };
}
function imageDescription(image: HistoryImage) {
  return historyTask(image)?.prompt ?? t("images.generate");
}
function imageFormat(image: HistoryImage) {
  return image.mime === "image/svg+xml"
    ? "SVG"
    : image.mime.replace("image/", "").toUpperCase();
}
function referenceAllowed(image: HistoryImage) {
  return ["image/png", "image/jpeg", "image/webp"].includes(image.mime);
}
function copyLabel(image: HistoryImage) {
  return t(
    image.mime === "image/gif" ? "images.copyFirstFrame" : "action.copy",
  );
}
</script>
<template>
  <section class="page-heading">
    <p class="eyebrow">{{ t("images.eyebrow") }}</p>
    <h1>{{ t("images.title") }}</h1>
    <p class="page-description">{{ t("images.description") }}</p>
  </section>
  <TabsRoot v-model="tab" class="image-tabs"
    ><TabsList class="tab-list" :aria-label="t('nav.images')"
      ><TabsTrigger value="create" class="tab-trigger"
        ><OrbitIcon name="images" />{{ t("images.create") }}</TabsTrigger
      ><TabsTrigger value="history" class="tab-trigger"
        ><OrbitIcon name="history" />{{ t("images.history")
        }}<span v-if="store.history.length" class="tab-count">{{
          store.history.length + (store.nextImages ? "+" : "")
        }}</span></TabsTrigger
      ></TabsList
    >
    <TabsContent value="create" class="image-workbench"
      ><form ref="composer" class="image-composer" @submit.prevent="submit">
        <div class="composer-connection">
          <span
            class="connection-dot"
            :class="{ connected: store.ready }"
          /><span class="truncate">{{ currentNode }}</span
          ><RouterLink to="/access" class="text-button">{{
            t("action.manage")
          }}</RouterLink>
        </div>
        <div class="field">
          <label for="image-model" class="field-label">{{
            t("access.model")
          }}</label
          ><OrbitSelect
            id="image-model"
            v-model="modelId"
            :options="
              store.imageModels.map((item) => ({
                value: item.id,
                label: item.label,
              }))
            "
            :placeholder="t('access.selectModel')"
            :disabled="
              store.modelsLoading || active || !store.imageModels.length
            "
          />
        </div>
        <div class="field prompt-field">
          <label for="image-prompt" class="field-label">{{
            t("images.prompt")
          }}</label
          ><textarea
            id="image-prompt"
            v-model="prompt"
            :placeholder="t('images.promptPlaceholder')"
            :aria-invalid="promptBytes > promptLimit"
            :disabled="active"
            rows="7"
          />
          <div
            class="prompt-count"
            :class="{ 'error-text': promptBytes > promptLimit }"
          >
            {{ promptBytes.toLocaleString() }} /
            {{ promptLimit.toLocaleString() }}
            {{ apiCaps ? t("images.characters") : "UTF-8 B" }}
          </div>
          <p v-if="promptBytes > promptLimit" class="error-text" role="alert">
            {{
              t(apiCaps ? "images.promptCharacterLimit" : "images.promptLimit")
            }}
          </p>
        </div>
        <div class="field">
          <div class="field-heading">
            <span class="field-label">{{ t("images.inputs") }}</span
            ><button
              type="button"
              class="text-button"
              :disabled="!canPrepare || remainingInputs <= 0"
              @click="chooseInputs()"
            >
              <OrbitIcon name="plus" />{{ t("images.addInputs") }}
            </button>
          </div>
          <button
            v-if="!inputs.length"
            type="button"
            class="image-drop-area"
            :class="{ dragging }"
            :disabled="!canPrepare || remainingInputs <= 0"
            @click="chooseInputs()"
          >
            <OrbitIcon name="upload" /><span>{{ t("images.drop") }}</span>
          </button>
          <ul v-else class="input-images" :class="{ dragging }">
            <li v-for="input in inputs" :key="input.id">
              <img
                v-if="safePreviewUrl(input.preview_url)"
                :src="safePreviewUrl(input.preview_url)!"
                :alt="input.name"
              /><OrbitIcon v-else name="images" /><span class="truncate"
                >{{ input.name
                }}<small
                  >{{ input.width }} × {{ input.height }} ·
                  {{ formatBytes(input.bytes) }}</small
                ></span
              ><button
                type="button"
                class="icon-button"
                :disabled="draftLocked"
                :aria-label="`${t('images.removeInput')}: ${input.name}`"
                @click="inputs = inputs.filter((item) => item.id !== input.id)"
              >
                <OrbitIcon name="close" />
              </button>
            </li>
          </ul>
        </div>
        <section v-if="constraints" class="parameter-details">
          <button
            type="button"
            class="advanced-trigger"
            :aria-label="t('images.params')"
            :aria-expanded="advanced"
            aria-controls="image-parameters"
            :disabled="active"
            @click="advanced = !advanced"
          >
            <OrbitIcon name="settings" :size="17" />
            {{ t("images.params") }}
            <span class="image-parameter-summary" :title="parameterSummary">{{
              parameterSummaryShort
            }}</span>
            <OrbitIcon name="chevron-down" :size="16" />
          </button>
          <div v-if="advanced" id="image-parameters">
            <div v-if="selectFields.length" class="parameter-grid">
              <div v-for="field in selectFields" :key="field.key" class="field">
                <label :for="`image-${field.key}`" class="field-label">{{
                  t(field.label)
                }}</label>
                <OrbitSelect
                  :id="`image-${field.key}`"
                  :model-value="fieldValue(field.key)"
                  :disabled="active"
                  :options="fieldOptions(field)"
                  @update:model-value="setParameter(field.key, $event)"
                />
              </div>
            </div>
            <p v-else-if="!parameterFields.length" class="field-hint">
              {{ t("images.noAdvancedOptions") }}
            </p>
            <p v-if="!apiCaps" class="field-hint">
              {{ t("images.apiUpgradeHint") }}
            </p>
            <div v-if="customSize" class="parameter-grid">
              <div class="field">
                <label for="image-custom-width" class="field-label">{{
                  t("images.width")
                }}</label
                ><input
                  id="image-custom-width"
                  type="number"
                  min="16"
                  max="3840"
                  step="16"
                  :value="parameters.size?.split('x')[0]"
                  :disabled="active"
                  @input="setDimension(0, $event)"
                />
              </div>
              <div class="field">
                <label for="image-custom-height" class="field-label">{{
                  t("images.height")
                }}</label
                ><input
                  id="image-custom-height"
                  type="number"
                  min="16"
                  max="3840"
                  step="16"
                  :value="parameters.size?.split('x')[1]"
                  :disabled="active"
                  @input="setDimension(1, $event)"
                />
              </div>
            </div>
            <div
              v-if="
                apiCaps &&
                ['jpeg', 'webp'].includes(parameters.output_format ?? '')
              "
              class="field"
            >
              <label for="image-compression" class="field-label">{{
                t("images.compression")
              }}</label
              ><input
                id="image-compression"
                type="number"
                min="0"
                max="100"
                :value="parameters.output_compression ?? 100"
                :disabled="active"
                @input="setNumeric('output_compression', $event)"
              />
            </div>
            <div
              v-if="apiCaps && parameters.output_format === 'gif'"
              class="parameter-grid"
            >
              <div class="field">
                <label for="image-frame-count" class="field-label">{{
                  t("images.frameCount")
                }}</label
                ><input
                  id="image-frame-count"
                  type="number"
                  min="2"
                  max="16"
                  :value="parameters.frame_count ?? 9"
                  :disabled="active"
                  @input="setNumeric('frame_count', $event)"
                />
              </div>
              <div class="field">
                <label for="image-frame-duration" class="field-label">{{
                  t("images.frameDuration")
                }}</label
                ><input
                  id="image-frame-duration"
                  type="number"
                  min="20"
                  max="655350"
                  step="10"
                  :value="parameters.frame_duration_ms ?? 200"
                  :disabled="active"
                  @input="setNumeric('frame_duration_ms', $event)"
                />
              </div>
            </div>
            <div
              v-if="apiCaps && parameters.output_format === 'svg'"
              class="field"
            >
              <label for="image-svg-model" class="field-label">{{
                t("images.svgAuthor")
              }}</label
              ><input
                id="image-svg-model"
                :value="parameters.svg?.model ?? ''"
                :placeholder="t('images.svgAuthorPlaceholder')"
                :disabled="active"
                @input="setSvgModel"
              />
              <label for="image-svg-reasoning" class="field-label">{{
                t("images.svgReasoning")
              }}</label
              ><OrbitSelect
                id="image-svg-reasoning"
                :model-value="
                  parameters.svg?.reasoning?.effort ?? '__default__'
                "
                :options="[
                  { value: '__default__', label: t('images.serviceDefault') },
                  ...apiCaps.svg_reasoning_efforts.map((value) => ({
                    value,
                    label: imageParameterLabel(value),
                  })),
                ]"
                :disabled="active"
                @update:model-value="setSvgEffort"
              />
            </div>
            <div class="image-count-control">
              <label for="image-n" class="field-heading">
                <span class="field-label">{{ t("images.count") }}</span>
                <output class="image-count-value" for="image-n">{{
                  imageCountLabel(parameters.n ?? 1)
                }}</output>
              </label>
              <input
                id="image-n"
                class="image-count-slider"
                type="range"
                min="1"
                :max="resultLimit"
                step="1"
                :value="parameters.n ?? 1"
                :aria-valuetext="imageCountLabel(parameters.n ?? 1)"
                :aria-label="t('images.count')"
                :disabled="active || resultLimit === 1"
                @input="setResultCount"
              />
              <div class="image-count-marks" aria-hidden="true">
                <span v-for="count in resultLimit" :key="count">{{
                  count
                }}</span>
              </div>
            </div>
            <div
              v-if="parameterFields.some((field) => field.key === 'background')"
              class="image-background-control"
            >
              <label for="image-background" class="field-heading">
                <span class="field-label">{{
                  t("images.transparentBackground")
                }}</span>
                <input
                  id="image-background"
                  type="checkbox"
                  role="switch"
                  class="orbit-switch image-background-switch"
                  :checked="parameters.background === 'transparent'"
                  :disabled="active || !canToggleBackground"
                  aria-describedby="image-background-hint"
                  @change="setBackground"
                />
              </label>
              <p id="image-background-hint" class="field-hint">
                {{ t(backgroundHint) }}
              </p>
            </div>
            <div
              v-if="
                apiCaps?.stream &&
                !['svg', 'gif'].includes(parameters.output_format ?? '')
              "
              class="field image-stream-control"
            >
              <label class="image-stream-toggle"
                ><input
                  id="image-stream"
                  type="checkbox"
                  :checked="parameters.stream ?? false"
                  :disabled="active"
                  @change="setStream"
                />{{ t("images.stream") }}</label
              >
              <p class="field-hint">{{ t("images.streamHint") }}</p>
              <template v-if="parameters.stream"
                ><label for="image-partials" class="field-label">{{
                  t("images.partialImages")
                }}</label
                ><input
                  id="image-partials"
                  type="number"
                  min="0"
                  max="3"
                  :value="parameters.partial_images ?? 0"
                  :disabled="active"
                  @input="setNumeric('partial_images', $event)"
              /></template>
            </div>
            <div
              v-if="
                apiCaps && inputs.length && (apiCaps.mask || apiCaps.markup)
              "
              class="field image-materials"
            >
              <div class="field-heading">
                <button
                  v-if="apiCaps.mask && parameters.output_format !== 'gif'"
                  type="button"
                  class="button secondary"
                  :disabled="!canPrepare"
                  @click="chooseInputs({ purpose: 'mask' })"
                >
                  {{ t("images.addMask") }}</button
                ><button
                  v-if="apiCaps.markup"
                  type="button"
                  class="button secondary"
                  :disabled="!canPrepare"
                  @click="chooseInputs({ purpose: 'markup' })"
                >
                  {{ t("images.addMarkup") }}
                </button>
              </div>
              <p class="field-hint">{{ t("images.materialHint") }}</p>
              <div
                v-for="item in [mask, markup].filter(
                  (entry): entry is ImageInput => !!entry,
                )"
                :key="item.id"
                class="image-input-item"
              >
                <span class="truncate"
                  >{{ mask ? t("images.mask") : t("images.markup") }} ·
                  {{ item.name }}</span
                ><button
                  type="button"
                  class="icon-button"
                  :aria-label="t('action.delete')"
                  :disabled="draftLocked"
                  @click="
                    mask = null;
                    markup = null;
                  "
                >
                  <OrbitIcon name="close" />
                </button>
              </div>
            </div>
          </div>
          <p v-if="parameterError" class="error-text" role="alert">
            {{ t(parameterError) }}
          </p>
        </section>
        <ImagePricingSummary
          v-if="model"
          :model="model"
          :scenario="pricingScenario"
          :count="parameters.n ?? 1"
        />
        <div class="image-submit-actions">
          <p
            v-if="submitReason"
            id="image-submit-reason"
            class="field-hint image-submit-hint"
            role="status"
            aria-live="polite"
          >
            <span>{{ t(submitReason) }}</span>
            <RouterLink
              v-if="
                submitReason === 'images.chooseKeyFirst' ||
                submitReason === 'images.keyRevoked'
              "
              to="/api-keys"
              class="text-button"
              >{{ t("keys.pickerTitle") }}</RouterLink
            >
            <RouterLink
              v-else-if="
                submitReason === 'access.chooseNodeFirst' ||
                submitReason === 'images.noModels'
              "
              to="/access"
              class="text-button"
              >{{ t("action.manage") }}</RouterLink
            >
            <button
              v-else-if="submitReason === 'images.prepareInputsFailed'"
              type="button"
              class="text-button"
              @click="store.refreshImageDraftInputs()"
            >
              {{ t("keys.retry") }}
            </button>
            <button
              v-else-if="submitReason === 'access.connectAccountFirst'"
              type="button"
              class="text-button"
              @click="store.loginOpen = true"
            >
              {{ t("action.login") }}
            </button>
          </p>
          <p v-if="anotherRequest" class="field-hint">
            {{ t("images.newRequestHint") }}
          </p>
          <button
            type="submit"
            class="button generate-button"
            :class="retryAvailable ? 'secondary' : 'primary'"
            :disabled="!canSubmit"
            :aria-describedby="submitReason ? 'image-submit-reason' : undefined"
          >
            <OrbitIcon name="spark" />{{
              t(
                anotherRequest
                  ? inputs.length
                    ? "images.newEdit"
                    : "images.newGeneration"
                  : inputs.length
                    ? "images.edit"
                    : "images.generate",
              )
            }}
          </button>
        </div>
      </form>
      <section class="image-result" :aria-label="t('images.empty')">
        <div
          v-if="taskOptions.length > 1 || (!activeTask && taskOptions.length)"
          class="field"
        >
          <label for="image-task" class="field-label">{{
            t("images.taskPicker")
          }}</label>
          <OrbitSelect
            id="image-task"
            :model-value="activeTask?.id ?? ''"
            :placeholder="t('images.taskPlaceholder')"
            :options="taskOptions"
            @update:model-value="store.openImageTask"
          />
        </div>
        <button
          v-if="store.nextTasks"
          type="button"
          class="text-button image-page-more"
          :disabled="
            store.busy.has('image-page-tasks') || store.state.maintenance_active
          "
          @click="store.loadImagePage('tasks')"
        >
          {{
            t(
              store.busy.has("image-page-tasks")
                ? "common.loading"
                : "images.olderTasks",
            )
          }}
        </button>
        <template v-if="activeTask && taskStatus"
          ><div class="task-header">
            <StatusBadge
              :text="taskStatus.label"
              :tone="taskTone(activeTask)"
            /><span v-if="active" class="elapsed" role="timer"
              >{{ elapsed }} {{ t("common.seconds") }}</span
            >
          </div>
          <div
            v-if="!active"
            class="image-task-status field-hint"
            role="status"
          >
            <span
              :data-image-partial-results="
                activeTask.state === 'partially_completed' ? '' : undefined
              "
              >{{ t("images.savedCount") }} · {{ taskStatus.saved }}</span
            >
            <span
              >{{ t("images.platformResult") }} ·
              {{ taskStatus.platform }}</span
            >
            <span
              >{{ t("images.chargeStatus") }} · {{ taskStatus.charge }}</span
            >
          </div>
          <p
            v-if="
              activeTask.error && activeTask.error.code !== 'result_unconfirmed'
            "
            class="error-text"
            role="alert"
          >
            {{
              imageFailureMessage(
                activeTask.error.code,
                activeTask.error.unsupported_parameters,
                activeTask.local_save_available,
              )
            }}
          </p>
          <div v-if="resultImages.length" class="result-grid">
            <article
              v-for="image in resultImages"
              :key="image.id"
              class="result-card"
            >
              <button
                class="image-preview-button"
                :style="{ aspectRatio: `${image.width} / ${image.height}` }"
                :disabled="!safePreviewUrl(image.preview_url)"
                :aria-label="t('images.zoom')"
                @click="
                  openZoom(
                    image,
                    ($event.currentTarget as HTMLElement).querySelector('img'),
                  )
                "
              >
                <img
                  v-if="safePreviewUrl(image.preview_url)"
                  :src="safePreviewUrl(image.preview_url)!"
                  :alt="activeTask.prompt"
                  :width="image.width"
                  :height="image.height"
                  @load="
                    ($event.currentTarget as HTMLImageElement).classList.add(
                      'result-loaded',
                    )
                  "
                /><OrbitIcon v-else name="images" />
              </button>
              <div class="image-card-meta">
                <span>{{ image.width }} × {{ image.height }}</span
                ><span>{{ imageFormat(image) }}</span
                ><span>{{ formatBytes(image.bytes) }}</span>
              </div>
              <div class="image-card-actions">
                <button
                  class="icon-button"
                  :disabled="store.busy.has(`save-${image.id}`)"
                  :aria-label="t('action.save')"
                  @click="save(image)"
                >
                  <OrbitIcon name="download" /></button
                ><button
                  class="icon-button"
                  :disabled="store.busy.has(`copy-${image.id}`)"
                  :aria-label="copyLabel(image)"
                  @click="copy(image)"
                >
                  <OrbitIcon name="copy" /></button
                ><button
                  class="icon-button"
                  :disabled="!canPrepare || !referenceAllowed(image)"
                  :title="
                    !referenceAllowed(image)
                      ? t('images.rasterReferenceOnly')
                      : t('action.edit')
                  "
                  :aria-label="t('action.edit')"
                  @click="edit(image)"
                >
                  <OrbitIcon name="image-plus" />
                </button>
              </div>
            </article>
          </div>
          <StreamPreview
            v-else-if="
              active &&
              activeTask.partial_preview &&
              safePreviewUrl(activeTask.partial_preview.preview_url)
            "
            :key="activeTask.id"
            :src="safePreviewUrl(activeTask.partial_preview.preview_url)!"
            :index="activeTask.partial_preview.index"
          />
          <div v-else class="task-waiting" :class="{ generating: active }">
            <OrbitIcon
              :name="active ? 'loader' : 'images'"
              :class="{ spinning: active }"
            />
            <p>{{ taskStatus.label }}</p>
            <p
              v-if="
                activeTask.result_state === 'unconfirmed' &&
                (activeTask.state === 'unconfirmed' ||
                  activeTask.state === 'cancelled')
              "
              class="muted"
            >
              {{ t("images.cancelHint") }}
            </p>
          </div>
          <div
            v-if="(active && activeTask.state !== 'saving') || retryAvailable"
            class="task-actions"
          >
            <button
              v-if="active && activeTask.state !== 'saving'"
              class="button secondary"
              :disabled="store.busy.has('image-cancel')"
              @click="cancel"
            >
              {{ t("action.cancel") }}</button
            ><button
              v-if="retryAvailable"
              class="button primary"
              :disabled="store.busy.has('image-save')"
              @click="retrySave"
            >
              {{ t("action.retrySave") }}
            </button>
          </div>
          <dl
            v-if="requestedModelLabel || activeTask.request_id"
            class="task-facts"
          >
            <div v-if="requestedModelLabel">
              <dt>{{ t("images.requestedModel") }}</dt>
              <dd>{{ requestedModelLabel }}</dd>
            </div>
            <div v-if="activeTask.request_id">
              <dt>Request ID</dt>
              <dd class="mono">{{ activeTask.request_id }}</dd>
            </div>
          </dl></template
        >
        <div v-else class="image-empty">
          <span class="empty-art" aria-hidden="true"
            ><OrbitIcon name="images"
          /></span>
          <h2>{{ t("images.empty") }}</h2>
        </div>
      </section></TabsContent
    >
    <TabsContent value="history" class="history-content"
      ><div v-if="!store.history.length" class="empty-state">
        <OrbitIcon name="history" />
        <h2>{{ t("images.noHistory") }}</h2>
        <p class="muted">{{ t("images.noHistoryHint") }}</p>
      </div>
      <div v-else class="history-grid">
        <article
          v-for="image in store.history"
          :key="image.id"
          class="history-card"
        >
          <button
            class="image-preview-button"
            :aria-label="t('images.viewDetails')"
            @click="detailImageId = image.id"
          >
            <img
              v-if="safePreviewUrl(image.preview_url)"
              :src="safePreviewUrl(image.preview_url)!"
              :alt="imageDescription(image)"
              :width="image.width"
              :height="image.height"
              loading="lazy"
            /><OrbitIcon v-else name="images" />
          </button>
          <div class="history-card-info">
            <div class="history-title-row">
              <strong class="truncate" :title="historyTitle(image)">{{
                historyTitle(image)
              }}</strong>
              <button
                class="icon-button history-rename"
                :aria-label="t('images.rename')"
                :title="t('images.rename')"
                :disabled="!canManageHistory || store.busy.has('image-rename')"
                @click="rename(image)"
              >
                <OrbitIcon name="edit" :size="13" />
              </button>
            </div>
            <p class="muted">
              {{ imageFormat(image) }} · {{ image.width }} ×
              {{ image.height }} ·
              {{ formatBytes(image.bytes) }}
            </p>
            <p class="muted">
              <time :datetime="image.created_at">{{
                formatUpdatedAt(image.created_at)
              }}</time>
            </p>
            <div class="image-card-actions">
              <button
                type="button"
                class="text-button history-details-button"
                @click="detailImageId = image.id"
              >
                {{ t("images.viewDetails")
                }}<OrbitIcon name="chevron" :size="14" />
              </button>
              <button
                class="icon-button"
                :aria-label="t('action.save')"
                @click="save(image)"
              >
                <OrbitIcon name="download" /></button
              ><button
                class="icon-button"
                :aria-label="copyLabel(image)"
                @click="copy(image)"
              >
                <OrbitIcon name="copy" /></button
              ><button
                class="icon-button"
                :disabled="!canPrepare || !referenceAllowed(image)"
                :title="
                  !referenceAllowed(image)
                    ? t('images.rasterReferenceOnly')
                    : t('action.edit')
                "
                :aria-label="t('action.edit')"
                @click="edit(image)"
              >
                <OrbitIcon name="image-plus" /></button
              ><button
                class="icon-button danger"
                :aria-label="t('action.delete')"
                @click="deleteImageIds = [image.id]"
              >
                <OrbitIcon name="trash" />
              </button>
            </div>
          </div>
        </article>
      </div>
      <button
        v-if="store.nextImages"
        type="button"
        class="button secondary image-page-more"
        :disabled="
          store.busy.has('image-page-images') || store.state.maintenance_active
        "
        @click="store.loadImagePage('images')"
      >
        {{
          t(
            store.busy.has("image-page-images")
              ? "common.loading"
              : "images.olderImages",
          )
        }}
      </button>
    </TabsContent>
  </TabsRoot>
  <ImageHistoryDetails
    :image="detailImage"
    :task="detailTask"
    :title="detailImage ? historyTitle(detailImage) : ''"
    :can-rename="canManageHistory && !store.busy.has('image-rename')"
    @close="detailImageId = null"
    @rename="rename"
    @zoom="openZoom"
  >
    <template v-if="detailImage" #actions>
      <button
        class="button secondary image-details-save"
        :disabled="store.busy.has('save-' + detailImage.id)"
        @click="save(detailImage)"
      >
        <OrbitIcon name="download" />{{ t("action.save") }}
      </button>
      <button
        class="button secondary"
        :disabled="store.busy.has('copy-' + detailImage.id)"
        @click="copy(detailImage)"
      >
        <OrbitIcon name="copy" />{{ copyLabel(detailImage) }}
      </button>
      <button
        class="button primary"
        :disabled="!canPrepare || !referenceAllowed(detailImage)"
        :title="
          !referenceAllowed(detailImage)
            ? t('images.rasterReferenceOnly')
            : t('action.edit')
        "
        @click="edit(detailImage)"
      >
        <OrbitIcon name="image-plus" />{{ t("action.edit") }}
      </button>
    </template>
  </ImageHistoryDetails>
  <OrbitDialog
    :open="enlarged !== null"
    :title="t('images.zoom')"
    content-class="image-zoom-dialog"
    wide
    @update:open="
      (value) => {
        if (!value) closeZoom();
      }
    "
    ><template v-if="enlarged"
      ><img
        v-if="safePreviewUrl(enlarged.preview_url)"
        ref="zoomImage"
        class="zoom-image"
        :src="safePreviewUrl(enlarged.preview_url)!"
        :alt="imageDescription(enlarged)"
        :width="enlarged.width"
        :height="enlarged.height"
      />
      <p class="muted">
        {{ enlarged.width }} × {{ enlarged.height }} ·
        {{ imageFormat(enlarged) }} ·
        {{ formatBytes(enlarged.bytes) }}
      </p>
      <p v-if="enlarged.mime === 'image/gif'" class="field-hint">
        {{ t("images.gifPreviewHint") }}
      </p>
      <div class="dialog-actions">
        <button class="button secondary" @click="save(enlarged)">
          {{ t("action.save") }}</button
        ><button class="button secondary" @click="copy(enlarged)">
          {{ copyLabel(enlarged) }}</button
        ><button
          class="button primary"
          :disabled="!canPrepare || !referenceAllowed(enlarged)"
          :title="
            !referenceAllowed(enlarged)
              ? t('images.rasterReferenceOnly')
              : t('action.edit')
          "
          @click="edit(enlarged)"
        >
          {{ t("action.edit") }}
        </button>
      </div></template
    ></OrbitDialog
  >
  <OrbitDialog
    :open="renamingImage !== null"
    :title="t('images.rename')"
    :description="t('images.renameHint')"
    @update:open="
      (value) => {
        if (!value) renamingImage = null;
      }
    "
  >
    <form class="history-rename-form" @submit.prevent="saveTitle">
      <label for="image-history-title" class="field-label">{{
        t("images.historyTitle")
      }}</label>
      <input
        id="image-history-title"
        v-model="imageTitle"
        :placeholder="renamingImage ? historyRequestId(renamingImage) : ''"
        :aria-invalid="!titleValid"
        :disabled="store.busy.has('image-rename')"
      />
      <p v-if="!titleValid" class="error-text" role="alert">
        {{ t("images.invalidTitle") }}
      </p>
      <div class="dialog-actions">
        <button
          type="button"
          class="button secondary"
          @click="renamingImage = null"
        >
          {{ t("action.cancel") }}
        </button>
        <button
          type="submit"
          class="button primary"
          :disabled="!titleValid || store.busy.has('image-rename')"
        >
          {{ t("keys.save") }}
        </button>
      </div>
    </form>
  </OrbitDialog>
  <OrbitDialog
    :open="deleteImageIds.length > 0"
    :title="t('action.delete')"
    :description="t('images.deleteHint')"
    @update:open="
      (value) => {
        if (!value) deleteImageIds = [];
      }
    "
    ><div class="dialog-actions">
      <button class="button secondary" @click="deleteImageIds = []">
        {{ t("action.cancel") }}</button
      ><button
        class="button danger-button"
        :disabled="store.busy.has('history-delete')"
        @click="deleteHistory"
      >
        {{ t("common.confirm") }}
      </button>
    </div></OrbitDialog
  >
</template>
