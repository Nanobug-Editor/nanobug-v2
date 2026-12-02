# Git 插件工单执行记录

执行日期：2026-12-01 至 2026-12-02。用户授权执行全部 18 张本地工单。源码分别位于 Nanobug 宿主与相邻独立 Rust 项目 `../nanobug-git-plugin`。未创建或关闭远端议题。

主仓库开始时已有大量未提交改动，实施期间还有其他任务更新 Image 功能。本次以开始时快照为基线，在独立 HEAD 副本只重放 Git 增量，并验证该提交组合；工作区其余改动保留。

## 验收索引

下面将各工单 AC 对应到实际证据。自动测试、源码复审和可视抽验分别记录，不把单元测试等同于原生验收。

| 工单 | AC | 实现与证据 |
| --- | --- | --- |
| T01 | 1–4 | 实际 ZIP 原生设置浏览/识别/Apply/Cancel；Session 可执行设置校验；旧设置 3 项回归；工具退出码/stderr/Unicode stdin 3 项测试。 |
| T02 | 1–5 | 原生 leader、当前分支/三层树、选择不签出、单区展开、退出恢复；owner/代次校验与关闭缓存回归；小窗及最大化可视检查。 |
| T03 | 1–4 | 真实 ZIP 引用到历史、HEAD 不变、原生焦点/Esc；源码复审历史分页及请求代次。 |
| T04 | 1–4 | 原生中文多行输入、普通模式首键、跨 Session 草稿恢复、系统剪贴板粘贴；项目草稿机制与成功 CAS 清空。 |
| T05 | 1–6 | 原生历史到文件双栏、真实文档/只读、向内行号/补齐映射；编辑器 91 项回归；搜索/复制/块跳转及横纵滚动接入；小窗/大窗可视抽验。 |
| T06 | 1–3 | 真实父对象内核测试；guest 父切换回归：菜单关闭、当前文件继续读取、基准标识及不存在文件清空。 |
| T07 | 1–4 | 原生同路径未暂存/已暂存文档替换；真实 stage/unstage 与版本过期测试；Refresh/Refreshed 和实际文件根路径回归。 |
| T08 | 1–6 | 真实 ZIP 选中文件提交、未选暂存保留、成功草稿清空；helper 依赖阻止、版本校验、index 锁/引用比较发布；刷新超限后保留提交身份。 |
| T09 | 1–5 | 原生 V→m→提交；真实 ZIP 两文件多范围部分提交；helper 保留未选内容/暂存、依赖拒绝与二进制整文件提交。 |
| T10 | 1–4 | 分支内核 4 项测试：签出/创建/改名/安全删除/名称失败；真实菜单制造合并场景；复审确认仅显式菜单写入。 |
| T11 | 1–4 | 真实裸远端 fetch、跟踪签出复用/同名冲突；真实 ZIP 远端到本地；共享工具错误与非阻塞边界。 |
| T12 | 1–4 | 裸远端 upstream 选择/push；实际检出分支写上下文；真实推送失败与重试未增加提交数。 |
| T13 | 1–4 | 真实 ZIP 先选目的地、只提交所选内容一次、失败后独立重推；草稿 CAS/Completed 回归。 |
| T14 | 1–3 | 内核快进/分叉及真实 ZIP 分叉拒绝；HEAD/工作区无隐式 merge/rebase。 |
| T15 | 1–5 | 真实 merge/common-dir 写锁/HEAD 与检出分支核验；同 OID 外部换分支回归；中止/合并所有权核验。 |
| T16 | 1–5 | 原生三栏、中文编辑、Apply/Finish；真实 ZIP 两文件保存/下一文件/双父提交；迟到保存保护与同步输入冻结。 |
| T17 | 1–4 | 5 项真实合并测试：简单/同一行 Unicode 非重叠/竞争保持人工；相邻手改覆盖先红后绿修复；真实 ZIP 自动后继续手改。 |
| T18 | 1–6 | 全量测试、旧原始 ZIP、最终 ZIP 原生重验、Windows 构建重启、隔离提交组合检查；发布版正常配置启动与真实按键验收已通过；提交结果以 Git 历史为准。 |

## 实际命令与结果

- 主仓库 `cargo test --workspace --locked`：成功退出，**793 通过、179 默认忽略、0 失败**。日志 `.scratch/git-plugin/workspace-tests.log`。忽略项不等于通过；本任务需要的 Git 原生/ZIP 测试另行明确运行，其他环境或外部服务测试没有普遍执行。
- 独立插件 `./Build.ps1`：成功退出，**24 项通过**（guest 5、分支 4、合并 5、仓库/提交 10），构建 WASM、静态 CRT Windows helper 和 ZIP。
- `cargo test -p nanobug-plugin-runtime --test session git_plugin:: -- --ignored --nocapture`：实际 ZIP 的引用/历史/差异、选中文件提交两项通过。
- `cargo test -p nanobug-plugin-runtime --test session git_flows:: -- --ignored --nocapture`：实际 ZIP 两条跨切片流程通过：多文件多行提交及失败重推；远端签出/分叉拒绝/自动与手动合并/独立推送。
- `cargo test --bin nanobug native_executable_settings_browse_detect_apply_cancel -- --ignored --nocapture --test-threads=1`：实际 ZIP 设置窗口验收通过。
- `cargo test --bin nanobug native_git_panel_opens_from_leader_without_changing_head -- --ignored --nocapture --test-threads=1`：最终 ZIP **1 项通过，270.94 秒含 4 次可视停留**。实际 Windows GPUI、真实临时仓库、三个 Session，包含 leader、历史/差异、中文 IME、持久草稿、系统粘贴/搜索输入、V/m 选择提交、同路径基准替换和三栏手动合并。
- 原编辑器回归 91 项通过；native 局部回归覆盖冻结后保留编辑状态、关闭缓存、隐藏滚动不持续调度及连续差异行按块跳转。
- 旧原始 Canvas ZIP `test-output/plugin-panel-first-frame-20261114/release/canvas/workspace-panel.zip`：`preserved_workspace_panel_runs_without_recompiling_the_guest --ignored --exact` 通过。原 ZIP 94,667 字节，SHA256 `47473C86F2D03D5F1F484A9C805A2BEE929A9FFAFE3E540A99F309208B3EDF80`；没有重编旧插件来替代兼容验证。
- 主仓库 `./Build.ps1`：成功退出，运行中的便携版正常关闭、替换并重启；`dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe`、`dist/Nanobug-Windows-Preview.zip` 均生成。原生窗口清单确认新进程窗口存在。

依赖 ZIP 的命令使用 `NANOBUG_GIT_PLUGIN_ZIP=C:/Projects/RustProjects/nanobug-git-plugin/dist/nanobug-git-plugin.zip`。最终 ZIP 839,681 字节，SHA256 `A47AA6DEEE5D1C3493B065E210C2AC794E7EF0AE682E73609E5C38A97E8EBDA7`。

## 审查与失败处理

分别进行 Standards 与 Spec 复审。已修复差异身份缺少来源、父比较切换、迟到合并保存覆盖、写入完成但刷新失败的结果表达、实际文件路径/刷新、同 OID 换分支保护、自动动作覆盖手改、隐藏滚动残留、底部裁切、紧凑状态行不可见、原生系统粘贴和搜索/命令输入显示。对内容丢失问题先用真实 helper 复现失败，修复后运行全部合并测试；模糊映射明确拒绝并保留手改。

最终验证曾因原生测试持有 `target/debug/nanobug-plugin-runtime.exe`，另一 cargo 调用无法替换而失败。没有终止用户进程；待该测试结束后顺序重试。编译产物占用与产品逻辑失败分别记录。

可视抽验覆盖小窗口、最大化历史差异、向内行号、低不透明度差异色、完整底部提示、搜索输入、工作区文件树/消息草稿、三栏合并及字符按钮。系统剪贴板测试保存并恢复原内容。没有进行公网认证服务测试；网络失败使用真实本地裸远端拒绝和不可达场景。

## 使用边界

精确选择提交不执行 Git commit hooks；普通合并完成执行 Git commit。文本差异对二进制、非 UTF-8 及超限内容明确报错，整文件提交不依赖文本渲染。详见独立插件 `README.md`、`docs/verification.md` 与[使用指南](Git插件使用指南.md)。

最终 ZIP 的四项 Session 用例顺序重跑全部通过：`cargo test -p nanobug-plugin-runtime --test session git_ -- --ignored --nocapture --test-threads=1`，4/4，83.66 秒，日志 `.scratch/git-plugin/final-session-tests.log`。隔离 HEAD 与主工作区曾共享 Cargo target，导致旧 SDK 缓存被另一副本复用；清理该 SDK 构建缓存后重跑通过，此后隔离副本改用独立 target。

原生局部最终回归 `cargo test --bin nanobug grid::windows::plugin_surface -- --nocapture`：5 通过、2 个既有 Canvas 视觉用例忽略。正式发布版的额外抽验识别出首次异步打开/关闭时 footer 缓存未刷新，已在生产 Session 发布链修复并补验；fixture 的授权路径已改为与原生启动一致的 canonical 路径，并通过第二 Session/不同项目 ID 的持久化验证。

发布版真实按键补验：重新运行根目录 `./Build.ps1` 成功（日志 `.scratch/git-plugin/windows-build-final.log`）。通过 `examples/git_plugin_setup.rs` 准备隔离 profile 与两个真实项目，使用正常 `dist/Nanobug.exe --plugin-profile ...` 启动。规范路径授权持久化后，实际 `<leader>gg` 首开显示当前三级分支与底部快捷键；Enter 打开历史/详情，点击文件只选择、Enter 才加载；180 行中文长差异中已观察浅黄修改、红色删除、左侧无虚构行号的补齐、纵向同步及仅左侧横移。Esc 立即返回历史；覆盖面板中 Alt+F4 正常关闭隔离窗口。用户普通配置未被验收工具改写。

生产订阅路径原生回归最终通过（26.41 秒），包括不借助下一按键刷新时的首开快捷键栏、关闭恢复普通状态栏以及 Alt+F4 不被插件吞掉。新增历史四列独立裁剪已通过原生及发布版验证，避免长引用挤掉作者与时间。


## 最终交付验证

18 张工单已完成实施与对应验证，80 项本地 AC 已更新。最终历史四列实际发布版截图确认长引用不会挤掉提交者或时间，更多历史在可继续分页时显示 L 提示；最终原生完整流程通过 29.07 秒，四个独立 label 的绘制断言通过。SDK 列预算/权重边界、资源计数及 8–160 格列宽回归通过。

仅本次 Git 增量构成的隔离 HEAD 候选：独立 target 的完整 workspace suite **727 通过、165 忽略、0 失败**；数量不同是因为没有引入原工作区的其他功能改动。可执行设置 1 项及真实 ZIP Session 4 项另外通过。最后列扩展补跑 SDK 6 项、宿主库 306 项及原生局部 5 项；最终 ZIP 跨切片结果随候选验证记录归档。候选检查不依赖未提交的 Image、Markdown、终端、安装器或 Rules 改动。

最终根目录 Build.ps1 成功，正常关闭、替换并重启本 checkout 的原运行实例。产物大小：Nanobug.exe 86,097,408 字节，nanobug-plugin-runtime.exe 53,740,544 字节，Nanobug-Windows-Preview.zip 47,577,454 字节。Git ZIP 839,681 字节，SHA256 `A47AA6DEEE5D1C3493B065E210C2AC794E7EF0AE682E73609E5C38A97E8EBDA7`。正式发布版、最终插件、隔离配置及真实仓库一起验证；验收结束后关闭隔离窗口，普通窗口保留。

最终归档仅清理源码与打包文本的末尾空行后重新打包；与功能验收包逐项比较，WASM 与 Windows helper 的字节及 SHA256 完全一致，仅 detect.js 与 nanobug-plugin.toml 各删除一个末尾换行。上述运行结果对应同一份功能二进制。

## 提交历史内嵌详情修正（Git 0.1.1）

用户复核设计图后指出，原实现将摘要和差异直接排在右侧，没有保持“历史列表内部的详情子窗口”。本次明确修正 D04/A05：外层历史框、对齐四列表头和当前提交行持续显示，下方展开内框；内框按 1:2:2 分配文件/完整消息列及两侧差异，左列内部为 2:1。边框与内容之间保留内距，复用原生列表和 Vim 窗口。加载期间先聚焦已经存在的摘要，Esc 可立即收起；迟到回复不抢回焦点。

- guest 新回归先复现缺失外框、加载焦点不存在，再分别修复。独立插件 `./Build.ps1` 的 25 项测试通过，生成 0.1.1 ZIP。
- SDK 8 项、原生局部 5 项、资源计数 2 项通过；极小尺寸回归覆盖 81 种宽高组合，固定表头与正文共用列宽和命中几何。
- 仅本轮改动的隔离 HEAD 候选执行完整 `cargo test --workspace --locked`：734 通过、165 忽略、0 失败。日志位于本机 `C:/Users/Tmiracle/.codex/work/git-history-nesting-workspace-tests.log`，未借用主工作区其他功能的未提交代码。
- 实际 ZIP 原生完整流程：1 通过、0 失败，32.49 秒。49 个真实提交的列表滚动到底后展开，核对四列表头实际绘制、表头点击不误选、两层边框与子区域内距、左列上下分区、双栏等宽全高；Esc 后选中项、滚动当前位置及目标位置恢复。既有 IME、部分提交和三栏合并流程同时通过。日志 `.scratch/git-plugin/nested-history-native.log`。

Spec 审查发现的加载中 Esc 焦点缺口已修复并通过复核。Standards 审查要求新布局使用新实验契约，防止旧宿主到运行时才遇到未知字段；此次交付同时补齐该兼容门禁。

最终包声明 `native-panel-2026-12-01-2`，新版宿主接受版本 1/2，旧宿主拒绝版本 2，未知版本拒绝。实际 Manifest 兼容矩阵先红后绿；隔离候选的矩阵测试 1 项通过。最终契约 2 ZIP 在同一隔离候选重跑上述原生完整流程，1 通过、0 失败，31.81 秒；日志 `C:/Users/Tmiracle/.codex/work/git-history-nesting-20261202/test-output/nested-history-final/`。Spec 与 Standards 最终复核均无待修问题。

根目录 `./Build.ps1` 成功完成并正常替换、重启原运行实例。最终产物：`Nanobug.exe` 86,249,472 字节、`nanobug-plugin-runtime.exe` 53,755,904 字节、`Nanobug-Windows-Preview.zip` 47,638,094 字节。Git 0.1.1 ZIP 为 840,262 字节，SHA256 `59421676AE08984CBBCD4FF689660D697E01C0D4B3269397BA638FB803A416C6`。

通过当前便携版的插件管理器将 Git 0.1.0 更新为 0.1.1，界面显示安装成功且无需新增权限。随后在用户当前 nanobug 项目实际执行 `<leader>gg`、分支 Enter、提交 Enter、文件选择及 Enter、Esc，观察到外层历史框及四列表头保留、当前提交行下内嵌详情、文件/消息上下分区和全高双栏差异；左侧新版本行号朝右，新增文本使用低不透明度绿色背景。Esc 返回原提交位置。原有其他工作区修改未纳入本次提交。

## 折叠侧栏保留窗口样式（Git 0.1.2）

按最新确认，左侧折叠区保留标题和上下边框，正文高度为 0。插件将折叠高度改为两行，宿主在聚焦后跳过普通折叠窗口的正文命中，避免点击标题改变隐藏草稿光标；两行 Inline 内容的交互保持原行为。

- 旧 0.1.1 ZIP 的真实原生回归先复现标签窗口高度为 1；失败日志 `test-output/collapsed-sidebar/native-red.log`。新 0.1.2 ZIP 完整流程 1 通过、0 失败，33.86 秒，覆盖零正文几何、标题/下边框展开、隐藏光标与草稿光标保留，并复验历史内嵌详情、IME、部分提交和合并。日志 `C:/Users/Tmiracle/.codex/work/git-collapsed-sidebar-native-green.log`。
- 隔离候选执行 `cargo test --workspace --locked`：735 通过、165 默认忽略、0 失败；独立插件 `./Build.ps1`：25 通过。Standards 与 Spec 静态复核均为 0 项发现。
- 根目录 `./Build.ps1` 成功，正常替换并重启便携版；三个产物均存在。通过当前插件管理器安装 Git 0.1.2，无新增权限；实际 `<leader>gg` 窗口中已观察到折叠区的完整标题边框、底边框及空正文。

Git ZIP 为 840,469 字节，SHA256 `F0B23A3281DC5D1573AA70353EF6631D0B071116FE21F5FAB6520AD993776EDB`。本轮不包含原工作区其他功能改动。

## 改动文件树复用资源管理器样式（Git 0.1.3）

历史及工作区改动文件树通过 `Row.file` 提供真实路径与独立装饰信息，复用宿主 `GridTree`、`GridFileRow` 的连接线、目录和文件类型图标、选中背景及长文件名省略。状态、checkbox、部分改动数量位于右侧，保持原有行身份、展开、选择、差异加载和滚动。路径仅用于绘制，不新增文件系统读取。新契约 3 接受旧契约 1/2；旧宿主拒绝新契约，文本预算与资源计费同时覆盖元数据。

- 独立插件 `./Build.ps1`：26 项测试通过，生成最终 0.1.3 ZIP。最终隔离候选 `cargo test --workspace --locked`：740 通过、166 默认忽略、0 失败；日志 `C:/Users/Tmiracle/.codex/work/git-file-tree-full-tests-final.log`。
- Standards 审查无待修问题。Spec 审查指出窄窗固定预留文件名宽度会挤掉状态，新增实际 Frame 回归先红后绿；改为优先保留状态及数量，再裁剪文件名。修正后隔离候选 `file_tree::tests` 3/3 通过，覆盖与真实 Explorer 的展开/折叠、窄宽/正常宽、选中及菜单变暗比较，18 格中文数量完整显示和 8 格标记互不重叠。Spec 复核已闭环。
- 最终实际 ZIP 的原生完整流程 1/1 通过，31.21 秒，核对历史、未暂存、部分勾选和已暂存行的路径及独立保留层标签，并复验原有历史内嵌、折叠侧栏、IME、选择提交和三栏合并。日志 `C:/Users/Tmiracle/.codex/work/git-file-tree-native-final.log`。
- 实际窗口核对同时发现既有焦点恢复缺口：点击项目 tab 后点回原生面板未恢复键盘归属。真实 ZIP 回归先在此处失败（6.87 秒），随后在原生点击入口恢复插件输入归属和 GPUI 焦点；上述最终流程额外验证点击离开/返回及 Tab、Shift-Tab、Enter。Standards 与 Spec 增量复审均无待修问题。
- 真实项目的完整工作树曾耗尽原 6M UI 执行预算。目录构造改为一次排序、公共祖先复用，保持全部文件、原顺序、行 ID 和折叠语义。新增真实 ZIP/WASM 运行时回归使用 200 个文件、245 行；旧包在进入工作树时失败（12.76 秒），新包打开、接收快照、切换、选择及 Esc 全部通过（9.89 秒），预算未调整。日志位于 `test-output/git-file-tree-fuel-20261202/`；默认运行忽略此依赖显式 ZIP 的用例。排序、折叠、中文路径测试与 Standards 增量复审通过。
- 最终根目录 `./Build.ps1` 成功退出，正常关闭、替换并重启当前便携版。产物大小：`Nanobug.exe` 86,239,744 字节，`nanobug-plugin-runtime.exe` 53,765,120 字节，`Nanobug-Windows-Preview.zip` 47,625,907 字节。

通过当前便携版的插件管理器安装最终 0.1.3 ZIP，无新增权限。实际项目的 177 个改动文件完整打开，观察到与资源管理器一致的目录连接线、图标、缩进、选中背景及长文件名省略，右侧状态和 checkbox 独立显示；点击文件并按 `j` 可正常移动选择，未触发暂存或业务提交。

Git ZIP 为 844,202 字节，SHA256 `D7F906EBC0AF849242466637D25ACF57DB172856ECCA2928E9B940697620A329`。原工作区其他功能修改保持独立。

补充限制：上述测试通过不代表任意大小的差异都已验收。最终实际窗口打开 `fbd4866` 中 `plugins/sdk/src/panel.rs` 的差异时停留在读取状态，后续 Esc 请求也失败。只读 helper/WASM 重放确认该响应为 105,487 字节、747 个显示行；本轮目录构造优化前的 0.1.3 包和最终包均在原 UI 通道耗尽 fuel，使用业务通道的诊断重放均通过。因此已排除本轮线性目录优化导致此问题，但未据此声称 0.1.2 无回归。该较大差异预览限制尚未修复，未提高运行预算；通过禁用后重新启用插件恢复会话，并保留可浏览的改动文件树。

## 原生 Git 面板接入共享光标

原生面板通过 `cursor.rs` 提供逻辑光标、所属绘制层和独立滚动视口，由 Workspace 复用已有动画、文字覆盖着色、主题和裁剪。分支、历史、文件树及菜单使用半格导航光标；差异和提交文本保持 Vim 模式光标。菜单、正文、折叠标题与底栏各自持有光标空间，纵横滚动使用原滚动位移同步。失焦后隐藏；只有对齐占位且无真实文本的一侧不生成虚构的编辑光标。此次不修改 SDK 契约或插件 ZIP。

- 三项原生接口回归先红后绿，覆盖列表/文件树选中行、滚动后隐藏与恢复、菜单接管/返回、折叠标题与零尺寸。
- 真实 ZIP 回归先复现列表仍走旧输入框的光标空间（15.44 秒），修复后通过。Spec 审查另发现既有原生按键入口吞掉 F6；真实 ZIP 先红（16.24 秒），修复后正反向切换复用 `cycle_cursor_effect`，长按及输入法预编辑不重复或误切换。
- 最终实际 ZIP 原生完整流程 1/1 通过，37.52 秒；实际绘制像素覆盖分支、滚动后的历史、文件树、左右有内容差异及菜单，另核对提交插入光标、空父版本隐藏、失焦隐藏、F6 状态保持和中文预编辑。日志 `test-output/git-cursor-workspace-baseline/final-green.log`。
- 仅本轮增量的隔离候选执行 `cargo test --workspace --locked`，743 通过、166 默认忽略、0 失败；日志 `C:/Users/Tmiracle/.codex/work/git-native-cursor-full-tests.log`。Standards 和 Spec 最终复核无待修发现。
- 根目录 `./Build.ps1` 成功，正常关闭、替换并重启便携版。产物大小：`Nanobug.exe` 86,235,648 字节、`nanobug-plugin-runtime.exe` 53,765,120 字节、`Nanobug-Windows-Preview.zip` 47,637,925 字节。日志 `C:/Users/Tmiracle/.codex/work/git-native-cursor-build.log`。

原工作区 162 个范围外文件的哈希保持不变；两个已有未提交改动的工作区适配文件只移植本轮增量，源码组织文档只追加光标职责。已有 Git 0.1.3 安装包保持不变，较大差异预览的既有 UI fuel 限制仍按上节记录。

## Git 窗口间距与编辑器一致

原生面板复用编辑器窗口的布局间距：横向分配先预留一列，纵向保留原网格行数，描边通过同一像素偏移维持相等净空。已有公式与常量提升到 `grid/render/pane_geometry.rs`，编辑器和原生面板共享；Inline、按钮、紧凑状态文本不参与窗口邻接。历史内嵌 Frame 的两格内距、折叠侧栏两行边框和零行正文保持原结构。

Spec 审查发现边框移动后折叠标题光标需要同步，已让 caret 与实际像素 clip 共用 `collapsed_title_clip`，并将工作区光标裁剪接到该结果。中间折叠窗格的标题上移与正文高度已有验证；Standards 与 Spec 最终复核无待修问题。两份工作区已有未提交内容仅移植本轮接口增量，其余旧修改保持独立。

- 原生局部 12 项通过，包含极小尺寸嵌套边界和折叠标题光标。
- 隔离候选完整 `cargo test --workspace --locked`：743 通过、166 默认忽略、0 失败；日志 `C:/Users/Tmiracle/.codex/work/git-window-spacing-full-tests-final.log`。共享几何沿用原编辑器的多字号净空回归。
- 最终真实 ZIP 原生完整流程 1/1 通过，36.45 秒，核对历史/工作区文件列与双栏之间各一列、竖向连续网格、两行折叠、原光标与交互；日志 `C:/Users/Tmiracle/.codex/work/git-window-spacing-native-verified.log`。插件仍为原 0.1.3 ZIP，不涉及契约或业务更改。
- 根目录 `./Build.ps1` 成功并正常替换、重启便携版；最终 `Nanobug.exe` 86,277,120 字节，`nanobug-plugin-runtime.exe` 53,765,120 字节，`Nanobug-Windows-Preview.zip` 47,652,766 字节。日志 `C:/Users/Tmiracle/.codex/work/git-window-spacing-build-final.log`。

## 2026-12-02：紧凑提交窗口与应用背景

提交窗口首次打开后保持展开，总高度最多 12 行（含边框及按钮），与最后展开的一个标签或分支列表共存。提交和提交并推送按钮位于外框内部右下角；正文独立滚动，标题点击只切换焦点而不移动正文光标。

SDK 契约升级至 `native-panel-2026-12-01-4`，新增 `Layout::PaneWithFooter`，宿主兼容旧版本 1–3。Git 插件更新为 0.1.4。Git 面板移除专用背景填色，沿用应用材质，并停止绘制被覆盖的编辑器、文件管理器、预览及补全内容。

验证：
- 独立 Git 插件完整测试 27 通过，WASM/helper/ZIP 构建成功。ZIP 843,750 字节，SHA256 `9EF2A593AE0F40A8A910702593FCA7F8C5A9CD84600E28B257F96AEC217D4677`。
- 仅本轮改动组成的隔离宿主候选完整 workspace suite 745 通过、167 忽略、0 失败。日志 `C:/Users/Tmiracle/.codex/work/git-commit-layout-full-tests-final.log`。
- 真实 ZIP 原生界面回归 1 通过，覆盖双窗口共存、框内按钮、草稿输入/光标恢复及实际选择性提交。日志 `C:/Users/Tmiracle/.codex/work/git-commit-layout-native-final.log`。
- 独立原生像素回归 1 通过，验证背景沿用应用材质且不透出底层内容。日志 `C:/Users/Tmiracle/.codex/work/git-commit-layout-background-native-fixed.log`。
- Standards 与 Spec 并行审查均无剩余发现。既有 Image 与其他工作区改动保留，候选未混入这些改动。
- 根目录 `./Build.ps1` 成功，正常关闭、替换并重启便携版。最终产物：`Nanobug.exe` 86,317,056 字节、`nanobug-plugin-runtime.exe` 53,775,872 字节、`Nanobug-Windows-Preview.zip` 47,671,624 字节。日志 `C:/Users/Tmiracle/.codex/work/git-commit-layout-host-build-final.log`。

当前便携版通过插件管理器安装 Git 0.1.4，界面确认无需新增权限并显示安装成功。实际打开提交模式，观察到本地分支与 12 行提交框共存、按钮位于框内右下角、应用背景贯通且不透出底层 Image 预览。
