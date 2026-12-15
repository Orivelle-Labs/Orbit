import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { nextTick } from "vue";
const bridge = vi.hoisted(() => ({
  call: vi.fn(),
  nativeAvailable: () => true,
  subscribeUpdateProgress: vi.fn(),
}));
vi.mock("../../src/shared/bridge", async (original) => ({
  ...(await original<typeof import("../../src/shared/bridge")>()),
  ...bridge,
}));
import SettingsPage from "../../src/pages/SettingsPage.vue";
import { useOrbitStore } from "../../src/stores/orbit";
import { OrbitError } from "../../src/shared/bridge";
import {
  UPDATE_CHECK_INTERVAL_MS,
  updateFailureMessage,
} from "../../src/shared/updates";
import type { UpdateProgress, UpdateView } from "../../src/shared/contracts";
import { bootstrap, orbitSelectStub } from "../fixtures";

let view: VueWrapper | undefined;

it("uses the secure DNS message for update operations without exposing network details", () => {
  for (const operation of ["check", "download", "install"] as const) {
    expect(
      updateFailureMessage(
        new OrbitError(
          "secure_dns_unavailable",
          "SYNTHETIC_PRIVATE_DNS_DETAIL",
        ),
        operation,
      ),
    ).toBe("安全域名解析失败，请检查网络后重试。");
  }
});

function state(supported = true, automatic = false) {
  const value = bootstrap();
  value.session.status = "logged_out";
  value.session.account = null;
  value.session.inference_credential_status = "unavailable";
  value.in_app_updates = supported;
  value.settings.check_updates_on_start = automatic;
  return value;
}
function latest(): UpdateView {
  return {
    status: "up_to_date",
    current_version: "0.1.0",
    version: null,
    reason: null,
  };
}
function show(renderStubDefaultSlot = false) {
  view = mount(SettingsPage, {
    global: {
      renderStubDefaultSlot,
      stubs: {
        OrbitSelect: orbitSelectStub,
        OrbitDialog: true,
        ImageStorageUsage: true,
      },
    },
  });
  return view;
}
beforeEach(() => {
  setActivePinia(createPinia());
  bridge.call.mockReset();
  bridge.subscribeUpdateProgress.mockReset();
  bridge.subscribeUpdateProgress.mockResolvedValue(() => undefined);
});
afterEach(() => {
  view?.unmount();
  view = undefined;
  useOrbitStore().dispose();
  vi.useRealTimers();
});

describe("update capability and lifecycle", () => {
  it("shows checking during the request, prevents duplicate checks and keeps the result across page visits", async () => {
    const store = useOrbitStore();
    store.acceptState(state());
    let resolve!: (result: UpdateView) => void;
    bridge.call.mockReturnValue(
      new Promise<UpdateView>((done) => {
        resolve = done;
      }),
    );
    const request = store.checkUpdates();
    const page = show();
    await nextTick();
    expect(page.get(".update-status").text()).toBe("正在检查更新…");
    await store.checkUpdates();
    expect(bridge.call.mock.calls).toEqual([["check_update", {}]]);
    resolve(latest());
    await request;
    await nextTick();
    expect(page.get(".update-status").text()).toBe("当前已是最新版本");
    expect(store.notice).toEqual({ text: "当前已是最新版本", tone: "success" });
    view!.unmount();
    expect(show().get(".update-status").text()).toBe("当前已是最新版本");
  });

  it.each([
    [true, true, 1],
    [true, false, 0],
    [false, true, 0],
  ] as const)(
    "checks once at startup only when supported=%s and enabled=%s",
    async (supported, automatic, count) => {
      bridge.call.mockImplementation(async (command) => {
        if (command === "bootstrap") return state(supported, automatic);
        if (command === "check_update") return latest();
        throw new Error(`Unexpected command: ${command}`);
      });
      const store = useOrbitStore();
      await Promise.all([store.initialize(), store.initialize()]);
      await flushPromises();
      expect(
        bridge.call.mock.calls.filter(
          ([command]) => command === "check_update",
        ),
      ).toHaveLength(count);
      expect(
        bridge.call.mock.calls.every(([command]) =>
          ["bootstrap", "check_update"].includes(command),
        ),
      ).toBe(true);
      if (count)
        expect(show().get(".update-status").text()).toBe("当前已是最新版本");
    },
  );

  it("keeps a failed startup check visible without claiming success or displaying an unsolicited error toast", async () => {
    bridge.call.mockImplementation(async (command) => {
      if (command === "bootstrap") return state(true, true);
      throw new OrbitError(
        "update_channel_unavailable",
        "Synthetic network failure",
      );
    });
    const store = useOrbitStore();
    await store.initialize();
    await flushPromises();
    expect(show().get(".update-status").text()).toBe("检查更新失败，请重试");
    expect(store.notice).toBeNull();
    bridge.call.mockResolvedValue(latest());
    await store.checkUpdates();
    await nextTick();
    expect(view!.get(".update-status").text()).toBe("当前已是最新版本");
  });

  it("switches to manual installation when native checking reports unavailable capability", async () => {
    const store = useOrbitStore();
    store.acceptState(state());
    bridge.call.mockResolvedValue({
      ...latest(),
      status: "disabled",
      reason: "internal build details",
    });
    await store.checkUpdates();
    const page = show();
    expect(page.get(".update-status").text()).toBe(
      "当前版本需手动下载安装包更新",
    );
    expect(page.text()).not.toContain("internal build details");
    expect(page.text()).not.toContain("自动检查并下载更新");
  });
});

function available(): UpdateView {
  return { ...latest(), status: "available", version: "0.2.0" };
}
function button(page: VueWrapper, label: string) {
  return page.findAll("button").find((button) => {
    const visibleLabel = button.find('[aria-hidden="false"]');
    return (
      (visibleLabel.exists() ? visibleLabel.text() : button.text()) === label
    );
  })!;
}

describe("automatic update downloads", () => {
  beforeEach(() => vi.useFakeTimers());

  it("downloads at startup without interrupting notices or opening installation confirmation", async () => {
    let finish!: (result: UpdateView) => void;
    bridge.call.mockImplementation(async (command) => {
      if (command === "bootstrap") return state(true, true);
      if (command === "check_update") return available();
      if (command === "download_update")
        return new Promise<UpdateView>((resolve) => {
          finish = resolve;
        });
      throw new Error(`Unexpected command: ${command}`);
    });
    const store = useOrbitStore();
    store.notify("Another operation completed", "success");
    await store.initialize();
    await flushPromises();
    const page = show();
    expect(store.notice?.text).toBe("Another operation completed");
    expect(store.updateOperation).toBe("download");
    expect(bridge.call).toHaveBeenCalledWith("download_update", {
      version: "0.2.0",
      confirmed: true,
      request_id: expect.any(String),
    });
    await store.checkUpdates();
    await store.initialize();
    expect(bridge.call.mock.calls.map(([command]) => command)).toEqual([
      "bootstrap",
      "check_update",
      "download_update",
    ]);
    const dialog = page.findAllComponents({ name: "OrbitDialog" }).at(-1)!;
    expect(dialog.props("open")).toBe(false);
    finish({ ...available(), status: "verified" });
    await flushPromises();
    expect(store.updateOperation).toBeNull();
    expect(store.busy.has("update")).toBe(false);
    expect(store.notice?.text).toBe("更新已准备好，可以安装 · 0.2.0");
    expect(dialog.props("open")).toBe(false);
    await button(page, "安装并重启").trigger("click");
    expect(dialog.props("open")).toBe(true);
    expect(bridge.call).not.toHaveBeenCalledWith(
      "install_update",
      expect.anything(),
    );
  });

  it("checks every two hours and reuses a verified package without downloading or notifying again", async () => {
    let checks = 0;
    bridge.call.mockImplementation(async (command) => {
      if (command === "bootstrap") return state(true, true);
      if (command === "check_update") {
        checks++;
        return checks === 1
          ? latest()
          : checks === 2
            ? available()
            : { ...available(), status: "verified" };
      }
      if (command === "download_update")
        return { ...available(), status: "verified" };
      throw new Error(`Unexpected command: ${command}`);
    });
    const store = useOrbitStore();
    await store.initialize();
    await flushPromises();
    expect(checks).toBe(1);
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS - 1);
    expect(checks).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(checks).toBe(2);
    expect(store.update?.status).toBe("verified");
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(checks).toBe(3);
    expect(store.notice).toBeNull();
    expect(bridge.call.mock.calls.map(([command]) => command)).toEqual([
      "bootstrap",
      "check_update",
      "check_update",
      "download_update",
      "check_update",
    ]);
  });

  it("keeps background download failures silent and retryable, then retries at the next check", async () => {
    let downloads = 0;
    bridge.call.mockImplementation(async (command) => {
      if (command === "bootstrap") return state(true, true);
      if (command === "check_update") return available();
      if (command === "download_update") {
        if (++downloads === 1)
          throw new OrbitError("update_request_timeout", "private detail");
        return { ...available(), status: "verified" };
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const store = useOrbitStore();
    await store.initialize();
    await flushPromises();
    expect(store.notice).toBeNull();
    expect(store.update?.status).toBe("available");
    expect(store.busy.has("update")).toBe(false);
    expect(button(show(), "下载并更新").attributes("disabled")).toBeUndefined();
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(downloads).toBe(2);
    expect(store.update?.status).toBe("verified");
  });

  it("stops and resumes scheduled checks when the preference changes and clears the timer on disposal", async () => {
    bridge.call.mockImplementation(async (command, request) => {
      if (command === "bootstrap") return state(true, true);
      if (command === "check_update") return latest();
      if (command === "update_settings")
        return { ...state().settings, ...request.patch };
      throw new Error(`Unexpected command: ${command}`);
    });
    const store = useOrbitStore();
    await store.initialize();
    await flushPromises();
    await store.saveSettings({ check_updates_on_start: false });
    await vi.advanceTimersByTimeAsync(2 * UPDATE_CHECK_INTERVAL_MS);
    expect(
      bridge.call.mock.calls.filter(([c]) => c === "check_update"),
    ).toHaveLength(1);
    await store.saveSettings({ check_updates_on_start: true });
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(
      bridge.call.mock.calls.filter(([c]) => c === "check_update"),
    ).toHaveLength(2);
    store.dispose();
    await vi.advanceTimersByTimeAsync(2 * UPDATE_CHECK_INTERVAL_MS);
    expect(
      bridge.call.mock.calls.filter(([c]) => c === "check_update"),
    ).toHaveLength(2);
    expect(vi.getTimerCount()).toBe(0);
  });

  it.each(["disabled", "disposed"])(
    "does not start a download from a late check after automatic updates are %s",
    async (action) => {
      let finish!: (result: UpdateView) => void;
      bridge.call.mockImplementation(async (command, request) => {
        if (command === "bootstrap") return state(true, true);
        if (command === "update_settings")
          return { ...state().settings, ...request.patch };
        if (command === "check_update")
          return new Promise<UpdateView>((resolve) => {
            finish = resolve;
          });
        throw new Error(`Unexpected command: ${command}`);
      });
      const store = useOrbitStore();
      await store.initialize();
      if (action === "disabled")
        await store.saveSettings({ check_updates_on_start: false });
      else store.dispose();
      finish(available());
      await flushPromises();
      await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
      expect(bridge.call).not.toHaveBeenCalledWith(
        "download_update",
        expect.anything(),
      );
      expect(store.notice).toBeNull();
      expect(vi.getTimerCount()).toBe(0);
    },
  );

  it("skips periodic checks during an active update or maintenance and resumes afterward", async () => {
    let finish!: (result: UpdateView) => void;
    bridge.call.mockImplementation(async (command) => {
      if (command === "bootstrap") return state(true, true);
      if (command === "check_update")
        return new Promise<UpdateView>((resolve) => {
          finish = resolve;
        });
      throw new Error(`Unexpected command: ${command}`);
    });
    const store = useOrbitStore();
    await store.initialize();
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(bridge.call).toHaveBeenCalledTimes(2);
    finish(latest());
    await flushPromises();
    store.state.maintenance_active = true;
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(bridge.call).toHaveBeenCalledTimes(2);
    store.state.maintenance_active = false;
    bridge.call.mockResolvedValue(latest());
    await vi.advanceTimersByTimeAsync(UPDATE_CHECK_INTERVAL_MS);
    expect(bridge.call).toHaveBeenCalledTimes(3);
  });
});

describe("update installation failures", () => {
  it("keeps the confirmed installation visible until native guard acquisition finishes", async () => {
    const store = useOrbitStore();
    store.acceptState(state());
    store.update = { ...available(), status: "verified" };
    let fail!: (error: OrbitError) => void;
    bridge.call.mockReturnValueOnce(
      new Promise<UpdateView>((_, reject) => {
        fail = reject;
      }),
    );
    const page = show(true);
    await button(page, "安装并重启").trigger("click");
    const dialog = page.findAllComponents({ name: "OrbitDialog" }).at(-1)!;
    await dialog.get(".primary").trigger("click");
    expect(bridge.call).toHaveBeenCalledWith("install_update", {
      version: "0.2.0",
      confirmed: true,
    });
    const cancel = dialog.get<HTMLButtonElement>(".secondary");
    await cancel.trigger("click");
    expect(dialog.props("open")).toBe(true);
    expect(cancel.element.disabled).toBe(true);
    expect(dialog.props("closeDisabled")).toBe(true);
    dialog.vm.$emit("update:open", false);
    await nextTick();
    expect(dialog.props("open")).toBe(true);
    expect(dialog.get('[role="status"]').text()).toBe("正在安装更新…");
    expect(dialog.get<HTMLButtonElement>(".primary").element.disabled).toBe(
      true,
    );
    expect(bridge.call).toHaveBeenCalledTimes(1);

    fail(new OrbitError("update_busy", "private native detail"));
    await flushPromises();
    expect(dialog.get('[role="alert"]').text()).toBe(store.updateInstallError);
    expect(dialog.props("closeDisabled")).toBe(false);
    expect(cancel.element.disabled).toBe(false);
    expect(dialog.get<HTMLButtonElement>(".primary").element.disabled).toBe(
      false,
    );
    await cancel.trigger("click");
    expect(dialog.props("open")).toBe(false);
  });

  it("keeps an actionable busy message and the verified update", async () => {
    const message =
      "仍有操作尚未结束，请等待任务或登录完成后重试；若持续出现，请从托盘完全退出 Orbit 后重新打开";
    const store = useOrbitStore();
    const initial = state();
    initial.settings.locale = "zh-CN";
    store.acceptState(initial);
    store.update = { ...available(), status: "verified" };
    bridge.call.mockRejectedValueOnce(
      new OrbitError("update_busy", "private native detail"),
    );

    await store.installUpdate();

    expect(show().get(".update-status").text()).toBe(message);
    expect(store.update?.status).toBe("verified");
    expect(store.busy.has("update")).toBe(false);
    expect(store.updateOperation).toBeNull();
    expect(bridge.call).toHaveBeenCalledTimes(1);
    expect(view!.text()).not.toContain("private native detail");
  });

  it("keeps a configuration blocker visible after the toast disappears and allows retry", async () => {
    const message =
      "Client configuration is unfinished. Resolve the configuration conflict on the Access page, then install the update.";
    vi.useFakeTimers();
    const store = useOrbitStore();
    const initial = state();
    initial.settings.locale = "en";
    store.acceptState(initial);
    store.update = { ...available(), status: "verified" };
    bridge.call.mockRejectedValueOnce(
      new OrbitError("update_configuration_pending", "private native detail"),
    );

    await store.installUpdate();
    const page = show();
    expect(bridge.call).toHaveBeenCalledWith("install_update", {
      version: "0.2.0",
      confirmed: true,
    });
    expect(page.get(".update-status").text()).toBe(message);
    expect(store.update?.status).toBe("verified");
    expect(store.busy.has("update")).toBe(false);
    expect(store.updateOperation).toBeNull();
    vi.advanceTimersByTime(6000);
    expect(store.notice).toBeNull();
    expect(page.get(".update-status").text()).toBe(message);
    expect(page.text()).not.toContain("private native detail");
    view!.unmount();
    expect(show().get(".update-status").text()).toBe(message);

    let finish!: (value: UpdateView) => void;
    bridge.call.mockReturnValueOnce(
      new Promise<UpdateView>((resolve) => {
        finish = resolve;
      }),
    );
    const retry = store.installUpdate();
    await nextTick();
    expect(store.updateInstallError).toBeNull();
    expect(store.busy.has("update")).toBe(true);
    expect(store.updateOperation).toBe("install");
    finish(latest());
    await retry;
    expect(store.updateInstallError).toBeNull();
    expect(store.update?.status).toBe("up_to_date");
  });
});

describe("update downloads", () => {
  it("cancels the native attempt, allows retry and ignores late events from the old download", async () => {
    const store = useOrbitStore();
    store.acceptState(state());
    store.update = available();
    let fail!: (error: OrbitError) => void;
    let currentId = "";
    const callbacks: ((progress: UpdateProgress) => void)[] = [];
    bridge.subscribeUpdateProgress.mockImplementation(async (callback) => {
      callbacks.push(callback);
      return () => undefined;
    });
    bridge.call.mockImplementation(async (command, request) => {
      if (command === "cancel_update_download") {
        expect(request.request_id).toBe(currentId);
        fail(new OrbitError("update_download_cancelled", "native details"));
        return null;
      }
      currentId = request.request_id;
      return new Promise<UpdateView>((_, reject) => {
        fail = reject;
      });
    });
    const download = store.downloadUpdate();
    await flushPromises();
    const oldId = currentId;
    await store.downloadUpdate();
    expect(bridge.call).toHaveBeenCalledOnce();
    await store.cancelUpdateDownload();
    await download;
    expect(store.notice).toEqual({
      text: "已取消下载，可随时重新下载",
      tone: "neutral",
    });
    expect(store.update?.status).toBe("available");
    expect(store.busy.has("update")).toBe(false);
    const retry = store.downloadUpdate();
    await flushPromises();
    expect(currentId).not.toBe(oldId);
    callbacks[0]!({
      request_id: oldId,
      phase: "downloading",
      downloaded_bytes: 80,
      total_bytes: 100,
    });
    expect(store.updateProgress?.downloaded_bytes).toBe(0);
    fail(new OrbitError("update_request_timeout", "internal URL"));
    await retry;
  });

  it.each(["result_unconfirmed", "invalid_update_signature"])(
    "uses a readable update error for %s and restores retry controls",
    async (code) => {
      const store = useOrbitStore();
      store.acceptState(state());
      store.update = available();
      bridge.call.mockRejectedValue(
        new OrbitError(code, "取消本地等待不能保证服务端停止或不结算。"),
      );
      const page = show();
      await button(page, "下载并更新").trigger("click");
      await flushPromises();
      expect(store.notice?.text).not.toMatch(
        /不结算|result_unconfirmed|internal|\(/,
      );
      expect(store.notice?.text).toMatch(/重新下载/);
      expect(button(page, "检查更新").attributes("disabled")).toBeUndefined();
      expect(button(page, "下载并更新").attributes("disabled")).toBeUndefined();
      expect(page.find("progress").exists()).toBe(false);
    },
  );

  it("allows cancellation before the progress listener has finished registering", async () => {
    const store = useOrbitStore();
    store.acceptState(state());
    store.update = available();
    let ready!: (stop: () => void) => void;
    bridge.subscribeUpdateProgress.mockReturnValue(
      new Promise((resolve) => {
        ready = resolve;
      }),
    );
    bridge.call.mockImplementation(async (command) => {
      if (command === "cancel_update_download") return null;
      throw new OrbitError("update_download_cancelled", "");
    });
    const download = store.downloadUpdate();
    await store.cancelUpdateDownload();
    expect(bridge.call.mock.calls[0]![0]).toBe("cancel_update_download");
    ready(() => undefined);
    await download;
    expect(store.busy.has("update")).toBe(false);
  });
});
