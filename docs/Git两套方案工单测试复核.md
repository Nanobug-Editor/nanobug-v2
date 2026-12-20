# Git 两套方案工单测试复核

复核日期：2026-12-07。范围：[Git 菜单与差异编辑的 33 张工单](tickets/git-menu-diff/README.md)（107 项 AC）和 [Git 历史功能完善 GH01–GH25](Git历史功能完善工单拆分方案.md)（102 项 AC）。

**结论：本轮复核未通过，不能继续把两套方案标为全部工单验收通过。** 普通测试套件全绿，但显式运行的真实 ZIP、宿主原生输入和 Session 回归存在失败；静态逐单核对也发现主流程覆盖不足。测试数量、工单数量和验收条件数量分别统计，不能互相替代。

本轮只执行测试、审查覆盖并修正文档结论，未修改生产代码或测试断言，未重新打包或覆盖当前编辑器安装。保留所有失败日志，包括后来重跑通过的记录；没有调大等待期限或追加位移输入使断言通过。

## 复核对象与方法

- 宿主：`08ec74f920d1cd9ee6be95b5b5979cabc0b61d9d`；静态比较 `git diff 02f34579abd9ed64c3dcad22da1f0c9e89b02403...HEAD`，包含 `56c002f`、`08ec74f`。
- 插件：`3e36ea4cefd6cb97c9261a1b32c96dcb8fcd9532`；静态比较 `git diff 031b683f3edef75f8677d88157b462fbbb27bc01...HEAD`，包含 `390f26f`、`3e36ea4`。工作区原有七个未提交文件保持不动；全套测试针对现工作区，实际安装链针对以下固定 ZIP，二者不冒充纯提交快照。
- 当前 Git **0.1.44 ZIP** SHA256：`EA80E53F37F99A3847F53268868E8174A9C070D0BD16C90BFE6B6E00627DD4E4`。
- 当前 `dist/Nanobug.exe` SHA256：`57448177628C2C360C160A26FE366B86F78062F651B788EA9026C464DF7BF567`。
- 当前 `dist/nanobug-plugin-runtime.exe` SHA256：`CB9AF8DB306AF8A2022D93906F77D22D29DB2B9AF6EFAF9CD0021929AC63A5EF`。
- 原始 0.1.43 ZIP SHA256：`8B908FB0C016A6025493D31EED9E16D7B54A0D50AA81C8D1B75FD6A4F20CDF05`；另测从原安装文件还原的 0.1.42 ZIP，没有重新编译旧源码来代替旧包。
- 所有 Git 写测试均使用隔离仓库／本地 bare 远程。libgit2 为只读样本：`C:/Projects/TestProjects/libgit2`，HEAD `5d85532b28db7d0dc9e8746160c69c2d83ca62be`，HEAD 可达提交 **16,534** 条。未向外部仓库推送。
- 原生 GUI 测试通过 `Start-Process -Wait` 串行运行；实际 ZIP、release runtime、隔离 profile 明确传入。普通 `cargo test` 中的 ignored 用例不算通过，另行执行的结果单列。
- 按仓库规则执行本轮 Hindsight 检索，正确记忆库返回连接不可用；本报告不采用未读取的历史记忆。

原始日志与逐次结果集中于 [test-output/git-plan-recheck-20261207](../test-output/git-plan-recheck-20261207)。其中 `native-results.jsonl`、`native-repeat-results.jsonl`、`session-results.jsonl` 和其 additional/configured/comparison 文件保留了测试名、退出码和结果摘要。

## 实际执行结果

| 检查 | 本轮结果 | 证据 |
| --- | --- | --- |
| 宿主 `cargo test --workspace --locked --offline` | **1,189 通过，0 失败，299 忽略** | [host-workspace.log](../test-output/git-plan-recheck-20261207/host-workspace.log) |
| 插件 `cargo test --locked --offline` | **231 通过，0 失败，1 忽略** | [plugin-full.log](../test-output/git-plan-recheck-20261207/plugin-full.log) |
| 当前 ZIP：39 条不同的 Workspace 原生／通用菜单回归 | **37 条首次通过；2 条未达到稳定通过**。GH07 五次执行四败一过；主原生链两次均失败 | [首轮](../test-output/git-plan-recheck-20261207/native-results.jsonl)、[菜单交互补跑](../test-output/git-plan-recheck-20261207/native-additional-results.jsonl)、[复跑](../test-output/git-plan-recheck-20261207/native-repeat-results.jsonl) |
| 当前 ZIP：15 条不同的 Git Session 回归 | **7 通过，8 失败**；含有效环境补跑结果。冷恢复项使用旧包已完成的完整缓存副本验证升级，失败性质见下文 | [首批](../test-output/git-plan-recheck-20261207/session-results.jsonl)、[补跑](../test-output/git-plan-recheck-20261207/session-additional-results.jsonl)、[环境补全](../test-output/git-plan-recheck-20261207/session-configured-results.jsonl)、[真实仓库](../test-output/git-plan-recheck-20261207/session-real-repository-results.jsonl) |
| 原始旧包兼容／对照 | 0.1.42 基础 Session 浏览通过；0.1.43 原生主链、文件失效后菜单刷新、libgit2 全历史分页及其冷恢复均通过 | [兼容与刷新对照](../test-output/git-plan-recheck-20261207/session-comparison-results.jsonl)、[分页对照](../test-output/git-plan-recheck-20261207/session-paging-comparison-results.jsonl) |
| 当前 ZIP 的专项计算／资源预算 | 10,000 条分页、2,800 个长路径冷恢复及勾选通过；真实 libgit2 的 2,000 条直接 worker/helper 预算用例新旧包均通过 | [资源预算](../test-output/git-plan-recheck-20261207/budget-results.jsonl)、[真实数据预算对照](../test-output/git-plan-recheck-20261207/budget-comparison-results.jsonl) |
| 折叠差异快速滚轮 | 原生回归通过，已计入上面 39 条，不重复加总 | [日志](../test-output/git-plan-recheck-20261207/native_folded_diff_rapid_wheel_does_not_jump_or_unfold.out) |

原生历史 29 项中，28 项首轮通过；GH07 不能因一次复跑通过而记为稳定通过。菜单 pointer 专用回归独立通过，17.97 秒，确实执行了菜单／剪贴板／多选、签出保存和共享编辑检查。

补跑 Session 时，有两项首次启动遗漏各自要求的仓库／文件环境变量，未进入业务流程。这两次配置错误保留在日志中，但不计为产品失败；补全只读 libgit2 参数和隔离的两个改动 Rust 文件夹具后，分支增量切换与工作区差异导航均通过。

## 动态复核发现

### R1 · P2：磁盘失效后的菜单操作没有完成刷新

`installed_git_file_invalidation_waits_for_authorized_refresh` 在 0.1.44 连续两次失败，0.1.43 用同一宿主通过。复现为：已有面板 → 磁盘新增 `new.txt` → 文件失效通知 → 在当前分支打开菜单。运行时仍为 Ready，pending 已归零，但待提交列表没有新文件，测试等待 `menu-after-invalidation` 超时。

源码支持的原因：插件 [guest.rs:425](../../nanobug-git-plugin/src/guest.rs#L425) 的失效刷新要求“用户事件且本次没有其他 operation”；打开菜单本身先安排 `menu_eligibility`（同文件 774 行），成功回调又不满足用户事件条件。现有“后续文件变化不得无限续刷”的测试覆盖了禁止循环，却未保证该用户链先完成一次应有的刷新。应区分此次用户操作开始时已有的刷新需求和请求期间新增的变化，不能恢复为无界回调刷新。

证据：[当前包复跑](../test-output/git-plan-recheck-20261207/refresh-current-repeat.err)、[旧包通过](../test-output/git-plan-recheck-20261207/refresh-original-0.1.43.out)。

### R2 · P2：冷恢复后仓库新增引用没有及时校验

`native_git_panel_opens_from_leader_without_changing_head` 在 0.1.44 两次都停于 `updated cached reference rows`；原始 0.1.43 通过。该原生链先退出隔离宿主，在仓库新增提交、`ui-publication-check` 标签和远程引用，再启动宿主打开 Git。当前包仍展示旧引用，pending 为 0、无运行时错误。

失败断言在 [git_navigation_test.rs:23](../crates/nanobug/src/grid/workspace/plugins/git_navigation_test.rs#L23)。缓存恢复中若导航与数据引用不同，会留下 `history_switch`；打开时优先读取恢复内容或 `history_delta`，可能跳过后面的 `snapshot/check`，且完成后没有一次必达的仓库校验。**日志只记录请求计数，尚未证明本次唯一请求具体落在哪个分支**；不能只凭 service_requests=1 就归因到 `resume_investigation`。这条恢复需求属于 GH24／GH25，旧包通过也不等于仅新增函数有问题。

证据：[当前包复跑](../test-output/git-plan-recheck-20261207/leader-current-repeat.err)、[旧包通过](../test-output/git-plan-recheck-20261207/compat-0.1.43.out)。

### R3 · P1：真实 Session 全历史分页在约 2,000 条时失败

在上述 libgit2、同一 Session 测试和同一 release runtime 下：

- 0.1.44 两次均在等待第 **2,000** 条附近报 `Module git · request failed (Failed, continuation=true)`；runtime.errors=1，pending=0，未完成 16,534 条全量分页。
- 原始 0.1.43 完成 **16,534** 条分页，分页阶段约 **46.32 秒**，最大单页观测 **875.54 ms**，冷恢复约 **1.60 秒**，整个用例通过。
- 单独直接 worker/helper 的 2,000 条预算用例新旧包都通过；10,000 条协商资源分页也通过。因此目前能定位为**完整 Session 请求／数据回调链的回归**，不能声称是 diff 算法慢、也不能用单独预算用例覆盖掉实际失败。具体请求分类、资源发布或计算预算触发点仍需进一步诊断。

证据：[首次失败](../test-output/git-plan-recheck-20261207/real-installed_git_history_pages_through_real_repository.err)、[重复失败](../test-output/git-plan-recheck-20261207/session-paging-0.1.44-repeat.err)、[旧包对照](../test-output/git-plan-recheck-20261207/session-paging-0.1.43.err)。

追加执行 `installed_git_history_cold_restores_preserved_real_profile`：把旧包成功生成的完整 profile **复制到新的隔离目录**，安装 0.1.44 后无分页／打开命令恢复，仍未恢复出 16,534 行，23.65 秒超时。此结果只证明该升级缓存夹具没有通过；新包自身完整分页先失败，因此不能把它说成“新包生成的完整缓存已经验证”。是否允许跨版本丢弃缓存、以及重开后能否重建，仍需对照 GH24／GH25 补验。[升级冷恢复日志](../test-output/git-plan-recheck-20261207/current-cold-from-original-profile.err)。

### R4 · P2：GH07 的快速返回／关闭流程不稳定

`native_git_history_multiple_paths_and_root_scope` 共执行五次，**四败一过**，失败均为 `closed with marked paths`。不能标为通过，亦未证明是纯测试错误。

[git_history_test.rs:452](../crates/nanobug/src/grid/workspace/plugins/git_history_test.rs#L452) 在同一 UI step 连发 Esc、q，没有等待筛选页退出。Esc 异步关闭筛选；随后的 q 可能仍携带已消失的 `query-message` 来源。宿主跨修订关闭仍要求来源 pane 存在并声明该动作，源码上构成竞态候选。现有日志没有逐事件接收／拒绝证据，尚不能确认实际进入该拒绝分支。后续应分别测试“等待已呈现返回状态后的关闭”与“用户快速 Esc、q”，保留后者作为输入稳定性验收，不能仅插入延时后把缺陷关闭。

### T1：旧有测试与新契约脱节，后半段未获验证

以下失败不能直接宣称对应产品功能坏了，但也不能算通过：

| 用例 | 当前停止位置与证据 | 必须补回的验证 |
| --- | --- | --- |
| `installed_git_working_flow_automatically_previews_files` | [git_loading.rs:211](../plugins/runtime/tests/session/git_loading.rs#L211) 等待 `new.text == "after a\n"`；新版可编辑本地文档提供 binding，内联 text 按设计为空（插件 `guest/view.rs:251–256`） | Session 层验证 binding／路径／身份；实际正文、预览切换和后续暂存需由 Workspace 验证。现有原生工作区导航通过不能自动覆盖该用例全部后续断言 |
| `selected_lines_commit_push_failure_and_retry_are_one_local_commit` | [git_flows.rs:119](../plugins/runtime/tests/session/git_flows.rs#L119) 仍检查 `row.checked`；当前 Canvas 复选框及稀疏行状态使用 `checkbox`，部分行选择为 Mixed | 通过解析后的行状态断言选择，再实际走提交、推送失败、独立重试并核对只新增一次本地提交 |
| `tracked_branch_divergence_resolves_through_three_panes_and_separate_push` | [git_flows.rs:94](../plugins/runtime/tests/session/git_flows.rs#L94) 等待旧扁平 `panel.menu`；新的分支菜单发布在 `context_menu` | 从新菜单树的真实启用项取动作及固定目标，完整验证跟踪分支／冲突／单独推送 |

另外两项失败目前只确定停止点，**不预先归为测试过时**：

- `installed_git_checkpoint_restores_cold_ui_reopens_and_invalidates_changed_history`：冷恢复时期待关闭面板立即携带完整 20,000 行正文，实际新旧正文为空且没有待处理请求。需对照不可变正文缓存／按身份恢复契约，分辨允许的正文淘汰与恢复缺陷。
- `installed_git_plugin_commits_selection_and_clears_only_successful_draft`：发送进入提交区域后未等到 `commit-buttons`，还未执行提交。需核对异步草稿更新、来源修订与区域切换，不能据此断言提交写入错误。

相应完整日志均以 `extra-` 前缀保存在本轮目录。未删除或放宽这些失败测试。

## 性能证据的范围

- 10,000 条协商分页每 1,000 条采样的 worker 数据计算约 **2.93–3.13 ms**；最后一页 wire 327,092 字节。这是 worker 计算及协议数据量，不是屏幕帧耗时。
- 2,800 个长路径冷恢复计算 **11.56 ms**、输出 825,030 字节；首次复选框计算 **145 µs**、输出 1,223 字节。保持实际预算上限，未通过放大 fuel 获得通过。
- 折叠差异快速滚轮回归通过；没有增加本轮物理触控板／多 DPI 人工设备验收。
- 当前完整 Session 分页失败优先于上述局部通过数据。现有证据不足以宣称大量历史滚动性能已经闭环。

## Standards

以下为独立规范审查的两项发现，按原顺序保留。它们是验收规范缺口，不等于已复现相应功能故障。

1. **[P2，规范缺口] E12 缺少箭头绘制、命中及宿主写入的真实主接缝验收。** `src/grid/windows/native_panel/hunks.rs:36–37` 直接向 `hunk_hits` 注入人工 `Hit`，然后调用 `hunk_press`。这作为局部单元测试是合法的，但即使生产绘制不再生成箭头，或绘制/命中坐标不一致，它仍可通过，不能独自承担最终箭头验收。真实 ZIP 的 `src/grid/workspace/plugins/git_menu_test.rs:5–55` 只验证编辑、撤销、保存与 q 重开；工作区和 runtime 测试没有真实改动块箭头点击，也没有成功的 `Alt+a` 追加验收。`docs/Git菜单与差异编辑工单拆分方案.md:25–26` 要求最终验收走真实 ZIP/Workspace 主接缝、观察实际行为；`docs/tickets/git-menu-diff/12.md:16,19` 明确要求真实箭头输入及原生过期命中。应保留现有局部事务测试，并补真实 ZIP 打开比较、等待绘制、原生点击箭头/追加、确认共享正文与单步撤销、index 不变的流程，以及滚动/编辑后的旧命中拒绝。

2. **[P2，规范缺口] GH 原生只读流程未实现 G1 的完整副作用门禁。** 例如 `src/grid/workspace/plugins/git_history_test.rs:504,531–532` 只对 HEAD OID 与 porcelain 状态做前后比较；多数其他用例仅核对其中之一，或一个文件的字节。Fixture/open/run_native 未提供公共 refs、index 和文档快照。`docs/Git历史功能完善工单拆分方案.md:21` 要求前后核对 HEAD、引用、index、工作区字节和未保存文档。现有断言无法发现非 HEAD 引用变化、同 OID 的 HEAD 分支变化、已有脏文件继续被改写而状态码不变等。建议公共夹具记录符号 HEAD/OID、全部引用、index 条目/阶段、工作区字节及打开文档文本/修订；各只读段结束统一比较，并让显式夹具写入在单独边界更新期望。

## Spec

以下六组为独立规格审查的覆盖缺口，保留菜单 M1–M3、历史 H1–H3 的原顺序。动态失败单列在前文，不混进此处的静态缺口计数。

### 菜单与差异编辑 01–33

### M1 · P1：危险写操作的主接缝验收仍未闭合

**性质：验收阻断，不是已证实生产故障。** 06-AC3、16-AC1/3/4、17-AC3、22-AC3、23-AC3、24-AC2/3、27-AC2、31-AC3 以及 33-AC1/3 要求在真实安装／Workspace 路径验证确认、取消、保存失败、恢复和重启；多张执行结果把这些项目移交 33，但 33 又宣称全部完成（各工单 24 行以后；`33.md:15–22,32`）。

本批菜单专用原生路径只执行了普通 checkout 保存成功及 q 隐藏（`menu_test:55–100`）、共享文档编辑／撤销／保存（5–50）和菜单复制／V 多选（104–185）。另一个真实原生用例确实覆盖了菜单 merge → 单文件三栏手动编辑 → 完成（`native_test:1200–1295`），不能说“所有 Git 写操作均无原生测试”。但未找到 reset、删除／恢复分支、Smart Stash/Shelf、rebase/rewrite、Undo Commit、Fixup、指定提交 push、worktree 的 Workspace 表单／取消／失败／重启断言。

对应实质后端断言存在，例如 `P:tests/branches.rs:53–119,165–219,288–312`，`P:tests/merge.rs:63–139`，`P:tests/rewrite.rs:11–74`。这些调用 `CARGO_BIN_EXE_nanobug-git-helper`；`rewrite.rs:7` 直接把 JSON 写入新 helper 的 stdin，不能证明最终 ZIP、菜单提交参数、保存屏障、确认按钮、焦点及重启 UI 串联。`H:plugins/runtime/tests/session/git_flows.rs:61–90` 直接派发 Session action，同样不是 Workspace 原生输入。

**日志映射另有错误（本轮已纠正）：** 菜单原最终验收记录曾把菜单复制／多选、checkout 保存和共享编辑归到 `native_git_panel_opens_from_leader_without_changing_head` 的 44.77 秒日志；实际只有独立 ignored 测试 `native_git_pointer_navigation_survives_cross_pane_clicks` 调用这三条函数（`H:src/grid/workspace/plugins/git_navigation_test.rs:187,237,268–269`）。前者结尾只调用另一条引用／删除预览 helper（`native_test:1298`）。旧的 `target/git-menu-native-latest.log` 确有 pointer 测试 45.25 秒通过，`git-menu-native-fixed.log` 也有该项通过，不能声称它从未执行过；单独重跑前者不会执行这些断言。本轮已独立补跑 pointer 用例并通过，见前文 17.97 秒结果；旧验收文档已修正归属。

**补齐方向：** 每种高风险动作至少一条最终 ZIP 的适用状态成功路径与取消／保存失败路径；保留策略和历史改写在关键断点重启，核对 refs、index、磁盘和 dirty Document。不能仅重跑现有全部用例后保留“33 已完整通过”。

### M2 · P2：块箭头的真实绘制、命中和追加路径没有对应主接缝断言

12-AC1/2/3 要求实际箭头、迟到点击、一次撤销和追加变体（`12.md:15–22`）。`H:src/grid/windows/native_panel/hunks.rs:28–39` 有扎实的文本替换／撤销单测，但 36 行由测试直接 `hunk_hits.push(...)`，然后调用 `hunk_press`，绕过生产绘制产生的命中区域和 Workspace 鼠标路由。44–53 行只断言锁定时追加被拒绝；解锁后的成功路径只执行 `append=false`。`menu_test:27–43` 是键入文本，没有点击任何块箭头。

因此“共享编辑已原生通过”不能覆盖箭头可见、箭头正确指向、DPI/滚动后命中、成功追加及追加撤销。应从最终包比较页绘制出的真实箭头坐标点击，并验证实际文本、index 未暂存和一步撤销。

### M3 · P2：未保存比较文档的冷恢复／关闭确认未被所引原生测试证明

15-AC1/2/3 要求跨项目保留 dirty 内容、冷启动重授权、旧回复不覆盖草稿，以及保存／取消／失败关闭路径（`15.md:15–22`）；33-AC5 要求正常退出重启。`menu_test:39–50` 在 q 前已 Ctrl+S，重开只检查 `local-files` pane 存在，未检查重开正文、修订、dirty、滚动或句柄。已有 `P:src/guest/tests/persistence.rs:297–319`、宿主 recovery 单测对单层恢复有价值，但不是安装包与宿主共同重启的 dirty 比较流程。最终窗口记录只描述引用选择／历史／远程列表滚动恢复（菜单验收记录 63 行），未补回此缺口。

### 历史 GH01–GH25

### H1 · P2：筛选错误、清除和竞态验收被成功查询替代

GH04-AC1/2/4 与 GH05-AC1/3/4 明确要求正则／大小写、零命中、非法正则、非法／逆序日期、单项清除、快速替换／迟到回复（正式方案 172–178、192–198 行）。`history_test:642–675` 只提交普通文本“深层 needle”，验证一次默认忽略大小写命中、未逐字查询及 omitted 标记；10–58 行字符输入测试只切正则开关并检查“开”标签，没有执行正则查询。1130–1169 行只执行一组有效作者／日期 AND 查询。

插件 `query_filters.rs`、`history/query.rs` 有实现这些分支，但测试搜索没有找到执行正则／大小写结果、非法日期／正则、清除单项或新查询压过迟到旧查询的断言；已有普通 history 旧回复测试不能自动证明新增 `query_history` 分支。执行记录 21、50、55 行的覆盖描述比具体测试范围更广。

### H2 · P2：行历史和 Blame 的源选择／迟到结果测试不足

GH18-AC1/2、GH19-AC1/2/3、GH20-AC1/3 要求多行和字符选区、真实物理行、改名／占位边界、映射期间编辑／撤销／保存／外部更新及迟到回复（正式方案 452–476、492–496 行）。`tracks_selected_source_lines` 与 `maps_unsaved_source_lines` 共用 `history_test:239–269`：只用 `gg j` 或多一个 `j` 选择光标单行，没有创建 Visual 或字符选区；dirty 变体只在查询前插入一行。Blame 用例 198–221 行是在注释已经显示后编辑，验证失效，不是“旧回复尚未返回时文档变更”。

`P:src/repository/history/lines.rs:55–64` 确有插入／删除、重复文本和歧义算法断言；`P:src/guest/tests/investigation.rs:48–64` 有精确路径重绑定断言；这些不等于原生选区捕获和异步跨层保护已经通过。需要最终包上的多行／字符选区和受控延迟请求，同时核对 revision、dirty、正文及不错误归属。

### H3 · P2：完整调查现场恢复及图形组合矩阵仍只有局部证据

GH24-AC1/2/3/4 要求各新增页面的完整现场、关闭期间源变更、不同实例／项目／工作树、损坏缓存和 dirty 文档（正式方案 572–578）；GH25-AC1/2 要求闭环和排序 × 简化 × 两种折叠组合（592–594）。原生重启用例 `history_test:65–97` 仅一仓库设置 all + message + date + long-edges + linear，在 q 后直接 `Action::FlushDrafts`，第二实例只检查存在折叠行／头 OID 和三个菜单选项。

它没有在比较、父对、修订预览或 Blame 页退出，没有断言比较基准、选中文件、光标/滚动、未保存文档、关闭期间引用/文件变化，也没有输入走正常退出保存确认。guest 冷缓存测试覆盖部分序列化／失效与导航，但并未补成上述原生重启矩阵。图形原生用例分别切排序（724–747）、简化（1084–1095）、长边（131–154）和线性段（103–124）；重启例只检查组合选项，不能证明所有简化模式下组合图边正确。GH23 所称“精确省略数量”也没有原生数量断言，实际只检查行数减少、存在 fold ID、保护节点及最终全部 OID 恢复。

此外第二实例 92 行没有核对原 18 个筛选 OID 集合或 message/range 条件；只凭“有 fold 行且含 HEAD”不能发现消息筛选丢失而仍显示可折叠全历史的回退。

## 菜单逐单覆盖表

“主路径”表示观察到真实安装／Workspace 断言，不表示整单所有 AC 已完备；“局部”表示 helper、guest 或组件断言。未覆盖栏只列明确的剩余验收，不推断功能错误。

| 工单 | 测试层级 | 实际断言证据及止步位置 | 仍缺的工单证据 |
| --- | --- | --- | --- |
| 01 | 原生／模型 | 主路径：`H:src/grid/workspace/vim_menu.rs:483–505,561–637,683–804` 检查子菜单、边缘、关闭不透传、模式和滚动；模型检查旧形式 | AC3 人工 IME/DPI 矩阵原记录已明确未覆盖，不能称所有环境验收 |
| 02 | 原生／guest／helper | `menu_test:110–160` current/remote 类型、锚点、完整 OID 剪贴板；`P:src/guest/tests/menus.rs:138–202` 类型、固定目标、重放拒绝 | AC2 菜单打开后换项目／外部引用移动的主接缝；AC4 旧包只有有限浏览路径 |
| 03 | 原生／组件 | `menu_test:164–184` V+j 两 OID 与单目标禁用；`H:src/grid/windows/native_panel/selection.rs:187–268` Ctrl/Shift/范围算法 | AC1/2 原生 Ctrl/Shift、失效锚点／跨页；不能把组件选择测试当全套 ZIP 断言 |
| 04 | 原生／宿主／helper | `menu_test:55–100` dirty 普通 checkout 保存、q 不取消；`repository_save.rs:91–113` 其他项目和磁盘冲突 | AC2 保存故障／取消经过 Session 后 refs 不变；AC3 跨项目／锁竞争主链；AC4 冷重启不重放 |
| 05 | helper／guest | `P:tests/branches.rs:270–286` refs/签出/标签；guest `menus.rs:84–95` 固定 OID、取消无 service | AC3 真正名称表单输入／取消／列表焦点；原生创建重命名串联 |
| 06 | helper | `P:tests/branches.rs:288–312` 删除、恢复、同名拒绝与远程 lease | AC2/3 UI 失败保留列表、取消、恢复、切项目通知；见 M1 |
| 07 | helper／guest | `P:tests/branches.rs:315–325` 可达性方向；guest `menus.rs:99–117` 返回／换向 | AC2/3 原生范围详情、底部拓扑、滚动与快速换向迟到结果 |
| 08 | helper／guest／历史原生 | `P:tests/branches.rs:328–340` 指定目录/blob；guest `menus.rs:121–134` 子树/只读；GH15 补简单原生树 | AC3 多类型／失效树回复主链；大树读取范围原生检查 |
| 09 | helper／历史原生 | `P:tests/branches.rs:343–351` 真实父子；GH12 补父菜单原生返回 | AC1 分支尖端／upstream 原生枚举；AC3 浏览器实际目标与不适用远程 |
| 10 | helper | `P:tests/branches.rs:240–267` 真实应用补丁、间隔、编码、已有文件保护 | AC1 剪贴板／文件表单；AC3 取消和文件权限失败的 GridToast／焦点主链 |
| 11 | 原生／组件 | `menu_test:22–43` binding、共享输入、撤销、保存；`binding.rs:53–76` 防 guest 覆盖与只读 | AC3 切文件、外部变化、旧 Git/语法结果与 dirty 共享文档组合 |
| 12 | 组件 | `hunks.rs:28–62` 文字变换／撤销／过期版本；直接注入 hit | AC1/2 真实绘制命中／滚动迟到点击；AC3 成功 append；见 M2 |
| 13 | helper／宿主通用原生 | `P:tests/branches.rs:221–237` 文件级计划；宿主通用 native file-plan 测试；原生历史删除预览 | AC2/3 Git 菜单→真实文件操作确认／失败→Explorer 同步完整链 |
| 14 | 原生／组件 | 既有 5 万行原生轮滚与后台 projection 测试；验收记录 70–85 行有测量口径 | AC1/2/3 编辑态 dirty 重算、折叠、同步滚动／旧高亮组合；AC3 物理触控板明确未覆盖 |
| 15 | 原生／guest／宿主恢复 | `menu_test:39–50` 已保存后 q 重开；guest persistence 与宿主 recovery 局部 | AC1/2/3 dirty 多项目／冷启动／正常关闭确认；见 M3 |
| 16 | helper | `P:tests/branches.rs:165–181,202–219` Stash 身份、部分暂存／二进制、冲突新 helper | AC1/3/4 最终 ZIP Smart/Force/取消、恢复 UI／重启；见 M1 |
| 17 | helper／组件 | `P:tests/branches.rs:183–199` Shelf 材料、index／binary／untracked；公共存储单测 | AC1 设置实际选后端；AC3 原生三栏恢复、持久化失败／宿主重启 |
| 18 | 原生／helper | `native_test:1200–1295` 真实菜单 merge + 单文件三栏 + 完成；helper 两策略冲突中止 | AC3/4 原生多文件、保存失败、中止／本地恢复冲突、关键断点重启 |
| 19 | helper | `P:tests/merge.rs:89–108` rebase 冲突继续/中止与新 helper | AC2/3 原生来源标题、继续/跳过/中止、恢复后 UI |
| 20 | helper | `P:tests/merge.rs:111–119` 正确签出后变基方向、旧分支不移动 | AC2 签出后竞态／失败；AC3 两阶段表单取消与恢复主链 |
| 21 | helper／Session | `P:tests/merge.rs:122–164` 两策略更新、缺失远端／fetch 后分支身份；Session 旧远程流程 | AC2/3/4 无上游配置表单、取消/失败保存、两种保留策略实际 Workspace 路径 |
| 22 | helper | `P:tests/branches.rs:53–64` 截止 OID、lease 变化拒绝 | AC2 无上游／保护／非快进 UI；AC3 表单取消、重复点击、重启不再推送 |
| 23 | helper | `P:tests/branches.rs:67–106` 四模式及 Keep/旧文件拒绝、ExecutePlan 包装 | AC2 dirty 保存失败主链；AC3 四模式 UI、文档同步／取消／重启 |
| 24 | helper | `P:tests/branches.rs:109–119` Undo index/本地改动、持久 change-set、重复拒绝 | AC2 选择本地集合→待提交区域→再提交；AC3 dirty/失败/宿主重启 |
| 25 | helper | `P:tests/merge.rs` replay 真实顺序／冲突／跳过／中止；多个 helper 保留状态 | AC2/3 原生多选目标→三栏→继续和重启不重复，未经过 ZIP 主链 |
| 26 | helper | `P:tests/branches.rs:122–162` 每项反向提交、abort/skip checkpoint；helper 未选文件保留 | AC2 原生每项选择／提交表单；AC3 取消／重启和 UI 返回 |
| 27 | helper／guest | `P:tests/rewrite.rs:11–27` 含边界、重排、中文消息、root/edit/continue、重放拒绝 | AC2 实际计划表单编辑/取消；AC3 多步冲突/空提交/故障与宿主重启 |
| 28 | helper／guest | `P:tests/rewrite.rs:31–36` 消息／tree／OID 映射；guest 选中映射 | AC1/2 多行表单与取消；AC3 失败/竞争和原生新 OID 定位 |
| 29 | helper | `P:tests/rewrite.rs:40–43` 非相邻 drop 不截掉后继 | AC2 原生保护拒绝/计划取消；AC3 冲突/中止/重启 |
| 30 | helper | `P:tests/rewrite.rs:47–53` 非相邻 squash、tree/OID/未跟踪排除 | AC2 原生中文表单取消；AC3 冲突/重启/原多选定位 |
| 31 | helper | `P:tests/rewrite.rs:57–65` Fixup/Squash Into 两分支、未选 staged 文件/行保留 | AC2/3 取消／保存失败不清草稿、冲突/重启和只清已完成选择 |
| 32 | helper／guest／宿主 | `P:tests/rewrite.rs:69–74` occupied branch 明确 force 计划、非空目录拒绝 | AC1 目录选择／远程映射；AC3 新 Tab 激活、旧 Tab 保留、打开失败重试 |
| 33 | 局部组合 | 旧包浏览、新包基础原生链、helper 交叉矩阵、测量／安装日志 | AC1/3 主接缝危险动作矩阵和关键断点仍缺；AC2 人工设备限制已披露；不能声明全 AC 已完成 |

## 历史逐单覆盖表

行号默认是 `history_test`。每单均存在真实 ZIP happy path；下面列出断言确切范围和未被它证明的 AC。

| 工单 | 测试层级 | 实际断言及止步位置 | 仍缺的工单证据 |
| --- | --- | --- | --- |
| GH01 | 原生／helper 或组件补充 | 507–532 检查 merge 描述淡化、开关、root 空侧/初始正文与 HEAD/status | AC3 非父相邻普通比较依赖旧 helper；AC4 不重读全部历史没有本例查询计数 |
| GH02 | 原生／helper 或组件补充 | 569–585 两页 127 OID 去重、删旧 ref/新增 ref 不污染已冻结查询、stash 排除 | AC1 detached HEAD/空仓库；AC2 刷新到新代次；AC3 helper 失败/迟到项目结果 |
| GH03 | 原生 | 615–635 取消原 5 行、勾两分支应用 6 行并含 orphan、HEAD 不变 | AC2 空选择、多装饰；AC3 删除/快速重复/迟到；AC4 多分支分页返回 |
| GH04 | 原生 | 655–674 输入不发 Git、深层普通 Unicode 文本命中、omitted | AC1 正则/大小写实际结果；AC2 零结果/非法正则；AC4 清除/迟到；见 H1 |
| GH05 | 原生 | 1134–1166 author OR + message/date AND，UTC 两端闭区间，显示提交时间 | AC1 单项/全部清除；AC3 非法/逆序日期、空作者/取消；AC4 条件分页竞态 |
| GH06 | 原生／helper 或组件补充 | 389–425 三类上下文；478–493 Git 删除特殊文件、旧正文/返回不创建文件 | AC1 多项目/多分屏；AC2 条件交集/清除；AC4 失败/分页 |
| GH07 | 原生／helper 或组件补充 | 440–460 两文件路径、marks 返回保留、项目根 5 唯一行 | AC1 重叠目录/跨根；AC2 组合筛选；AC3 目录移动/复制；AC4 大路径集合分页 |
| GH08 | 原生／helper 或组件补充 | 1109–1123 同名 branch/tag 候选、root 选中/返回；705–717 深层 OID 定位并续页 | AC1 唯一缩写；AC2 歧义 OID/非提交 tag/未知/缺失对象；AC4 跨项目迟到 |
| GH09 | 原生 | 733–747 非单调时间 DAG，结果对比 Git topo/date-order | AC2 旧排序分页迟到；AC3 筛选/选中身份恢复；AC4 连续切换取消 |
| GH10 | 原生／helper 或组件补充 | 1089–1095 first-parent/no-merges/full 的行集合；1030–1034 shallow 标记 | AC2/3 真实父图边／筛选组合主要依赖 helper，主路径未核对模式组合边 |
| GH11 | 原生／helper 或组件补充 | 1008–1015 连续改名三提交及 old/new 内容；1060–1066 copy/rebirth 独立出生 | AC3 低相似度/歧义；AC4 大改名集合和换行路径主接缝；跨改名分页/消息组合有 helper 部分补充 |
| GH12 | 原生 | 946–959 真父候选、筛选外取消/接受、返回 filtered merge | AC1 多子/非父相邻；AC2 深页父子；AC3 引用变更/浅缺失；AC4 项目切换 |
| GH13 | 原生／helper 或组件补充 | 818–830 非祖先 fixed OID、两侧文本/只读、换向、返回 5 行 | AC1 相同提交；AC2 实际写入/箭头尝试；AC3 多类型；AC4 快速端点/项目 |
| GH14 | 原生 | 761–781 未保存 prefix 进入共享比较、显式编辑/撤销、原稿保留、磁盘不变 | AC1 非活动文件；AC3 文件级取消/冲突；AC4 重命名/旧 diff 绑定竞态 |
| GH15 | 原生／helper 或组件补充 | 790–805 工作区同名不同内容，固定修订完整根/只读预览/返回 | AC1 大目录和 ref 移动；AC3 symlink/submodule/缺失对象；AC4 项目切换迟到 |
| GH16 | 原生／helper 或组件补充 | 910–932 两实际父分组、各自文件/内容/父标题、返回、HEAD/status | AC1 多父组全枚举；AC2 延迟父/文件选择；AC3 缺失对象／非文本 |
| GH17 | 原生／helper 或组件补充 | 867–886 三份实际文本均 read_only、无 merge-actions；尝试 i/x；更换第三父并返回 | AC1 行映射/同步滚动断言；AC3 延迟父对；AC4 缺侧/二进制/缺失对象 |
| GH18 | 原生／helper 或组件补充 | 239–269 光标单行正确两提交、内容、返回物理行 | AC1 多行/字符选区；AC2 折叠/占位/改名源；AC3 新文件/空/浅缺失；见 H2 |
| GH19 | 原生／helper 或组件补充 | 同上，只增加查询前一行未保存 prefix，验证行偏移/dirty/磁盘 | AC1 删除/混合原生；AC2 算法单测有边界；AC3 查询期间编辑/撤销/保存/外部更新未覆盖 |
| GH20 | 原生／helper 或组件补充 | 204–221 未提交标签+root OID、保留 editor、结果显示后编辑移除注释 | AC1 历史版本和多作者逐行；AC2 折叠/横纵自动；AC3 迟到结果和类型失败 |
| GH21 | 原生／helper 或组件补充 | 178–191 Blame→实际 commit diff→前一版本文本/OID→原 editor | AC2 多父/改名/替换候选 helper 有补充；AC3 候选取消；AC4 多级/源变化竞态 |
| GH22 | 原生 | 131–154 长边显示开关、OID 集合不变、定位真 parent、恢复原 edges | AC2 所有排序/简化/过滤组合；AC3 跨详情/跨页几何；AC4 按需 Git 查询计数 |
| GH23 | 原生 | 110–124 行减少/fold ID、保护节点、展开后行增、关闭折叠恢复所有 OID | AC1 精确数量/未加载尾；AC3 简化/排序/筛选/迟到组合；AC4 原生大规模 |
| GH24 | 原生／guest | 65–97 一仓库查询/图形选项冷重启；guest persistence 存储/导航/损坏补充 | AC1 所有新增页面及 dirty；AC2 关闭期间变更；AC3 多项目/实例；见 H3 |
| GH25 | 原生／Session／安装日志 | 29 原生单例、旧包、实际安装、独立性能对比有日志；性能用例检查 refs/HEAD/status | AC1 完整调查串联；AC2 图形模式组合与全部 E08–E15 风险路径未补齐；不能由单例总数宣布全部 102 AC 通过 |

## 后续关闭条件

1. 先修复完整 Session 分页失败、仓库失效刷新及冷恢复引用校验，并用本轮红测及原始旧包重新对照；保持既定资源预算。
2. 定位 GH07 快速 Esc、q 的输入竞态；分别覆盖正常返回和快速连续输入，保留四次失败记录。
3. 将过时测试迁移到真实新契约，不只改成“面板存在”或删除断言；提交、推送、冲突等后半程必须真正执行。两条冷恢复／提交区域失败也需查明原因。
4. 按逐单表补齐危险写操作的实际菜单输入、取消／保存失败／重启，真实块箭头，完整只读副作用快照，查询竞态、选区和调查现场恢复。
5. 所有上述失败和验收缺口有新证据关闭后，再更新各工单验收状态。现有“已实现”记录可以保留，不能继续据此宣称全部 209 项 AC 已通过。

**静态审查计数：Standards 2 项，最高 P2；Spec 6 组，最高 P1。两个轴有重叠关注点，不相加为独立产品缺陷数。**
