# 文件本地历史：IntelliJ IDEA 与 VS Code

核查日：2026-12-02。本文只调查和提出候选方案；Nanobug 尚未据此实施。用户指定未来存放位置为安装目录下的 `data/history`。

证据分为两层：**官方文档**描述产品对用户提供的行为；**源码观察**只描述本文固定版本的实现。VS Code 源码使用已发布的 `1.149.0` tag；IntelliJ Community 使用核查时主干提交 `bba12d03ec134be45941c864d9df5ceef940e6d1`，不能把该主干的内部细节当成所有已发布 IDEA 版本的保证。VS Code 的发行身份由[官方 release][v-release]核对。

## 核心比较

| 项目 | IntelliJ IDEA | VS Code 内置 Local History |
| --- | --- | --- |
| 面向的对象 | 项目、目录、文件及部分代码的变化历史 | 单个文件的保存版本，呈现在 Timeline |
| 采集入口 | IDE 操作和 VFS 文件事件；特定动作边界还登记未保存文档 | 保存成功事件；手动创建条目；IDE 内移动/重命名迁移历史 |
| 存储模型 | 按操作分组的变更日志，内容变更引用 VFS 中的旧内容 | 每条独立的完整文件副本，加每文件 JSON 索引 |
| 默认限制 | 官方说明为最近 5 个有修改的工作日；没有核实到可靠的总字节数上限 | 启用；自动采集文件不超过 256 KiB；每文件 50 条；同来源 10 秒内替换最后一条 |
| 恢复范围 | 整文件、部分代码、目录/多文件、已删除文件 | 恢复选定条目的完整文件内容；可找到已删除文件的既存历史 |

表内行为与默认值依据[IDEA 官方帮助][i-help]、[VS Code 官方说明][v-help]、[VS Code 设置定义][v-settings]及下文源码；“变更日志”不等于逐行文本差分。

## IntelliJ IDEA

### 触发与覆盖范围

官方说明涵盖 IDE 内及外部的有意义变化，并可在运行测试、部署、提交等事件标记标签。可从项目、目录或文件查看历史，也能恢复删除的文件或抽取旧版本中的一段代码。[官方帮助][i-help]

源码把 VFS 的内容变更、创建、复制、移动、重命名、删除等转换为历史事件；内容事件在变化前取得旧内容，删除前构造被删除的条目树。VFS refresh 的一批变化以外部变更分组，IDE command 也作为分组边界。这里的“外部改动”依赖 IDE/VFS 实际观察到事件，不能解释为 IDE 关闭期间的系统级连续监控。[事件分派][i-events]

未保存文档在本地历史 action 的开始/结束和 system label 等检查点被登记；`IdeaGateway` 遍历未保存文档，以 modification stamp 跳过未变内容，保留文档内容及此前状态。故它可以涵盖尚未写回源文件的编辑，但本次证据不支持“每次按键都立即、可靠地持久化”的承诺。[事件分派][i-events]、[LocalHistoryImpl][i-impl]、[IdeaGateway][i-gateway]

源码还对适用文件过滤：项目排除/忽略项及部分特殊文件不跟踪；普通二进制文件的内容变化默认不进入这条文本内容版本路径。因此“跟踪项目变化”不是所有字节、所有文件都必然可恢复。[IdeaGateway][i-gateway]

### 实际存储结构

`ChangeListImpl` 将同一操作中的变更归入 `ChangeSet`，持久层将它序列化为二进制记录；记录表有前后记录关联及时间戳。创建、移动、重命名、删除等是结构性事件，并非每次复制整个项目目录。[ChangeListImpl][i-change-list]、[PersistentChangeListStorage][i-persistent]、[LocalHistoryStorage][i-storage]

`ContentChange` 保存旧内容引用和旧时间戳，回溯时把条目的内容替换为旧内容。`StoredContent` 序列化的是 content ID，具体字节由 `PersistentFS` 的 `storeUnlinkedContent`、`acquireContent`、`contentsToByteArray` 管理。准确概括是**操作日志 + VFS 内容存储**；不能将其简化为只存文本 diff 的增量链，也不应照搬成一个独立 JSON 快照库。[ContentChange][i-content-change]、[StoredContent][i-content]

官方位置为 IDE system directory 下的 `LocalHistory`。Windows 典型路径是 `%LOCALAPPDATA%\JetBrains\<product><version>\LocalHistory`；system directory 可由 `idea.system.path` 改变。源码的日志入口名为 `changes`，但内容 ID 依赖 VFS，所以不能据此推断单独复制 `LocalHistory` 子目录就是完整、可移植的备份。[官方帮助][i-help]、[存储初始化][i-util]、[StoredContent][i-content]

### 保留与可靠性边界

官方默认最近 **5 个有修改的工作日**，可在 Advanced Settings 调整。官方同时说明存在时间和容量约束，历史不保证永久保留，升级 IDE 也可能清除历史。[官方帮助][i-help]

当前主干按配置清理旧变更并释放其内容；存储格式版本或 VFS 创建时间不匹配时会重建存储。主干还存在内存缓冲及周期 flush，不能把“已在内存登记”直接等同于崩溃后一定保留。[存储初始化与清理][i-util]、[持久层][i-persistent]、[LocalHistoryImpl][i-impl]

**未证实项：**本次没有查到可作为公开保证的默认总容量字节数、每文件版本数或类似 VS Code 的统一 10 秒合并配置。分组由操作边界决定；不据此杜撰固定时间窗口。VFS 底层的压缩、去重算法和空间占用也未在此次核查中展开。

## VS Code

### 触发与恢复语义

官方在 1.66 引入内置本地历史：根据设置，每次保存编辑器时增加记录，每条含创建时的完整文件内容；可以比较、恢复、删除、重命名历史条目，另有手动创建和跨文件查找恢复命令。当前帮助仍提供这些入口。[1.66 发布说明][v-release-notes]、[当前帮助][v-help]

`WorkingCopyHistoryTracker` 的内容变化事件只更新版本计数；真正添加历史发生在已存储文件的保存事件。相同内容版本的重复保存会跳过。普通未保存编辑、尚未命名缓冲区不会因打字本身形成这种历史；自动保存则能经保存事件进入历史。[Tracker][v-tracker]

Tracker 的文件操作监听只处理 MOVE：编辑器内移动/重命名会尝试迁移对应历史，并附加来源信息。没有看到把任意外部文件修改或 DELETE 事件转成新快照的分支。因此外部覆盖、删除前的最后状态没有自动补拍保证；删除后的恢复依赖此前已有的历史。外部重命名也不能据此保证自动关联。[Tracker][v-tracker]、[History service][v-service]

恢复命令会要求确认，用历史文件内容覆盖目标，再登记恢复来源的新条目。其含义是恢复整文件内容；目录/多文件原子回退不是这里的内置模型。用户仍可在比较视图自行选取所需内容。[恢复命令实现][v-commands]

### 实际存储结构与位置

源码以资源 URI 字符串的 hash 命名文件历史目录，目录中有 `entries.json` 和完整内容文件。索引含格式版本、资源 URI、条目 ID、时间戳、来源等；内容文件使用随机名称及原扩展名，通过文件服务 `cloneFile` 建立独立快照。这里没有文本 diff 链；`cloneFile` 是否由平台优化复制，不改变每个条目可直接读取完整内容的逻辑。[History service][v-service]

原生环境把 `History` 放在应用设置目录下，即通常的用户数据目录中；源码的准确表达式是 `joinPath(appSettingsHome, 'History')`，并非安装目录。连接远程时优先使用远程历史目录；官方也说明无文件系统的某些 Web 场景使用 IndexedDB。[环境路径][v-environment]、[History service][v-service]、[1.66 发布说明][v-release-notes]

### 当前默认限制

以下已直接核对 `1.149.0` 的设置定义与 Tracker，既不是第三方扩展参数，也不只是早期发布说明的值。[设置定义][v-settings]、[Tracker][v-tracker]

| 设置 | 默认值与含义 |
| --- | --- |
| `workbench.localHistory.enabled` | `true` |
| `workbench.localHistory.maxFileSize` | `256`，实现乘以 1024，即 256 KiB；超过的文件不自动记录 |
| `workbench.localHistory.maxFileEntries` | 每文件 `50` 条；超过则清理最旧条目 |
| `workbench.localHistory.mergeWindow` | `10` 秒；同一来源且距离最后条目不超过窗口时，**替换最后条目**，不是把两个 diff 拼接 |
| `workbench.localHistory.exclude` | 用 glob 排除文件；改变设置不追溯删除既存记录 |

上述设置与已查服务中没有按天过期或全库总字节数限额；这仅是本次源码观察，不宣称所有部署永远无限保存。每文件条数与大小受控也不能保证全库不随文件数量增长。合并替换意味着密集保存的中间状态可能不保留。[设置定义][v-settings]、[History service][v-service]

## 对 Nanobug 的候选建议

以下是本次设计建议，**不是两款产品的既有行为，也尚未获选实施**。

建议第一版采用接近 VS Code 的**完整内容快照 + 元数据索引**，保存在用户指定的安装目录 `data/history`。它的读取、比较、恢复和回收可以按单条快照进行，不必先引入 IDEA 那样依赖项目结构事件与 VFS 的回溯系统。

为 Nanobug 选择以下语义会比机械照抄默认值更重要：

1. 保存成功后记录新状态；首次覆盖已有文件前保留磁盘旧状态，否则第一次保存可能丢失最需要救回的内容。
2. 编辑器自身执行删除、覆盖、重命名前建立检查点，重命名后延续稳定的文件历史身份；外部变化另定捕获范围。
3. 用内容 hash 去掉相同内容；普通连续保存允许时间合并，但删除前、恢复前及手动检查点应保留。
4. 同时提供每文件条数、保留时间、全库容量预算，避免全库随文件数无界增长；具体值待需求确定。
5. 恢复前保存当前状态，并清楚区分“恢复到编辑缓冲区”与“立即覆盖磁盘”；未保存编辑的崩溃恢复另行定义，不能用保存历史替代。

用户已确认原型和实现方向，并明确要求先确定历史保存方案再开始编写代码。本轮只完成调查；当前待确定的是记录范围与保存策略。

## Nanobug 当前代码与公共差异模块

当前撤销树保留有限的编辑状态，持久 undo 档案还要求当前文本摘要匹配；崩溃恢复按缓冲区原子替换最新草稿。两者均不能直接提供长期、独立可浏览的文件版本时间线。[撤销模型](../../src/document/history.rs)、[undo 档案](../../src/document/history/file.rs)、[恢复存储](../../crates/nanobug/src/grid/workspace/recovery/store.rs)

常规保存具有磁盘基准检查和原子替换路径；历史应捕获本次实际写入的不可变内容，并在保存成功后登记“已保存”事件，不能等后台工作时再读取已经变化的缓冲区。首次覆盖前保留原磁盘基线；文本快照还须保留 BOM、换行格式等信息。[文档读写](../../src/document/mod.rs)

Git 插件当前负责 Histogram 差异计算、对齐行和变化块，并生成 SDK 的文本投影；选择性提交还会再次计算变化块。宿主已有 Vim 文本窗、投影绘制和同步滚动。三栏当前由三个普通文本窗组成，冲突处理也在插件中。[差异计算](../../../nanobug-git-plugin/src/repository/diff.rs)、[选择性提交](../../../nanobug-git-plugin/src/repository/commit.rs)、[双栏视图](../../../nanobug-git-plugin/src/guest/view.rs)、[三栏视图](../../../nanobug-git-plugin/src/guest/merge.rs)、[冲突处理](../../../nanobug-git-plugin/src/conflict.rs)、[宿主投影](../../crates/nanobug/src/grid/windows/editor/native_presentation.rs)

按用户要求，后续实施应将职责收拢为：

- 编辑器公共计算模块：双向差异、行内差异、行对齐、变化块、三方合并与冲突状态。独立于 Git 和历史存储。
- 编辑器公共对比窗口：双栏及三栏布局、原生 Vim 输入、同步滚动、差异跳转、只读源与可编辑结果；本地历史和插件面板共用。
- SDK：提供计算请求和内嵌对比窗口入口，由宿主维护会话。三方合并接收 `base/ours/theirs`，结果是另一个文档；界面仍显示“当前 / 结果 / 合入”。
- Git 插件：保留 Git 对象读取、仓库版本校验、提交/暂存等业务写入；不再自行实现差异和合并文本算法。选择性提交必须消费与预览一致、绑定源版本的变化描述，避免两次计算得到不同块编号。

拟采用完整快照的压缩内容对象，并按内容摘要去重；索引保存稳定文件身份、路径变化、时间、来源和内容引用。差异在浏览时计算。未保存编辑是否也形成可浏览检查点、默认保留时间和容量仍属于本轮建议，不是已经实现或已确认的产品行为。

安装路径还有一项实际约束：现有安装版检测到 `nanobug.installed` 后，把通用 data 根目录转到 `%LOCALAPPDATA%/Nanobug`；安装器默认使用 Program Files，尚未为历史配置单独写权限。遵循用户指定的 `<EXE目录>/data/history` 时，需要独立定位该路径并配套处理数据子目录写权限及多用户隔离，不能直接复用当前通用 data 函数后声称路径相同。[数据路径](../../src/app_data.rs)、[安装器](../../packaging/windows/installer.iss)

[i-help]: https://www.jetbrains.com/help/idea/local-history.html
[i-events]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/integration/LocalHistoryEventDispatcher.kt
[i-impl]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/integration/LocalHistoryImpl.kt
[i-gateway]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/integration/IdeaGateway.java
[i-change-list]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/ChangeListImpl.kt
[i-persistent]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/PersistentChangeListStorage.kt
[i-storage]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/LocalHistoryStorage.java
[i-content-change]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/changes/ContentChange.java
[i-content]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/StoredContent.java
[i-util]: https://github.com/JetBrains/intellij-community/blob/bba12d03ec134be45941c864d9df5ceef940e6d1/platform/lvcs-impl/src/com/intellij/history/core/LocalHistoryStorageUtil.kt
[v-release]: https://github.com/microsoft/vscode/releases/tag/1.149.0
[v-release-notes]: https://code.visualstudio.com/updates/v1_66#_local-history
[v-help]: https://code.visualstudio.com/docs/editing/getting-started/userinterface#_timeline-view
[v-settings]: https://github.com/microsoft/vscode/blob/1.149.0/src/vs/workbench/browser/workbench.contribution.ts
[v-tracker]: https://github.com/microsoft/vscode/blob/1.149.0/src/vs/workbench/services/workingCopy/common/workingCopyHistoryTracker.ts
[v-service]: https://github.com/microsoft/vscode/blob/1.149.0/src/vs/workbench/services/workingCopy/common/workingCopyHistoryService.ts
[v-commands]: https://github.com/microsoft/vscode/blob/1.149.0/src/vs/workbench/contrib/localHistory/browser/localHistoryCommands.ts
[v-environment]: https://github.com/microsoft/vscode/blob/1.149.0/src/vs/platform/environment/common/environmentService.ts
