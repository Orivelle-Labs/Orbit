import { computed, ref, watch } from "vue";
import { defineStore } from "pinia";
import { call, publicFailure } from "../shared/bridge";
import type {
  PublicError,
  ClientKind,
  ClaudeModelMapping,
} from "../shared/contracts";
import type {
  ApiKeyPage,
  ApiKeyQuery,
  ApiKeyView,
  ApiKeyChanges,
  KeyAction,
  KeyReference,
} from "../shared/api-keys";
import { useOrbitStore } from "./orbit";

export const useApiKeysStore = defineStore("api-keys", () => {
  const orbit = useOrbitStore();
  const page = ref<ApiKeyPage | null>(null);
  const loading = ref(false);
  const busy = ref(false);
  const error = ref<PublicError | null>(null);
  const search = ref("");
  const status = ref<ApiKeyQuery["status"]>(null);
  const number = ref(1);
  const updateMapping = ref<{
    client: ClientKind;
    mapping: ClaudeModelMapping | null;
  } | null>(null);
  let generation = 0;
  let requested = false;
  let listScope = "";
  let listBindings = "";
  const bindingScope = computed(() =>
    JSON.stringify(
      orbit.state.clients.map((client) => [
        client.client,
        client.configuration_state,
        client.codex_route_revision,
        client.claude_route_revision,
      ]),
    ),
  );
  const identity = computed(() => {
    const connection = orbit.activeConnection;
    return connection
      ? [connection.panel_origin, connection.account_id, connection.id].join(
          "/",
        )
      : "";
  });
  function scope() {
    const connection = orbit.activeConnection;
    if (!connection || orbit.state.session.status !== "authenticated")
      return null;
    return {
      connection_id: connection.id,
      expected_revision: connection.revision,
    };
  }
  async function load() {
    requested = true;
    const queryScope = scope();
    const captured = orbit.scope;
    const capturedBindings = bindingScope.value;
    const request = ++generation;
    error.value = null;
    if (!queryScope || !orbit.native) {
      listScope = "";
      listBindings = "";
      // Token rotation keeps the same actor. Retain its metadata while reads
      // pause, but never preserve an expired or logged-out account's page.
      if (
        !orbit.native ||
        !identity.value ||
        orbit.state.session.status !== "refreshing"
      )
        page.value = null;
      loading.value = false;
      return;
    }
    loading.value = true;
    listScope = captured;
    listBindings = capturedBindings;
    try {
      const result = await call("list_api_keys", {
        ...queryScope,
        search: search.value.trim(),
        status: status.value,
        page: number.value,
      });
      if (
        request === generation &&
        captured === orbit.scope &&
        capturedBindings === bindingScope.value
      ) {
        page.value = result;
        if (result.page > result.last_page && result.last_page > 0) {
          number.value = result.last_page;
          await load();
        }
      }
    } catch (reason) {
      if (
        request === generation &&
        captured === orbit.scope &&
        capturedBindings === bindingScope.value
      )
        error.value = publicFailure(reason);
    } finally {
      if (request === generation) loading.value = false;
    }
  }
  function reference(key: ApiKeyView): KeyReference | null {
    const current = scope();
    return current
      ? { ...current, api_key_id: key.id, key_revision: key.key_revision }
      : null;
  }
  async function choose(key: ApiKeyView) {
    const request = reference(key);
    if (!request || busy.value) return false;
    busy.value = true;
    const actor = identity.value;
    try {
      const result = await call("select_api_key", request);
      if (actor !== identity.value) return false;
      orbit.acceptState(result);
      if (
        actor !== identity.value ||
        orbit.activeConnection?.credential_revision !== key.key_revision
      )
        return false;
      ++generation;
      if (page.value) {
        page.value = {
          ...page.value,
          selected: { ...key },
          selected_ready:
            orbit.state.session.inference_credential_status === "ready",
          bindings: page.value.bindings.map((binding) => ({
            ...binding,
            current:
              binding.api_key_id === key.id &&
              binding.key_revision === key.key_revision,
          })),
        };
      }
      // State has committed. Refresh metadata without holding the picker open.
      void load();
      return true;
    } catch (reason) {
      if (actor === identity.value) orbit.report(reason);
      return false;
    } finally {
      busy.value = false;
    }
  }
  async function mutate(
    action: KeyAction,
    key: ApiKeyView | null,
    changes: ApiKeyChanges | null = null,
  ) {
    const current = scope();
    if (!current || busy.value) return;
    const actor = identity.value;
    busy.value = true;
    try {
      const result = await orbit.callWithAccountFreshness("mutate_api_key", {
        ...current,
        action,
        api_key_id: key?.id ?? null,
        management_revision: key?.management_revision ?? null,
        changes,
      });
      if (actor !== identity.value) return;
      await orbit.refresh();
      await load();
      return result;
    } catch (reason) {
      if (actor === identity.value) {
        orbit.report(reason);
        await orbit.refresh();
        await load();
      }
      return;
    } finally {
      busy.value = false;
    }
  }
  async function recover() {
    const current = scope();
    if (!current || busy.value) return;
    const actor = identity.value;
    busy.value = true;
    try {
      const result = await orbit.callWithAccountFreshness(
        "recover_api_key_operation",
        current,
      );
      if (actor !== identity.value) return;
      await orbit.refresh();
      await load();
      return result;
    } catch (reason) {
      if (actor === identity.value) {
        orbit.report(reason);
        await load();
      }
    } finally {
      busy.value = false;
    }
  }
  async function details(key: ApiKeyView) {
    const request = reference(key);
    const captured = orbit.scope;
    if (!request) return;
    try {
      const result = await call("get_api_key", request);
      if (captured === orbit.scope) return result;
    } catch (reason) {
      if (captured === orbit.scope) throw publicFailure(reason);
    }
    return;
  }
  async function copy(key: ApiKeyView) {
    const request = reference(key);
    const actor = identity.value;
    if (!request) return false;
    try {
      await call("copy_api_key", request);
      return actor === identity.value;
    } catch (reason) {
      if (actor === identity.value) orbit.report(reason);
      return false;
    }
  }
  watch(
    identity,
    () => {
      ++generation;
      listScope = "";
      listBindings = "";
      page.value = null;
      error.value = null;
      search.value = "";
      status.value = null;
      number.value = 1;
      updateMapping.value = null;
      loading.value = false;
    },
    { flush: "sync" },
  );
  watch([() => orbit.scope, bindingScope, busy], () => {
    if (
      requested &&
      !busy.value &&
      (listScope !== orbit.scope || listBindings !== bindingScope.value)
    )
      void load();
  });
  watch(
    () => orbit.state.session.status,
    (session) => {
      if (requested && (session !== "authenticated" || !busy.value))
        void load();
    },
    { flush: "sync" },
  );
  return {
    page,
    loading,
    busy,
    error,
    search,
    status,
    number,
    identity,
    updateMapping,
    load,
    choose,
    mutate,
    recover,
    details,
    copy,
  };
});
