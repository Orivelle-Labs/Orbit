import type { ChargeState, HistoryImage, TaskView } from "./contracts";
import { t, type MessageKey } from "./i18n";

const localLabels: Record<TaskView["state"], MessageKey> = {
  draft: "images.ready",
  queued: "menubar.queued",
  sending: "menubar.sending",
  waiting: "menubar.generating",
  saving: "images.saving",
  completed: "images.completed",
  partially_completed: "images.partiallyCompleted",
  failed: "images.failed",
  save_failed: "images.saveFailed",
  unconfirmed: "images.unconfirmed",
  cancelled: "images.cancelled",
};
const outcomes = new Map<string, MessageKey>([
  ["succeeded", "usage.success"],
  ["failed", "usage.failed"],
  ["cancelled", "usage.cancelled"],
  ["rejected", "usage.rejected"],
  ["interrupted", "usage.interrupted"],
]);
const chargeLabels: Record<ChargeState, MessageKey> = {
  incomplete: "images.incomplete",
  reconciliation_pending: "images.reconciliation",
  charged: "images.charged",
  recorded: "images.recorded",
  pending: "images.pendingCharge",
  unbilled: "images.unbilled",
  unavailable: "usage.unknown",
};

export function imageInProgress(task: TaskView) {
  return ["queued", "sending", "waiting", "saving"].includes(task.state);
}
export function canRetryImageSave(task: TaskView) {
  return (
    task.local_save_available &&
    (task.state === "save_failed" || task.state === "unconfirmed")
  );
}
export function needsImageAttention(task: TaskView) {
  return (
    ["partially_completed", "save_failed", "failed", "unconfirmed"].includes(
      task.state,
    ) ||
    (task.state === "cancelled" && !!task.request_id)
  );
}
export function firstImageToReview(tasks: TaskView[]) {
  return tasks.find(canRetryImageSave) ?? tasks.find(needsImageAttention);
}

export function localImageLabel(task: TaskView) {
  if (task.state === "unconfirmed" && task.result_state !== "unconfirmed") {
    if (canRetryImageSave(task)) return t("images.savePending");
    return t(
      task.image_ids.length ? "images.partiallyCompleted" : "images.notSaved",
    );
  }
  if (
    task.state === "failed" &&
    task.result_state === "confirmed" &&
    task.outcome === "succeeded"
  )
    return t("images.notSaved");
  if (
    ["completed", "partially_completed"].includes(task.state) &&
    !task.image_ids.length
  )
    return t("images.notSaved");
  return t(localLabels[task.state]);
}

// The platform lookup can change after the local worker has stopped. Never
// infer a file, a charge, or a successful request from either of the other two.
export function imageTaskStatus(task: TaskView, history: HistoryImage[]) {
  // Native staging assigns IDs before committing a file to local history.
  const count = history.filter(
    (image) =>
      image.task_id === task.id &&
      image.account_id === task.account_id &&
      task.image_ids.includes(image.id),
  ).length;
  const requested = task.parameters.n ?? 1;
  const platform: MessageKey =
    task.result_state === "confirmed"
      ? (outcomes.get(task.outcome ?? "") ?? "images.confirmed")
      : task.result_state === "conflict"
        ? "common.conflict"
        : task.result_state === "incomplete"
          ? "images.incomplete"
          : task.result_state === "historical"
            ? "images.historical"
            : "usage.unconfirmed";
  return {
    label: localImageLabel(task),
    saved: `${count}/${requested}`,
    platform: t(platform),
    charge: t(chargeLabels[task.charge_state] ?? "usage.unknown"),
  };
}
