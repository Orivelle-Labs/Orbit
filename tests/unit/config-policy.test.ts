import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { nextTick, watch } from "vue";

const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));

import ConfigReviewDialog from "../../src/components/ConfigReviewDialog.vue";
import ClientRow from "../../src/components/ClientRow.vue";
import AccessPage from "../../src/pages/AccessPage.vue";
import { OrbitError } from "../../src/shared/bridge";
import type { ClientView, ConfigPreview } from "../../src/shared/contracts";
import { useOrbitStore } from "../../src/stores/orbit";
import {
  bootstrap,
  orbitSelectStub,
  syntheticClaudeConfigurationTarget,
  syntheticCodexCatalog,
  syntheticCodexConfigurationTarget,
  syntheticCodexModel,
  syntheticCodexRuntime,
} from "../fixtures";

let wrapper: VueWrapper | undefined;
const model = syntheticCodexModel();
beforeEach(async () => {
  setActivePinia(createPinia());
  bridge.call.mockReset().mockResolvedValue([model]);
  useOrbitStore().acceptState(bootstrap());
  await flushPromises();
  bridge.call.mockClear();
});
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
});
function preview(client: "codex" | "claude" = "codex"): ConfigPreview {
  const connection = useOrbitStore().activeConnection!;
  return {
    id: "11111111-1111-4111-8111-111111111111",
    operation: "apply",
    client,
    target_version: "synthetic-version",
    paths:
      client === "codex"
        ? ["/fixture/config", "/fixture/codex-model-catalog.json"]
        : [
            "/fixture/synthetic-claude-profile.json",
            "/fixture/synthetic-claude-metadata.json",
            "/fixture/synthetic-claude-desktop.json",
          ],
    claude_configuration_target:
      client === "claude" ? syntheticClaudeConfigurationTarget() : null,
    codex_catalog: client === "codex" ? syntheticCodexCatalog() : null,
    codex_configuration_target:
      client === "codex" ? syntheticCodexConfigurationTarget() : null,
    codex_runtime:
      client === "codex"
        ? { state: "unverified", cli_version: null, revision: null }
        : null,
    model_id: model.id,
    context: {
      account_id: connection.account_id,
      account_label: "Synthetic account",
      connection_id: connection.id,
      connection_revision: connection.revision,
      credential_revision: connection.credential_revision!,
      node_id: connection.node_id!,
      node_label: "Synthetic node",
      model_revision: model.revision,
    },
    restore_owner: null,
    restore_source: null,
    impact: [],
    redacted_diff: "synthetic config",
    expires_at: new Date(Date.now() + 60_000).toISOString(),
    can_apply: true,
    can_export_import: false,
    blocking_reason: null,
  };
}
function show(value: ConfigPreview) {
  wrapper = mount(ConfigReviewDialog, {
    props: { preview: value },
    global: { stubs: { OrbitDialog: { template: "<div><slot /></div>" } } },
  });
  return wrapper;
}

function codexRestorePreview(): ConfigPreview {
  const value = preview("codex");
  const owner = {
    account_id: "synthetic-account-a",
    account_label: "Synthetic account",
    panel_origin: "https://panel.invalid",
    installation_id: "synthetic-installation",
  };
  const source = {
    ...owner,
    id: "selected-codex-snapshot",
    client: "codex" as const,
    created_at: "2026-10-22T00:00:00Z",
    expires_at: "2099-01-01T00:00:00Z",
    file_count: 2,
    state: "available" as const,
  };
  useOrbitStore().state.switch_snapshots = [source];
  return {
    ...value,
    operation: "restore",
    context: null,
    model_id: null,
    codex_catalog: null,
    restore_owner: owner,
    restore_source: {
      snapshot_id: source.id,
      expires_at: source.expires_at,
    },
  };
}

describe("Codex disconnect completion", () => {
  const result = {
    client: "codex",
    state: "restored",
    loaded_state: "restart_required",
    snapshot_id: "completed-codex-restore",
  };

  it("shows a pending original-configuration check immediately and does not request another preview", async () => {
    const value = codexRestorePreview();
    let finish!: (value: ConfigPreview) => void;
    bridge.call.mockImplementation(async (command) => {
      if (command === "preview_restore")
        return new Promise((resolve) => {
          finish = resolve;
        });
      return [];
    });
    wrapper = mount(AccessPage, {
      global: {
        stubs: {
          OrbitSelect: orbitSelectStub,
          ClientRow: true,
          ConfigReviewDialog: true,
          OrbitDialog: true,
        },
      },
    });
    const button = wrapper.get<HTMLButtonElement>(
      "#client-codex .access-client-action",
    );
    await button.trigger("click");
    await flushPromises();
    expect(button.text()).toBe("正在核对原配置…");
    expect(button.attributes("aria-busy")).toBe("true");
    expect(button.element.disabled).toBe(true);
    await button.trigger("click");
    expect(
      bridge.call.mock.calls.filter(
        ([command]) => command === "preview_restore",
      ),
    ).toHaveLength(1);
    finish(value);
    await flushPromises();
    expect(button.text()).toBe("取消接入");
    expect(wrapper.findComponent(ConfigReviewDialog).props("preview")).toEqual(
      value,
    );
  });

  it("refreshes recovery state after a real Codex conflict without replaying the restore", async () => {
    const store = useOrbitStore();
    const value = codexRestorePreview();
    const refreshed = bootstrap("synthetic-account-a", 2);
    refreshed.switch_snapshots = store.state.switch_snapshots.map((source) => ({
      ...source,
      state: "conflict",
    }));
    refreshed.clients.find(
      (client) => client.client === "codex",
    )!.configuration_state = "conflict";
    bridge.call.mockImplementation(async (command) => {
      if (command === "restore_client_config")
        throw new OrbitError("configuration_conflict", "PRIVATE_NATIVE_DETAIL");
      if (command === "bootstrap") return refreshed;
      return [];
    });
    const view = show(value);
    const button = view.get<HTMLButtonElement>(".button.primary");
    await button.trigger("click");
    await flushPromises();
    expect(bridge.call.mock.calls.map(([command]) => command)).toEqual([
      "restore_client_config",
      "bootstrap",
    ]);
    expect(store.state.switch_snapshots[0]!.state).toBe("conflict");
    expect(store.notice?.tone).toBe("error");
    expect(button.element.disabled).toBe(true);
    await button.trigger("click");
    expect(bridge.call).toHaveBeenCalledTimes(2);
    expect(view.emitted("applied")).toBeUndefined();
  });

  it("does not call a consumed restore preview expired while its confirmation is still running", async () => {
    const store = useOrbitStore();
    const value = codexRestorePreview();
    let finish!: (value: typeof result) => void;
    const refreshed = bootstrap("synthetic-account-a", 2);
    refreshed.switch_snapshots = [];
    bridge.call.mockImplementation(async (command) => {
      if (command === "restore_client_config")
        return new Promise((resolve) => {
          finish = resolve;
        });
      if (command === "bootstrap") return refreshed;
      return [];
    });
    const view = show(value);
    const button = view.get<HTMLButtonElement>(".button.primary");
    await button.trigger("click");
    await flushPromises();
    // The native state event can precede the command acknowledgement.
    store.acceptState(refreshed);
    await nextTick();
    expect(view.find('[role="alert"]').exists()).toBe(false);
    expect(button.element.disabled).toBe(true);
    finish(result);
    await flushPromises();
    expect(store.notice?.tone).toBe("success");
  });

  it("keeps confirmation disabled until the successful restore finishes its state refresh", async () => {
    const value = codexRestorePreview();
    let finish!: (value: ReturnType<typeof bootstrap>) => void;
    bridge.call.mockImplementation(async (command) => {
      if (command === "restore_client_config") return result;
      if (command === "bootstrap")
        return new Promise((resolve) => {
          finish = resolve;
        });
      return [];
    });
    const view = show(value);
    const button = view.get<HTMLButtonElement>(".button.primary");
    await button.trigger("click");
    await flushPromises();
    expect(button.element.disabled).toBe(true);
    await button.trigger("click");
    expect(
      bridge.call.mock.calls.filter(
        ([command]) => command === "restore_client_config",
      ),
    ).toHaveLength(1);
    finish(bootstrap("synthetic-account-a", 2));
    await flushPromises();
    expect(view.emitted("applied")).toHaveLength(1);
  });

  it("does not flash a failure when only the refresh after a committed restore fails", async () => {
    const store = useOrbitStore();
    const value = codexRestorePreview();
    const tones: string[] = [];
    const stop = watch(
      () => store.notice,
      (notice) => {
        if (notice) tones.push(notice.tone);
      },
      { flush: "sync" },
    );
    bridge.call.mockImplementation(async (command) => {
      if (command === "restore_client_config") return result;
      if (command === "bootstrap")
        throw new OrbitError("state_unavailable", "Synthetic refresh error");
      return [];
    });
    const view = show(value);
    await view.get(".button.primary").trigger("click");
    await flushPromises();
    stop();
    expect(tones).not.toContain("error");
    expect(store.notice?.text).toBe("已取消接入，请重启应用。");
    expect(view.emitted("applied")).toHaveLength(1);
  });
});

describe("configuration confirmation follows current policy", () => {
  it.each(["codex", "claude"] as const)(
    "keeps a %s switch open past five minutes, accepts a recovered probe, and blocks a changed target",
    async (kind) => {
      vi.useFakeTimers();
      try {
        const value = preview(kind);
        value.expires_at = null;
        const view = show(value);
        const button = view.get<HTMLButtonElement>(".button.primary");
        vi.advanceTimersByTime(45 * 60_000);
        await nextTick();
        expect(button.element.disabled).toBe(false);
        useOrbitStore().state.session.status = "refreshing";
        await nextTick();
        expect(button.element.disabled).toBe(true);
        useOrbitStore().state.session.status = "authenticated";
        await nextTick();
        expect(button.element.disabled).toBe(false);
        const client = useOrbitStore().state.clients.find(
          (item) => item.client === kind,
        )!;
        client.configuration_access = "unverified";
        await nextTick();
        expect(button.element.disabled).toBe(true);
        client.configuration_access = "allowed";
        await nextTick();
        expect(button.element.disabled).toBe(false);
        client.version = "different version";
        await nextTick();
        expect(button.element.disabled).toBe(true);
        expect(view.get("[role=alert]").text()).toContain(
          kind === "codex" ? "Codex" : "Claude",
        );
        client.version = value.target_version;
        await nextTick();
        expect(button.element.disabled).toBe(true);
        expect(bridge.call).not.toHaveBeenCalled();
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it("opens the confirmation before native checks, discards a canceled result and shows the specific save error", async () => {
    const value = preview();
    value.expires_at = null;
    let finish!: (value: ConfigPreview) => void;
    bridge.call.mockImplementation(async (command) => {
      if (command === "preview_client_config")
        return new Promise<ConfigPreview>((resolve) => {
          finish = resolve;
        });
      if (command === "apply_client_config")
        throw new OrbitError("configuration_conflict", "private native detail");
      if (command === "list_models") return [model];
    });
    wrapper = mount(AccessPage, {
      global: {
        stubs: {
          ClientRow: true,
          OrbitSelect: orbitSelectStub,
          OrbitDialog: {
            props: ["open"],
            template: '<section v-if="open" role="dialog"><slot /></section>',
          },
        },
      },
    });
    await flushPromises();
    const connect = wrapper
      .findAll(".access-client")[0]!
      .get<HTMLButtonElement>(".button.primary");
    await connect.trigger("click");
    const pending = wrapper.get('[role="dialog"]');
    expect(pending.get('[role="status"]').text()).toContain("正在核对 Codex");
    expect(pending.get<HTMLButtonElement>(".primary").element.disabled).toBe(
      true,
    );
    await pending.get(".secondary").trigger("click");
    finish(value);
    await flushPromises();
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false);
    expect(bridge.call).toHaveBeenCalledWith("discard_config_preview", {
      preview_id: value.id,
    });
    await connect.trigger("click");
    finish({ ...value, id: "22222222-2222-4222-8222-222222222222" });
    await flushPromises();
    const dialog = wrapper.get('[role="dialog"]');
    await dialog.get(".primary").trigger("click");
    await flushPromises();
    expect(dialog.get('[role="alert"]').text()).toContain("已停止覆盖");
    expect(dialog.text()).not.toContain("预览已失效");
    expect(dialog.text()).not.toContain("private native detail");
    expect(dialog.text()).toContain("重新检查");
  });
  it.each([
    { kind: "codex", qualification: "managed" },
    { kind: "claude", qualification: "blocked" },
    { kind: "codex", qualification: "unverified" },
    { kind: "codex", qualification: "changed target" },
    { kind: "claude", qualification: "changed target" },
  ] as const)(
    "retires a $kind confirmation after local qualification becomes $qualification, including after it clears again",
    async ({ kind, qualification }) => {
      useOrbitStore().state.clients.find(
        (client) => client.client === kind,
      )!.managed = "unknown";
      const view = show(preview(kind));
      const apply = view.get<HTMLButtonElement>(".button.primary");
      expect(apply.element.disabled).toBe(false);
      if (kind === "claude") {
        expect(view.findAll(".path-list li")).toHaveLength(0);
        expect(view.text()).not.toContain("Chat、Code 与 Cowork");
        expect(view.text()).not.toContain("远端组织策略尚未确认");
        expect(view.text()).not.toContain("客户端载入已确认");
      }
      const changed = bootstrap("synthetic-account-a", 2);
      const client = changed.clients.find((item) => item.client === kind)!;
      if (qualification === "managed") client.managed = "yes";
      else if (qualification === "changed target")
        client.configuration_access_revision = "synthetic-new-qualification";
      else client.configuration_access = qualification;
      useOrbitStore().acceptState(changed);
      await nextTick();
      expect(apply.element.disabled).toBe(true);
      await apply.trigger("click");
      expect(bridge.call).not.toHaveBeenCalled();
      useOrbitStore().acceptState(bootstrap("synthetic-account-a", 3));
      await nextTick();
      expect(apply.element.disabled).toBe(true);
      await apply.trigger("click");
      expect(bridge.call).not.toHaveBeenCalled();

      const fresh = {
        ...preview(kind),
        id: "22222222-2222-4222-8222-222222222222",
      };
      await view.setProps({ preview: fresh });
      expect(apply.element.disabled).toBe(false);
      bridge.call.mockImplementation(async (command) =>
        command === "bootstrap"
          ? bootstrap("synthetic-account-a", 4)
          : {
              client: kind,
              state: "saved",
              loaded_state: "restart_required",
              snapshot_id: "synthetic-backup",
            },
      );
      await apply.trigger("click");
      await flushPromises();
      expect(bridge.call).toHaveBeenCalledWith("apply_client_config", {
        preview_id: fresh.id,
        confirmed: true,
      });
      expect(
        bridge.call.mock.calls.filter(
          ([command]) => command === "apply_client_config",
        ),
      ).toHaveLength(1);

      await view.setProps({ preview: preview(kind) });
      expect(apply.element.disabled).toBe(true);
      await apply.trigger("click");
      expect(
        bridge.call.mock.calls.filter(
          ([command]) => command === "apply_client_config",
        ),
      ).toHaveLength(1);
    },
  );

  it("also blocks the existing Claude diagnostic export when policy is unconfirmed", async () => {
    const value = preview("claude");
    value.claude_configuration_target = null;
    value.can_apply = false;
    value.can_export_import = true;
    value.blocking_reason = "schema_unverified";
    const client = useOrbitStore().state.clients[1]!;
    client.configuration_access = "unverified";
    client.configuration_access_revision = null;
    const view = show(value);
    const exportButton = view
      .findAll<HTMLButtonElement>("button")
      .find((button) => button.text().includes("导出 Claude"))!;
    expect(exportButton.element.disabled).toBe(false);
    expect(
      view.get<HTMLButtonElement>(".button.primary").element.disabled,
    ).toBe(true);
    expect(view.text()).not.toContain("官方导入文件");
    const changed = bootstrap("synthetic-account-a", 2);
    changed.clients[1]!.managed = "unknown";
    useOrbitStore().acceptState(changed);
    await nextTick();
    expect(exportButton.element.disabled).toBe(true);
    await exportButton.trigger("click");
    expect(bridge.call).not.toHaveBeenCalled();
  });

  it("retires a rejected confirmation without retrying or exposing the native policy message", async () => {
    const view = show(preview());
    bridge.call.mockRejectedValueOnce(
      new OrbitError(
        "managed_policy_changed",
        "synthetic-private-policy-value",
      ),
    );
    const apply = view.get<HTMLButtonElement>(".button.primary");
    await apply.trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledTimes(1);
    expect(apply.element.disabled).toBe(true);
    expect(useOrbitStore().notice?.text).toContain("组织管理策略已变化");
    expect(useOrbitStore().notice?.text).not.toContain(
      "synthetic-private-policy-value",
    );
    await apply.trigger("click");
    expect(bridge.call).toHaveBeenCalledTimes(1);
  });
});

describe("Claude configuration target confirmation", () => {
  it.each([
    "missing access",
    "missing access revision",
    "missing target",
    "empty target revision",
    "different target revision",
    "different target app",
  ] as const)(
    "rejects %s without accepting old payloads as a write qualification",
    async (missing) => {
      const value = preview("claude");
      const client = useOrbitStore().state.clients[1]!;
      client.managed = "unknown";
      if (missing === "missing access")
        delete (client as Partial<ClientView>).configuration_access;
      else if (missing === "missing access revision")
        delete (client as Partial<ClientView>).configuration_access_revision;
      else if (missing === "missing target")
        delete (value as Partial<ConfigPreview>).claude_configuration_target;
      else if (missing === "empty target revision")
        value.claude_configuration_target!.revision = "";
      else if (missing === "different target revision")
        value.claude_configuration_target!.revision = "synthetic-other-target";
      else
        value.claude_configuration_target!.app_version =
          "synthetic-other-version";
      const view = show(value);
      const button = view.get<HTMLButtonElement>(".button.primary");
      expect(button.element.disabled).toBe(true);
      await button.trigger("click");
      expect(bridge.call).not.toHaveBeenCalled();
      await view.setProps({
        preview: {
          ...value,
          claude_configuration_target: syntheticClaudeConfigurationTarget(),
        },
      });
      expect(button.element.disabled).toBe(true);
    },
  );

  it("permanently retires a confirmation when the installed Claude version changes, even if it returns", async () => {
    const view = show(preview("claude"));
    const button = view.get<HTMLButtonElement>(".button.primary");
    expect(button.element.disabled).toBe(false);
    const client = useOrbitStore().state.clients[1]!;
    client.version = "synthetic-other-version";
    await nextTick();
    expect(button.element.disabled).toBe(true);
    client.version = "synthetic-version";
    await nextTick();
    expect(button.element.disabled).toBe(true);
    await button.trigger("click");
    expect(bridge.call).not.toHaveBeenCalled();
  });
});

describe("Codex catalog confirmation", () => {
  it("accepts a compatible installed CLI from a different release than the catalog template", () => {
    const value = preview();
    value.codex_configuration_target!.cli_version = "999.1.0";
    const view = show(value);
    expect(
      view.get<HTMLButtonElement>(".button.primary").element.disabled,
    ).toBe(false);
  });
  it.each([
    "missing access",
    "missing access revision",
    "missing preview target",
    "empty target revision",
  ] as const)(
    "rejects %s even when old or synthetic runtime metadata says verified",
    async (missing) => {
      const value = preview();
      value.codex_runtime = syntheticCodexRuntime();
      const client = useOrbitStore().state.clients[0]!;
      if (missing === "missing access")
        delete (client as Partial<ClientView>).configuration_access;
      else if (missing === "missing access revision")
        delete (client as Partial<ClientView>).configuration_access_revision;
      else if (missing === "missing preview target")
        delete (value as Partial<ConfigPreview>).codex_configuration_target;
      else if (missing === "empty target revision")
        value.codex_configuration_target!.revision = "";
      const view = show(value);
      const apply = view.get<HTMLButtonElement>(".button.primary");
      expect(apply.element.disabled).toBe(true);
      await apply.trigger("click");
      expect(bridge.call).not.toHaveBeenCalled();
    },
  );

  it("shows saved, restart and connection states without treating local qualification as loaded evidence", () => {
    const store = useOrbitStore();
    store.state.clients[0]!.managed = "unknown";
    wrapper = mount(ClientRow, {
      props: {
        client: store.state.clients[0]!,
        connection: store.activeConnection,
        detected: true,
      },
      global: { stubs: { RouterLink: { template: "<a><slot /></a>" } } },
    });
    expect(wrapper.text()).not.toContain("可预览本地用户配置");
    expect(wrapper.text()).toContain("如使用组织管理的账户");
    expect(wrapper.text()).toContain("配置已保存");
    expect(wrapper.text()).toContain("待重启");
    expect(wrapper.text()).not.toContain("连接未验证");
    expect(wrapper.text()).not.toContain("客户端载入已确认");
    expect(wrapper.text()).not.toContain("连接验证通过");
    expect(bridge.call).not.toHaveBeenCalled();
  });

  it.each(["codex", "claude"] as const)(
    "enables the %s preview entry for current local write eligibility with unknown remote policy",
    async (kind) => {
      const store = useOrbitStore();
      const client = store.state.clients.find((item) => item.client === kind)!;
      client.managed = "unknown";
      wrapper = mount(AccessPage, {
        global: {
          stubs: {
            OrbitSelect: orbitSelectStub,
            ConfigReviewDialog: true,
            OrbitDialog: true,
            ClientRow: true,
          },
        },
      });
      if (kind === "claude") {
        for (const role of ["sonnet", "opus", "haiku"]) {
          await wrapper.get(`#claude-${role}`).setValue(model.id);
        }
      }
      const button = wrapper
        .findAll(".access-client")
        [kind === "codex" ? 0 : 1]!.get<HTMLButtonElement>(".button.primary");
      expect(button.element.disabled).toBe(false);
      for (const access of ["blocked", "unverified"] as const) {
        client.configuration_access = access;
        await nextTick();
        const canRequestNativeCheck = access === "unverified";
        expect(button.element.disabled).toBe(!canRequestNativeCheck);
        if (!canRequestNativeCheck) await button.trigger("click");
      }
      client.configuration_access = "allowed";
      client.managed = "yes";
      await nextTick();
      expect(button.element.disabled).toBe(true);
      await button.trigger("click");
      client.managed = "unknown";
      delete (client as Partial<ClientView>).configuration_access;
      await nextTick();
      expect(button.element.disabled).toBe(true);
      await button.trigger("click");
      expect(
        bridge.call.mock.calls.filter(
          ([command]) =>
            !["probe_nodes", "cancel_node_probes", "list_api_keys"].includes(
              command,
            ),
        ),
      ).toEqual([]);
      client.configuration_access = "allowed";
      await nextTick();
      expect(button.element.disabled).toBe(false);
      bridge.call.mockResolvedValueOnce(preview(kind));
      await button.trigger("click");
      await flushPromises();
      expect(bridge.call).toHaveBeenCalledWith("preview_client_config", {
        connection_id: store.activeConnection!.id,
        expected_revision: store.activeConnection!.revision,
        client: kind,
        ...(kind === "claude"
          ? {
              claude_mapping: {
                sonnet: model.id,
                opus: model.id,
                haiku: model.id,
              },
            }
          : {}),
      });
    },
  );

  it.each(
    (["codex", "claude"] as const).flatMap((kind) =>
      (["restored", "conflict"] as const).map((state) => ({ kind, state })),
    ),
  )(
    "confirms an eligible $kind restore while logged out and reports $state using its original backup owner",
    async ({ kind, state }) => {
      const store = useOrbitStore();
      const original = preview(kind);
      const owner = {
        account_id: "synthetic-account-a",
        account_label: "Synthetic original account",
        panel_origin: "https://panel.invalid",
        installation_id: "synthetic-installation",
      };
      store.state.clients.find((item) => item.client === kind)!.managed =
        "unknown";
      store.state.session.status = "logged_out";
      store.state.session.account = null;
      store.state.session.inference_credential_status = "unavailable";
      store.state.switch_snapshots.push({
        ...owner,
        id: "synthetic-backup",
        client: kind,
        created_at: "2026-10-22T00:00:00Z",
        expires_at: "2099-01-01T00:00:00Z",
        file_count: kind === "claude" ? 3 : 2,
        state: "available",
      });
      const value: ConfigPreview = {
        ...original,
        operation: "restore",
        model_id: null,
        context: null,
        restore_owner: owner,
        restore_source: {
          snapshot_id: "synthetic-backup",
          expires_at: "2099-01-01T00:00:00Z",
        },
        codex_catalog: null,
        codex_runtime: null,
      };
      const view = show(value);
      const button = view.get<HTMLButtonElement>(".button.primary");
      expect(store.ready).toBe(false);
      expect(button.element.disabled).toBe(false);
      expect(button.text()).toBe("确认取消接入");
      expect(view.text()).not.toContain("远端组织策略尚未确认");
      expect(view.text()).not.toContain("本次预览的执行来源已核验");
      bridge.call.mockImplementation(async (command) =>
        command === "bootstrap"
          ? bootstrap("synthetic-account-a", 2)
          : {
              client: kind,
              state,
              loaded_state: "unconfirmed",
              snapshot_id: null,
            },
      );
      await button.trigger("click");
      await flushPromises();
      expect(bridge.call).toHaveBeenCalledWith("restore_client_config", {
        preview_id: value.id,
        confirmed: true,
      });
      expect(store.notice).toEqual({
        text: state === "conflict" ? "配置冲突" : "已取消接入，请重启应用。",
        tone: state === "conflict" ? "error" : "success",
      });
    },
  );

  it("shows only basic connection information while retaining catalog validation", () => {
    const value = preview();
    value.context!.api_key = {
      id: "A".repeat(26),
      name: "Chosen key",
      prefix: "orv_sk_public",
    };
    value.codex_runtime = syntheticCodexRuntime();
    const view = show(value);
    expect(view.text()).not.toContain("应用");
    expect(view.text()).not.toContain("账户");
    expect(view.text()).not.toContain("Synthetic account");
    expect(view.text()).toContain("Chosen key");
    expect(view.findAll("dl")).toHaveLength(1);
    expect(view.findAll("dt").map((item) => item.text())).toEqual([
      "节点",
      "API Key",
    ]);
    expect(view.findAll("h3, pre, .path-list, .impact-list")).toHaveLength(0);
    expect(view.text()).not.toContain("/fixture/config");
    expect(view.text()).not.toContain(value.codex_catalog!.sha256);
    expect(
      view.get<HTMLButtonElement>(".button.primary").element.disabled,
    ).toBe(false);
    expect(bridge.call).not.toHaveBeenCalled();
  });

  it("allows a qualified target without runtime metadata and retires it on native rejection", async () => {
    const value = preview();
    value.codex_runtime = null;
    useOrbitStore().state.clients[0]!.managed = "unknown";
    const view = show(value);
    const apply = view.get<HTMLButtonElement>(".button.primary");
    expect(apply.element.disabled).toBe(false);
    expect(view.text()).not.toContain("本次预览的执行来源已核验");
    bridge.call.mockRejectedValueOnce(
      new OrbitError(
        "codex_configuration_target_changed",
        "synthetic-private-target",
      ),
    );
    await apply.trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledWith("apply_client_config", {
      preview_id: value.id,
      confirmed: true,
    });
    expect(apply.element.disabled).toBe(true);
    expect(useOrbitStore().notice?.text).toContain(
      "配置目标或本地写入资格已变化",
    );
    expect(useOrbitStore().notice?.text).not.toContain(
      "synthetic-private-target",
    );
  });

  it("requires a generated catalog even with synthetic verified runtime metadata", async () => {
    const value = preview();
    value.codex_catalog = null;
    value.codex_runtime = syntheticCodexRuntime();
    const view = show(value);
    const apply = view.get<HTMLButtonElement>(".button.primary");
    expect(apply.element.disabled).toBe(true);
    expect(view.text()).not.toContain("本次预览的执行来源已核验");
    expect(view.text()).not.toContain("0.163.0-alpha.10.2");
    await apply.trigger("click");
    expect(bridge.call).not.toHaveBeenCalled();
  });

  it("retires the preview when native rejects a late change to another catalog model", async () => {
    const store = useOrbitStore();
    store.models.push(syntheticCodexModel("synthetic-second"));
    const value = preview();
    value.codex_catalog!.aliases.push("synthetic-second");
    const view = show(value);
    store.models[1]!.revision = "synthetic-later-revision";
    store.models[1]!.codex_catalog_binding = {
      state: "unavailable",
      verified: false,
    };
    await nextTick();
    const apply = view.get<HTMLButtonElement>(".button.primary");
    // Native owns validation of the full catalog scope, beyond this dialog's primary model.
    expect(apply.element.disabled).toBe(false);
    bridge.call.mockRejectedValueOnce(
      new OrbitError("codex_catalog_scope_invalid", "synthetic-private-scope"),
    );
    await apply.trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledWith("apply_client_config", {
      preview_id: value.id,
      confirmed: true,
    });
    expect(apply.element.disabled).toBe(true);
    expect(store.notice?.text).toContain("模型目录、权限或连接状态已变化");
    expect(store.notice?.text).not.toContain("synthetic-private-scope");
    await apply.trigger("click");
    expect(bridge.call).toHaveBeenCalledTimes(1);
  });

  it.each([
    [
      "claude",
      "claude_configuration_context_changed",
      "Claude 配置的账户、节点、授权或文件状态已变化",
    ],
    ["codex", "codex_configuration_invalid", "请检查 config.toml 的格式"],
    ["codex", "PRIVATE_UNKNOWN_BLOCKING_REASON", "本地用户配置写入受阻"],
  ] as const)(
    "keeps a blocked %s preview disabled for %s",
    async (kind, code, explanation) => {
      const value = preview(kind);
      value.can_apply = false;
      value.blocking_reason = code;
      const view = show(value);
      expect(view.get('[role="alert"]').text()).toContain(explanation);
      expect(view.text()).not.toContain(code);
      const apply = view.get<HTMLButtonElement>(".button.primary");
      expect(apply.element.disabled).toBe(true);
      await apply.trigger("click");
      expect(bridge.call).not.toHaveBeenCalled();
    },
  );

  it("explains a native runtime rejection in English without exposing exception details", async () => {
    const state = bootstrap("synthetic-account-a", 2);
    state.settings.locale = "en";
    const store = useOrbitStore();
    store.acceptState(state);
    const view = show(preview());
    bridge.call.mockRejectedValueOnce(
      new OrbitError(
        "codex_runtime_changed",
        "synthetic-private-runtime-value",
      ),
    );
    const apply = view.get<HTMLButtonElement>(".button.primary");
    await apply.trigger("click");
    await flushPromises();
    expect(store.notice?.text).toContain("execution source changed");
    expect(store.notice?.text).not.toContain("synthetic-private-runtime-value");
    expect(store.notice?.text).not.toContain("codex_runtime_changed");
    expect(apply.element.disabled).toBe(true);
    await apply.trigger("click");
    expect(bridge.call).toHaveBeenCalledTimes(1);
  });
});
