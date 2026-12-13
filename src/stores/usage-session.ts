import { watch } from "vue";
import { defineStore } from "pinia";
import { call } from "../shared/bridge";
import {
  dateRange,
  type UsagePage,
  type UsageQuery,
  type UsageSummary,
} from "../shared/usage";
import { useOrbitStore } from "./orbit";

export const USAGE_CACHE_TTL_MS = 30_000;
export const USAGE_SUMMARY_CACHE_LIMIT = 8;
export const USAGE_RECORDS_CACHE_LIMIT = 24;
const viewLimit = 8;

type Entry<T> = { value: T; wall: number; monotonic: number };
type UsageView = {
  range: Pick<UsageQuery, "date_from" | "date_to">;
  outcome: string;
  cursor: string | undefined;
};

export const useUsageSessionStore = defineStore("usage-session", () => {
  const orbit = useOrbitStore();
  // Financial replies stay in private, memory-only maps, outside serializable
  // Pinia state. A Pinia session owns and disposes its own cache.
  const summaries = new Map<string, Entry<UsageSummary>>();
  const records = new Map<string, Entry<UsagePage>>();
  const summaryReads = new Map<string, Promise<UsageSummary | undefined>>();
  const recordReads = new Map<string, Promise<UsagePage | undefined>>();
  const views = new Map<string, UsageView>();
  let actor: string | null = null;
  let revision: number | undefined;
  let generation = 0;

  function session() {
    const connection = orbit.activeConnection;
    return orbit.native &&
      connection &&
      orbit.account &&
      ["authenticated", "refreshing"].includes(orbit.state.session.status)
      ? {
          actor: JSON.stringify([
            orbit.state.source,
            connection.panel_origin,
            connection.account_id,
            connection.id,
          ]),
          revision: connection.revision,
          connection: connection.id,
          readable: orbit.state.session.status === "authenticated",
        }
      : null;
  }
  function synchronize() {
    const next = session();
    if (actor !== (next?.actor ?? null) || revision !== next?.revision) {
      if (actor !== (next?.actor ?? null)) views.clear();
      summaries.clear();
      records.clear();
      summaryReads.clear();
      recordReads.clear();
      ++generation;
      actor = next?.actor ?? null;
      revision = next?.revision;
    }
    return next;
  }
  watch(
    () => [orbit.state.source, orbit.state.session.status, orbit.scope],
    synchronize,
    { immediate: true, flush: "sync" },
  );
  function key(query: UsageQuery) {
    const current = synchronize();
    return current &&
      current.connection === query.connection_id &&
      current.revision === query.expected_revision
      ? JSON.stringify([
          current.actor,
          query.connection_id,
          query.expected_revision,
          query.api_key_id ?? "",
          query.date_from,
          query.date_to,
          query.timezone,
          query.outcome ?? "",
          query.cursor ?? "",
        ])
      : null;
  }
  function touch<T>(entries: Map<string, T>, name: string): T | undefined {
    const value = entries.get(name);
    if (value !== undefined) {
      entries.delete(name);
      entries.set(name, value);
    }
    return value;
  }
  function retain<T>(
    entries: Map<string, T>,
    name: string,
    value: T,
    limit: number,
  ) {
    entries.delete(name);
    entries.set(name, value);
    while (entries.size > limit) entries.delete(entries.keys().next().value!);
  }
  function peek<T>(entries: Map<string, Entry<T>>, query: UsageQuery) {
    const name = key(query);
    return name ? touch(entries, name)?.value : undefined;
  }
  function read<T>(
    entries: Map<string, Entry<T>>,
    pending: Map<string, Promise<T | undefined>>,
    query: UsageQuery,
    load: (query: UsageQuery) => Promise<T>,
    limit: number,
    force: boolean,
  ): Promise<T | undefined> {
    const name = key(query);
    if (!name || !session()?.readable) return Promise.resolve(undefined);
    const inFlight = pending.get(name);
    if (inFlight) return inFlight;
    const existing = touch(entries, name);
    if (
      !force &&
      existing &&
      Date.now() - existing.wall < USAGE_CACHE_TTL_MS &&
      performance.now() - existing.monotonic < USAGE_CACHE_TTL_MS
    )
      return Promise.resolve(existing.value);
    const captured = generation;
    const started = { wall: Date.now(), monotonic: performance.now() };
    const result = Promise.resolve()
      .then(() => {
        if (
          key(query) !== name ||
          generation !== captured ||
          !session()?.readable
        )
          return undefined;
        return load(query);
      })
      .then((value) => {
        if (
          value === undefined ||
          key(query) !== name ||
          generation !== captured
        )
          return undefined;
        retain(entries, name, { value, ...started }, limit);
        return value;
      })
      .finally(() => {
        if (pending.get(name) === result) pending.delete(name);
      });
    pending.set(name, result);
    return result;
  }
  function summaryQuery(query: UsageQuery): UsageQuery {
    // Native summaries cover the range; only records accept outcome/cursor.
    return {
      connection_id: query.connection_id,
      expected_revision: query.expected_revision,
      date_from: query.date_from,
      date_to: query.date_to,
      timezone: query.timezone,
      ...(query.api_key_id ? { api_key_id: query.api_key_id } : {}),
    };
  }
  function peekSummary(query: UsageQuery) {
    return peek(summaries, summaryQuery(query));
  }
  function readSummary(query: UsageQuery, force = false) {
    return read(
      summaries,
      summaryReads,
      summaryQuery(query),
      (request) => call("read_usage_summary", request),
      USAGE_SUMMARY_CACHE_LIMIT,
      force,
    );
  }
  function peekRecords(query: UsageQuery) {
    return peek(records, query);
  }
  function readRecords(query: UsageQuery, force = false) {
    return read(
      records,
      recordReads,
      query,
      (request) => call("list_usage_records", request),
      USAGE_RECORDS_CACHE_LIMIT,
      force,
    );
  }
  function viewKey(apiKeyId: string | undefined, timezone: string) {
    return synchronize() ? JSON.stringify([apiKeyId ?? "", timezone]) : null;
  }
  function restoreView(
    apiKeyId: string | undefined,
    timezone: string,
  ): UsageView {
    const name = viewKey(apiKeyId, timezone);
    const view = name ? touch(views, name) : undefined;
    return view
      ? { ...view, range: { ...view.range } }
      : { range: dateRange(30), outcome: "", cursor: undefined };
  }
  function saveView(
    apiKeyId: string | undefined,
    timezone: string,
    view: UsageView,
  ) {
    const name = viewKey(apiKeyId, timezone);
    if (name)
      retain(views, name, { ...view, range: { ...view.range } }, viewLimit);
  }
  return {
    peekSummary,
    readSummary,
    peekRecords,
    readRecords,
    restoreView,
    saveView,
  };
});
