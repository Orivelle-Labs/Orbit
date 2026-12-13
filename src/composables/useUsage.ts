import { computed, onUnmounted, ref, watch, type Ref } from "vue";
import { useOrbitStore } from "../stores/orbit";
import { useUsageSessionStore } from "../stores/usage-session";
import { OrbitError } from "../shared/bridge";
import {
  dateRange,
  validUsageRange,
  type UsagePage,
  type UsageQuery,
  type UsageSummary,
} from "../shared/usage";
import { t } from "../shared/i18n";
export function useUsage(apiKeyId?: Readonly<Ref<string | undefined>>) {
  const store = useOrbitStore();
  const session = useUsageSessionStore();
  const range = ref(dateRange(30));
  const draft = ref({ ...range.value });
  const outcome = ref("");
  const summary = ref<UsageSummary | null>(null),
    records = ref<UsagePage | null>(null);
  const summaryLoading = ref(false),
    recordsLoading = ref(false);
  const summaryError = ref(""),
    recordsError = ref(""),
    rangeError = ref("");
  const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  let summaryGeneration = 0,
    recordsGeneration = 0;
  let cursor: string | undefined;
  let restoring = false;
  let disposed = false;
  const scope = computed(() =>
    store.account && store.activeConnection
      ? JSON.stringify([
          store.state.source,
          store.account.id,
          store.activeConnection.panel_origin,
          store.activeConnection.id,
          store.activeConnection.revision,
          apiKeyId?.value ?? "",
        ])
      : "none",
  );
  const available = computed(
    () =>
      store.native &&
      !!store.account &&
      !!store.activeConnection &&
      store.state.session.status === "authenticated",
  );
  function request(pageCursor = cursor): UsageQuery {
    return {
      connection_id: store.activeConnection!.id,
      expected_revision: store.activeConnection!.revision,
      ...range.value,
      timezone,
      ...(apiKeyId?.value ? { api_key_id: apiKeyId.value } : {}),
      ...(outcome.value ? { outcome: outcome.value } : {}),
      ...(pageCursor ? { cursor: pageCursor } : {}),
    };
  }
  function remember() {
    session.saveView(apiKeyId?.value, timezone, {
      range: range.value,
      outcome: outcome.value,
      cursor,
    });
  }
  async function loadSummary(force = false) {
    if (!available.value || disposed) return;
    const generation = ++summaryGeneration,
      before = scope.value;
    const query = request();
    summary.value = session.peekSummary(query) ?? summary.value;
    summaryLoading.value = true;
    summaryError.value = "";
    try {
      const value = await session.readSummary(query, force);
      if (generation === summaryGeneration && before === scope.value && value)
        summary.value = value;
    } catch (error) {
      if (generation === summaryGeneration && before === scope.value)
        summaryError.value = t(
          error instanceof OrbitError && error.code === "endpoint_unavailable"
            ? "usage.summaryUnavailable"
            : "usage.loadFailed",
        );
    } finally {
      if (generation === summaryGeneration) summaryLoading.value = false;
    }
  }
  async function loadRecords(
    pageCursor = cursor,
    force = false,
  ): Promise<boolean> {
    if (!available.value || disposed) return false;
    const generation = ++recordsGeneration,
      before = scope.value;
    const query = request(pageCursor);
    records.value = session.peekRecords(query) ?? records.value;
    recordsLoading.value = true;
    recordsError.value = "";
    try {
      const value = await session.readRecords(query, force);
      if (generation !== recordsGeneration || before !== scope.value || !value)
        return false;
      records.value = value;
      cursor = value.cursor_reset ? undefined : pageCursor;
      remember();
      return true;
    } catch {
      if (generation === recordsGeneration && before === scope.value)
        recordsError.value = t("usage.loadFailed");
      return false;
    } finally {
      if (generation === recordsGeneration) recordsLoading.value = false;
    }
  }
  function load(force = false) {
    void loadSummary(force);
    void loadRecords(cursor, force);
  }
  function refresh() {
    load(true);
  }
  function retryRecords() {
    return loadRecords(cursor, true);
  }
  function applyRange() {
    if (!validUsageRange(draft.value.date_from, draft.value.date_to)) {
      rangeError.value = t("usage.invalidRange");
      return;
    }
    rangeError.value = "";
    range.value = { ...draft.value };
    cursor = undefined;
    remember();
    load();
  }
  function preset(days: number) {
    draft.value = dateRange(days);
    applyRange();
  }
  watch(
    outcome,
    () => {
      if (restoring) return;
      cursor = undefined;
      remember();
      void loadRecords();
    },
    { flush: "sync" },
  );
  watch(
    [scope, available],
    ([next, enabled], old) => {
      summaryGeneration++;
      recordsGeneration++;
      summaryLoading.value = false;
      recordsLoading.value = false;
      summaryError.value = "";
      recordsError.value = "";
      if (next !== old?.[0]) {
        summary.value = null;
        records.value = null;
        restoring = true;
        const view = session.restoreView(apiKeyId?.value, timezone);
        range.value = view.range;
        draft.value = { ...view.range };
        outcome.value = view.outcome;
        cursor = view.cursor;
        rangeError.value = "";
        restoring = false;
        remember();
      }
      if (store.activeConnection) {
        const query = request();
        summary.value = session.peekSummary(query) ?? summary.value;
        records.value = session.peekRecords(query) ?? records.value;
      }
      if (enabled) load();
    },
    { immediate: true, flush: "sync" },
  );
  onUnmounted(() => {
    disposed = true;
    summaryGeneration++;
    recordsGeneration++;
  });
  return {
    range,
    draft,
    outcome,
    summary,
    records,
    summaryLoading,
    recordsLoading,
    summaryError,
    recordsError,
    rangeError,
    available,
    timezone,
    applyRange,
    preset,
    refresh,
    loadRecords,
    retryRecords,
  };
}
