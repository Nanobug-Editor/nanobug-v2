# 文件变更同步执行记录

2026-12-05：用户通过 implement 技能授权执行全部 10 张工单，沿用已审阅的场景拆分、测试接缝及验收矩阵。当前分支 main，起始 HEAD e9a6d06845382e7e463391dd9372399025e2d708。其他任务已有改动单独备份并保留，提交仅包含本任务。

| 工单 | 状态 | 证据 |
| --- | --- | --- |
| 01 外部内容同步 | 完成 | 首个原生测试验证真实外部写入、无需额外输入、身份和干净状态保持 |
| 02 目录浏览同步 | 完成 | 目录新增、选择保持及 picker 更新原生测试通过；根节点保持随树滚动 |
| 03 内部操作同步 | 完成 | 已接入成功写入/实际 PathChange 回执；禁用原生通知、延后轮询的保存场景通过 |
| 04 外部删除与移动 | 完成 | Windows 分离 rename 提示结合文件身份核对；原生重命名后保存目标测试通过；缺失/安全重建库测试通过 |
| 05 冲突处理 | 完成 | 持久标签状态；checktime 使用现有原生比较与真实基线合并；原生过期决定拒绝测试通过 |
| 06 历史统一观察 | 完成 | 原有 30 秒磁盘轮询已移除，草稿定时器保留；独立有界归档队列，已跟踪关闭文件原生测试通过 |
| 07 实时预览 | 完成 | picker 同路径版本刷新原生测试通过；图片代次失效、Markdown 异步资源依赖已接入，本地引用图片真实像素测试通过：改写/删除/重建，无额外输入 |
| 08 插件与语言订阅 | 完成 | SDK 新旧默认/独立通道；真实 Git 面板无需输入更新；真实 rust-analyzer 未打开依赖类型更新通过 |
| 09 恢复与压力 | 完成 | 有界原生提示、按需内容与注册模式的分片修复；故障、背压、慢读隔离与真实 Git/构建压力通过 |
| 10 集成与 Windows 交付 | 完成 | 全量、原生、审查、构建及便携版烟测完成；本记录随独立任务提交交付 |

使用 implement、tdd、codebase-design 和 documenting-code；完成后使用 code-review 双轴审查与 git-commit 提交。结构与版本约束以规格、逐单 AC 和仓库约定为准，未通过验证不标记完成。

## 本轮确认与基线

- 用户确认沿用当前其他任务的滚动配置：文件管理器项目根节点随目录树滚动。相关规格 US36、T09 与工单 02 已修正，刷新不恢复根节点吸顶。
- 其他任务起始改动备份：C:/Users/Tmiracle/AppData/Local/Temp/nanobug-file-sync-baseline-ca93c8bba87f4e55a310cd6e323e61d4；包含 tracked.patch、index.patch、status.txt 及 49 个已有修改文件。
- 依赖采用 notify 8.2.0，其原生事件只作候选，实际文件版本和浅目录快照由后台核对。资料：https://docs.rs/notify/8.2.0/notify/ 。
- 并行任务运行同一个测试 EXE，曾导致 LNK1104。后续本任务原生测试使用 `--config 'profile.test.package.nanobug.codegen-units=128'`，生成独立测试 EXE；不改变测试断言或运行模式。

## 已运行验证（过程记录，当前状态以最终验收为准）

- 外部内容原生测试：先失败（5 秒内无更新），接入后通过（身份和干净状态保持，无额外输入）。
- 目录新增与选择保持原生测试：先失败，后台浅目录投影接入后通过。
- 文件选择器原生测试：初始夹具因普通打开入口定位项目的父目录而失败，已改用明确目录的选择入口并校验初始文件可见；修正后通过，不能将夹具错误作为功能失败证据。
- 尚未完成各工单全部 AC、全量测试、审查、便携版打包与提交。

## 后续验证增量

- 8 个 `native_file_sync_` 原生场景全部通过（3.30 秒），涵盖外部文本、目录、picker、内部无系统通知保存、可靠重命名、脏冲突过期确认、已跟踪未打开文件历史，以及同路径实时预览。
- 3 个 `cargo test --lib file_sync_` 文档测试通过：显式再次处理冲突、磁盘版本再校验与合并撤销、缺失重建不覆盖后来出现的文件。
- 前台图片解码失败改为 GridToast；Markdown 本地图片改为有界后台解码和代次校验，仍保持原来的目录/符号链接访问边界。
- 本记录的“通过”仅对应已列场景，工单仍需其余 AC、SDK/语言/Git 消费、恢复压力、全套检查、代码审查、Build.ps1 与任务独立提交。

- `cargo test --lib --locked`：此前 360 passed、23 ignored（新增 08 代码后仍需受影响及最终门禁）。
- SDK 协议测试先因不识别订阅输出失败，新增 `file-changes-2026-12-05-1` 后通过；旧输入不携带新能力，新事件与草稿/文档通道独立。
- Git 消费仓库 `C:/Projects/RustProjects/nanobug-git-plugin`：已有其他任务变更先备份到 `C:/Users/Tmiracle/AppData/Local/Temp/nanobug-file-sync-git-baseline-y68o53jt`，保存原始 ZIP/WASM 供旧产物兼容验证；本任务只增加订阅/被动只读查询及防止 status 自写 index 的 `GIT_OPTIONAL_LOCKS=0`。
- Git 消费行为测试先失败，接入后通过：只读重查、保留提交草稿与焦点。新 WASM/helper/ZIP 已构建，版本沿用当前工作区 0.1.36，尚未提交或安装到用户配置。
- `native_file_sync_real_git_updates_without_input` 通过（20.63 秒）：真实临时仓库，外部新增未打开文件及 checkout 新分支后，原生面板自动显示文件与分支，不调用测试刷新；HEAD 提交不变，文件仍未跟踪，无 index.lock。
- LSP 登记测试先返回 Unsupported client method，接入动态登记/撤销后通过；使用 globset 0.4.18 处理 LSP glob，统一监听器承担有界补查，不在适配器另起原生监听或轮询。
- `real_file_sync_updates_unopened_rust_dependency` 通过（1.55 秒），实际 rust-analyzer 1.98.1 (48a229ce 2026-09-01)：仅打开 lib.rs，外部改变 dependency.rs 返回类型后，真实 hover 从 usize 更新为 str。发现服务器将全局用户配置与项目文件合并登记，已仅接纳项目读取范围并记录被排除数量，避免整组拒绝。
- 尚未宣称 08 完成：旧原始产物回归正在运行，实例/订阅代次、慢消费及更完整过滤矩阵还需验证；09/10、Build.ps1、双轴审查和本任务独立提交仍待完成。

- 旧原始 Git ZIP 回归 `native_git_panel_opens_from_leader_without_changing_head` 通过（47.92 秒）：使用备份 ZIP，未重编译旧消费者，覆盖 leader 入口、实际 native 面板及现有复选行为，HEAD 不变。
- Session `file_subscription_authority_lifecycle_and_scopes_reject_stale_delivery` 通过：能力与既有 ReadProject 授权、路径/事件类型过滤、旧运行代次/旧订阅修订/旧根路径拒绝、取消释放。
- SDK 2 项协议/范围/慢消费上限测试通过；超过 256 个积压路径转为明确 rescan，不宣称每个原始事件都必达。
- 新增文档基线恢复回归先失败，新增 StatusChanged 后 4 个 `file_sync_` 库测试通过；被动错误按 60 秒、最多 128 条去重，显式冲突操作仍可再次提示。
- 原生监听初始化/传输失败已加入 2～30 秒受控重试，按需轮询保持；目录移动后重建原生句柄；尚待故障/压力测试。文件读取的身份核对允许明确打开的文件链接，但不据链接进行重命名推断。

- 09 的 4 个恢复测试通过：同尺寸同修改时间改写、提示溢出显式 rescan、取消/重订阅，目录消失返回，Windows 共享锁读失败保留状态、原生传输中断后的重新创建。使用私有可控时间入口调用同一生产观察路径。
- 40 × 1 MiB 文件压力测试先失败（单批 41,943,040 字节），新增 4 个固定 I/O worker 与 32 MiB 发布上限后通过，实测峰值 4,194,304 字节、0.25 秒。一个阻塞读取不阻止另一个文件完成的门控测试通过。消费者全部释放后 reader 线程释放；Workspace 保留原始读取 epoch 的文档/目录版本，避免迟到读取匹配到新的 UI 快照。
- 6 项 filesystem::changes 测试合跑通过（0.29 秒）。原生 10 项合跑有 9 项通过；Git 场景因测试未等待 SettingsChanged 消费就发送打开命令失败（状态为 Module is adopting updated settings），已补上与既有测试相同的设置采用等待，正在重跑。
- 归档队列减为 1 个批次；已完成回执在延迟读取完成后按精确版本重新关联，避免依赖原始通知同批到达。历史迟到观察覆盖较新 Saved 顺序的测试先失败，新增存储锁内写入前版本前置条件后通过（0.03 秒）。这是一项写入校验，未恢复独立磁盘轮询。历史订阅整理从逐文件重复搜索改为一次索引。
- 仍需：模式补查目前在 monitor 内串行执行，需要隔离慢模式读取并明确全局预算；大批量真实 Git/终端与 UI 响应测量、关闭重开/跨项目/预编辑/历史迁移组合回归，各单剩余 AC，完整套件、最终双轴审查、Build.ps1 和任务独立提交。

## 最终验收（2026-12-05）

### 实现与审查闭环

10 张场景工单均已实现；78 条 AC 逐项结果见 drafts。T01–T20、US01–US62 的导航见 docs/文件变更同步实现与验收.md。

双轴 code-review 分别审查仓库标准和规格。历史存储锁阻塞自动重载、历史根迁移持久化/目标碰撞、连续 A→B→C 移动、旧项目批准迁移新 opening、目录分批失效、提示 owner 和隐藏项目串提示等发现均已修复复核，无剩余 P1/P2。

提交候选独立于并行统一 UI 迁移，两个隔离 worktree 位于 C:/Users/Tmiracle/.codex/worktrees/file-sync-validation/。旧架构的冲突 flush 放在 plugins/manager_input.rs；当前工作区保留并行迁移后的 ui_updates 入口。候选剔除一行并行任务的 Manager 物理坐标适配；主工作区保留它以匹配新几何。根节点随树滚动及对应 file_tree、pointer fixture 是用户明确确认的配置，纳入候选。

并行 UI 新增 Input.ui 时，当前工作区 6 处 runtime 测试初始化漏填字段，已补 None；这些 UI 字段不进入文件同步候选。新 UI 不发布未改变的面板，当前 Git 测试按调用完成判断设置已采用，旧候选保留旧发布修订入口。

### 测试命令与结果

| 对象 | 命令或 test-output 日志 | 结果 |
| --- | --- | --- |
| 主仓库独立候选 | cargo test --workspace --locked --offline --target-dir C:/Projects/RustProjects/nanobug/target --config 'profile.test.package.nanobug.codegen-units=64' -- --test-threads=2；file-sync-isolated-full.log | 1033 passed，0 failed，231 ignored |
| 当前组合工作区 | cargo test --workspace --locked --offline --config 'profile.test.package.nanobug.codegen-units=128' -- --test-threads=2；file-sync-source-final.log | 1103 passed，0 failed，241 ignored |
| 原生文件同步 | 候选 cargo test --bin nanobug ... native_file_sync_ -- --ignored --test-threads=1 --nocapture；file-sync-isolated-native.log | 14 项通过；Git 夹具入口修正后单项通过，合计 15 项通过 |
| 候选实际 Git | NANOBUG_GIT_PLUGIN_ZIP 指向候选 ZIP；file-sync-isolated-git-native.log | 1 passed，20.66 秒 |
| 当前实际 Git | 当前 0.1.36 ZIP；file-sync-source-git-native.log | 1 passed，28.21 秒；新文件/新分支自动显示，HEAD 与未跟踪状态保持 |
| 真实语言服务 | cargo test --lib ... real_file_sync_updates_unopened_rust_dependency -- --ignored --test-threads=1 --nocapture；file-sync-isolated-rust-analyzer.log | 1 passed，4.85 秒，真实 rust-analyzer |
| Git 独立候选 | Git 候选全套；file-sync-isolated-git.log | 125 passed，0 failed，1 ignored |
| Git 当前工作区 | Git 工作区全套；file-sync-git-final.log | 140 passed，0 failed，1 ignored |
| 旧消费者兼容 | 备份原始 Git ZIP，未重编译；native_git_panel_opens_from_leader_without_changing_head | 通过，47.92 秒，HEAD 保持 |
| 本机压力 | native_file_sync_git_bulk_changes_keep_input_responsive | 500 文件 checkout + 1500 构建写入，1.90 秒，62 次前台命令，最长回调 2.55 ms |
| 读取/背压 | 40×1 MiB、门控慢 reader、600 匹配文件重放及关闭重开 | 单批峰值 4194304 字节；慢对象不阻塞其他对象，取消/恢复通过 |

ignored 是仓库中需要显式环境的用例，不计为通过；本任务列出的原生和真实消费者场景另外用 --ignored 执行。Git 夹具由无效 section: work 改为公开的 section: commit。当前新 UI 的设置等待也采用对应的新旧兼容条件；有一次原生启动通道超时，重新执行同一命令通过，未放宽功能断言。

### Windows 便携版交付

在当前 checkout 运行 ./Build.ps1，退出 0，日志 test-output/file-sync-build.log。脚本正常关闭旧版 PID 50252，替换并重启新版，实际窗口已由 computer-use 确认。

| 产物 | 大小（字节） | 本地时间 |
| --- | ---: | --- |
| dist/Nanobug.exe | 91868672 | 2026-12-05 19:00:43 |
| dist/nanobug-plugin-runtime.exe | 54953472 | 2026-12-05 18:59:48 |
| dist/Nanobug-Windows-Preview.zip | 50038852 | 2026-12-05 19:00:46 |

便携版烟测使用独立临时文件：从 file sync before 外部改写成 file sync after external write，期间不发送窗口输入，截图确认自动更新。随后使用真实中文输入法候选输入“想”，Esc 后第一个 :w 命令正常执行；磁盘读回 file syn想c after external write，标签脏标记清除，检查进程 stderr 为空。第一次保存尝试遇到窗口消失，重开后的完整中文输入/退出/保存流程通过；不把不完整尝试计为通过。

候选 Git WASM/helper/ZIP 与当前 0.1.36 ZIP 均构建成功；0.1.36 已通过便携版内置安装 CLI 安装，退出 0，installed=1、failed=0。回执：C:/Users/Tmiracle/AppData/Local/Temp/nanobug-file-sync-install-59e3cf24c7c441a0bfdb9e2348a8452d.json。候选提交保持 HEAD 的 0.1.26，不混入并行任务的版本和 UI 迁移。

### 验证边界与提交

- 真实 UNC 断连、真实 OS 休眠及其他操作系统没有可用本机环境，未执行；故障适配器/可控时间测试不能代替这些实测。
- 所有容量与延迟数字来自上述 Windows 本机；阻塞系统调用的取消仍受平台支持限制。
- 本次提交采用独立验证的候选；当前工作区保留其他任务的 UI、面板、版本和文档改动。未执行远端推送。

- 最后补充候选原生 pointer 回归：4 passed，0 failed（file-sync-isolated-pointer.log），包含根节点随树滚动、点击、标签切换/关闭和六像素分隔条。旧吸顶测试曾读到空 pinned 区域，已按用户确认的随树滚动更新夹具；未修改生产行为来迎合旧预期。
