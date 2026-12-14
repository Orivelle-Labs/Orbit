import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import type { Component } from "vue";
import { createMemoryHistory, createRouter } from "vue-router";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import ApiKeysPage from "../../src/pages/ApiKeysPage.vue";
import { useApiKeysStore } from "../../src/stores/api-keys";
import { useOrbitStore } from "../../src/stores/orbit";
import { bootstrap, orbitSelectStub } from "../fixtures";
import { apiKey, apiKeyPage } from "../api-key-fixtures";
import { locale } from "../../src/shared/i18n";
import { localDate } from "../../src/shared/usage";
let wrapper: VueWrapper | undefined;
beforeEach(() => {
  locale.value = "zh-CN";
  setActivePinia(createPinia());
  const state = bootstrap();
  bridge.call.mockReset().mockImplementation((command) => {
    if (command === "bootstrap") return state;
    if (command === "list_api_keys") return apiKeyPage();
    if (command === "get_api_key") return apiKeyPage().items[0];
    if (command === "reveal_api_key")
      return {
        api_key_id: "A".repeat(26),
        plain_text_token: "orv_sk_UNIT_TEST_SECRET",
      };
    if (command === "copy_api_key") return undefined;
    return [];
  });
  useOrbitStore().acceptState(state);
});
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
  vi.useRealTimers();
});
async function show(stubs: Record<string, Component | boolean> = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: "/:pathMatch(.*)*", component: { template: "<div />" } }],
  });
  await router.push("/api-keys");
  wrapper = mount(ApiKeysPage, {
    global: {
      plugins: [router],
      stubs: {
        ...stubs,
        OrbitSelect: orbitSelectStub,
        OrbitDialog: {
          props: ["open", "title"],
          template:
            '<section v-if="open" role="dialog"><h2>{{title}}</h2><slot /><button @click="$emit(\'update:open\', false)">关闭</button></section>',
        },
      },
    },
  });
  await flushPromises();
}
function button(label: string) {
  return wrapper!.findAll("button").find((button) => button.text() === label)!;
}
function sessionState(
  status: ReturnType<typeof bootstrap>["session"]["status"],
  revision: number,
) {
  const state = bootstrap("synthetic-account-a", revision);
  state.session.status = status;
  return state;
}
describe("API Key session refresh", () => {
  it("keeps the same account metadata during a temporary refresh and reloads after authentication resumes", async () => {
    const orbit = useOrbitStore();
    const api = useApiKeysStore();
    await api.load();
    const previous = api.page;
    const scope = orbit.scope;
    bridge.call.mockClear();
    orbit.acceptState(sessionState("refreshing", 2));
    await flushPromises();
    await api.load();
    expect(api.page).toEqual(previous);
    expect(orbit.scope).toBe(scope);
    expect(bridge.call).not.toHaveBeenCalledWith(
      "list_api_keys",
      expect.anything(),
    );
    const updated = apiKeyPage({ currency: "EUR" });
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys" ? updated : [],
    );
    orbit.acceptState(sessionState("authenticated", 3));
    await flushPromises();
    expect(api.page?.currency).toBe("EUR");
    expect(orbit.scope).toBe(scope);
    expect(
      bridge.call.mock.calls.filter(([command]) => command === "list_api_keys"),
    ).toHaveLength(1);
  });
  it("loads after entering the page during a temporary session refresh", async () => {
    const orbit = useOrbitStore();
    orbit.acceptState(sessionState("refreshing", 2));
    const api = useApiKeysStore();
    bridge.call.mockClear();
    await api.load();
    expect(api.page).toBeNull();
    expect(bridge.call).not.toHaveBeenCalled();
    orbit.acceptState(sessionState("authenticated", 3));
    await flushPromises();
    expect(api.page?.items).toHaveLength(3);
  });
  it("drops a pending metadata read once the session starts refreshing", async () => {
    const orbit = useOrbitStore();
    const api = useApiKeysStore();
    await api.load();
    let reject!: (reason: unknown) => void;
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys"
        ? new Promise((_resolve, fail) => {
            reject = fail;
          })
        : [],
    );
    const reading = api.load();
    orbit.acceptState(sessionState("refreshing", 2));
    await flushPromises();
    reject({ code: "account_scope_mismatch" });
    await reading;
    expect(api.page?.items).toHaveLength(3);
    expect(api.error).toBeNull();
  });
  it("does not reuse the previous actor's page during another account's refresh", async () => {
    const orbit = useOrbitStore();
    const api = useApiKeysStore();
    await api.load();
    orbit.acceptState(sessionState("refreshing", 2));
    const other = bootstrap("other-actor", 3);
    other.session.status = "refreshing";
    orbit.acceptState(other);
    await flushPromises();
    expect(api.page).toBeNull();
    bridge.call.mockClear();
    orbit.acceptState(bootstrap("other-actor", 4));
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledWith(
      "list_api_keys",
      expect.objectContaining({ connection_id: "connection-other-actor" }),
    );
  });
  it("does not apply a pre-refresh response over metadata from a newer connection revision", async () => {
    const orbit = useOrbitStore();
    const api = useApiKeysStore();
    await api.load();
    const releases: ((value: ReturnType<typeof apiKeyPage>) => void)[] = [];
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys"
        ? new Promise((resolve) => {
            releases.push(resolve);
          })
        : [],
    );
    const first = api.load();
    orbit.acceptState(sessionState("refreshing", 2));
    const authenticated = sessionState("authenticated", 3);
    authenticated.connections[0]!.revision++;
    orbit.acceptState(authenticated);
    await flushPromises();
    expect(releases).toHaveLength(2);
    releases[1]!(apiKeyPage({ currency: "EUR" }));
    await flushPromises();
    releases[0]!(apiKeyPage({ currency: "USD" }));
    await first;
    expect(api.page?.currency).toBe("EUR");
    expect(bridge.call).toHaveBeenCalledWith(
      "list_api_keys",
      expect.objectContaining({ expected_revision: 2 }),
    );
  });
  it.each(["expired", "logged_out"] as const)(
    "clears metadata for %s instead of preserving it as a temporary refresh",
    async (status) => {
      const orbit = useOrbitStore();
      const api = useApiKeysStore();
      await api.load();
      orbit.acceptState(sessionState(status, 2));
      await flushPromises();
      expect(api.page).toBeNull();
      expect(api.error).toBeNull();
    },
  );
  it("disables key actions while the visible details belong to a refreshing session", async () => {
    await show();
    await button("详情").trigger("click");
    await flushPromises();
    useOrbitStore().acceptState(sessionState("refreshing", 2));
    await flushPromises();
    expect(wrapper!.get('[role="dialog"]').text()).toContain("日常开发");
    for (const label of ["创建密钥", "切换密钥", "编辑", "查看与复制"])
      expect(button(label).attributes("disabled")).toBeDefined();
  });
  it("requires a successful detail retry after opening cached details during session refresh", async () => {
    await show();
    const orbit = useOrbitStore();
    bridge.call.mockClear();
    orbit.acceptState(sessionState("refreshing", 2));
    await flushPromises();
    await button("详情").trigger("click");
    await flushPromises();
    const dialog = wrapper!.get('[role="dialog"]');
    expect(dialog.text()).toContain("日常开发");
    expect(bridge.call).not.toHaveBeenCalledWith(
      "get_api_key",
      expect.anything(),
    );
    orbit.acceptState(sessionState("authenticated", 3));
    await flushPromises();
    for (const label of ["编辑", "查看与复制"])
      expect(button(label).attributes("disabled")).toBeDefined();
    expect(dialog.get('[role="alert"]').text()).toContain(
      "详情未能更新，当前显示上次读取的信息。",
    );
    await button("重试").trigger("click");
    await flushPromises();
    expect(dialog.find('[role="alert"]').exists()).toBe(false);
    for (const label of ["编辑", "查看与复制"])
      expect(button(label).attributes("disabled")).toBeUndefined();
    expect(bridge.call).toHaveBeenCalledWith(
      "get_api_key",
      expect.objectContaining({ api_key_id: "A".repeat(26) }),
    );
  });
  it("hides revealed text and blocks reveal or copy until the session is authenticated again", async () => {
    await show();
    await button("详情").trigger("click");
    await flushPromises();
    await button("查看与复制").trigger("click");
    let release!: (value: {
      api_key_id: string;
      plain_text_token: string;
    }) => void;
    bridge.call.mockImplementation((command) =>
      command === "reveal_api_key"
        ? new Promise((resolve) => {
            release = resolve;
          })
        : command === "list_api_keys"
          ? apiKeyPage()
          : [],
    );
    await button("显示密钥").trigger("click");
    const orbit = useOrbitStore();
    orbit.acceptState(sessionState("refreshing", 2));
    release({
      api_key_id: "A".repeat(26),
      plain_text_token: "orv_sk_LATE_REFRESH_SECRET",
    });
    await flushPromises();
    expect(wrapper!.text()).not.toContain("orv_sk_LATE_REFRESH_SECRET");
    for (const label of ["显示密钥", "复制密钥"])
      expect(button(label).attributes("disabled")).toBeDefined();
    bridge.call.mockClear();
    await button("显示密钥").trigger("click");
    await button("复制密钥").trigger("click");
    expect(bridge.call).not.toHaveBeenCalled();
    orbit.acceptState(sessionState("authenticated", 3));
    await flushPromises();
    for (const label of ["显示密钥", "复制密钥"])
      expect(button(label).attributes("disabled")).toBeUndefined();
  });
});
describe("API Key details refresh", () => {
  it("opens the metadata already received before a slow refresh and updates it in place", async () => {
    let release!: (value: ReturnType<typeof apiKey>) => void;
    bridge.call.mockImplementation((command) => {
      if (command === "list_api_keys") return apiKeyPage();
      if (command === "get_api_key")
        return new Promise((resolve) => {
          release = resolve;
        });
      return [];
    });
    await show();
    await button("详情").trigger("click");
    const dialog = wrapper!.get('[role="dialog"]');
    expect(dialog.text()).toContain(apiKeyPage().items[0]!.name);
    expect(dialog.text()).toContain("正在更新密钥详情…");
    expect(button("查看与复制").attributes("disabled")).toBeDefined();
    release(apiKey("A", { name: "已更新名称" }));
    await flushPromises();
    expect(dialog.get("h2").text()).toBe("已更新名称");
    expect(dialog.text()).not.toContain("正在更新密钥详情…");
    expect(button("查看与复制").attributes("disabled")).toBeUndefined();
  });
  it("keeps metadata visible with an inline retry when the refresh fails", async () => {
    bridge.call.mockImplementation((command) => {
      if (command === "list_api_keys") return apiKeyPage();
      if (command === "get_api_key")
        return Promise.reject({ code: "secure_dns_unavailable" });
      return [];
    });
    await show();
    await button("详情").trigger("click");
    await flushPromises();
    const dialog = wrapper!.get('[role="dialog"]');
    expect(dialog.text()).toContain(apiKeyPage().items[0]!.name);
    expect(dialog.get('[role="alert"]').text()).toContain(
      "详情未能更新，当前显示上次读取的信息。",
    );
    expect(dialog.get('[role="alert"]').text()).toContain("安全域名解析失败");
    expect(useOrbitStore().notice).toBeNull();
    expect(button("编辑").attributes("disabled")).toBeDefined();
    bridge.call.mockImplementation((command) =>
      command === "get_api_key" ? apiKey("A", { name: "重试成功" }) : [],
    );
    await button("重试").trigger("click");
    await flushPromises();
    expect(dialog.get("h2").text()).toBe("重试成功");
    expect(dialog.find('[role="alert"]').exists()).toBe(false);
    expect(button("编辑").attributes("disabled")).toBeUndefined();
  });
  it("does not reopen a closed dialog when its refresh completes", async () => {
    let release!: (value: ReturnType<typeof apiKey>) => void;
    bridge.call.mockImplementation((command) => {
      if (command === "list_api_keys") return apiKeyPage();
      if (command === "get_api_key")
        return new Promise((resolve) => {
          release = resolve;
        });
      return [];
    });
    await show();
    await button("详情").trigger("click");
    await button("关闭").trigger("click");
    release(apiKey("A"));
    await flushPromises();
    expect(wrapper!.find('[role="dialog"]').exists()).toBe(false);
  });
  it("ignores a late refresh for a different inspected key", async () => {
    const releases = new Map<
      string,
      (value: ReturnType<typeof apiKey>) => void
    >();
    bridge.call.mockImplementation((command, request) => {
      if (command === "list_api_keys") return apiKeyPage();
      if (command === "get_api_key")
        return new Promise((resolve) => {
          releases.set(request.api_key_id, resolve);
        });
      return [];
    });
    await show();
    const details = wrapper!
      .findAll("button")
      .filter((button) => button.text() === "详情");
    await details[0]!.trigger("click");
    await details[1]!.trigger("click");
    releases.get("B".repeat(26))!(apiKey("B", { name: "第二把密钥" }));
    await flushPromises();
    releases.get("A".repeat(26))!(apiKey("A", { name: "迟到的第一把密钥" }));
    await flushPromises();
    expect(wrapper!.get('[role="dialog"] h2').text()).toBe("第二把密钥");
  });
  it("closes cached details and drops a late failure after the connection scope changes", async () => {
    let reject!: (reason: unknown) => void;
    bridge.call.mockImplementation((command) => {
      if (command === "list_api_keys") return apiKeyPage();
      if (command === "get_api_key")
        return new Promise((_resolve, fail) => {
          reject = fail;
        });
      return [];
    });
    await show();
    await button("详情").trigger("click");
    const next = bootstrap("synthetic-account-a", 2);
    next.connections[0]!.revision++;
    useOrbitStore().acceptState(next);
    reject({ code: "account_scope_mismatch" });
    await flushPromises();
    expect(wrapper!.find('[role="dialog"]').exists()).toBe(false);
    expect(useOrbitStore().notice).toBeNull();
  });
});
describe("API Key expiry", () => {
  it("uses a fixed date format, rejects invalid or past dates and submits the local end of day", async () => {
    const mutate = vi
      .spyOn(useApiKeysStore(), "mutate")
      .mockResolvedValue(undefined);
    await show();
    await button("创建密钥").trigger("click");
    await wrapper!.get("#key-name").setValue("Expiry regression");
    const expiry = wrapper!.get<HTMLInputElement>("#key-expiry");
    expect(expiry.attributes("placeholder")).toBe("yyyy/mm/dd");
    for (const value of [
      "2099/02/30",
      "2099/13/01",
      "2099/01",
      "0000/01/01",
      "2000/01/01",
    ]) {
      await expiry.setValue(value);
      expect(expiry.element.checkValidity(), value).toBe(false);
      await wrapper!.get(".key-form").trigger("submit");
      expect(mutate).not.toHaveBeenCalled();
    }
    await expiry.setValue("2096/02/29");
    expect(expiry.element.checkValidity()).toBe(true);
    await wrapper!.get(".key-form").trigger("submit");
    expect(mutate).toHaveBeenLastCalledWith(
      "create",
      null,
      expect.objectContaining({
        expires_at: new Date("2096-02-29T23:59:59").toISOString(),
      }),
    );
    await expiry.setValue("");
    expect(expiry.element.checkValidity()).toBe(true);
    await wrapper!.get(".key-form").trigger("submit");
    expect(mutate).toHaveBeenLastCalledWith(
      "create",
      null,
      expect.objectContaining({ expires_at: null }),
    );
  });
  it("preserves an unchanged expiry timestamp when editing and accepts calendar selection", async () => {
    const key = apiKey("A", { expires_at: "2099-05-06T10:11:12Z" });
    bridge.call.mockImplementation((command) => {
      if (command === "list_api_keys")
        return apiKeyPage({ items: [key], selected: key, total: 1 });
      if (command === "get_api_key") return key;
      return [];
    });
    const mutate = vi
      .spyOn(useApiKeysStore(), "mutate")
      .mockResolvedValue(undefined);
    await show();
    await button("详情").trigger("click");
    await flushPromises();
    await button("编辑").trigger("click");
    const expiry = wrapper!.get<HTMLInputElement>("#key-expiry");
    expect(expiry.element.value).toBe(
      localDate(new Date(key.expires_at!)).replaceAll("-", "/"),
    );
    await wrapper!.get(".key-form").trigger("submit");
    expect(mutate).toHaveBeenLastCalledWith(
      "update",
      key,
      expect.objectContaining({ expires_at: key.expires_at }),
    );
    await wrapper!.get(".key-date-native").setValue("2099-06-07");
    expect(expiry.element.value).toBe("2099/06/07");
    await wrapper!.get(".key-form").trigger("submit");
    expect(mutate).toHaveBeenLastCalledWith(
      "update",
      key,
      expect.objectContaining({
        expires_at: new Date("2099-06-07T23:59:59").toISOString(),
      }),
    );
  });
});
describe("API Key spending amounts", () => {
  it.each([
    ["USD", "0.00000001", "0.00010000", "$0.00000001", "$0.0001", "$0.00"],
    [
      "USD",
      "9007199254740992.00000001",
      "9007199254740993.10000010",
      "$9,007,199,254,740,992.00000001",
      "$9,007,199,254,740,993.1000001",
      "$0.00",
    ],
    [
      "EUR",
      "8.25000000",
      "1000.00000000",
      "EUR 8.25",
      "EUR 1,000.00",
      "EUR 0.00",
    ],
  ])(
    "preserves %s %s in the list, details and reset confirmation",
    async (currency, used, limit, usedText, limitText, zeroText) => {
      const key = apiKey("A", {
        spending_active_used: used,
        spending_limit: limit,
      });
      const page = apiKeyPage({
        currency,
        items: [key],
        selected: key,
        total: 1,
      });
      bridge.call.mockImplementation((command) => {
        if (command === "list_api_keys") return page;
        if (command === "get_api_key") return key;
        return [];
      });
      const slot = { template: "<div><slot /></div>" };
      await show({
        DropdownMenuRoot: slot,
        DropdownMenuTrigger: true,
        DropdownMenuPortal: slot,
        DropdownMenuContent: slot,
        DropdownMenuSeparator: true,
        DropdownMenuItem: {
          template: `<button @click="$emit('select')"><slot /></button>`,
        },
      });
      await button("详情").trigger("click");
      await flushPromises();
      for (const selector of [".key-spending", ".key-detail-spending strong"]) {
        const amounts = wrapper!.get(selector).text();
        expect(amounts).toContain(usedText);
        expect(amounts).toContain(limitText);
      }
      await button("重置消费计数").trigger("click");
      const confirmation = wrapper!.get(".key-confirm-note").text();
      expect(confirmation).toBe(`当前已用 ${usedText}，重置后为 ${zeroText}。`);
    },
  );
});
describe("API Key account and secret boundaries", () => {
  it("shows the client's existing binding when it differs from Orbit's default and is outside the current key page", async () => {
    const page = apiKeyPage();
    page.selected = page.items[1]!;
    page.items = [page.selected];
    page.bindings = [{ ...page.bindings[0]!, current: false }];
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys" ? page : [],
    );
    await show();
    const rows = wrapper!.findAll(".key-binding");
    expect(rows[0]!.get(".key-bound-name").text()).toBe("日常开发");
    expect(rows[0]!.get(".key-binding-ok").text()).toBe("已绑定");
    expect(rows[0]!.find("button").text()).toBe("更新接入");
    expect(rows[1]!.get(".key-bound-name").text()).toBe("未绑定");
    expect(rows[1]!.find(".key-binding-ok").exists()).toBe(false);
    expect(rows[1]!.find("button").text()).toBe("前往接入");
  });
  it("does not describe a known helper binding as unbound when its key metadata is unavailable", async () => {
    const page = apiKeyPage();
    page.items = [];
    page.total = 0;
    page.selected = null;
    page.selected_ready = false;
    page.bindings = [
      { ...page.bindings[0]!, api_key_id: null, name: "", current: false },
    ];
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys" ? page : [],
    );
    await show();
    const row = wrapper!.get(".key-binding");
    expect(row.get(".key-bound-name").text()).toBe("API Key");
    expect(row.get(".key-binding-ok").text()).toBe("已绑定");
    expect(row.find("button").text()).toBe("更新接入");
  });
  it("refreshes bindings after a client configuration changes without changing the active account scope", async () => {
    const orbit = useOrbitStore();
    const api = useApiKeysStore();
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys" ? apiKeyPage({ bindings: [] }) : [],
    );
    await api.load();
    bridge.call
      .mockClear()
      .mockImplementation((command) =>
        command === "list_api_keys" ? apiKeyPage() : [],
      );
    const scope = orbit.scope;
    const state = bootstrap("synthetic-account-a", 2);
    state.clients[0]!.configuration_state = "saved";
    state.clients[0]!.codex_route_revision = "new-helper-route";
    orbit.acceptState(state);
    await flushPromises();
    expect(orbit.scope).toBe(scope);
    expect(api.page?.bindings).toHaveLength(2);
    expect(
      bridge.call.mock.calls.filter(([command]) => command === "list_api_keys"),
    ).toHaveLength(1);
  });
  it("commits a selection from its returned state without waiting for a slow metadata list or another bootstrap", async () => {
    const api = useApiKeysStore();
    await api.load();
    const chosen = apiKeyPage().items[1]!;
    api.page!.bindings[0]!.api_key_id = chosen.id;
    api.page!.bindings[0]!.key_revision = "a".repeat(64);
    api.page!.bindings[1]!.api_key_id = chosen.id;
    api.page!.bindings[1]!.key_revision = chosen.key_revision;
    const result = bootstrap("synthetic-account-a", 2);
    result.connections[0]!.credential_revision = chosen.key_revision;
    result.connections[0]!.revision++;
    const releaseList: ((value: ReturnType<typeof apiKeyPage>) => void)[] = [];
    bridge.call.mockClear().mockImplementation((command) => {
      if (command === "select_api_key") return result;
      if (command === "list_api_keys")
        return new Promise((resolve) => {
          releaseList.push(resolve);
        });
      return [];
    });
    expect(await api.choose(chosen)).toBe(true);
    await flushPromises();
    expect(api.busy).toBe(false);
    expect(api.page?.selected?.id).toBe(chosen.id);
    expect(api.page?.bindings.map((binding) => binding.current)).toEqual([
      false,
      true,
    ]);
    expect(useOrbitStore().activeConnection?.credential_revision).toBe(
      chosen.key_revision,
    );
    expect(
      bridge.call.mock.calls.filter(([command]) => command === "bootstrap"),
    ).toHaveLength(0);
    expect(releaseList).toHaveLength(1);
    for (const release of releaseList)
      release({ ...apiKeyPage(), selected: chosen });
    await flushPromises();
  });
  it("does not apply a late key-selection result after the account changes", async () => {
    const api = useApiKeysStore();
    await api.load();
    let release!: (value: ReturnType<typeof bootstrap>) => void;
    const pendingList = new Promise<ReturnType<typeof apiKeyPage>>(() => {});
    bridge.call.mockImplementation((command) =>
      command === "select_api_key"
        ? new Promise((resolve) => {
            release = resolve;
          })
        : command === "list_api_keys"
          ? pendingList
          : [],
    );
    const choosing = api.choose(apiKeyPage().items[1]!);
    useOrbitStore().acceptState(bootstrap("other-actor", 3));
    release(bootstrap("synthetic-account-a", 2));
    expect(await choosing).toBe(false);
    expect(api.page).toBeNull();
    expect(useOrbitStore().account?.id).toBe("other-actor");
  });
  it("loads the new account after an old account selection finishes", async () => {
    const api = useApiKeysStore();
    await api.load();
    let release!: (value: ReturnType<typeof bootstrap>) => void;
    const nextPage = { ...apiKeyPage(), currency: "EUR" };
    bridge.call.mockClear().mockImplementation((command) =>
      command === "select_api_key"
        ? new Promise((resolve) => {
            release = resolve;
          })
        : command === "list_api_keys"
          ? nextPage
          : [],
    );
    const choosing = api.choose(apiKeyPage().items[1]!);
    useOrbitStore().acceptState(bootstrap("other-actor", 3));
    await flushPromises();
    expect(api.page).toBeNull();
    release(bootstrap("synthetic-account-a", 2));
    expect(await choosing).toBe(false);
    await flushPromises();
    expect(api.page?.currency).toBe("EUR");
    const lists = bridge.call.mock.calls.filter(
      ([command]) => command === "list_api_keys",
    );
    expect(lists).toHaveLength(1);
    expect(lists[0]![1]).toMatchObject({
      connection_id: "connection-other-actor",
    });
    expect(useOrbitStore().account?.id).toBe("other-actor");
  });
  it("reloads after switching away and back while an old selection fails", async () => {
    const api = useApiKeysStore();
    await api.load();
    let reject!: (error: Error) => void;
    bridge.call.mockClear().mockImplementation((command) =>
      command === "select_api_key"
        ? new Promise((_resolve, fail) => {
            reject = fail;
          })
        : command === "list_api_keys"
          ? apiKeyPage()
          : [],
    );
    const choosing = api.choose(apiKeyPage().items[1]!);
    useOrbitStore().acceptState(bootstrap("other-actor", 3));
    await flushPromises();
    useOrbitStore().acceptState(bootstrap("synthetic-account-a", 4));
    await flushPromises();
    expect(api.page).toBeNull();
    expect(
      bridge.call.mock.calls.filter(([command]) => command === "list_api_keys"),
    ).toHaveLength(0);
    reject(new Error("account_scope_mismatch"));
    expect(await choosing).toBe(false);
    await flushPromises();
    expect(useOrbitStore().account?.id).toBe("synthetic-account-a");
    expect(api.page?.selected?.id).toBe(apiKeyPage().items[0]!.id);
    const lists = bridge.call.mock.calls.filter(
      ([command]) => command === "list_api_keys",
    );
    expect(lists).toHaveLength(1);
    expect(lists[0]![1]).toMatchObject({
      connection_id: "connection-synthetic-account-a",
      expected_revision: 1,
    });
  });
  it("drops a list response after the active account changes", async () => {
    let release!: (value: ReturnType<typeof apiKeyPage>) => void;
    bridge.call.mockImplementation((command) =>
      command === "list_api_keys"
        ? new Promise((resolve) => {
            release = resolve;
          })
        : [],
    );
    const api = useApiKeysStore();
    const loading = api.load();
    useOrbitStore().acceptState(bootstrap("other-actor", 2));
    release(apiKeyPage());
    await loading;
    expect(api.page).toBeNull();
  });
  it("keeps revealed text out of stores and Pinia action results and clears it on blur", async () => {
    await show();
    const results: unknown[] = [];
    useApiKeysStore().$onAction(({ after }) =>
      after((value) => results.push(value)),
    );
    await button("详情").trigger("click");
    await flushPromises();
    await button("查看与复制").trigger("click");
    await button("显示密钥").trigger("click");
    await flushPromises();
    expect(wrapper!.text()).toContain("orv_sk_UNIT_TEST_SECRET");
    expect(JSON.stringify(useApiKeysStore().$state)).not.toContain(
      "orv_sk_UNIT_TEST_SECRET",
    );
    expect(JSON.stringify(results)).not.toContain("orv_sk_UNIT_TEST_SECRET");
    window.dispatchEvent(new Event("blur"));
    await flushPromises();
    expect(wrapper!.text()).not.toContain("orv_sk_UNIT_TEST_SECRET");
    await button("复制密钥").trigger("click");
    await flushPromises();
    expect(bridge.call).toHaveBeenCalledWith(
      "copy_api_key",
      expect.objectContaining({ api_key_id: "A".repeat(26) }),
    );
    expect(wrapper!.text()).not.toContain("orv_sk_UNIT_TEST_SECRET");
  });
  it("discards a late reveal after the account changes and closes all key dialogs", async () => {
    await show();
    let release!: (value: {
      api_key_id: string;
      plain_text_token: string;
    }) => void;
    bridge.call.mockImplementation((command) =>
      command === "get_api_key"
        ? apiKeyPage().items[0]
        : command === "reveal_api_key"
          ? new Promise((resolve) => {
              release = resolve;
            })
          : command === "list_api_keys"
            ? apiKeyPage()
            : [],
    );
    await button("详情").trigger("click");
    await flushPromises();
    await button("查看与复制").trigger("click");
    await button("显示密钥").trigger("click");
    useOrbitStore().acceptState(bootstrap("other-actor", 3));
    release({
      api_key_id: "A".repeat(26),
      plain_text_token: "orv_sk_LATE_SECRET",
    });
    await flushPromises();
    expect(wrapper!.text()).not.toContain("orv_sk_LATE_SECRET");
    expect(wrapper!.find('[role="dialog"]').exists()).toBe(false);
  });
});
