# Git 菜单与差异编辑验收记录

> **2026-12-07 复核：未通过完整验收。** 以下保留 0.1.43 的原执行记录；当前 0.1.44 实跑存在回归，部分旧测试断言与新契约脱节，危险写操作等主流程覆盖仍不足。最新结果、逐单缺口和原始失败日志见 [两套方案工单测试复核](Git两套方案工单测试复核.md)，不能继续将本记录理解为所有 AC 已通过。

本记录对应 [完整规格](Git菜单与差异编辑完整改造规格.md)、[33 张执行工单](tickets/git-menu-diff/README.md) 和 [US01–US90 / T01–T32 映射](Git菜单与差异编辑工单拆分方案.md)。功能已实施；自动验证、实际窗口观察和未覆盖的人工设备项分别列出，不能把 helper 测试当成每个菜单动作都做过人工点击。

## 交付边界

- 宿主提供公共 `GridMenu`：本地键鼠导航、延迟悬停、旁侧子菜单、按可用空间翻转、长菜单平滑滚动、禁用理由、固定目标及关闭后的焦点恢复。现有 Vim 菜单和 Git 共用该组件。
- Git 0.1.43 按当前本地分支、其他本地分支、远程分支及标签区分菜单；提交菜单支持稳定 ID 多选。新契约为 `native-panel-2026-12-06-2`，旧扁平菜单与旧包仍有兼容路径。
- 本地比较绑定宿主同一份文档，支持编辑、块替换/追加、撤销和保存。历史及索引快照只读；缺失文件、图片、二进制用文件级计划处理，不把空文本当作删除文件。
- Git 写操作使用固定 OID、仓库身份、保存屏障和不可重放计划。Shelf 与 Stash 使用不同的真实材料；中断后的 sequencer、恢复引用、推送 lease 与原始备份按操作分别保留。
- 提示走 GridToast；插件 UI 继续使用既有布局、公共 GridTree、共享语法服务和统一 UI 更新通道。

## 功能证据索引

下表的插件路径以相邻的 `nanobug-git-plugin` 仓库为根。逐单的场景和早期红绿结果保留在工单正文；本表补最终联合证据。

| 工单 | 交付和主要验证入口 |
| --- | --- |
| 01 | 公共级联菜单；宿主 `grid::workspace::vim_menu::tests` 原生键鼠、悬停、翻转、外部点击及模式回归 |
| 02–03 | 固定菜单目标和历史多选；插件 `guest::tests::menus`、宿主 `native_panel::selection`、实际 ZIP 原生 `git_menu_test` |
| 04 | 签出及保存屏障；`tests/branches.rs` 固定引用/计划重放、宿主 `repository_save`，原生脏文档签出及操作期间 q 隐藏 |
| 05–06 | 引用创建/重命名、删除/恢复；真实 helper 的中文名称、已占用分支、保护规则、远程 lease 和恢复碰撞测试 |
| 07–09 | 定向提交范围、完整修订树及关系导航；`branch_range_is_directional_and_cannot_escape_its_immutable_bounds`、`revision_tree_reads_only_requested_directory_and_exact_blob`、`related_navigation_uses_real_parents_and_children`；guest 缓存和返回锚点测试 |
| 10 | 补丁聚合和编码；`selected_patch_compounds_gaps_applies_and_honors_export_options` 实际应用补丁，验证间隔提交、反向、基准路径、编码和不覆盖文件 |
| 11–12 | 宿主共享编辑与箭头；`native_panel::binding`、`native_panel::hunks`，实际 ZIP `verify_shared_local_comparison` 覆盖原生输入、共享撤销、保存、q 重开 |
| 13 | 缺失/二进制/图片；真实 helper `binary_and_deleted_comparisons_prepare_exact_host_file_operations`、宿主 `fixed_binary_file_plan_preserves_original_and_refuses_stale_bytes`，现有图片解码和原生删除文件流程 |
| 14 | 编辑投影合并、折叠滚动；宿主后台投影测试、5 万行原生快速滚轮测试，性能数据见下文 |
| 15 | 比较页和草稿恢复；guest persistence、宿主 recovery/共享文档测试、实际 ZIP q 重开、便携版正常重启后的页面观察 |
| 16–17 | Smart Checkout 两策略；真实 helper 的部分暂存、未跟踪二进制、已有用户 Stash、独立 Shelf、冲突与新进程恢复 |
| 18–21 | 合并、变基、签出后变基、两种更新；`tests/merge.rs` 的真实 sequencer 及 Stash/Shelf × rebase/update-merge/update-rebase 交叉矩阵，每次请求由新 helper 执行 |
| 22–24 | 固定推送、四种 Reset、Undo Commit；`tests/branches.rs` 的 bare 远程 lease、HEAD/index/worktree 区别、持久改动集和过期计划拒绝 |
| 25–26 | Cherry-pick / Revert；批量排序、合并父侧、冲突后继续/跳过/中止、还原逐项确认、未选文件保持暂存、HEAD 相同但外部切分支的拒绝测试 |
| 27–31 | 交互式变基、改消息、Drop、Squash、Fixup/Squash Into；`tests/rewrite.rs` 真实 Git 历史/树/OID 映射，根提交、非相邻成员、edit 停点及未选本地改动保留 |
| 32 | 新工作树；`worktree_create_reviews_occupied_branch_and_never_overwrites_nonempty_directory`，guest 内置目录选择/新项目请求及宿主来源/权限校验 |
| 33 | 完整套件、真实 ZIP 安装链、旧包兼容、复杂仓库浏览、性能、权限续调用和发布产物核验 |

## 最终验证

宿主完整工作区 `cargo test --workspace --locked --offline`：1187 通过，267 项原声明忽略，0 失败。日志 `target/git-menu-workspace-final.log`。忽略的原生/真实 ZIP 用例中，本任务需要的另行执行如下，并非全部 267 项都运行过。

- `native_git_panel_opens_from_leader_without_changing_head`：原记录通过，44.77 秒；真实 ZIP → 隔离安装 → Workspace 原生输入 → Session → 临时仓库。覆盖原有部分提交/冲突/删除文件、引用导航、焦点及折叠。日志 `target/git-menu-final-native_git_panel_opens_from_leader_without_changing_head.{log,err}`。本轮纠正证据归属：菜单/剪贴板、多选、签出保存屏障和共享编辑/撤销/保存由独立的 `native_git_pointer_navigation_survives_cross_pane_clicks` 调用验证，不由此用例执行；其本轮当前包结果为通过，见复核记录。
- 六项原生 Vim/菜单回归：通过，2.82 秒，日志 `target/git-menu-native_vim_.log`。先前 `git-menu-cascade-final.log` 是修复前的失败，不作为通过证据。
- 实际 ZIP 本地比较续调用：通过，5.66 秒，日志 `target/git-menu-final-continuation.log`。
- 后台请求不可借用稍后用户请求的权限、预算耗尽停止、关闭时排空已派发写入：相关真实 Session 回归通过；日志 `git-menu-service-security.log`、`git-menu-drain-regression.log` 及完整工作区日志。
- 独立候选索引导出后，宿主 `cargo check --workspace --locked --offline` 通过，插件完整测试通过；日志 `target/git-menu-candidate-host-check.log` 与插件 `target/git-menu-candidate-tests.log`。候选检查不依赖工作区里未纳入提交的无关修改。

独立插件最终 `./Build.ps1`：206 通过、1 项原声明忽略、0 失败，WASM、Windows helper 和 ZIP 生成成功，日志 `nanobug-git-plugin/target/git-menu-authority-release-final.log`。最后授权修复也在独立候选树上通过 4 项定向回归，日志 `git-menu-candidate-authority.log`。

### 文件通知授权缺陷

实际窗口发现菜单操作附近出现 `Native tools require an explicit command for a permitted module`。带操作标识的临时诊断及真实 ZIP 测试确认：失败请求是被动 `FilesChanged` 触发的 `check`，菜单适用性查询正常。宿主没有授予文件通知原生工具执行权，拒绝行为正确。

修复在 guest 合并刷新入口：通知仅置失效标志；下一次 `Command` / `Ui`，或已知成功请求的有效回调再刷新。未知/拒绝回调及 Layout 不重新发起 Git，避免请求丢弃、错误循环和额外刷新。打开面板仍先显示缓存，在该用户命令的后台回调中检查变化。宿主权限门禁未放宽，临时诊断前缀不进入最终包。

红灯：`target/git-menu-authority-session-release-red.log` 重现精确权限错误；插件两个通知回归也先失败。未优化 debug 运行时曾在包编译阶段超过 30 秒，此失败单独保留，真实 ZIP 验收使用随便携版交付的发布运行时，不把该超时混作业务失败。

绿灯：`installed_git_file_invalidation_waits_for_authorized_refresh` 使用最终 ZIP，通过，6.57 秒，日志 `target/git-menu-authority-session-green.log`。断言通知后无错误提示、下一次菜单操作更新到磁盘新增文件、菜单仍在、草稿保留、HEAD 不变；最终宿主权限和规格两轴增量复核均无阻断项。

### 兼容与真实窗口

- 原有已安装 0.1.42 的文件逐字节重新归档，未重新编译旧 guest；真实 Session 浏览/历史/差异通过，4.23 秒，HEAD 不变。记录 `test-output/git-menu-original-0.1.42-files.json`，日志 `target/git-menu-original-package.log`。这是原已安装文件重建的 ZIP，不声称找回了原始压缩包。
- 不支持新增契约的组合由协商校验明确拒绝/保留旧能力，不静默解析新结构。对应 SDK/模型测试包含在完整套件中。
- libgit2 实窗核对标签、本地及远程分支、复杂拓扑；当前分支 m 菜单、上游级联、远程与标签右键、底部提交长菜单及边缘翻转可见。正常退出重启恢复引用选择、历史和远程分支滚动位置；未在 libgit2 执行签出或其他仓库写操作。

## 性能与测量边界

| 场景 | 实测结果 | 测量范围 |
| --- | --- | --- |
| 600 次历史移动：100 / 20,000 条 | 9.2914 / 9.2147 ms；每次 6795 字节 | guest 事件；复用历史 Arc，不是 GPU 帧率 |
| 20,000 行中文，连续 50 次编辑 | 2 次后台投影；输入合计 25.72 ms | 宿主编辑/投影接缝；旧结果不得覆盖新文档 |
| 同一投影 120 次换向滚动 | 8.04 ms；没有额外差异计算 | 宿主滚动状态推进 |
| 50,000 行折叠差异，原生快速滚轮 | 派发 P50/P95/P99：4.439 / 5.409 / 6.064 ms | 可见窗口的原生事件路径；4.65 秒用例通过 |
| 上述用例 103 个逐帧回调 | 间隔 P50/P95：41.019 / 45.312 ms | debug 测试事件/绘制泵，不能据此宣称稳定 60 FPS |
| libgit2 16,534 个提交，100 条/页 | 全历史 51.476 s；最慢页 373.602 ms；缓存恢复 1.7553 s | 真实 Session/helper，不清空已显示数据；HEAD/status 不变 |

原生 920×580、缩放 1.5、字符格 9.333×21.333；四次预热后各 40 次输入/像素回读：

| 场景 | 首次输入到回读 ms | 热态回读 P50/P95 ms | 事件派发 P50/P95 ms |
| --- | ---: | ---: | ---: |
| Explorer | 64.0283 | 64.5105 / 70.0684 | 1.1853 / 1.7729 |
| Settings | 65.7701 | 64.9683 / 80.4705 | 1.0067 / 1.4481 |
| Comparison | 64.1553 | 64.9783 / 72.4768 | 1.8039 / 2.5680 |
| Checkbox | 67.8495 | 64.6877 / 69.3649 | 0.7489 / 0.9347 |

回读包含等待与像素扫描开销，是该测试链的观测时间，不能解释为 GPU Present 或显示器扫描延迟。数据在 `test-output/unified-ui/native-timing.json`。进程工作集峰值：完整原生 Git 296,079,360 字节；折叠滚轮 196,120,576 字节；四场景基线 185,536,512 字节；不是整机内存或所有进程合计。测量日志 `target/git-menu-final-native-resources.log` 保留了此前失败的测试尝试，最终各 exit=0 行为通过结果。

## 固定 IDEA 行为依据

本轮将关键未决行为核对到 Community 提交 `b59090240d7d1f187faeb625d08e58a1e4c6ec4a`：

- [交互式变基起点](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/plugins/git4idea/backend/src/rebase/interactive/GitInteractiveRebaseUsingLog.kt#L104-L135)：包含所选提交，取其父作为上游，根提交走 root。
- [Fixup/Squash Into](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/plugins/git4idea/backend/src/rebase/GitAutoSquashCommitAction.kt#L28-L70)：从本地改动补入一个旧提交，与压缩已选提交集合分别实现。
- [工作树占用处理](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/plugins/git4idea/backend/src/workingTrees/GitCreateWorkingTreeService.kt#L421-L436)：显式 Create Anyway 审阅，不默认强制复用已占用分支。
- [本地分支重命名](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/plugins/git4idea/backend/src/actions/branch/GitRenameBranchAction.kt#L14-L35)：当前 main 可以重命名，不能把删除/重写保护误用于全部分支动作；其他工作树占用仍检查。

## 未覆盖的人工设备项

已运行自动原生鼠标/滚轮输入、中文文本和布局缩放测试，也观察了真实窗口；没有实际用物理触控板连续操作，没有完成中文输入法候选框的人工选词上屏矩阵，也没有逐个菜单动作进行人工点击。T06/T31 的人工 IME 部分、T14/T29 的物理触控板部分及多显示器 DPI 切换不标记为已人工验收。Windows 结果不外推为 macOS/Linux 实机验证。

## 安装与产物

根目录 `./Build.ps1` 成功生成三个便携版产物，日志 `target/git-menu-portable-final.log`。最后一次宿主构建后仅追加测试及验收文档；生产代码未变。

通过便携版 `Nanobug.exe --install-plugin <ZIP> --install-report <receipt>` 安装最终 Git 0.1.43，回执 `test-output/git-menu-authority-fixed-install.json` 为 installed=1、failed=0。正常关闭旧窗口后启动新版，安装索引的摘要与最终 ZIP 一致，`pending_takeover` 已清除。

| 产物 | 字节数 | SHA256 |
| --- | ---: | --- |
| `nanobug/dist/Nanobug.exe` | 93751808 | `D429CA7D4F4268AB5786597D01BF131679AE377C3E3F2E23EAACD2DC5FFD0717` |
| `nanobug/dist/nanobug-plugin-runtime.exe` | 55371264 | `089CE89D1C176621CD8C82B50255B523339A9572A252F028A1E2491B677E297A` |
| `nanobug/dist/Nanobug-Windows-Preview.zip` | 50803455 | `E95B8FF53430D39C1558F338B48BDC37B0C2D9E6A968F0DA2B8C367F2750799E` |
| `nanobug-git-plugin/dist/nanobug-git-plugin.zip` | 2029209 | `8B908FB0C016A6025493D31EED9E16D7B54A0D50AA81C8D1B75FD6A4F20CDF05` |

## 用户个人测试仓库

按用户追加要求创建私有仓库 [T-miracle/nanobug-git-test](https://github.com/T-miracle/nanobug-git-test)，本地 `C:/Projects/TestProjects/nanobug-git-test`。全部为新生成的 Rust、Markdown、文本及二进制夹具，不复制开发仓库或第三方项目源码。`origin` 的读取和推送地址均指向该个人仓库。

初始化并推送 21 个提交、10 个分支、4 个标签；含四次非快进合并、两个未合并特性分支、两条冲突分支、专用 `codex/smoke/push-check`、3 万行折叠差异、中文路径、重命名及删除历史。`git fsck --full` 通过，初始化后工作区干净。日志 `test-output/git-menu-private-fixture.log`。

后续真实网络写入测试仅使用该仓库；原有自动测试仍使用本机临时仓库与 bare 远程；libgit2 只读。新项目已在最终便携版打开，默认项目执行权限关闭时，Git 面板准确提示权限限制；不把空面板当成请求链故障。
