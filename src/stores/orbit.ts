import {
  computed,
  onScopeDispose,
  reactive,
  ref,
  shallowRef,
  watch,
} from "vue";
import { defineStore } from "pinia";
import {
  call,
  nativeAvailable,
  OrbitError,
  publicFailure,
  subscribeAuthorization,
  subscribeErrors,
  subscribeState,
  subscribeUpdateProgress,
} from "../shared/bridge";
import type {
  BootstrapView,
  AuthorizationEvent,
  ClientKind,
  ClientView,
  ConnectionView,
  IpcCommands,
  ModelView,
  SessionPackageStatusView,
  ImageInput,
  ImageHistoryPage,
  ImagePageKind,
  ImageParameters,
  ScopedErrorEvent,
  SettingsView,
  StartupNotice,
  TaskView,
  UpdateView,
  UpdateProgress,
} from "../shared/contracts";
import { CAPABILITIES } from "../shared/contracts";
import {
  sessionPackageMonotonicDeadline,
  supportedSessionPackage,
  unknownSessionPackage,
} from "../shared/session-packages";
import type { PackageReadStart } from "../shared/session-packages";
import { locale, t } from "../shared/i18n";
import {
  canRetryImageSave,
  imageInProgress,
  needsImageAttention,
} from "../shared/image-task";
import { configPolicyMessage } from "../shared/format";
import {
  UPDATE_CHECK_INTERVAL_MS,
  updateFailureMessage,
} from "../shared/updates";

// These failures leave the confirmed catalog without a compatible model and
// require model configuration changes. Network retries and provider switches
// do not require a background notification.
const catalogActionErrors = new Set([
  "codex_binding_unavailable",
  "codex_reasoning_unavailable",
  "codex_catalog_reasoning_invalid",
  "codex_model_id_unsupported",
  "codex_models_unavailable",
]);
type ModelReadOptions = {
  silent?: boolean;
  cached?: boolean;
  syncCatalog?: boolean;
};
const defaultSettings: SettingsView = {
  theme: "system",
  locale: "zh-CN",
  close_behavior: "keep_running",
  image_disk_limit_bytes: 2 * 1024 ** 3,
  preview_cache_limit_bytes: 128 * 1024 ** 2,
  check_updates_on_start: true,
};
function undetectedClient(client: ClientKind): ClientView {
  return {
    client,
    installed: false,
    display_name: client === "codex" ? "ChatGPT" : "Claude Desktop",
    version: null,
    bundle_id: null,
    app_path: null,
    config_paths: [],
    platform_supported: false,
    managed: "unknown",
    configuration_access: "unverified",
    configuration_access_revision: null,
    configuration_state: "not_configured",
    loaded_state: "unconfirmed",
    connection_state: "not_tested",
    configuration_revision: null,
    loaded_evidence: null,
    connection_evidence: null,
    manual_steps: [],
  };
}
export function emptyState(): BootstrapView {
  return {
    schema_version: 1,
    state_revision: 0,
    source: "local",
    platform: null,
    pending_authorization: null,
    maintenance_active: false,
    in_app_updates: false,
    session: {
      status: "logged_out",
      panel_origin: null,
      account: null,
      inference_credential_status: "unavailable",
    },
    connections: [],
    nodes: [],
    active_connection_id: null,
    clients: [undetectedClient("codex"), undetectedClient("claude")],
    settings: { ...defaultSettings },
    tasks: [],
    image_history: [],
    image_page: {
      key: "",
      next_tasks: null,
      next_images: null,
      related_tasks: [],
      related_images: [],
    },
    switch_snapshots: [],
  };
}

export const useOrbitStore = defineStore("orbit", () => {
  const state = ref<BootstrapView>(emptyState());
  const initialized = ref(false);
  const startupNotice = ref<StartupNotice | null>(null);
  const detecting = ref(false);
  const native = ref(nativeAvailable());
  const models = ref<ModelView[]>([]);
  const modelsLoading = ref(false);
  const modelsStatus = ref<"idle" | "ready" | "error">("idle");
  const packageRows = ref<SessionPackageStatusView[]>([]);
  const packagesFresh = ref(false);
  const sessionPackages = computed(() =>
    packageRows.value.map((row) =>
      packagesFresh.value && supportedSessionPackage(row)
        ? row
        : unknownSessionPackage(row),
    ),
  );
  let packageTimer: ReturnType<typeof setTimeout> | undefined;
  let packageGeneration = 0;
  let packageStamp = "";
  let packageCapture = -Infinity;
  let packageDeadline = -Infinity;
  let packagesSupported = false;
  const observedPackageBindings = new Map<
    string,
    {
      revision: number;
      order: string | null;
      chain: string | null;
      period: number | null;
      periodEnds: string | null;
      window: number | null;
      exclusiveRevision: number | null;
      assignmentRevision: number | null;
      capture: number;
    }
  >();
  const observedPackageSnapshots = new Map<
    string,
    { capture: number; scope: string; deadline: number }
  >();
  const invalidatedPackageCaptures = new Map<string, number>();
  const seenPackageScopes = new Map<string, Set<string>>();
  const pendingPackageReads = new Map<
    number,
    { account: string | null; started: PackageReadStart }
  >();
  const packageReplyStarts = new WeakMap<object, PackageReadStart>();
  const packageReadStart = (): PackageReadStart => ({
    wall: Date.now(),
    monotonic: performance.now(),
  });
  let packageReadSequence = 0;
  // Workbench selection lasts for this app session, independently of saved history.
  const imagePreviewTaskId = ref<string | null>(null);
  const emptyImageDraft = () => ({
    prompt: "",
    modelId: "",
    inputs: [] as ImageInput[],
    mask: null as ImageInput | null,
    markup: null as ImageInput | null,
    parameters: {} as ImageParameters,
    advanced: false,
  });
  const imageDraft = reactive(emptyImageDraft());
  const imageDraftRefreshing = ref(false);
  const imageDraftInputsError = ref(false);
  let imageDraftGeneration = 0;
  const busy = ref(new Set<string>());
  const update = ref<UpdateView | null>(null);
  const updateOperation = ref<"check" | "download" | "install" | null>(null);
  const updateCheckFailed = ref(false);
  const updateInstallError = ref<string | null>(null);
  const updateProgress = ref<UpdateProgress | null>(null);
  const updateCancelling = ref(false);
  let updateDownloadId: string | null = null;
  let updateCheckTimer: ReturnType<typeof setTimeout> | undefined;
  let unsubscribeUpdateSchedule: (() => void) | undefined;
  const inAppUpdates = computed(
    () =>
      native.value &&
      initialized.value &&
      state.value.in_app_updates &&
      update.value?.status !== "disabled",
  );
  const notice = ref<{
    text: string;
    tone: "success" | "error" | "warning" | "neutral";
  } | null>(null);
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  const loginOpen = ref(false);
  const loginPending = ref(false);
  const loginExpiresAt = ref<string | null>(null);
  const loginRequestId = ref<string | null>(null);
  let loginAttempt: {
    terminalEvents: Map<
      string,
      { event: AuthorizationEvent; handled: boolean }
    >;
  } | null = null;
  let unsubscribe: (() => void) | undefined;
  let unsubscribeErrors: (() => void) | undefined;
  let unsubscribeAuthorization: (() => void) | undefined;
  let modelGeneration = 0;
  let modelScopeGeneration = 0;
  let modelPriceTimer: ReturnType<typeof setTimeout> | undefined;
  let modelDeadline = { wall: Infinity, monotonic: Infinity };
  let modelRead: { generation: number; result: Promise<boolean> } | undefined;
  let accountRead:
    { scope: string; result: Promise<BootstrapView | undefined> } | undefined;
  const readers = { catalog: 0, prices: 0, packages: 0 };
  let foreground = true;
  let online = typeof navigator === "undefined" || navigator.onLine !== false;
  let refreshingRemote = false;
  let disposed = false;
  let initPromise: Promise<void> | undefined;
  let refreshFeedback = false;
  let lastCatalogIssue: string | null = null;
  let settingsGeneration = 0;
  const account = computed(() =>
    ["authenticated", "refreshing"].includes(state.value.session.status)
      ? state.value.session.account
      : null,
  );
  const activeConnection = computed(
    () =>
      state.value.connections.find(
        (connection) =>
          connection.id === state.value.active_connection_id &&
          connection.account_id === account.value?.id &&
          connection.panel_origin === state.value.session.panel_origin,
      ) ?? null,
  );
  const scope = computed(() =>
    activeConnection.value
      ? `${activeConnection.value.panel_origin}/${activeConnection.value.account_id}/${activeConnection.value.id}/${activeConnection.value.revision}/${activeConnection.value.credential_revision ?? ""}/${activeConnection.value.node_id ?? ""}`
      : "none",
  );
  const imageDraftScope = computed(() =>
    activeConnection.value
      ? `${activeConnection.value.panel_origin}/${activeConnection.value.account_id}/${activeConnection.value.id}`
      : "none",
  );
  const draftInputIds = computed(() => {
    const ids = new Set(imageDraft.inputs.map((input) => input.id));
    if (imageDraft.mask) ids.add(imageDraft.mask.id);
    if (imageDraft.markup) ids.add(imageDraft.markup.id);
    return ids;
  });
  type DraftOwner = Pick<ConnectionView, "account_id" | "id">;
  let draftOwner: DraftOwner | null = null;

  // The previous draft still belongs to its original connection when
  // acceptState resets it after an account change. A key change only
  // refreshes previews and keeps all input IDs.
  watch(
    draftInputIds,
    (current, previous) => {
      if (!previous.size) draftOwner = activeConnection.value;
      if (draftOwner && previous.size)
        void releaseImageInputs(draftOwner, [...previous]);
      if (!current.size) draftOwner = null;
    },
    { flush: "sync" },
  );
  async function releaseImageInputs(owner: DraftOwner, ids: string[]) {
    const removed = [...new Set(ids)].filter(
      (id) => !draftInputIds.value.has(id),
    );
    if (!removed.length) return;
    try {
      // Independent removals can overlap. They must not share a busy key.
      await call("release_image_inputs", {
        account_id: owner.account_id,
        connection_id: owner.id,
        input_ids: removed,
      });
    } catch {
      if (!disposed) notify(t("images.releaseFailed"), "warning");
    }
  }
  const canLogin = computed(
    () =>
      !["authenticated", "refreshing", "authorizing"].includes(
        state.value.session.status,
      ),
  );
  const ready = computed(
    () =>
      state.value.session.status === "authenticated" &&
      state.value.session.inference_credential_status === "ready" &&
      !busy.value.has("refresh-account") &&
      !state.value.maintenance_active &&
      activeConnection.value?.permission_state === "allowed" &&
      !!activeConnection.value.node_id,
  );
  const taskPages = shallowRef<ImageHistoryPage[]>([]);
  const imagePages = shallowRef<ImageHistoryPage[]>([]);
  let pageGeneration = 0;
  const nextTasks = computed(
    () => (taskPages.value.at(-1) ?? state.value).image_page?.next_tasks,
  );
  const nextImages = computed(
    () => (imagePages.value.at(-1) ?? state.value).image_page?.next_images,
  );
  const pages = computed(() => [
    state.value,
    ...taskPages.value,
    ...imagePages.value,
  ]);
  async function loadImagePage(kind: ImagePageKind) {
    const next = kind === "tasks" ? nextTasks : nextImages;
    const target = kind === "tasks" ? taskPages : imagePages;
    const cursor = next.value;
    const key = state.value.image_page?.key;
    const captured = scope.value;
    const generation = pageGeneration;
    if (!key || !cursor || !activeConnection.value) return;
    const current = () =>
      !disposed &&
      pageGeneration === generation &&
      scope.value === captured &&
      key === state.value.image_page?.key &&
      cursor === next.value;
    const result = await perform(
      `image-page-${kind}`,
      "list_image_history",
      { kind, key, cursor },
      {
        onError(error) {
          if (!current()) return;
          if (
            error instanceof OrbitError &&
            error.code === "image_history_changed"
          ) {
            void refresh();
            return;
          }
          report(error);
        },
      },
    );
    if (result && current() && result.image_page.key === key)
      target.value = [...target.value, result];
  }
  // A gallery page can supply the parent of an image before its task page.
  // Keep primary ordering and deduplicate those related records by identity.
  const tasksById = computed(() => {
    const allowed = new Set(
      state.value.connections
        .filter(
          (connection) =>
            connection.account_id === account.value?.id &&
            connection.panel_origin === activeConnection.value?.panel_origin,
        )
        .map((connection) => connection.id),
    );
    const result = new Map<string, TaskView>();
    for (const task of [
      ...pages.value.flatMap((page) => page.tasks),
      ...pages.value.flatMap((page) => page.image_page?.related_tasks ?? []),
    ]) {
      if (
        task.account_id === account.value?.id &&
        allowed.has(task.connection_id) &&
        !result.has(task.id)
      )
        result.set(task.id, task);
    }
    return result;
  });
  const tasks = computed(() => [...tasksById.value.values()]);
  const connectionTasks = computed(() =>
    tasks.value.filter(
      (task) => task.connection_id === activeConnection.value?.id,
    ),
  );
  const imageTaskOpenRequested = ref(false);
  function openImageTask(id: string) {
    // A tray event may arrive after an account or connection switch.
    if (!connectionTasks.value.some((task) => task.id === id)) return;
    imagePreviewTaskId.value = id;
    imageTaskOpenRequested.value = true;
  }
  const imageTasksToReview = computed(() =>
    connectionTasks.value.filter(
      (task) =>
        !!nextTasks.value ||
        taskPages.value.length > 0 ||
        imageInProgress(task) ||
        needsImageAttention(task) ||
        task.id === imagePreviewTaskId.value,
    ),
  );
  const imagePreviewTask = computed(
    () =>
      connectionTasks.value.find(
        (task) => task.id === imagePreviewTaskId.value,
      ) ??
      // A failed request can still have an unconfirmed platform result.
      // Keep it in the picker, but only resume live work and pending recovery.
      connectionTasks.value.find(imageInProgress) ??
      connectionTasks.value.find(canRetryImageSave) ??
      connectionTasks.value.find((task) => task.state === "unconfirmed") ??
      null,
  );
  const scopedImages = (related: boolean) => {
    const seen = new Set<string>();
    let rows = pages.value.flatMap((page) => page.image_history);
    if (related)
      rows = rows.concat(
        pages.value.flatMap((page) => page.image_page?.related_images ?? []),
      );
    return rows.filter((image) => {
      if (
        image.account_id !== account.value?.id ||
        !tasksById.value.has(image.task_id) ||
        seen.has(image.id)
      )
        return false;
      seen.add(image.id);
      return true;
    });
  };
  const history = computed(() => scopedImages(false));
  const taskImages = computed(() => scopedImages(true));
  const switchSnapshots = computed(() =>
    state.value.switch_snapshots.filter(
      (backup) =>
        backup.account_id === account.value?.id &&
        backup.panel_origin === activeConnection.value?.panel_origin,
    ),
  );
  const textModels = computed(() =>
    models.value.filter(
      (model) =>
        model.category === "text" &&
        model.support_status !== "unsupported" &&
        !model.image_parameters &&
        !model.image_api_parameters &&
        !["codex-images-json-v1", "sub2api-images-json-v1"].includes(
          model.execution_profile ?? "",
        ) &&
        !model.capabilities.some(
          (capability) =>
            capability === CAPABILITIES.imageGeneration ||
            capability === CAPABILITIES.imageEdit,
        ),
    ),
  );
  const imageModels = computed(() =>
    models.value.filter(
      (model) =>
        model.category === "image" && model.support_status !== "unsupported",
    ),
  );

  function notify(
    text: string,
    tone: "success" | "error" | "warning" | "neutral" = "neutral",
    durationMs = tone === "error" ? 6000 : 4000,
  ) {
    clearNotice();
    notice.value = { text, tone };
    if (durationMs > 0) noticeTimer = setTimeout(clearNotice, durationMs);
  }
  function clearNotice() {
    clearTimeout(noticeTimer);
    noticeTimer = undefined;
    notice.value = null;
  }
  async function refreshImageDraftInputs() {
    const generation = ++imageDraftGeneration;
    const captured = scope.value;
    const connection = activeConnection.value;
    const selected = [...draftInputIds.value];
    imageDraftInputsError.value = false;
    imageDraftRefreshing.value = !!connection && selected.length > 0;
    if (!connection || !selected.length) return;
    try {
      const refreshed = await call("refresh_image_inputs", {
        connection_id: connection.id,
        expected_revision: connection.revision,
        input_ids: selected,
      });
      if (generation !== imageDraftGeneration || captured !== scope.value)
        return;
      const byId = new Map(refreshed.map((input) => [input.id, input]));
      imageDraft.inputs = imageDraft.inputs.map(
        (input) => byId.get(input.id) ?? input,
      );
      if (imageDraft.mask)
        imageDraft.mask = byId.get(imageDraft.mask.id) ?? imageDraft.mask;
      if (imageDraft.markup)
        imageDraft.markup = byId.get(imageDraft.markup.id) ?? imageDraft.markup;
    } catch (error) {
      if (generation === imageDraftGeneration && captured === scope.value) {
        imageDraftInputsError.value = true;
        report(error);
      }
    } finally {
      if (generation === imageDraftGeneration)
        imageDraftRefreshing.value = false;
    }
  }
  function report(error: unknown) {
    const code = error instanceof OrbitError ? error.code : "operation_failed";
    const policyMessage =
      code === "panel_origin_not_allowed"
        ? t("login.officialOnly")
        : code === "result_unconfirmed"
          ? t("common.resultUnconfirmed")
          : configPolicyMessage(code);
    const message =
      policyMessage ??
      `${error instanceof OrbitError ? error.message : t("common.failed")} (${code})`;
    notify(message, "error");
    return message;
  }
  function reportLoginError(error: unknown) {
    const failure = publicFailure(error);
    if (failure.code === "result_unconfirmed")
      notify(t("login.unconfirmed"), "error");
    else report(failure);
  }
  function acceptError(event: ScopedErrorEvent) {
    const global =
      event.account_id === null &&
      event.connection_id === null &&
      event.connection_revision === null;
    const connection = activeConnection.value;
    if (
      !global &&
      (!connection ||
        event.account_id !== account.value?.id ||
        event.connection_id !== connection.id ||
        event.connection_revision !== connection.revision)
    )
      return;
    report(publicFailure(event.error));
  }
  function acceptAuthorization(event: AuthorizationEvent) {
    // Opening the browser can finish authorization before start_login returns.
    // Keep early events only for that in-flight command and match its returned ID.
    let terminal = loginAttempt?.terminalEvents.get(event.request_id);
    if (loginAttempt && !terminal) {
      terminal = { event, handled: false };
      loginAttempt.terminalEvents.set(event.request_id, terminal);
    }
    if (event.request_id !== loginRequestId.value) return;
    if (terminal) terminal.handled = true;
    loginPending.value = false;
    loginExpiresAt.value = null;
    loginRequestId.value = null;
    if (event.state === "connected") {
      loginOpen.value = false;
      notify(t("login.connected"));
    } else if (event.state === "denied") notify(t("login.denied"), "error");
    else if (event.state === "expired") notify(t("login.expired"), "error");
    else if (event.state === "failed") reportLoginError(event.error);
    else notify(t("login.cancelled"));
  }
  function acceptState(
    next: BootstrapView,
    requestedAt = packageReadStart(),
  ): boolean {
    if (
      next.schema_version !== 1 ||
      !Number.isSafeInteger(next.state_revision) ||
      next.state_revision < 0 ||
      (initialized.value && next.state_revision <= state.value.state_revision)
    )
      return false;
    const before = scope.value;
    const previousConnection = activeConnection.value;
    const couldRead = canRefresh();
    const beforeDraftScope = imageDraftScope.value;
    const wasInitialized = initialized.value;
    const previousSync = state.value.clients.find(
      (client) => client.client === "codex",
    )?.catalog_sync;
    const previousAccountId = account.value?.id;
    const previousPageKey = state.value.image_page?.key;
    state.value = next;
    if (
      !previousPageKey ||
      next.image_page?.key !== previousPageKey ||
      scope.value !== before
    ) {
      pageGeneration++;
      taskPages.value = [];
      imagePages.value = [];
    }
    if (imageDraftScope.value !== beforeDraftScope) {
      ++imageDraftGeneration;
      imageDraftRefreshing.value = false;
      imageDraftInputsError.value = false;
      Object.assign(imageDraft, emptyImageDraft());
    } else if (scope.value !== before) {
      void refreshImageDraftInputs();
    }
    initialized.value = true;
    locale.value = next.settings.locale;
    loginPending.value = next.pending_authorization !== null;
    loginExpiresAt.value = next.pending_authorization?.expires_at ?? null;
    if (next.pending_authorization)
      loginRequestId.value = next.pending_authorization.request_id;
    if (
      next.session.status === "authenticated" &&
      !next.pending_authorization &&
      account.value?.id !== previousAccountId
    )
      loginOpen.value = false;
    if (scope.value !== before) {
      imagePreviewTaskId.value = null;
      imageTaskOpenRequested.value = false;
      modelGeneration++;
      modelScopeGeneration++;
      clearModelPriceTimer();
      models.value = [];
      modelsStatus.value = "idle";
      modelsLoading.value = false;
      modelDeadline = { wall: Infinity, monotonic: Infinity };
      // A key rotation changes the model scope but does not require a node.
      // Prompt only on entering a connection or losing a previously selected node.
      const connection = activeConnection.value;
      if (!connection?.node_id) {
        if (
          connection &&
          next.session.status === "authenticated" &&
          !refreshFeedback &&
          (previousConnection?.node_id ||
            beforeDraftScope !== imageDraftScope.value)
        )
          notify(t("access.chooseNodeFirst"), "warning");
      } else if (!refreshingRemote && canRefresh()) {
        void loadModels({ silent: true });
      }
    }
    if (
      !connectionTasks.value.some(
        (task) => task.id === imagePreviewTaskId.value,
      )
    ) {
      // Track live work across page changes without selecting persisted results.
      imagePreviewTaskId.value =
        connectionTasks.value.find(imageInProgress)?.id ?? null;
    }
    const sync = next.clients.find(
      (client) => client.client === "codex",
    )?.catalog_sync;
    if (before !== scope.value || sync?.state !== "blocked")
      lastCatalogIssue = null;
    if (
      wasInitialized &&
      !busy.value.has("refresh") &&
      before === scope.value &&
      sync?.state === "blocked" &&
      sync.error &&
      catalogActionErrors.has(sync.error) &&
      sync.checked_at !== previousSync?.checked_at &&
      next.session.status === "authenticated" &&
      switchSnapshots.value.some((snapshot) => snapshot.client === "codex")
    ) {
      const issue = `${scope.value}/${sync.error}`;
      if (issue !== lastCatalogIssue) {
        const reason = configPolicyMessage(sync.error);
        if (reason) notify(reason, "warning", 6000);
        lastCatalogIssue = issue;
      }
    }
    const packageAccount = `${next.session.panel_origin ?? ""}/${next.session.account?.id ?? ""}`;
    const pendingStarts = [...pendingPackageReads.values()]
      .filter(
        (read) => read.account === null || read.account === packageAccount,
      )
      .map((read) => read.started);
    acceptPackageSnapshot(
      [requestedAt, packageReplyStarts.get(next), ...pendingStarts]
        .filter((value): value is PackageReadStart => value !== undefined)
        .reduce((first, value) =>
          value.monotonic < first.monotonic ? value : first,
        ),
    );
    if (before === scope.value && !couldRead && canRefresh()) resumeData();
    return true;
  }
  function acceptPackageSnapshot(requestedAt: PackageReadStart) {
    const current = account.value;
    const accountStamp = `${state.value.session.panel_origin ?? ""}/${current?.id ?? ""}`;
    const stamp = `${scope.value}/${current?.id ?? ""}/${current?.session_package_scope ?? ""}`;
    if (stamp !== packageStamp) {
      ++packageGeneration;
      packageStamp = stamp;
      packageCapture = -Infinity;
      packageDeadline = -Infinity;
      packagesFresh.value = false;
      clearTimeout(packageTimer);
    }
    packageRows.value = current?.session_packages ?? [];
    packagesSupported =
      current?.session_packages !== undefined &&
      !!current.session_package_scope &&
      !!current.session_package_freshness;
    if (!current || (!packagesSupported && !packageRows.value.length)) {
      packagesFresh.value = false;
      clearTimeout(packageTimer);
      return;
    }
    const capture = Date.parse(
      current.session_package_freshness?.captured_at ?? "",
    );
    let candidate = sessionPackageMonotonicDeadline(current, requestedAt);
    const observed = observedPackageSnapshots.get(accountStamp);
    if (observed?.capture === capture)
      candidate = Math.min(candidate, observed.deadline);
    const quoteScope = current.session_package_scope ?? "";
    const seen = seenPackageScopes.get(accountStamp) ?? new Set<string>();
    let stale =
      capture <= (invalidatedPackageCaptures.get(accountStamp) ?? -Infinity) ||
      (!!observed &&
        (capture < observed.capture ||
          (capture === observed.capture &&
            quoteScope !== observed.scope &&
            seen.has(quoteScope))));
    for (const row of packageRows.value) {
      const prior = observedPackageBindings.get(
        `${accountStamp}/${row.api_key_id}`,
      );
      // A server-authorized renewal advances within the same immutable chain
      // without rebinding the Key. It can only move forward, with a newer
      // capture and an actual next period; caches cannot rewind this identity.
      const nextPeriod =
        prior &&
        ["session-packages-v2", "session-packages-postpaid-status-v1"].includes(
          row.contract ?? "",
        ) &&
        supportedSessionPackage(row) &&
        row.kind === "periodic_tokens" &&
        row.period &&
        row.chain &&
        row.chain.id === prior.chain &&
        row.chain.current_order_id === row.order_id &&
        row.period.id === row.order_id &&
        prior.period !== null &&
        row.period.index > prior.period &&
        capture > prior.capture &&
        prior.periodEnds !== null &&
        Date.parse(row.period.starts_at) >= Date.parse(prior.periodEnds);
      if (
        prior &&
        (row.binding_revision < prior.revision ||
          (row.binding_revision === prior.revision &&
            row.order_id !== null &&
            prior.order !== null &&
            ((row.order_id !== prior.order && !nextPeriod) ||
              (row.order_id === prior.order &&
                ((row.window &&
                  prior.window !== null &&
                  row.window.index < prior.window) ||
                  (row.exclusive &&
                    ((prior.exclusiveRevision !== null &&
                      row.exclusive.order_revision < prior.exclusiveRevision) ||
                      (prior.assignmentRevision !== null &&
                        row.exclusive.assignment_revision !== null &&
                        row.exclusive.assignment_revision <
                          prior.assignmentRevision) ||
                      (row.exclusive.order_revision ===
                        prior.exclusiveRevision &&
                        prior.assignmentRevision !== null &&
                        row.exclusive.assignment_revision !== null &&
                        row.exclusive.assignment_revision !==
                          prior.assignmentRevision))))))))
      )
        stale = true;
    }
    if (capture < packageCapture || stale) {
      packagesFresh.value = false;
      schedulePackages(1000);
      return;
    }
    if (Number.isFinite(capture)) {
      observedPackageSnapshots.set(accountStamp, {
        capture,
        scope: quoteScope,
        deadline: candidate,
      });
      seen.add(quoteScope);
      seenPackageScopes.set(accountStamp, seen);
      for (const row of packageRows.value) {
        const key = `${accountStamp}/${row.api_key_id}`;
        const prior = observedPackageBindings.get(key);
        // Unavailable projections redact the order without changing a Key's
        // binding. Retain known identity, and allow authorization to recover.
        observedPackageBindings.set(key, {
          revision: row.binding_revision,
          order:
            row.order_id ??
            (prior?.revision === row.binding_revision ? prior.order : null),
          chain:
            row.chain?.id ??
            (row.order_id === null && prior?.revision === row.binding_revision
              ? prior.chain
              : null),
          period:
            row.period?.index ??
            (row.order_id === null && prior?.revision === row.binding_revision
              ? prior.period
              : null),
          periodEnds:
            row.period?.ends_at ??
            (row.order_id === null && prior?.revision === row.binding_revision
              ? prior.periodEnds
              : null),
          window:
            row.window?.index ??
            (row.order_id === null && prior?.revision === row.binding_revision
              ? prior.window
              : null),
          exclusiveRevision:
            row.exclusive?.order_revision ??
            (row.order_id === null && prior?.revision === row.binding_revision
              ? prior.exclusiveRevision
              : null),
          assignmentRevision:
            row.exclusive?.assignment_revision ??
            (prior?.revision === row.binding_revision &&
            (row.order_id === null || row.order_id === prior.order)
              ? prior.assignmentRevision
              : null),
          capture,
        });
      }
    }
    packageDeadline =
      capture === packageCapture
        ? Math.min(packageDeadline, candidate)
        : candidate;
    packageCapture = capture;
    packagesFresh.value = packageDeadline > performance.now();
    if (!packagesFresh.value && Number.isFinite(capture))
      invalidatedPackageCaptures.set(
        accountStamp,
        Math.max(
          capture,
          invalidatedPackageCaptures.get(accountStamp) ?? -Infinity,
        ),
      );
    schedulePackages(
      packagesFresh.value
        ? packageDeadline - performance.now()
        : Number.isFinite(capture) && current.session_package_scope
          ? 1000
          : 30_000,
    );
  }
  function schedulePackages(delay: number) {
    clearTimeout(packageTimer);
    if (disposed || (!packagesSupported && !packageRows.value.length)) return;
    const captured = scope.value;
    const generation = packageGeneration;
    packageTimer = setTimeout(
      () => {
        packageTimer = undefined;
        if (
          disposed ||
          captured !== scope.value ||
          generation !== packageGeneration
        )
          return;
        expirePackages();
        // No entitlement is being displayed for an empty snapshot. Recheck
        // it on a later visit or restore, never every 30 s in the background.
        if (readers.packages && packageRows.value.length && canRefresh()) {
          if (refreshingRemote) schedulePackages(30_000);
          else void refreshPackages();
        }
      },
      Math.max(0, Math.min(30_000, delay)),
    );
  }
  function expirePackages() {
    const accountStamp = `${state.value.session.panel_origin ?? ""}/${account.value?.id ?? ""}`;
    if (Number.isFinite(packageCapture))
      invalidatedPackageCaptures.set(
        accountStamp,
        Math.max(
          packageCapture,
          invalidatedPackageCaptures.get(accountStamp) ?? -Infinity,
        ),
      );
    packagesFresh.value = false;
    clearTimeout(packageTimer);
  }
  function readAccount(
    connection: ConnectionView,
    background: boolean,
    manual = false,
  ) {
    const captured = scope.value;
    if (accountRead?.scope === captured) return accountRead.result;
    const result = perform(
      background ? `package-status:${captured}` : "refresh-account",
      "refresh_account",
      {
        connection_id: connection.id,
        expected_revision: connection.revision,
        ...(manual ? { reconcile_images: true } : {}),
      },
      { silent: background || manual },
    );
    accountRead = { scope: captured, result };
    void result.finally(() => {
      if (accountRead?.result === result) accountRead = undefined;
    });
    return result;
  }
  async function refreshPackages() {
    if (disposed || refreshingRemote || accountRead?.scope === scope.value)
      return;
    expirePackages();
    const current = account.value;
    const connection =
      activeConnection.value ??
      state.value.connections.find(
        (row) =>
          row.account_id === current?.id &&
          row.panel_origin === state.value.session.panel_origin,
      );
    if (
      disposed ||
      !current ||
      !connection ||
      !native.value ||
      state.value.maintenance_active
    ) {
      schedulePackages(30_000);
      return;
    }
    const captured = scope.value;
    const actor = current.id;
    const generation = ++packageGeneration;
    const requestedAt = packageReadStart();
    const updated = await readAccount(connection, true);
    if (
      disposed ||
      captured !== scope.value ||
      generation !== packageGeneration ||
      actor !== account.value?.id
    )
      return;
    if (
      updated?.session &&
      (updated.session.account === null || updated.session.account.id === actor)
    ) {
      if (!acceptState(updated, requestedAt))
        acceptPackageSnapshot(requestedAt);
    } else {
      packagesFresh.value = false;
      schedulePackages(30_000);
    }
  }
  function canRefresh() {
    return (
      !disposed &&
      native.value &&
      online &&
      foreground &&
      (typeof document === "undefined" ||
        document.visibilityState === "visible") &&
      !state.value.maintenance_active &&
      state.value.session.status === "authenticated"
    );
  }
  function observeData(kind: keyof typeof readers) {
    if (++readers[kind] === 1) resumeData();
    return () => {
      --readers[kind];
    };
  }
  function resumeData() {
    // Timers may have been suspended while the WebView was hidden. Mask
    // quotes synchronously before announcing demand or starting any IPC.
    const now = packageReadStart();
    if (
      now.wall >= modelDeadline.wall ||
      now.monotonic >= modelDeadline.monotonic
    )
      expireCurrentPrices();
    if (
      packagesFresh.value &&
      (now.monotonic >= packageDeadline ||
        now.wall >=
          Date.parse(
            account.value?.session_package_freshness?.expires_at ?? "",
          ))
    )
      expirePackages();
    if (!canRefresh() || refreshingRemote) return;
    if (
      readers.packages &&
      !packagesFresh.value &&
      (packagesSupported || packageRows.value.length)
    )
      void refreshPackages();
    if (
      !modelsLoading.value &&
      activeConnection.value?.node_id &&
      ((readers.prices && modelDeadline.wall === -Infinity) ||
        ((readers.catalog || readers.prices) && modelsStatus.value !== "ready"))
    )
      void loadModels({ silent: true });
  }
  function onBlur() {
    foreground = false;
  }
  function onFocus() {
    foreground = true;
    resumeData();
  }
  function onOffline() {
    online = false;
  }
  function onOnline() {
    online = true;
    resumeData();
  }
  if (typeof window !== "undefined") {
    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", onFocus);
    window.addEventListener("offline", onOffline);
    window.addEventListener("online", onOnline);
  }
  if (typeof document !== "undefined")
    document.addEventListener("visibilitychange", resumeData);

  function clearModelPriceTimer() {
    clearTimeout(modelPriceTimer);
    modelPriceTimer = undefined;
  }
  function withoutCurrentPrices(model: ModelView): ModelView {
    return {
      ...model,
      sales_price: null,
      image_pricing: model.image_pricing?.map((profile) => ({
        ...profile,
        pricing: null,
      })),
    };
  }
  function expireCurrentPrices() {
    if (modelDeadline.wall !== -Infinity)
      models.value = models.value.map(withoutCurrentPrices);
    modelDeadline = { wall: -Infinity, monotonic: -Infinity };
  }
  function scheduleModelPriceRefresh(delay: number) {
    clearModelPriceTimer();
    if (disposed) return;
    const capturedScope = scope.value;
    const epoch = modelScopeGeneration;
    modelPriceTimer = setTimeout(
      () => {
        modelPriceTimer = undefined;
        if (
          disposed ||
          epoch !== modelScopeGeneration ||
          capturedScope !== scope.value
        )
          return;
        // Remove old estimates before any asynchronous IPC can complete.
        expireCurrentPrices();
        if (!readers.prices || !canRefresh()) return;
        if (modelsLoading.value || refreshingRemote) {
          scheduleModelPriceRefresh(1000);
          return;
        }
        void loadModels({ silent: true });
      },
      Math.max(0, Math.min(30_000, delay)),
    );
  }
  function currentModels(
    result: ModelView[],
    started: PackageReadStart,
    cached: boolean,
  ): ModelView[] {
    const requestedAt = started.wall;
    const receivedAt = Date.now();
    const elapsed = Math.max(0, performance.now() - started.monotonic);
    return result.map((model) => {
      // An explicit cache read is for local configuration review. It cannot
      // grant a new lifetime or silently authorize a network refresh.
      if (cached) return withoutCurrentPrices(model);
      const freshness = model.pricing_freshness;
      const budget = freshness?.refresh_after_ms ?? 30_000;
      const lifetime =
        Number.isSafeInteger(budget) && budget >= 0 && budget <= 30_000
          ? budget
          : 0;
      const nativeDeadline = freshness
        ? Date.parse(freshness.expires_at)
        : requestedAt + lifetime;
      // Include the whole IPC time as well as native HTTP/session latency.
      const deadline = Math.min(
        nativeDeadline,
        requestedAt + lifetime,
        receivedAt + lifetime - Math.floor(elapsed),
      );
      const value = {
        ...model,
        pricing_freshness: {
          captured_at: freshness?.captured_at ?? null,
          refresh_after_ms: lifetime,
          expires_at: new Date(
            Number.isFinite(deadline) ? deadline : requestedAt,
          ).toISOString(),
        },
      };
      return Number.isFinite(deadline) && deadline > receivedAt
        ? value
        : withoutCurrentPrices(value);
    });
  }
  function scheduleCurrentPrices() {
    clearModelPriceTimer();
    if (!models.value.length) {
      modelDeadline = { wall: Infinity, monotonic: Infinity };
      return;
    }
    const deadlines = models.value.map((model) =>
      Date.parse(model.pricing_freshness?.expires_at ?? ""),
    );
    const deadline = Math.min(...deadlines);
    modelDeadline = {
      wall: deadline,
      monotonic: performance.now() + deadline - Date.now(),
    };
    // A late/zero-budget response stays unknown and gets a bounded fresh read.
    scheduleModelPriceRefresh(
      Number.isFinite(deadline) && deadline > Date.now()
        ? deadline - Date.now()
        : 1000,
    );
  }
  function loadModels(options: ModelReadOptions = {}): Promise<boolean> {
    if (
      !options.cached &&
      !options.syncCatalog &&
      modelRead?.generation === modelGeneration
    )
      return modelRead.result;
    const result = fetchModels(options);
    if (!options.cached) {
      modelRead = { generation: modelGeneration, result };
      void result.finally(() => {
        if (modelRead?.result === result) modelRead = undefined;
      });
    }
    return result;
  }
  async function fetchModels(options: ModelReadOptions): Promise<boolean> {
    if (disposed) return false;
    const requestedAt = packageReadStart();
    const connection = activeConnection.value;
    const capturedScope = scope.value;
    const generation = ++modelGeneration;
    if (!connection || state.value.session.status !== "authenticated") {
      if (state.value.session.status !== "refreshing") {
        models.value = [];
        modelsStatus.value = "idle";
      }
      modelsLoading.value = false;
      return false;
    }
    if (!connection.node_id) {
      models.value = [];
      modelsStatus.value = "idle";
      modelsLoading.value = false;
      if (!options.silent) notify(t("access.chooseNodeFirst"), "warning");
      return false;
    }
    modelsLoading.value = true;
    try {
      const result = await call("list_models", {
        connection_id: connection.id,
        ...(options.cached ? { cached: true } : {}),
        ...(options.syncCatalog ? { sync_catalog: true } : {}),
      });
      if (generation !== modelGeneration || capturedScope !== scope.value)
        return false;
      // Panel scopes this catalog to the authenticated account and selected node.
      // A unified key's legacy provider label does not restrict model access.
      models.value = currentModels(
        result,
        requestedAt,
        options.cached === true,
      );
      modelsStatus.value = "ready";
      if (!options.cached) scheduleCurrentPrices();
      else modelDeadline = { wall: -Infinity, monotonic: -Infinity };
      return true;
    } catch (error) {
      if (generation === modelGeneration && capturedScope === scope.value) {
        modelsStatus.value = "error";
        if (!options.silent) report(error);
        if (!options.cached) {
          expireCurrentPrices();
          scheduleModelPriceRefresh(30_000);
        }
      }
      return false;
    } finally {
      if (generation === modelGeneration) modelsLoading.value = false;
    }
  }
  async function callWithAccountFreshness<K extends keyof IpcCommands>(
    command: K,
    request: IpcCommands[K]["args"],
  ): Promise<IpcCommands[K]["result"]> {
    // These native operations refresh account data and can emit self.changed()
    // before invoke resolves. Track their whole IPC lifetime at every call site.
    const readsAccount = [
      "bootstrap",
      "refresh_account",
      "apply_client_config",
      "mutate_api_key",
      "recover_api_key_operation",
    ].includes(command);
    const id = (request as { connection_id?: string }).connection_id;
    const connection = id
      ? state.value.connections.find((row) => row.id === id)
      : activeConnection.value;
    const read = readsAccount ? ++packageReadSequence : undefined;
    if (read !== undefined)
      pendingPackageReads.set(read, {
        account: connection
          ? `${connection.panel_origin}/${connection.account_id}`
          : null,
        started: packageReadStart(),
      });
    try {
      const result = await call(command, request);
      if (read !== undefined && result !== null && typeof result === "object") {
        const started = pendingPackageReads.get(read)?.started;
        if (started !== undefined) packageReplyStarts.set(result, started);
      }
      return result;
    } finally {
      if (read !== undefined) pendingPackageReads.delete(read);
    }
  }
  async function perform<K extends keyof IpcCommands>(
    key: string,
    command: K,
    request: IpcCommands[K]["args"],
    options: { silent?: boolean; onError?: (error: unknown) => void } = {},
  ): Promise<IpcCommands[K]["result"] | undefined> {
    if (
      state.value.maintenance_active &&
      !["bootstrap", "list_models", "prepare_diagnostics"].includes(command)
    ) {
      notify(t("common.updateMaintenance"));
      return undefined;
    }
    if (busy.value.has(key)) return undefined;
    busy.value.add(key);
    try {
      const result = await callWithAccountFreshness(command, request);
      return result;
    } catch (error) {
      if (
        command === "bootstrap" &&
        error instanceof OrbitError &&
        error.code === "startup_upgrade_blocked"
      ) {
        startupNotice.value = await call("startup_upgrade", "inspect").catch(
          () => ({ reason: "invalid" as const, version: null }),
        );
      } else if (options.onError) options.onError(error);
      else if (!options.silent) report(error);
      return undefined;
    } finally {
      busy.value.delete(key);
    }
  }
  async function refresh(
    remote = false,
    notifyResult = false,
    options: { silent?: boolean } = {},
  ) {
    if (busy.value.has("refresh")) return;
    busy.value.add("refresh");
    refreshingRemote = remote;
    refreshFeedback = notifyResult;
    const originalScope = scope.value;
    let succeeded = false;
    try {
      const result = await perform(
        "bootstrap",
        "bootstrap",
        {},
        { silent: notifyResult || options.silent },
      );
      if (!result) return;
      acceptState(result);
      const session = state.value.session;
      // A successful authorization can precede its first account response.
      // Recover that read without allowing paid actions or rendering another actor.
      const connection =
        activeConnection.value ??
        (session.status === "authenticated" && !session.account
          ? (state.value.connections.find(
              (candidate) =>
                candidate.id === state.value.active_connection_id &&
                candidate.panel_origin === session.panel_origin,
            ) ?? null)
          : null);
      if (
        remote &&
        connection &&
        state.value.session.status === "authenticated"
      ) {
        const captured = scope.value;
        const updated = await readAccount(connection, false, notifyResult);
        if (!updated || captured !== scope.value) return;
        acceptState(updated);
        if (captured !== scope.value) return;
        if (
          activeConnection.value?.node_id &&
          (notifyResult || canRefresh()) &&
          !(await loadModels({
            silent: true,
            syncCatalog:
              notifyResult &&
              switchSnapshots.value.some(
                (snapshot) => snapshot.client === "codex",
              ),
          }))
        )
          return;
      }
      succeeded = true;
    } finally {
      refreshFeedback = false;
      refreshingRemote = false;
      busy.value.delete("refresh");
      if (
        remote &&
        modelsStatus.value === "idle" &&
        activeConnection.value?.node_id &&
        canRefresh()
      )
        void loadModels({ silent: true });
      if (notifyResult && originalScope === scope.value) {
        notify(
          t(succeeded ? "app.refreshSucceeded" : "app.refreshFailed"),
          succeeded ? "success" : "error",
        );
      }
    }
  }
  async function refreshData() {
    await refresh(true, true);
  }
  function clearSubscriptions() {
    unsubscribe?.();
    unsubscribe = undefined;
    unsubscribeErrors?.();
    unsubscribeErrors = undefined;
    unsubscribeAuthorization?.();
    unsubscribeAuthorization = undefined;
    unsubscribeUpdateSchedule?.();
    unsubscribeUpdateSchedule = undefined;
  }
  async function initialize(): Promise<void> {
    if (initPromise) return initPromise;
    initPromise = (async () => {
      if (!native.value) return;
      detecting.value = true;
      try {
        unsubscribe = await subscribeState(acceptState);
        unsubscribeErrors = await subscribeErrors(acceptError);
        unsubscribeAuthorization =
          await subscribeAuthorization(acceptAuthorization);
        unsubscribeUpdateSchedule = watch(
          () =>
            inAppUpdates.value && state.value.settings.check_updates_on_start,
          scheduleUpdateCheck,
        );
        await refresh(true);
        if (inAppUpdates.value && state.value.settings.check_updates_on_start) {
          void checkUpdates(true);
        }
        scheduleUpdateCheck();
      } catch (error) {
        report(error);
      } finally {
        detecting.value = false;
        if (!initialized.value) {
          clearSubscriptions();
          initPromise = undefined;
        }
      }
    })();
    return initPromise;
  }
  function dispose() {
    disposed = true;
    modelGeneration++;
    modelScopeGeneration++;
    clearModelPriceTimer();
    clearTimeout(updateCheckTimer);
    clearSubscriptions();
    ++packageGeneration;
    clearTimeout(packageTimer);
    packagesFresh.value = false;
    if (typeof window !== "undefined") {
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("offline", onOffline);
      window.removeEventListener("online", onOnline);
    }
    if (typeof document !== "undefined")
      document.removeEventListener("visibilitychange", resumeData);
    clearNotice();
  }
  onScopeDispose(dispose);
  async function login() {
    if (!native.value || !canLogin.value || loginAttempt || loginPending.value)
      return undefined;
    const attempt = {
      terminalEvents: new Map<
        string,
        {
          event: AuthorizationEvent;
          handled: boolean;
        }
      >(),
    };
    loginAttempt = attempt;
    try {
      // Windows prepares native services asynchronously. Every platform must
      // first restore its local session before deciding whether to authorize.
      if (!initialized.value) await initialize();
      if (
        loginAttempt !== attempt ||
        disposed ||
        !initialized.value ||
        !canLogin.value
      )
        return undefined;
      const result = await perform(
        "login",
        "start_login",
        {},
        {
          onError: reportLoginError,
        },
      );
      if (result) {
        const terminal = attempt.terminalEvents.get(result.request_id);
        if (!terminal?.handled) {
          loginRequestId.value = result.request_id;
          if (terminal) acceptAuthorization(terminal.event);
          else {
            loginPending.value = true;
            loginExpiresAt.value = result.expires_at;
          }
        }
        await refresh();
      }
      return result;
    } finally {
      if (loginAttempt === attempt) loginAttempt = null;
    }
  }
  async function cancelLogin() {
    // No native authorization exists while an early click is waiting on startup.
    if (!busy.value.has("login")) loginAttempt = null;
    const id = loginRequestId.value;
    if (loginPending.value && id) {
      const result = await perform("login-cancel", "cancel_login", {
        request_id: id,
      });
      if (!result) return;
      acceptState(result);
    }
    loginOpen.value = false;
  }
  async function selectNode(id: string) {
    const connection = activeConnection.value;
    if (!connection) return;
    const result = await perform("node", "select_node", {
      connection_id: connection.id,
      node_id: id,
      expected_revision: connection.revision,
    });
    if (result) acceptState(result);
  }
  async function saveSettings(patch: Partial<SettingsView>) {
    if (busy.value.has("settings")) return;
    const generation = ++settingsGeneration;
    const result = await perform("settings", "update_settings", { patch });
    if (result && generation === settingsGeneration) {
      state.value = { ...state.value, settings: result };
      locale.value = result.locale;
    }
    return result;
  }
  function scheduleUpdateCheck() {
    clearTimeout(updateCheckTimer);
    if (
      disposed ||
      !inAppUpdates.value ||
      !state.value.settings.check_updates_on_start
    )
      return;
    updateCheckTimer = setTimeout(() => {
      updateCheckTimer = undefined;
      void checkUpdates(true).finally(scheduleUpdateCheck);
    }, UPDATE_CHECK_INTERVAL_MS);
  }
  async function checkUpdates(silent = false) {
    if (
      disposed ||
      !inAppUpdates.value ||
      busy.value.has("update") ||
      state.value.maintenance_active
    )
      return undefined;
    updateOperation.value = "check";
    updateCheckFailed.value = false;
    updateInstallError.value = null;
    const previousVerifiedVersion =
      update.value?.status === "verified" ? update.value.version : null;
    let result: UpdateView | undefined;
    try {
      result = await perform(
        "update",
        "check_update",
        {},
        {
          onError: (error) => {
            if (!silent && !disposed)
              notify(updateFailureMessage(error, "check"), "error");
          },
        },
      );
      if (disposed) return undefined;
      if (result) update.value = result;
      else updateCheckFailed.value = true;
      if (result?.status === "available" && !silent)
        notify(
          `${t("settings.updateAvailable")} · ${result.version}`,
          "success",
        );
      else if (result?.status === "up_to_date" && !silent)
        notify(t("settings.upToDate"), "success", 4000);
      else if (
        result?.status === "verified" &&
        (!silent || result.version !== previousVerifiedVersion)
      )
        notify(
          `${t("settings.updateVerified")} · ${result.version}`,
          "success",
        );
    } finally {
      updateOperation.value = null;
    }
    if (
      silent &&
      result?.status === "available" &&
      state.value.settings.check_updates_on_start
    )
      await downloadUpdate(true);
    return result;
  }
  async function downloadUpdate(silent = false) {
    if (
      disposed ||
      !inAppUpdates.value ||
      update.value?.status !== "available" ||
      !update.value.version ||
      busy.value.has("update") ||
      state.value.maintenance_active
    )
      return undefined;
    const requestId = crypto.randomUUID();
    const version = update.value.version;
    if (!silent) clearNotice();
    updateOperation.value = "download";
    updateInstallError.value = null;
    busy.value.add("update");
    updateDownloadId = requestId;
    updateCancelling.value = false;
    updateProgress.value = {
      request_id: requestId,
      phase: "downloading",
      downloaded_bytes: 0,
      total_bytes: null,
    };
    let unsubscribeProgress: (() => void) | undefined;
    try {
      // Listen before starting, so even the first native progress event is kept.
      unsubscribeProgress = await subscribeUpdateProgress((progress) => {
        if (!disposed && progress.request_id === updateDownloadId)
          updateProgress.value = progress;
      });
      if (disposed) return undefined;
      const result = await call("download_update", {
        version,
        confirmed: true,
        request_id: requestId,
      });
      if (disposed) return undefined;
      update.value = result;
      if ((silent || updateCancelling.value) && result.status === "verified")
        notify(
          `${t("settings.updateVerified")} · ${result.version}`,
          "success",
        );
      return updateCancelling.value ? undefined : result;
    } catch (error) {
      const cancelled =
        error instanceof OrbitError &&
        error.code === "update_download_cancelled";
      if (!disposed && (!silent || cancelled))
        notify(
          updateFailureMessage(error, "download"),
          cancelled ? "neutral" : "error",
        );
      return undefined;
    } finally {
      unsubscribeProgress?.();
      updateDownloadId = null;
      updateProgress.value = null;
      updateCancelling.value = false;
      busy.value.delete("update");
      updateOperation.value = null;
    }
  }
  async function cancelUpdateDownload() {
    if (!updateDownloadId || updateCancelling.value) return;
    const requestId = updateDownloadId;
    updateCancelling.value = true;
    try {
      await call("cancel_update_download", { request_id: requestId });
    } catch {
      if (updateDownloadId !== requestId) return;
      updateCancelling.value = false;
      notify(t("settings.cancelDownloadFailed"), "error");
    }
  }
  async function installUpdate() {
    if (
      !inAppUpdates.value ||
      update.value?.status !== "verified" ||
      !update.value.version ||
      busy.value.has("update")
    )
      return undefined;
    updateOperation.value = "install";
    updateInstallError.value = null;
    try {
      const result = await perform(
        "update",
        "install_update",
        { version: update.value.version, confirmed: true },
        {
          onError: (error) => {
            updateInstallError.value = updateFailureMessage(error, "install");
            notify(updateInstallError.value, "error");
          },
        },
      );
      if (result) update.value = result;
      return result;
    } finally {
      updateOperation.value = null;
    }
  }
  function acceptTask(task: TaskView) {
    if (
      task.account_id !== account.value?.id ||
      !state.value.connections.some(
        (connection) =>
          connection.id === task.connection_id &&
          connection.account_id === task.account_id &&
          connection.panel_origin === activeConnection.value?.panel_origin,
      )
    )
      return;
    if (
      task.connection_id === activeConnection.value?.id &&
      task.connection_revision === activeConnection.value.revision
    )
      imagePreviewTaskId.value = task.id;
    const index = state.value.tasks.findIndex((item) => item.id === task.id);
    // Command acknowledgements may arrive after a newer authoritative state event.
    // Existing tasks are refreshed through monotonic bootstrap/events, never replaced by acknowledgements.
    if (index >= 0) return;
    else state.value.tasks.unshift(task);
  }
  return {
    state,
    initialized,
    startupNotice,
    detecting,
    native,
    models,
    modelsLoading,
    modelsStatus,
    imagePreviewTaskId,
    imageDraft,
    imageDraftScope,
    imageDraftRefreshing,
    imageDraftInputsError,
    releaseImageInputs,
    refreshImageDraftInputs,
    imagePreviewTask,
    imageTasksToReview,
    openImageTask,
    imageTaskOpenRequested,
    busy,
    update,
    updateOperation,
    updateCheckFailed,
    updateInstallError,
    updateProgress,
    updateCancelling,
    inAppUpdates,
    notice,
    loginOpen,
    loginPending,
    loginExpiresAt,
    loginRequestId,
    account,
    sessionPackages,
    observeData,
    refreshPackages,
    activeConnection,
    canLogin,
    scope,
    ready,
    tasks,
    tasksById,
    history,
    taskImages,
    nextTasks,
    nextImages,
    loadImagePage,
    switchSnapshots,
    textModels,
    imageModels,
    notify,
    report,
    clearNotice,
    acceptState,
    acceptError,
    acceptAuthorization,
    loadModels,
    perform,
    callWithAccountFreshness,
    refresh,
    refreshData,
    initialize,
    dispose,
    login,
    cancelLogin,
    selectNode,
    saveSettings,
    checkUpdates,
    downloadUpdate,
    cancelUpdateDownload,
    installUpdate,
    acceptTask,
  };
});
