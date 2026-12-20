# Git 历史功能完善执行记录

> **2026-12-07 复核：未通过完整验收。** 本文保留原实施与测试记录。本轮当前包在 libgit2 完整分页、恢复后引用刷新等流程失败，GH07 存在不稳定失败；若干工单的实际断言不足以支持全部 AC 已覆盖。最新结论见 [两套方案工单测试复核](Git两套方案工单测试复核.md)，下文原“29/29”“无剩余 P1/P2”等结论不能代表本轮状态。

依据 [正式工单方案](Git历史功能完善工单拆分方案.md) 执行 GH01–GH25。主验收入口为实际 Git ZIP → 隔离安装 → Workspace 原生输入 → Session → 真实 Git 仓库 → 视图及仓库状态。构建、单元测试和实际窗口观察分别记录，不相互替代。

## 基线及交付范围

- 宿主 `main`，基线 `56c002faf5c6a02d0228811fd15e4c233770b2a3`；插件 `codex/git-plugin`，基线 `390f26f6b6ec21ae19990b222986cf0f8ff736e8`。
- 插件升级至 **0.1.44**，宿主能力契约 `native-panel-2026-12-07-1`。保留并运行 **0.1.43 原始 ZIP**，不以重新编译的旧源码代替兼容验证。
- 插件开始时已有七个文件修改，原始补丁及文件备份于本机临时目录 `nanobug-history-gh-20261207`。本批提交排除旧改动；实际安装包保留已有功能，另导出 index 候选树验证本批提交独立可构建、可测试。
- 写操作仅使用临时真实仓库。libgit2 仅作只读样本，未向任何远端推送；未代替用户开启 `T-miracle/nanobug-git-test` 的项目执行权限。

## 逐单交付与证据

下表测试名省略 `native_git_history_` 前缀，定义在 [原生历史回归](../crates/nanobug/src/grid/workspace/plugins/git_history_test.rs)。最终日志为 `test-output/final-native_git_history_<名称>.out`。102 项工单验收按所属行及公共验证交叉核对；人工范围限制单独列出。

| 工单 | 交付行为 | 最终原生证据 |
| --- | --- | --- |
| GH01 | 真实父数判型、默认淡化及切换、首提交空树比较 | `classifies_and_dims_merges` |
| GH02 | 全引用范围、冻结查询起点、增量分页去重 | `all_references_freezes_page_roots` |
| GH03 | 多分支草稿、取消及应用并集 | `multiple_branches_apply_and_cancel` |
| GH04 | Unicode 完整消息、正则及大小写、筛选省略语义 | `searches_full_messages` |
| GH05 | 多作者 OR、条件 AND、UTC 提交时间闭区间 | `combines_authors_and_commit_dates` |
| GH06 | 编辑器／文件树／Git 文件菜单入口，删除及特殊路径 | `uses_focused_file_context`、`deleted_literal_file_returns_to_detail` |
| GH07 | 多路径并集、递归目录、项目根范围 | `multiple_paths_and_root_scope` |
| GH08 | 哈希／分支／标签定位、同名候选、深页直接跳转及返回 | `locates_revision_and_restores_query`、`jumps_to_deep_page_without_loading_prefix` |
| GH09 | 拓扑／提交时间排序与选中身份恢复 | `changes_graph_order` |
| GH10 | 第一父链／隐藏合并、真实父关系、浅克隆边界 | `simplifies_without_rewriting_parents`、`marks_shallow_boundary` |
| GH11 | 连续改名及旧新路径比较，复制／重建独立历史 | `follows_renames_and_reads_both_paths`；真实 Git helper 边界测试 |
| GH12 | 真实父子导航、筛选外确认／取消、返回 | `parent_navigation_restores_filter` |
| GH13 | 固定非祖先基准 A/B、交换方向及只读比较 | `compares_fixed_nonancestor_endpoints` |
| GH14 | 共享未保存 Document，本地编辑／撤销同步，进入不写盘 | `compares_unsaved_file_without_saving` |
| GH15 | 完整修订树及只读预览，忽略工作区同名文件 | `revision_tree_returns_to_query` |
| GH16 | 按真实父提交分组，按选定父读取版本 | `groups_actual_merge_parents` |
| GH17 | 父对及最终合并结果的只读三栏审阅 | `reviews_actual_three_parent_result` |
| GH18 | 当前行／物理选区的行历史 | `tracks_selected_source_lines` |
| GH19 | 未保存选区映射到 Git 源行，不隐式保存 | `maps_unsaved_source_lines` |
| GH20 | 行旁 Blame、精确文档版本绑定、未提交标记与失效 | `blame_annotates_exact_unsaved_document` |
| GH21 | Blame → 提交差异 → 前一版本 → 原编辑器 | `blame_traces_commit_and_previous_version` |
| GH22 | 长连线显示折叠及真实目标定位 | `folds_long_edges_without_changing_commits` |
| GH23 | 线性段精确计数，保留重要节点，按身份展开 | `folds_linear_segments_by_identity` |
| GH24 | 查询、图形和导航现场持久化，关闭／重启恢复，缓存有界 | `restores_investigation_after_restart`；冷恢复导航及失效测试 |
| GH25 | 最终 ZIP、新旧兼容、性能、正式安装及实际窗口 | 下列测试、发布与人工记录 |

## 规格验收覆盖

| 规格 | 最终证据归属 |
| --- | --- |
| AC01–AC02 | GH01–GH03：父数、全引用及多分支 |
| AC03–AC04 | GH04/GH09/GH10/GH22/GH23：排序、简化、长边及线性段组合 |
| AC05–AC06 | GH04–GH07：消息、作者、日期、路径及非法输入 |
| AC07–AC08 | GH08/GH12/GH21/GH22：同名／深页定位及父子／Blame 往返 |
| AC09–AC11 | GH06/GH07/GH11：特殊路径、删除、改名、复制及同名重建 |
| AC12–AC14 | GH18–GH21：已提交／未保存选区、版本注释及追溯 |
| AC15–AC19 | GH13–GH17：任意比较、共享文档、修订树、按父分组及三栏 |
| AC20 | 请求代次、冻结快照、取消、迟到响应、范围及文档版本绑定测试 |
| AC21 | 分页去重、选中身份及查询恢复：GH02/GH03/GH07/GH09/GH23/GH24 |
| AC22 | 各切片 Esc/q 返回、父子导航、重启恢复及旧包完整流程 |
| AC23 | 原生表单普通／插入模式及快捷键回归；系统 IME 人工范围另列 |
| AC24 | libgit2 对照采样、5 万行折叠滚轮、缓存及资源预算回归 |
| AC25 | 真实 Git 边界夹具、浅克隆、首提交、特殊文件及 E13 文件级处理 |
| AC26 | 原始旧 ZIP、新契约、损坏缓存重建、正式安装回执 |
| AC27 | HEAD、refs、index、工作区及未保存文档快照，显式编辑分段核对 |

## 最终检查与审查

- 插件工作区全量：**231 通过、1 忽略、0 失败**，包含一项开始前已有测试。独立导出的最终待提交候选树重新全量运行：**230 通过、1 忽略、0 失败**。日志 `test-output/git-history-plugin-delivery-final.log`、`git-history-index-candidate-final.log`。
- 宿主最终 `cargo test --workspace --locked --offline`：**1,189 项通过、0 失败、299 项忽略**；日志 `test-output/git-history-workspace-final.log`。环境型 ignored 测试不计作通过。
- 新增历史原生流程 **29/29 通过**，包含最后补充的真实 Windows 字符输入及复制／同名重建边界。这些测试在普通 cargo test 中显式 ignored，本轮提供真实 ZIP、匹配运行时和隔离配置逐个运行；自动条件等待期限维持 10 秒，不追加位移事件或放宽期限掩盖失败。人工观察使用单独显式开启的 `inspect_native` 暂停点，其停留时间不计入功能性能。
- 新旧实际 ZIP 均通过 `native_git_panel_opens_from_leader_without_changing_head`，回归 E08/E09/E11/E13/E14/E15 受影响链路。新包通过 `native_folded_diff_rapid_wheel_does_not_jump_or_unfold`。
- 实际 UI 暴露筛选按钮在底部被裁切。新增 `native_standalone_buttons_keep_inset_click_targets` 先复现失败，再统一绘制／命中区域；兼容旧 ZIP 的一、两行工具栏和原有 Inline footer。128 项原生组件测试通过，扩展的 1/2/4 行检查纳入最终全量。
- Standards 和 Spec 审查完成。资源计数、助记文案、Blame 路径、深页标记泄漏、重启导航栈和按钮兼容问题均已修正；最终复核无剩余 P1/P2。

### 最终窗口验证发现的修正

- 筛选日期输入的普通字符被命令路由提前消费。原生 Windows 字符、AltGr 和无预判字符回归现已覆盖；退出中文输入后第一个 `r` 命令立即切换正则，见 `git-history-ime-final.jpg`、`git-history-date-final.jpg`。
- 文件监听刷新完成后又触发新一轮被动刷新，可能使请求链持续运行。现在后续磁盘失效合并到下一次用户操作，显式后续请求保留。24 轮回归先失败后通过，日志 `git-history-refresh-chain-red.log` / `git-history-refresh-chain-green.log`。
- 用户现有缓存含 2,639 个待提交文件，紧凑缓存展开为树行后耗尽冷恢复额度。恢复按每字节 768 fuel 估算，保持原有恢复 24 亿、数据回调 12 亿、普通 UI 600 万上限；行身份校验改为 HashSet，并省略默认行字段，减少序列化与校验工作。没有删除用户缓存。
- 真正销毁旧 worker 后，以 2,800 个长路径文件冷恢复的实际 ZIP 回归先红后绿。最终测得恢复计算 11,842 µs、输出 825,030 字节；首次勾选计算 173 µs、输出 1,223 字节。该时间来自 worker 计算计数，不是整个窗口呈现时间。日志 `git-history-cold-tree-release-red.log` / `git-history-cold-tree-green.log`。直接读取现有用户缓存也已成功，两个实际项目模块恢复为 Ready。
- 文件历史的复制／同名重建边界补充到 GridToast，首次接受显式改名查询时说明，分页和缓存恢复不重复。提示有中英文文案，ID 保持不变；新原生夹具核对复制和同名重建仅返回各自出生提交。

### Standards

最终增量审查未发现规范阻断项；提示复用 GridToast，查询与测试保持原模块归属，原有未提交修改单独保留。

### Spec

最终增量审查发现的新提示缺少英文文案（P3）已修复并复核关闭。最终无遗留 P1/P2/P3；审查为静态检查，实际包和窗口验证见本记录对应日志。

## 性能口径

只读样本 libgit2：16,534 次提交，HEAD `5d85532b28db7d0dc9e8746160c69c2d83ca62be`。同宿主、硬件、字体、窗口及新建隔离配置，串行采样；冷启动含运行时初始化，不含夹具创建或包复制。每页 100 条、追加至 400 条，120 次列表移动和 120 次差异滚轮换向，新包另测筛选与 Blame。

| 指标 | 原始 0.1.43 | 最终 0.1.44 |
| --- | ---: | ---: |
| 冷启动首屏 | 4152.99 ms | 2849.84 ms |
| 3 次分页 | 309.54 / 290.55 / 308.17 ms | 300.91 / 293.30 / 325.74 ms |
| 缓存重新显示 | 31.52 ms | 32.11 ms |
| 消息筛选 | 旧包无此入口 | 594.62 ms |
| Blame | 旧包无此入口 | 421.39 ms |
| 差异就绪 | 479.95 ms | 532.87 ms |
| 列表输入 P50 / P95 / 最大 | 5.41 / 6.62 / 7.26 ms | 5.12 / 6.10 / 6.79 ms |
| 差异滚轮 P50 / P95 / 最大 | 4.75 / 6.87 / 7.51 ms | 5.27 / 7.41 / 8.49 ms |
| 宿主预算资源峰值 | 604,945 字节 | 392,521 字节 |

日志：`test-output/delivery-controlled-perf-old.err`、`delivery-controlled-perf-new.err`。最终两版在构建及全量测试结束后串行测量；新包记录 `baseline=false`，包含新增筛选和 Blame。两版输入分发均在既有 50 ms 门限内；新包列表 P95 降低约 0.52 ms、滚轮增加约 0.54 ms，差异就绪增加约 53 ms，记录实际差值，不宣称每一项都更快。未见异常停顿或滚动跳回。
输入计时为原生处理和布局分发，**不是 GPU 呈现时间**；峰值为宿主模型／绘制／布局队列／共享正文预算，**不是 RSS**。单轮对照不能代替统计显著性证明。

5 万行折叠差异：滚轮 P50 4.441 ms、P95 5.714 ms、P99 6.766 ms；107 个动画回调间隔 P50 39.967 ms、P95 43.597 ms（不代表屏幕刷新帧率）。未见错误展开、反向跳回或返回流程失效。

2,100 提交夹具定位 `HEAD~1800`：当前引用约 817 ms、全部引用约 811 ms；初次只返回目标附近不超过 100 行，追加后 200 个唯一 OID，Esc 恢复原页。helper 流式扫描 OID 位置后直接读取目标窗口，不逐页向 UI 传输完整前缀。

普通无路径分页只对零父记录补读对象头，区分真正根与浅边界；路径筛选仍批量恢复真实父关系。普通历史加详情 Git 调用预算由 9 降至 8，首提交保持 5，不按每条提交启动进程。

## 发布及实际窗口

最终根目录 `./Build.ps1` 成功退出，日志 `test-output/git-history-release-cold-fixed.log`，生成并重启当前 checkout 的便携版。插件最终打包及全量验证日志为 `test-output/git-history-plugin-delivery-final.log`。

| 产物 | SHA256 |
| --- | --- |
| `dist/Nanobug.exe`（93,351,936 字节） | `57448177628C2C360C160A26FE366B86F78062F651B788EA9026C464DF7BF567` |
| `dist/nanobug-plugin-runtime.exe`（55,421,440 字节） | `CB9AF8DB306AF8A2022D93906F77D22D29DB2B9AF6EFAF9CD0021929AC63A5EF` |
| `dist/Nanobug-Windows-Preview.zip`（50,686,899 字节） | `B95361A82770359C974933849D18EEEA3F032963B53FAC398989595F6E5A8FC0` |
| Git 最终 0.1.44 ZIP | `EA80E53F37F99A3847F53268868E8174A9C070D0BD16C90BFE6B6E00627DD4E4` |
| Git 原始 0.1.43 ZIP | `8B908FB0C016A6025493D31EED9E16D7B54A0D50AA81C8D1B75FD6A4F20CDF05` |

宿主正式安装命令：`dist/Nanobug.exe --install-plugin C:/Projects/RustProjects/nanobug-git-plugin/dist/nanobug-git-plugin.zip --install-report C:/Projects/RustProjects/nanobug/test-output/git-history-install-delivery-final.json`。正式回执 installed=1、failed=0；`dist/plugins/installed.json` 中 Git 0.1.44 启用，摘要与最终 ZIP 一致；安装后退出旧实例，再启动当前 checkout 的 `dist/Nanobug.exe`（本次 PID 51088，2026-12-07 06:34:40 +08:00）；运行时也来自同一 dist。重新打开 libgit2 验证实际面板，未触发执行权限变更。

最终安装后实际观察：新增 Leader 入口，libgit2 标签／分支、哈希及复杂拓扑；单击选中／双击展开；布局先显示再加载；真实父分组；C 高亮；默认折叠未更改段；底部三条提交与延伸拓扑；Esc 回到原历史位置。筛选按钮已完整显示；鼠标点击正则开关立即变化，取消返回原历史，Enter 正常展开并加载真实父分组与 C 差异。截图：`test-output/git-history-final-ui.jpg`。最终包安装后再次核对两项目缓存恢复、Leader 新增入口、libgit2 完整历史及 C 差异：`git-history-delivery-leader.jpg`、`git-history-delivery-installed.jpg`、`git-history-delivery-detail.jpg`。

### 人工验收与范围限制

补充完成的人工验收：

- GH01：浅色／深色、窄窗口、合并描述淡化及行选择，`git-history-light-narrow.jpg`。
- GH04/GH05：中文候选词“你”上屏，Esc 后首个 `r` 命令生效；UTC 日期筛选与 Git 实际 10 条结果对应，`git-history-ime-final.jpg`、`git-history-date-final.jpg`。
- GH10：真实 depth=1 浅克隆端点为封口，区别于过滤省略短横标记和未加载延伸；真实父身份由自动 DAG 检查核对，`git-history-shallow-final.jpg`。
- GH11：复制文件只显示复制出生提交，同名删除重建只显示新身份提交；路径中文与空格正确，右上角说明边界且不占正文。`git-history-copy-path-final.jpg`、`git-history-copy-boundary-final.jpg`、`git-history-recreated-boundary-final.jpg`，原生日志 `git-history-identity-visual.out`。
- GH15：修订版 `assets/nanobug.ico` 显示实际图片且只读；超出 1 MiB 的 PNG 显示右上角限额警告，不截断为伪造文本。`git-history-revision-image-final.jpg`、`git-history-revision-limit-final.jpg`。
- GH20：libgit2 README 物理第 197 行的 Blame、软换行、滚动、窄窗口及浅／深色布局；关闭后仍回到同一物理行。`git-history-blame-light-narrow.jpg`、`git-history-blame-dark-narrow.jpg`。

正式工单要求的人工样本已补充核对；不把这些样本扩大为所有运行环境的保证：

- 未穷举所有 DPI、字体、窗口尺寸和系统输入法组合。
- 未测 GPU 像素级呈现和长期进程 RSS，不用上述指标替代。
- 没有本批远端推送测试，也未代用户开启自有测试项目的新执行权限。临时夹具写操作与真实仓库只读段分开。

这些是验证范围限制，不把未执行的环境组合登记为通过。未创建远端议题或推送代码。
