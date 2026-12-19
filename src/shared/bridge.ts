import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, TauriEvent } from "@tauri-apps/api/event";
import type {
  BootstrapView,
  AuthorizationEvent,
  ImageInputsEvent,
  IpcCommands,
  ScopedErrorEvent,
  UpdateProgress,
} from "./contracts";
import { t, type MessageKey } from "./i18n";
import { imageFailureMessage, IMAGE_ADJUSTED_LABELS } from "./image-parameters";

export class OrbitError extends Error {
  constructor(
    public code: string,
    message: string,
    public retryable = false,
    public unsupportedParameters: string[] = [],
  ) {
    super(message);
  }
}
export function nativeAvailable(): boolean {
  return isTauri();
}
export function publicFailure(error: unknown): OrbitError {
  const value =
    typeof error === "object" && error !== null
      ? (error as Record<string, unknown>)
      : null;
  const code =
    typeof value?.code === "string" && /^[a-z0-9_]{1,80}$/.test(value.code)
      ? value.code
      : "operation_failed";
  const keyErrors: Partial<Record<string, MessageKey>> = {
    result_unconfirmed: "common.resultUnconfirmed",
    api_key_changed: "keys.errorChanged",
    api_key_operation_conflict: "keys.errorChanged",
    api_key_authorization_required: "keys.errorAuthorization",
    api_key_management_unavailable: "keys.errorUpgrade",
    api_key_operation_pending: "keys.errorPending",
    api_key_operation_expired: "keys.errorExpired",
    api_key_operation_missing: "keys.errorExpired",
    api_key_expired: "keys.errorUnavailable",
    api_key_unavailable: "keys.errorUnavailable",
    invalid_api_key_request: "keys.errorInvalid",
    orbit_delivery_unusable: "keys.errorDelivery",
    orbit_credential_unavailable: "keys.errorUnavailable",
    invalid_image_title: "images.invalidTitle",
    image_input_limit_exceeded: "images.inputLimit",
  };
  const parameters = Array.isArray(value?.unsupported_parameters)
    ? [
        ...new Set(
          value.unsupported_parameters.filter(
            (key): key is string =>
              typeof key === "string" &&
              Object.hasOwn(IMAGE_ADJUSTED_LABELS, key),
          ),
        ),
      ].slice(0, 20)
    : [];
  // Native and network messages can contain paths, headers or secret material.
  return new OrbitError(
    code,
    keyErrors[code]
      ? t(keyErrors[code])
      : imageFailureMessage(code, parameters),
    value?.retryable === true,
    parameters,
  );
}
export async function call<K extends keyof IpcCommands>(
  command: K,
  request: IpcCommands[K]["args"],
): Promise<IpcCommands[K]["result"]> {
  if (!isTauri())
    throw new OrbitError("desktop_required", t("common.desktopRequired"));
  try {
    return await invoke<IpcCommands[K]["result"]>(command, { request });
  } catch (error) {
    throw publicFailure(error);
  }
}
export async function subscribeState(
  callback: (state: BootstrapView) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<BootstrapView>("orbit://state", (event) =>
    callback(event.payload),
  );
}
export async function subscribeUpdateProgress(
  callback: (progress: UpdateProgress) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<UpdateProgress>("orbit://update-progress", (event) => {
    const progress = event.payload;
    if (
      !progress ||
      typeof progress.request_id !== "string" ||
      !["downloading", "preparing"].includes(progress.phase) ||
      !Number.isSafeInteger(progress.downloaded_bytes) ||
      progress.downloaded_bytes < 0 ||
      (progress.total_bytes !== null &&
        (!Number.isSafeInteger(progress.total_bytes) ||
          progress.total_bytes <= 0 ||
          progress.total_bytes < progress.downloaded_bytes))
    )
      return;
    callback(progress);
  });
}
export async function subscribeOpenSettings(
  callback: () => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen("orbit://open-settings", callback);
}
export async function subscribeOpenPage(
  callback: (path: string, imageTaskId?: string) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<string | { image_task_id: string }>(
    "orbit://open-page",
    (event) => {
      if (typeof event.payload !== "string") {
        const id = event.payload?.image_task_id;
        if (
          typeof id === "string" &&
          /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i.test(id)
        )
          callback("/images", id);
        return;
      }
      if (
        [
          "/",
          "/settings",
          "/usage",
          "/images",
          "/access",
          "/access#client-codex",
          "/access#client-claude",
        ].includes(event.payload)
      )
        callback(event.payload);
    },
  );
}
export async function subscribeMenubarOpened(
  callback: () => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen("orbit://menubar-opened", callback);
}
export async function subscribeMenubarLayout(
  callback: (offset: number) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<number>("orbit://menubar-layout", (event) => {
    if (Number.isFinite(event.payload)) callback(event.payload);
  });
}
export async function subscribeMenubarHidden(
  callback: () => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen("orbit://menubar-hidden", callback);
}
// Only signal hover here. The scoped native drop offer remains the sole import path.
export async function subscribeImageDrag(update: (over: boolean) => void) {
  if (!isTauri()) return () => undefined;
  const stops: Array<() => void> = [];
  const stop = () => stops.forEach((unlisten) => unlisten());
  try {
    for (const name of [
      TauriEvent.DRAG_ENTER,
      TauriEvent.DRAG_LEAVE,
      TauriEvent.DRAG_DROP,
    ]) {
      stops.push(
        await listen(name, () => update(name === TauriEvent.DRAG_ENTER)),
      );
    }
  } catch {
    stop();
    return () => undefined;
  }
  return stop;
}
export async function subscribeImageInputs(
  callback: (event: ImageInputsEvent) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<ImageInputsEvent>("orbit://image-inputs", (event) =>
    callback(event.payload),
  );
}
export async function subscribeErrors(
  callback: (event: ScopedErrorEvent) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<ScopedErrorEvent>("orbit://error", (event) => {
    const payload = event.payload;
    if (!payload || typeof payload !== "object") return;
    const global =
      payload.account_id === null &&
      payload.connection_id === null &&
      payload.connection_revision === null;
    const scoped =
      typeof payload.account_id === "string" &&
      typeof payload.connection_id === "string" &&
      Number.isSafeInteger(payload.connection_revision) &&
      payload.connection_revision !== null &&
      payload.connection_revision >= 0;
    if (!global && !scoped) return;
    const failure = publicFailure(payload.error);
    callback({
      ...payload,
      error: {
        code: failure.code,
        message: failure.message,
        retryable: failure.retryable,
      },
    });
  });
}
export async function subscribeAuthorization(
  callback: (event: AuthorizationEvent) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  return listen<AuthorizationEvent>("orbit://authorization", (event) => {
    const payload = event.payload;
    if (
      !payload ||
      typeof payload.request_id !== "string" ||
      !/^[a-zA-Z0-9_-]{1,128}$/.test(payload.request_id) ||
      !["connected", "denied", "expired", "failed", "cancelled"].includes(
        payload.state,
      )
    )
      return;
    const failure =
      payload.error === null ? null : publicFailure(payload.error);
    callback({
      request_id: payload.request_id,
      state: payload.state,
      error: failure
        ? {
            code: failure.code,
            message: failure.message,
            retryable: failure.retryable,
          }
        : null,
    });
  });
}
