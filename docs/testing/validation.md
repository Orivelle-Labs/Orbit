# 验证方法与证据索引

用户操作见[使用指南](../user-guide/usage.md)，当前职责与安全边界见[运行机制](../architecture/runtime.md)，命令、构建和发布合同见[开发指南](../development/build-and-release.md)。本页维护验证方法及有保留价值的结果；固定日期的通过不延伸到当前版本、其他平台或真实上游。

## 按变更选择验证

| 变更                               | 入口与边界                                                                                                                                                                                                                                                                                   |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Vue、状态与 typed IPC              | `npm run check`，页面流程按需运行 `npm run test:e2e`；合成 bridge 不代替 Tauri、系统凭据或平台网络                                                                                                                                                                                           |
| Rust/core/helper、持久化和配置事务 | [native-workflow](../../scripts/native-workflow.mjs)及受影响测试；预览失效、文件冲突、应用/恢复、迟到响应、幂等与恢复状态                                                                                                                                                                    |
| 账户、API Key 与用量               | [Panel 夹具](../../tests/acceptance/panel)、[真实消费者](../../crates/orbit-core/src/service/tests/panel_acceptance.rs)及[本地发布检查](../../crates/orbit-core/src/service/tests/release_check.rs)；独立数据库和内存 Vault 不代表系统 Vault 或真实钱包                                      |
| 图片网络与本地保存                 | [发布检查](../../crates/orbit-core/src/service/tests/release_check.rs)的独立合成链路，真实上游另走[显式入口](../../crates/orbit-core/src/service/tests/image_live_demo.rs)；草稿权限与提交资格分别检查，结果不确定不重发                                                                     |
| 图片销售价格                       | [原生映射与缺价前置检查](../../crates/orbit-core/src/service/tests/image_pricing.rs)、[十进制估算](../../tests/unit/image-pricing.test.ts)、[工作台流程](../../tests/e2e/image-pricing.spec.ts)；两档各自按张/Token、账户费率、零价/缺价、旧目录与不同币种，均为合成数据，不证明真实账户消费 |
| 托盘、窗口和文件系统               | 目标 OS 的真实 app、系统控件、普通用户令牌和实际窗口事件；浏览器 UA、纯几何测试、快捷键不代替真实托盘鼠标事件                                                                                                                                                                                |
| 安装、更新和发布                   | 双平台 package evidence、NSIS/DMG 与 updater 签名；包可创建、签名通过、安装/重启成功分别记账                                                                                                                                                                                                 |

当前价格过期与恢复由 [fake-timer 状态测试](../../tests/unit/pricing-freshness.test.ts)和 [原生目录/缓存测试](../../crates/orbit-core/src/service/tests/pricing_freshness.rs)覆盖，包括活动边界、改价/下架、迟到和零预算响应、断线、作用域切换及显式只读缓存。这些测试使用合成价格，不代表真实付费上游。

用量页的[会话缓存测试](../../tests/unit/usage-session.test.ts)和[页面测试](../../tests/unit/usage.test.ts)核对请求合并、期限、强制刷新、分页、账户和币种隔离。返回页面复用缓存的整段导航不再单独回放。
浏览器回归保留图片预览交接、提交与恢复流程。图片两档计费的四种组合由单元测试验证。

场次只读投影由[原生映射测试](../../crates/orbit-core/src/service_session_packages.rs)、
[状态与组件测试](../../tests/unit/session-packages.test.ts)及[独立回归](../../tests/unit/session-package-regressions.test.ts)
覆盖：空快照发现首次绑定、到期先失效、失败重试、跨连接旧额度、Panel/账户隔离、
共享撤销后恢复，以及账户刷新、确认接入、Key 管理/核对的 IPC 耗时与先到状态事件。
这些合成投影和时钟测试不代替真实桌面及付费上游执行。

2026-12-13 的[本轮上线前检查](evidence/launch-check.json)绑定正式 `v1.0.18` 到候选的源码与本地证据。
多图预览现在接受 Edge 为保护完整结果而暂存最终帧的既有流序；预览组仍受请求张数和组内索引约束，
最终帧、响应字节上限、严格像素解码和禁止重发生成的保护保持。正式 `v1.0.18` 的消费者有同一预览缺陷，
使用多图预览流需要升级修复后的 Orbit；这不是旧 Orbit 的成功兼容回执。修复不改变本地持久化格式。
平台和组件的通过、失败、未跑以及合成替换边界分别记在回执中，不把 Linux 编译尝试或浏览器 IPC 当作原生 Windows 验收。

2026-12-13 的运行状态、配置偏好、API Key 绑定与安装语言修复完成了 Rust 全量回归（451 通过、11 ignored），
随后 profile 继承补修的 9 条纯配置用例通过；相关前端 69 条、Chromium 11 条通过，格式、Clippy、ESLint、类型与构建检查通过。
Rust 使用已有的 1.98.0。安装语言使用锁定 Tauri CLI 2.12.2 schema，并在 lab 的 NSIS 3.09 完成真实预处理与编译，未执行夹具 EXE。
锁定 Rust 1.97.1、正式 NSIS 3.11、Windows 进程 API 及真实安装/升级/卸载界面未在本轮验收。

2026-11-29 场次改动的前端完整检查通过 221 项测试并完成生产构建；原生检查实际使用
本机已有 Rust 1.98.0，仓库锁定仍为 1.97.1。本轮没有运行锁定的 1.97.1，也没有重新
验收真实 Windows 应用、系统凭据或第三方客户端。下列历史 Windows 回执仅证明各自
记录的候选，不能作为场次功能在 Windows 上已通过的证据。

运行前固定完整源码、依赖锁、数据目录和实际包摘要，明确 peer、HTTP、Vault 与资金的替换组件。生产构建排除 demo/fixture；独立标识、数据库和非持久 WebView 的演示应用不证明正式数据迁移或登录链路。

以下外部入口保持显式 opt-in，具体保护以当前源码为准：

- [真实本地 Panel](../../crates/orbit-core/src/service/tests/panel_acceptance.rs)：受保护的独立 Panel/MySQL/TLS 与私有输入，包含 Key 管理和结果未知后的核对。
- [合成图片/只读用量](../../crates/orbit-core/src/service/tests/release_check.rs)：真实原生消费者与本地组件，合成会话/内存 Vault。证据目录以 create_new 防止同一用例原地重放。
- [真实图片上游](../../crates/orbit-core/src/service/tests/image_live_demo.rs)：当前明确预算与专属 fixture；重建目录不增加付款授权。
- [设备凭据库和独立 helper](../../crates/orbit-core/tests/device_vault.rs)使用项目内临时目录、合成凭据和真实 Secure Enclave / DPAPI。在对应原生系统用 `system-integration` 构建 helper 后，将 `ORBIT_BUNDLED_HELPER_PATH` 指向项目内可执行文件，运行 `cargo test --locked -p orbit-core --test device_vault -- --ignored --exact device_round_trip_and_standalone_helper`。检查关闭桌面端连接、移走主库密钥后 helper 仍能读取指定凭据，错误模式和撤销后无输出。此检查不覆盖系统重启或正式签名升级。
- 设置 `ORBIT_REPLACEMENT_HELPER_PATH` 指向项目内另一份不同的 helper 构建，可加测替换二进制后、主库密钥未恢复时读取同一授权。随后在项目临时数据库用触发器拒绝切换后的元数据提交，验证旧程序摘要、原凭据和 helper 输出均恢复，重新打开后自动切换成功。
- 用新版 helper 运行 `cargo test --locked -p orbit-core --lib -- --ignored device_vault_migrates_a_live_claude_mapping` 验证合成旧映射的迁移、模式隔离和撤销。Windows 常规单测另覆盖当前用户 DPAPI 封装、错误上下文和篡改。
- [切换事务单测](../../crates/orbit-core/src/vault/device/tests.rs)使用模拟系统存储和真实 SQLCipher，覆盖读取拒绝、部分迁移、绑定异常、状态变更及提交前后中断。macOS 更新恢复单测使用合成应用包，核对重试时保留用户新写入的数据和现有授权。
- 旧系统存储的 [Codex/Keychain roundtrip](../../crates/orbit-core/src/service/tests/macos_config_roundtrip.rs)、[NativeVault](../../crates/orbit-core/tests/macos_native_preflight.rs)和 [CLI signer](../../crates/orbit-core/tests/updater_cli.rs)各有独立 ignored 入口，不能计入普通合成通过。

未运行与 ignored 分开记录；历史预算、凭据及真实客户端写入授权不延续。Windows 真实多屏/DPI、全新 WebView2 引导和 macOS 完整签名包安装/在线更新等，须按实际候选另行提供证据。

## 测试维护边界

按核心业务风险维护测试，不以声明数或覆盖率为目标。重复或非核心展示组可直接退休，并明确接受减少的保护；不能靠 skip、放宽必要断言或缩窄发现入口隐藏失败。

浏览器不再逐项验证启动、托盘和加载动效，窗口布局和截图，菜单栏与登录框的焦点、快捷键和 Escape，翻页滚动轨迹，客户端提示的位置，以及更新通知倒计时。图片工作台的参数排列、历史标题截断与重置、缺参提示也退出逐项浏览器回归。这些界面细节没有完整替代。

用量失败恢复、分页与账户隔离由[用量测试](../../tests/unit/usage.test.ts)覆盖。[配置测试](../../tests/unit/config-policy.test.ts)用可控时钟验证两种客户端的长时间确认和资格变更。[更新测试](../../tests/unit/updates.test.ts)保留错误替换、后台检查、取消与重试。登录终态和客户端资格保留每类结果及跨目标变化，减少与中间状态、客户端名称的重复组合。

浏览器继续验证账户切换、密钥绑定、图片请求和交付、改名与局部删除、下载重试及安装确认。原生 Rust、Windows 交互和安装签名入口保留，浏览器夹具无法证明真实托盘、系统凭据、安装或上游执行。

## 保留的原生回执

机器 JSON 按原字节保留，绑定其源码、平台和实际包；旧参数及界面只描述当时版本。原生包只允许构建合同规定的 Tauri UNK→NSS 标记差异，不能泛化任意摘要差异。

| 回执                                                          | 用途与范围                                                                            |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| [2026-12-09 增量复核](evidence/launch-readiness.json)         | v1.0.16 到 1d761c8 的定向检查与既有精确候选 CI 证据，未新增正式旧包升级或真实上游验收 |
| [Windows v1.0.2](evidence/v1.0.2-windows.json)                | v1.0.1 到候选的安装与数据保留，使用受控 HTTPS peer                                    |
| [DMG v1.0.2](evidence/v1.0.2-dmg.json)                        | 挂载与 Finder 布局，不含安装后更新或重启                                              |
| [macOS 快捷面板](evidence/menubar-native-2026-11-14.json)     | 单屏/全屏点击及修复，多屏与后续右键另验                                               |
| [Windows 原生客户端](evidence/windows-native-2026-11-15.json) | 托盘、客户端请求与恢复；按 current_delivery / follow_up_ordinary_user 判断最终交付    |
| [Windows updater](evidence/windows-updater-2026-11-15.json)   | 临时信任密钥下 NSIS 实装/重启，构建与验收脚本来源分别绑定                             |
| [macOS 焦点](evidence/tray-focus-native-2026-11-16.json)      | NSPanel/WKWebView 焦点，不代替完整 Tauri 或真实图标点击                               |

Windows 普通用户入口为 [with-panel-fixture.ps1](../../tests/windows/with-panel-fixture.ps1) 的 `-OrdinaryUser`，仅适用于明确标记的 disposable VM。使用已有 .NET Framework 将 [hidden-test-host.cs](../../tests/windows/hidden-test-host.cs) 编为 GUI host，测试启动器和观察器不进入发行物。

2026-11-15 的 Windows 回执包含真实普通用户检查；提升权限的准备进程不作为 app 运行条件。早期控制台黑窗的归属未捕获，验收启动器隐藏进程后未再观察到控制台显示，不能据此确定原反馈根因。Codex publishing 冲突、测试选择器及 fixture 缺路由等首轮问题与最终复验分别判断。

## 平台、图片与更新的关键结论

- **平台读取（2026-11-18）**：原生用量消费者经 TLS/Ed25519、真实 Panel/MySQL 读取合成调用，父付款账户未读到子账户记录；真实聚合 flush 后钱包与账本未变。内存 Vault 和预置会话不证明真实登录链路。
- **图片执行（2026-11-17）**：原生 Service 经真实 Panel/MySQL、Edge 和受控上游，覆盖默认订阅、API stream+n=2 及蒙版编辑的本地保存、解码与禁止重发。旧版本 Service 成功不代表旧 UI 或正式包已验收。
- **真实图片（2026-11-11）**：当时仅执行一张生成和一张编辑；实际文件均为 1536×1024 PNG，与请求尺寸/格式并不完全一致。使用合成会话、FakeVault、独立 SQLite 钱包和内存凭据 broker，合成销售共 USD 0.02；不覆盖桌面登录、系统 Vault、MySQL 并发，也不证明所有请求参数被兑现。
- **Windows 更新（2026-11-15）**：临时密钥和受控 HTTPS 下，签名 NSIS 0.2.0→0.3.0 完成安装、重启与数据保留，覆盖错误签名、取消、维护互斥和安装前篡改。仅断言脚本变化时复用原包，不能称为当前源码重编；无正式 Release，也不具有 macOS 同等自动回滚证明。

图片草稿隔离、标题持久化、模型目录同步与配置恢复的现行行为由单元/浏览器/Rust 回归维护；源码入口见上表和[运行机制](../architecture/runtime.md)，失效演示端口及逐轮统计不作为使用前提。

## DoH 受控 TLS 夹具

[本地 HTTPS peer](../../tests/support/doh/server.mjs)供原生 DNS 测试使用。`.test` 域名、CA 和服务端私钥都是公开测试数据；只有测试客户端显式信任 `ca.pem`，不安装系统 CA，也不修改 hosts、DNS 或代理。CA 签名私钥不随仓库分发。证书覆盖 `doh.orbit.test` 与 `origin.orbit.test`，`wrong.orbit.test` 用于验证主机名拒绝，有效期至 2036 年 12 月。

原生测试启动现有 Node，临时文件写入项目 `.cache/trusted-doh/tests`。受控 TLS 通过与公开 Cloudflare/Google 解析器连通性分别记录；公开服务用例默认 ignored，须明确选中运行。

## 结果维护

说明保留必要的源码、环境、替换组件与结论，现存回执直接关联到本页。更新现有主题，清理无继续价值的阶段过程和失效路径；不通过旧稿索引或固定提交查询维持文档可用性。可执行 Panel 夹具继续位于 [tests/acceptance/panel](../../tests/acceptance/panel/)。

## GPT-6.3 Astra 兼容验证

2026-12-12 本机[验证回执](evidence/gpt63-astra-compat-orbit.json)记录前端、核心/辅助、原生源构建与双来源资源检查。使用已安装的 Rust/Cargo 1.98.0 和项目内离线依赖，未执行锁定 1.97.1 的正式候选打包。能力、渠道和价格的核对来源见[共享合同](../contracts/gpt63-astra-compat-v1.md)。Rust 的目录/配置测试覆盖别名保留、五档固定 effort、独立 persistent 状态、Codex 与 API 上下文、原生音频投影、客户端字段、能力变化引发的 scope 失效，以及旧来源快照同步和原始配置恢复。最终增量通过 2 项能力读取及 54 项 Codex 回归，逐字段保留 null、空列表和 false；独立 Pro 声明不会丢失其他能力，也不会给 Astra 增加 Pro 支持。最终 macOS system-integration 开发构建通过，未启动应用。构建脚本测试核对双来源许可证与来源摘要。

合成通过不证明真实 Codex 已载入或上游 OAuth 原生 persistent/音视频可用。真实验收需在单独授权的测试账户上，确认配置加载与所选实际渠道，分别执行固定推理、工具/流式、配置更新、persistent deadline/取消续接、音视频与可信 usage，检查 Panel/Edge 返回的权限和冻结计费证据。
