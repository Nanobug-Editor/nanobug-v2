# 统一 UI 更新：最终验收

本报告对应工单 20，前序逐单证据见[执行记录](../统一UI更新执行记录.md)。Windows 实测环境及原始基准见[基准报告](2026-12-05-ui-update-baseline.md)。macOS、Linux 与其他 GPU 未做实机验收。

## 窗口与更新来源覆盖

| 范围 | 状态所有者与统一入口 | 已验证的更新来源与证据 |
| --- | --- | --- |
| 工作区、启动页、项目、Tab、分屏、标题及底栏 | Workspace / ShellPublication；Panel 的 Frame 发布 | 输入、焦点、项目切换、Resize、Ctrl+左右、DPI、主题、语言：工单 14 的 8 项原生检查 |
| 文件管理器 | ManagerWindow / HostView<TreeSnapshot> | 目录增删、排序、文件变化、稳定身份、平滑滚动与名称展开：03、12、14 |
| 文件选择器、搜索与 Quickfix | 各窗口 / ListPublication | 筛选、异步扫描及迟到结果、十万项导航、中文输入：12、13 |
| 插件管理、设置及按钮 | 所属窗口 / State、Computed、ControlPublication | 批处理、选择、加载、错误、5000 字段的可见投影：11、12、20 原生边界用例 |
| 菜单、输入、确认、帮助、Toast | 所属窗口 / Panel 的不可变 Frame | 键盘与点击、双语言助记键、中文 IME、计时消失、原焦点不变：13 |
| 编辑器、行号、高亮、诊断 | Document/Vim 与 EditorWindow / Editor 绑定、可见 Frame | 五万行 Unicode 编辑、撤销、保存、过期高亮、文档换绑：15 |
| 差异、三栏合并、本地历史 | 比较模型与 NativePanel / Comparison 绑定 | 空侧、删除文件、折叠、行映射、历史及磁盘冲突、独立请求：16、20 Git 原生流程 |
| Markdown | EditorWindow / 有界后台 preparation、HostView | 大文档、连续编辑、宽度/主题变化、图片、旧链接命中、关闭后迟到结果：17 |
| Canvas、图片、Git 拓扑 | 受管资源 / UiRuntime、PublishedFrame、Panel Frame | 异步解码、重复资源、失败保留、Resize、实际绘制后命中、预算与释放：18、20 |
| 终端、光标与滚动动画 | TerminalWindow、既有动画模型 / FrameRequest | PTY 批次、输入、隐藏、换向、边界、静止停止：19、20 发布版压力 |
| 新插件 | SDK UiPublisher / Session 可信通道 / UiRuntime | 原子批次、Patch、Ready、重同步、回执、草稿隔离、崩溃与重启：07–10、20 真实 WASM |
| 旧 Panel、Text、Canvas | 原始旧包 / 兼容适配 / 同一 UiRuntime | 原始产物加载、输入、点击、窗口大小及旧完整行状态语义：04–06、20 |

统一的是发布、身份、版本、预算与绘制确认；文件读取、Git 操作、语法解析、文档保存继续归原业务模块。保留专用文本、列表和 Canvas 投影，不创建逐字符节点。新旧协议分别适配到同一更新模型，单个视图只有一个活动发布入口；沿用 GPUI 的帧时钟，不增加轮询计时器。

## 第 20 单发现并修复的边界

- 多 Surface 事务未完整绘制时，局部重叠更新等待 Ready，避免新旧半批次混合显示。
- 已 Release 但仍被旧帧、隐藏场景或原生适配缓存持有的资源继续计入 64 MiB 预算；Dispose 释放缓存 lease。
- 十万历史最终压力暴露旧帧和新帧各复制完整行前缀导致第 65,800 项触及预算。共享模型改为不可变分页 `Rows`：追加只保留新页，旧帧共享旧页；`RowSlice` 可直接定位可见范围。逐页缓存编码字节数，预算分别计入共享页、Page 包装及每份私有分页目录，不能靠大量小页绕过限制。任意结构变更仍按需物化，完整身份验证留在后台；不把它描述为所有操作恒定耗时。
- 原生命中使用实际绘制的来源版本、布局及精确滚动位置；接受新状态不提前开放新动作。
- 设置只发布可见控件，5000 项表单不突破声明节点上限。
- Canvas 预检失败同样遵守有界回执队列。
- 打开实际文件改用独立、逐项确认的 `Output.open_file` 业务队列。视图合并和 Busy 不吞操作；仅用户动作、项目读权限、当前实例及代次有效时执行。关闭实例清理待处理请求，控制回调不能伪造导航。失败使用所属窗口的 GridToast。

Standards 与 Spec 最终静态复审均通过，未发现剩余必修问题；审查结果不替代下列实际测试。

## 最终测量与日志

发布版通过实际 DXGI Present 记录延迟，未把整图读回或后台 Git 耗时冒充准备就绪的 UI 延迟；Present 也不等于显示器物理扫描时刻。

| 场景 | 结果 |
| --- | --- |
| 40 次静止复选框切换 | 最终分页版发布到 Present：P95 7.5008 ms、P99 7.7370 ms；每次随后读回核对像素，无跟随按键或鼠标输入 |
| Markdown 后台解析与 ConPTY 输出并行，30 次输入 | 本地输入 P95 415 μs；发布到 Present P95 2.2706 ms、P99 2.2894 ms |
| 同一终端场景：输入到 1000 行输出后的 ACK | P95 101.9069 ms、P99 105.8157 ms，包含命令与 ConPTY 处理，不计作 UI 发布预算 |
| 64 个真实在途帧、Busy/Ready、失败恢复、关闭和崩溃重启 | 真实 WASM 通过；未绘制不伪报 Presented，业务导航仍可确认；关闭到重开/崩溃恢复部分约 1.25 s |
| 5000 字段与接受后未绘制动作 | 原生测试通过，0.75 s |

日志目录为 `test-output/unified-ui/`。最终时序对应 `20-release-checkbox-paged.log`、`20-release-terminal-paged.log`；大型设置及恢复对应 `20-release-native_ui_delivery_rejects_unpainted_actions_and_bounds_large_settings.log`、`20-recovery-isolated.log`。真实 WASM 的非法事务夹具改为覆盖原完整原子批次后验证错误字段，保留“无真实绘制不报 Presented”的断言。

四场景各 40 次最终发布版本地分发 P95 为 0.6404/0.4998/0.7093/0.4167 ms（Explorer/设置/差异折叠/勾选）；输入到读回的上界 P95 分别为 48.1834/47.7246/16.9785/19.1556 ms，不能替代上表的 Present 时序。日志 `20-release-baseline-paged.log` 及 `20-release-timing.json`。

调试版对照保留两批原始数据。最新分发 P95 为 2.1680/1.8487/3.2486/1.2686 ms；相对 14 单，浏览选择无超过 10% 的回退，差异折叠增加约 0.4522 ms（16.2%），列为调查结果，不写成所有指标零退化。分项显示调试整图读回 P95 35–57 ms、逐像素比较 24–30 ms；发布版差异折叠主线程 P95 0.7093 ms，满足局部更新预算。读回基准包含测试扫描及等待，其变动不能归因为绘制或滚动卡顿。日志 `20-native-baseline-paged.log`、`20-native-baseline-phases.log` 与对应 JSON；没有扩大阈值或删去慢样本。

并行发布编译时有一次 ZIP 检查超过测试的 20 秒门限，日志 `20-sdk-real-wasm-final.log` 保留为失败；编译停止后原样单独运行通过（`20-recovery-isolated.log`），未扩大产品或测试超时。

## 最终候选与数据回退

最终候选从当前 HEAD 与本轮独立 index 导出，未借用其他聊天尚未提交的 Tab/字符居中/文件监听排除规则修改。候选完整 `cargo test --workspace --locked` 为 1147 项通过、0 失败、254 项按原声明忽略；后者不计为通过，相关 Windows/真实 WASM 用例另行运行。最终被动测试夹具版本记录为 `20-candidate-workspace-delivery.log`。

最终 Git 0.1.37 的独立 `./Build.ps1` 通过 140 项测试，1 项原声明忽略。归档 SHA256 为 `EA0FEBC1247C3050B6DAA79835E99F5D33C61626F3B9321C01E7D53E45D91F8C`，测试使用其冻结副本 `git-20-paged.zip`。最终真实 WASM 完整加载 100,000 条历史（1000 页，每页 100 条）通过，整段 21.27 s；最后一页 guest 计算 1.277 ms、传输 58,592 字节。64 MiB 宿主保留资源预算及普通按键的 6M fuel 不变。这是后台数据压力结果，不是滚动帧率或点击到像素延迟；日志 `20-history-100k-paged.log`。旧预算失败日志 `20-history-100k.log` 保留。

真实 0.1.36 原始 Git ZIP → 最终 0.1.37 → 安装索引回退 → 0.1.37 的往返通过（4.08 s）。测试从实际便携版 data 复制有效 JSON 到临时配置，在原相对路径保留 `plugins/drafts.json`、`plugins/ui-state` 的 manifest/blob 和 `project-sessions`，往返后 23 个文件逐字节摘要一致；不修改运行中的用户数据。记录为 `20-real-rollback-paged.log`。这项测试证明数据保留，草稿恢复语义由完整套件 `broken_update_restores_previous_package_before_use` 等真实 Session 测试覆盖，Git 会话恢复另由原生流程覆盖。

原生 Git 夹具的发布观察和动作派发改为使用生产订阅，不在动作前主动拉取 Session。合并会话恢复正常启动入口；列表选择收到目标确认后才发送绑定该版本的菜单动作。最终旧包复核还发现共享测试 `step` 会在命中检查后主动拉取新版本：诊断中已接受来源为 `(1,37)`，实际绘制仍为 `(1,35)`。已改用本地被动 `step`，每次点击在同一应用回合检查真实绘制来源后才发送一次，未就绪只观察；不放宽产品版本校验。日志 `20-native-git-legacy-diagnostic.log` 保留该失败证据。

存量光标配色辅助仍显式唤醒光标并绘制，因此它只证明光标归属、裁剪和配色，不充当 V01 静止刷新的证据。无需后续输入的更新由静止勾选、生产订阅和独立 Present 测试验证。完整流程里偶发“old cursor did not become visible”的失败日志保留，失败诊断区分空间身份、视口、可见性及焦点，不用延长超时掩盖。

最终新 Git 完整原生流程通过 36.14 s（`20-cursor-diagnostic.log`），原始旧 Git 通过 35.30 s（`20-native-legacy-passive.log`）；两者包含标签/远程分支双击、逐级 Enter/Esc、删除文件、折叠、窗口尺寸及草稿恢复。旧 Canvas/Text 分别 2.23/2.21 s，新 SDK Canvas 1.65 s，通过原生输入、命中、绘制与尺寸测试（`20-native-legacy-canvas-paged.log`、`20-native-legacy-text-paged.log`、`20-native-canvas-paged.log`）。

## Windows 发布、安装与实窗

根目录标准 `./Build.ps1` 成功退出，release 编译 1m21s；正常关闭当前 checkout 的发布实例并打开新版。三个产物均存在，记录为 `20-build-final.log`、`20-delivery-hashes.json`：

| 产物 | 字节数 | SHA256 |
| --- | ---: | --- |
| `dist/Nanobug.exe` | 92,978,176 | `A6222EF38F17E51C41EA1EAC5E5D3F3C39CB25DEC6973C341BC127FD80FD0A19` |
| `dist/nanobug-plugin-runtime.exe` | 55,021,056 | `6720B6E003306A0A2E4DE1D8CEC739C02063C1856C6E7513547A3FA477AE4301` |
| `dist/Nanobug-Windows-Preview.zip` | 50,448,703 | `AA8183B3E605F84F9FCCD72E0679114825A961A0678AEB55B3A85DFE1C831545` |

通过当前便携版 `dist/Nanobug.exe --install-plugin C:/Projects/RustProjects/nanobug-git-plugin/dist/nanobug-git-plugin.zip --install-report test-output/unified-ui/20-install.json` 安装最终 Git 0.1.37，回执 installed 1 / failed 0；注册表版本与包摘要一致。安装后正常退出并重开同一 checkout 发布版，窗口 28838586、PID 49388；没有强制终止或删除用户会话数据。桌面启动工具曾误选另一个安装目录，未将其作为验收对象，实际发布路径经进程检查确认。

实窗打开 `C:/Projects/TestProjects/libgit2`：仓库有 125 个标签、148 个远程分支（另有一个 symbolic HEAD）。已观察标签树、远程分支树、main 的复杂分叉/合并拓扑和前八位哈希列；双击 `v0.12.0` 后显示 `40774549`，远程分支 `origin/cmn/backport-diff-header` 按 Enter 后显示 `6fa78bca`，与 Git 读取一致。main 的 Enter → 首个改动文件 → 差异及 Esc 逐级返回通过；默认折叠、差异底色、空侧斜线、焦点边框和选中背景正确。结束时保留 main 历史面板打开，未在用户仓库暂存、提交或修改文件。截图为 `20-installed-libgit2-topology.png`、`20-installed-libgit2-detail.png`、`20-installed-libgit2-tag.png`、`20-installed-libgit2-remote.png`。

Standards 和 Spec 最终复审均为必修问题 0；最后的被动观察夹具与诊断补充也通过复审。构建保留现有未使用项/链接器提示，不影响成功退出。macOS/Linux 原生绘制及输入法本轮未验证，不能将 Windows 结果推广为跨平台验收。
