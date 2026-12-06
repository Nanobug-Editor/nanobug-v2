# Git 历史功能完善规格（IDEA 对照）

确认日期：2026-12-06。版本：**1.0**。状态：**正式方案已确认，待实施；主测试接缝及配套 25 张垂直切片工单均已确认。** 远端议题尚未发布，功能实施尚未开始。见[正式工单方案](Git历史功能完善工单拆分方案.md)。

本规格统一此前 IDEA 对照中需要完善的 Git 历史能力，作为实施与验收的正式需求依据。范围包含历史查询、拓扑展示、文件与代码追溯、合并结果审阅、跨版本比较及修订版仓库浏览。与已批准的“Git 菜单与差异编辑”规格重合的能力在此列为复用依赖，不重复建立另一套实现，也不改变其已经确认的编辑和保存规则。

## Problem Statement

用户看到 IDEA 中淡化显示的合并提交、多个分支交织的历史和文件追溯入口后，难以判断 Nanobug 是否遗漏了某类提交。当前 Git 查询已经读取真实父提交并显示拓扑，但按单个引用进入历史的方式无法覆盖全分支总览和组合筛选；合并提交缺少明确的视觉区分。

用户需要从项目、目录、文件乃至一段代码追查变化，确认“谁在什么时候改了什么、文件改名前在哪里、合并最终保留了什么”。目前这些 Git 历史入口和追溯链条尚不完整，容易把本地历史误当成 Git 文件历史，或者把列表中的上一条记录误当成真实父提交。

用户还需要在不同提交、本地工作区及完整历史项目之间连贯比较。若每个入口分别实现文件树、差异窗口和导航，会造成焦点、返回、只读属性、未保存内容及性能行为不一致。大型仓库和连续筛选下，查询结果必须准确，不能为了显示完整历史而阻塞键盘与滚动。

## Solution

### 1. 目标体验

保留 Nanobug 已确认的全屏 Git 面板、项目 Tab、左侧引用树、提交窗口、底部按键提示，以及提交列表内部展开详情的布局。参考 IDEA 的历史查询和审阅能力，不复制其窗口布局或覆盖 Nanobug 已确认的键鼠行为。

历史窗口顶部增加紧凑查询工具栏，提供范围、作者、日期、路径与消息搜索。用户能够从当前分支扩展到多分支或全部引用，查看合并提交并沿真实父子关系导航。搜索、筛选和图形选项可组合使用，返回时保留查询条件与原选中位置。

从资源管理器和编辑区进入 Git 文件、目录或选区历史；从 Blame 定位行作者和对应提交。文件重命名可追溯，历史合并可用只读三栏审阅。跨版本比较和完整修订树使用现有公共 Comparison、GridTree 与菜单流程。

### 2. 统一完成清单

以下 F01–F12 是本规格的功能编号，不是远端议题或已完成标记。复用项同样需要从新增历史入口联合验收，不能因为另一份工单写有“已实现”而自动认定完成。

| 编号 | 必须交付的能力 | 本次核对的基线与责任 |
| --- | --- | --- |
| F01 | 普通、首提交、合并提交的正确识别与合并提交淡化 | 已读取全部父提交；补充显示与可关闭的淡化选项 |
| F02 | 当前分支、指定引用、多分支、全部引用的历史范围 | 单引用历史已有；新增多引用查询、去重和查询快照 |
| F03 | 拓扑/时间优先排序、第一父链、隐藏合并、长线及线性段折叠 | 已有分页拓扑；新增显示选项并保持关系准确 |
| F04 | 消息搜索及作者、日期、路径的组合筛选 | 新增查询条件、工具栏与异步结果协调 |
| F05 | 哈希/分支/标签定位及父子提交、分支头导航 | 哈希定位和筛选协同需补充；复用已批准菜单规格的引用及父子导航 |
| F06 | Git 单文件、目录及多路径历史 | 新增上下文入口、查询范围和返回路径；与本地历史区分 |
| F07 | 文件重命名识别、旧路径追踪和改名展示 | 当前普通详情查询禁用重命名识别；需完善变更路径模型 |
| F08 | 当前行、代码选区的 Git 历史 | 新增行范围查询、版本映射与未提交内容处理 |
| F09 | Git Blame、行归属、提交跳转和继续追溯 | 新增查询及宿主行号槽展示；不依赖语言服务器 |
| F10 | 按父提交分组的合并详情与只读三栏结果审阅 | 已能选择真实父提交双栏比较；新增分组和三栏审阅 |
| F11 | 任意两提交比较、明确基准，以及与当前工作区比较 | 新增任意提交对的历史入口；复用已有本地比较和共享文档能力 |
| F12 | 浏览任意提交的完整仓库目录并打开历史文件 | 已批准菜单规格和当前修订树实现为基础；补齐历史查询入口的联合验收 |

### 3. 必须保留的使用约定

- `<leader>gg` 打开 Git；项目 Tab 保留，底部状态区显示上下文快捷键。关闭和重开沿用当前的 `q` 与缓存恢复约定。
- 引用树上下移动只选中；`Enter/l` 或已有双击动作进入该引用历史，不签出分支。目录节点继续使用已有展开、折叠行为。
- 提交项单击只选中；`Enter` 或双击在列表内部展开。顶部保留当前提交，底部保留后续最多三条，详情在拓扑右侧，轨道连续延伸；不恢复“提交详情”外框。
- `Esc` 先退出输入或局部菜单，再沿当前导航层级返回；最外层保持 Git 面板，`q` 关闭。新入口不能把既有返回行为改回旧版本规则。
- 标签、本地分支、远程分支及文件树使用 GridTree；目录使用宿主文件夹图标，标签和分支使用既有插件图标。
- 提交描述溢出省略，时间格式保持 `YYYY-MM-DD HH:mm:ss`，列间留有边距，行选择光标位于文字左侧独立槽位。
- 双栏历史差异左侧为当前选中版本，右侧为真实比较基准；行号朝向中间。继续使用红色删除、绿色新增、浅黄色修改的低透明背景标记。
- 差异与历史文件复用已安装语言插件的高亮服务，不为本功能启动语言服务器。
- 所有提示使用所属窗口内容区右上角的 GridToast，不加入内容正文、不预留提示行、不夺取焦点。

## User Stories

以下故事使用技能要求的 `As an …, I want …, so that …` 格式；交互和验收约束以后文中文决策为准。

1. As a Git user, I want merge commits to be recognized from their parents, so that misleading commit messages do not change their type.
2. As a Git user, I want merge descriptions to be visually subdued, so that ordinary code changes remain easy to scan.
3. As a Git user, I want to disable merge dimming, so that I can choose a readable presentation for my theme.
4. As a Git user, I want root commits to compare with an empty baseline, so that their initial files are fully visible.
5. As a Git user, I want to browse the current branch without checking out another branch, so that viewing history does not change my work.
6. As a Git user, I want a single history of all available local references, so that unmerged branch work is not hidden.
7. As a Git user, I want to select several branches for one history query, so that I can inspect their shared and separate development.
8. As a Git user, I want each commit to appear once with all relevant reference labels, so that shared ancestors are not duplicated.
9. As a Git user, I want detached HEAD and tag-only commits to remain discoverable, so that the history is not limited to named local branches.
10. As a Git user, I want history browsing to use already fetched remote references, so that opening a view does not silently perform network operations.
11. As a Git user, I want topological and commit-time-prioritized ordering, so that I can choose how to explore a repository.
12. As a Git user, I want first-parent and no-merge views, so that I can focus on integration history or individual changes.
13. As a Git user, I want long edges and linear sequences to be collapsible, so that dense graphs remain navigable.
14. As a Git user, I want omitted history to be explicitly represented, so that filtering never invents direct parent relationships.
15. As a Git user, I want to search subjects and full commit messages, so that text absent from a shortened list row is still searchable.
16. As a Git user, I want case-sensitive and regular-expression search options, so that I can narrow a history query precisely.
17. As a Git user, I want author, date, path and reference filters to work together, so that I can locate a specific change.
18. As a Git user, I want to clear one filter or all filters, so that I can broaden a search without losing orientation.
19. As a Git user, I want to jump to a hash, branch or tag, so that I can open a revision directly.
20. As a Git user, I want ambiguous or filtered-out jump targets to be explained, so that the application never silently chooses the wrong commit.
21. As a Git user, I want to navigate to true parents and children, so that list adjacency is never mistaken for ancestry.
22. As a Git user, I want to open Git history for a file from the editor or file manager, so that I do not need to search the entire repository.
23. As a Git user, I want directory and multiple-path history, so that I can review changes affecting a feature spread across files.
24. As a Git user, I want a changed-file entry to lead into that file's Git history, so that investigating a commit can continue naturally.
25. As a Git user, I want Git history and Local History to have distinct names and data sources, so that committed and uncommitted revisions are not confused.
26. As a Git user, I want to see previous file names and follow supported renames, so that a rename does not hide earlier commits.
27. As a Git user, I want uncertain rename matches to remain explicit, so that unrelated files are not presented as one confirmed identity.
28. As a Git user, I want history for a selected code range or the current line, so that I can investigate a small change without scanning every file revision.
29. As a Git user, I want unsaved lines to be mapped against the correct Git version, so that line history does not blame another line after local insertions.
30. As a Git user, I want purely uncommitted lines to be identified, so that missing committed history is not mistaken for a query failure.
31. As a Git user, I want author, date and commit annotations beside code, so that I can identify the last committed change to each line.
32. As a Git user, I want to open the annotated commit and its change, so that Blame is a starting point for investigation.
33. As a Git user, I want to trace a line before its last change, so that I can follow its earlier evolution.
34. As a Git user, I want annotations to stay aligned with scrolling and document changes, so that attribution never drifts to another line.
35. As a Git user, I want merge changes grouped by actual parent, so that I can inspect what differs from each source branch.
36. As a Git user, I want a read-only parent/result/parent view, so that I can inspect the final merge result side by side.
37. As a Git user, I want to choose parent pairs for merges with more than two parents, so that every parent remains inspectable.
38. As a Git user, I want historical merge review to avoid claiming an unknown conflict-resolution process, so that displayed facts are trustworthy.
39. As a Git user, I want to set one commit as a comparison baseline and select another, so that unrelated revisions can be compared deliberately.
40. As a Git user, I want both comparison endpoints and direction to be visible, so that additions and deletions are not misread.
41. As a Git user, I want to compare a historical revision with my working content including unsaved changes, so that I can review my actual current state.
42. As a Git user, I want local comparisons to reuse the editor's document and undo state, so that entering history does not create a conflicting copy of my work.
43. As a Git user, I want to browse the complete project at a revision, so that files unchanged by that commit remain accessible.
44. As a Git user, I want historical files to open as immutable revision buffers, so that current files cannot be overwritten accidentally.
45. As a Git user, I want binary files, deleted files, submodules and missing objects to be represented accurately, so that unsupported text views do not show misleading content.
46. As a Git user, I want queries to load incrementally and remain cancellable, so that large repositories do not freeze navigation.
47. As a Git user, I want late responses from old queries or projects to be discarded, so that history always belongs to my current context.
48. As a Git user, I want pagination to stay consistent while branches advance, so that commits are neither skipped nor duplicated.
49. As a Git user, I want query conditions, selection and scroll position to survive navigation and reopening, so that I can continue an investigation.
50. As a keyboard user, I want all new history actions to use the editor's mapping and menu system, so that shortcuts remain discoverable and consistent.
51. As a user of Chinese input methods, I want text inputs and command navigation to switch input modes correctly, so that the first command after typing still works.
52. As a Git user, I want all historical browsing actions to leave repository data unchanged, so that investigation is safe alongside unfinished work.

## Implementation Decisions

### 1. 模块职责与复用边界

- Git 业务仍由独立 Rust 插件负责。受管原生 helper 调用设置中配置的本机 Git；WASM 维护查询、选择、菜单、导航和视图状态。
- 宿主负责 Workspace 上下文、Session、共享 Document、原生输入、GridTree、GridToast、Comparison、光标、语言插件高亮和渲染。业务窗口不反向依赖整个 Workspace。
- 历史查询、重命名追踪、选区历史和 Blame 的 Git 语义归插件；公共行映射、比较与绘制能力只在确有多个调用方时提升为公共组件。
- 扩展现有插件业务请求、响应及原生面板能力，不新增第二个历史引擎或测试专用 API。接口出现不兼容能力时，沿用显式能力契约和旧包兼容校验。
- 不重新实现差异算法；双栏及三栏继续通过已有公共 Comparison 提供行映射、差异标记和同步滚动。
- 与本地比较、完整修订树、菜单多选、父子导航已归入另一份获批规格。本规格负责新增历史入口、查询上下文传递与联合验收；共享文档编辑和保存仍由原规格负责。

### 2. 查询上下文与协议

一次历史查询必须明确仓库身份、引用范围、已解析的起始 OID 集合、搜索及筛选条件、排序/图形模式和查询代次。分页、详情、拓扑、跳转和缓存均绑定该上下文。

- 范围包括当前分支、单个分支或标签、多分支和全部引用。全部引用取当前仓库的本地分支、远程跟踪分支、可解析为提交的标签以及有效 HEAD；不自动包含 reflog、stash 或任意内部引用。
- 引用在查询开始时解析为固定 OID；同一提交按完整 OID 去重。引用名称和装饰与提交内容分离，引用移动不会改变历史快照内容。
- 分页令牌必须属于同一查询快照；引用新增、删除或前移不会在旧查询中间改变后续页。显式刷新或接受新鲜度更新时建立新代次。
- 请求、分页和结果数量有上界；查询使用结构化参数，不拼接可执行 shell 文本。路径作为字面路径处理，不能把通配符、前导连字符或换行当成额外命令参数。
- 保留真实有序父 OID，另行表示显示路径和省略信息。为了过滤或折叠生成的可见连接不能覆盖真实父关系。
- 保存小型查询和导航状态；正文、图形和摘要缓存继续按现有有界机制管理。恢复缓存要核对仓库、查询和能力版本，不能把旧缓存视为新查询结果。

### 3. 提交类型、排序与图形

- 无父提交为首提交，一个父提交为普通提交，两个及以上为合并提交；不根据消息前缀或 PR 编号判断类型。
- 合并提交默认淡化描述，提供开关；选中和键盘焦点优先保证可读性。拓扑节点和父关系不因淡化改变。
- 默认完整历史和拓扑排序。时间优先排序以 Git 提交时间为优先级，同时保持用于拓扑显示的父子顺序约束，不能将它描述为无条件按字符串时间排序。
- 时间展示继续使用标准格式；日期筛选明确其时间基准，与当前选定的时间展示语义一致，不能混用作者日期和提交日期。
- 第一父链模式沿每个查询起点的第一父关系遍历；隐藏合并模式仅隐藏合并记录，不等于排除合入分支的普通提交。这两种图形简化模式互斥，均可恢复完整历史。
- 线性段折叠显示省略数量并可展开；当前选中项、重要引用端点和分叉/合流节点不被静默吞并。长边折叠保留可定位的目标；尚未遍历完整的段落不伪造精确计数。
- 过滤、分页边界和浅克隆边界使用可区分的延续或省略标识。超出轨道能力时保留提交数据并提示，不能合并无关轨道制造错误图形。
- 父子导航复用现有菜单动作；多个父或子目标由菜单选择，目标不在当前页时允许按需定位。列表中相邻的记录不作为祖先查询依据。

### 4. 工具栏、筛选与跳转

- 工具栏紧凑放在历史内容上方，保留现有表头、图槽及详情几何。窄窗口将次要条件收进筛选菜单，不挤占差异区为不可用宽度。
- 消息搜索覆盖主题和完整提交消息，支持普通文本、大小写匹配和可选正则。搜索由后台 Git 查询完成，不要求将全部历史正文传给 UI。
- 不同条件之间取交集；同一条件中多个作者、路径或分支取并集。清除单项保留其余条件；清除全部恢复当前历史入口的基础范围。
- 输入变化只更新待提交条件；按 Enter 或明确应用动作提交查询，避免每个输入字符启动一个 Git 进程。切换查询可取消或使旧任务失效。
- 哈希定位支持完整 OID 与唯一缩写。分支与标签同名、缩写不唯一时列出具体目标供选择，不取任意第一个结果。
- 目标被筛选隐藏时，保留原查询，提供明确的清除筛选并定位动作；取消则不改变原列表。对象不在本机、浅克隆缺少对象或目标不是提交时通过 GridToast 说明。
- 清空结果要确实显示该查询的空列表，不能把上一次成功查询的内容标为新查询结果；失败保留最后有效数据并清楚保留其查询身份。
- 各入口保留导航栈中的查询、选中 OID、展开文件、父提交选择和滚动位置。返回依据身份恢复，不能只保存易漂移的行号。

### 5. Git 文件、目录和重命名历史

- 资源管理器文件、目录、多选菜单，当前编辑文件菜单，以及提交改动文件菜单均可进入对应 Git 历史。入口记录仓库、路径和所选修订，返回原上下文。
- 文件历史只显示与该文件相关的提交；目录及多路径历史显示作用于所选路径集合的提交，同一提交只显示一次。可与引用、作者、日期及消息条件组合。
- 历史文件使用对应修订中的路径；从旧修订进入时不能改用当前工作区同名文件。允许查看当前已删除文件的提交历史。
- 单文件追踪支持 Git 可识别的重命名链，显示旧路径到新路径。变更模型保留旧/新路径和状态；读取两侧内容使用各自路径与 OID。
- 目录和多路径查询不能直接套用只适用于单文件的追踪方式；不承诺将目录移动或文件复制推断为永久身份关系。
- 重命名识别保持有界；无法确定时保留删除/新增等真实记录并说明限制，不把相似文件强行连接成一条确定历史。
- Git 文件历史与内置本地历史分别命名、分别查询。打开本地历史的既有入口和检查点存储行为保持不变。

### 6. 选区历史与 Blame

- 选区历史从编辑器当前选择或光标行开始。字符选区按覆盖行范围处理；请求绑定文档版本、文件路径及明确 Git 基线。
- 未保存或未提交内容先映射到对应 Git 文本。能唯一映射的既有行继续追踪；纯新增行标记“未提交”；无法可靠映射的混合替换不能拿相同数字行号代查其他内容。
- Git 历史里的选区变化与当前原文范围分离保存；历史差异对齐或折叠产生的占位行不进入 Git 行范围。
- Blame 默认针对当前文件的明确版本，显示作者、日期和提交标识；本地修改作为未提交状态，不伪造提交归属。只读历史缓冲区使用其固定 OID 和历史路径。
- 点击或菜单可进入对应提交、查看该次变化及继续追溯前一版本；有多个父关系或路径候选时显式选择，不能把显示上一条当作前一版本。
- Blame 使用宿主附属行信息展示，不替代行号和光标槽；与原文滚动、软换行、折叠及文档修订同步。关闭恢复原布局。
- 文档更新后使旧行归属失效，重新计算或明确保留为旧版本结果，不能短暂把旧作者贴到新的行上。只查询所需文件，避免对全仓库预先执行 Blame。

### 7. 合并提交详情与只读三栏

- 详情的改动树按真实父提交分组，每组清楚标明父序号和 OID；展开与文件读取按需进行。
- 双栏继续采用左侧合并结果、右侧选定父提交。组切换更新文件与差异身份，迟到结果不能覆盖新选择。
- 三栏为左侧父提交 1、中间最终合并结果、右侧父提交 2，全部只读，沿用公共行对齐、差异标记、高亮与同步滚动。
- 多于两个父提交时允许选择两个父作为左右来源，中间始终是同一个实际合并提交结果。
- 历史三栏不提供自动解决、接受一侧、应用或提交按钮。它审阅已经存在的结果；正在解决冲突的可编辑三栏由既有合并流程管理。
- 提交对象并不记录完整人工冲突解决过程。允许展示来源与结果的差别，但不能宣称某段一定曾发生冲突或某按钮一定被按过；无需重新执行 merge 来打开历史审阅。
- 某侧不存在文件时显示明确的空侧语义；缺少对象、二进制或不支持的内容遵循统一的文件级展示和提示规则。

### 8. 跨版本比较和修订树

- 设置提交 A 为比较基准，再选择 B 比较；A、B 均固定为 OID。左侧 B、右侧 A，标题和来源标签明确方向，允许交换两端。
- 任意提交对可以不具备直接父子关系。比较两棵实际树，不用提交列表顺序或 merge-base 偷换所选基准。两个历史端点均只读。
- 从历史选择“与本地比较”复用已批准的本地比较页：左侧为宿主共享 Document，右侧为固定 Git 快照。已有未保存内容、撤销、箭头应用及保存约定继续有效，不建立第二份可写文本。
- 进入本地比较本身不修改文件或自动保存；未保存内容被纳入比较且明确标识。本地比较的写入行为由对应已批准规格负责，不纳入本规格重新设计。
- 完整修订树按固定 OID 和目录逐层读取，显示包括未在该提交中改动的文件。使用 GridTree 和同一只读历史内容入口。
- 历史缓冲区具有仓库、OID 和路径身份，不绑定当前工作区文件的可写身份。打开同名历史文件不会替换当前文档。
- 二进制、图片、符号链接、子模块及缺失对象保留真实类型与引用。可复用既有预览能力；不能解引用工作区同名对象冒充历史内容，不自动下载外部内容。

### 9. 响应性、缓存与更新

- 使用现有后台工具任务、Session 发布视图、不可变列表快照和可见行绘制，不在 UI 输入或绘制路径中同步遍历仓库。
- 按页查询、按目录展开、按文件读取正文；查询并发、回复大小、摘要、差异、Blame 及图形缓存均有上界。纯光标移动、打开菜单和样式切换不触发全量 Git 查询。
- 缓存按仓库、固定 OID、路径、比较端点和查询条件区分。涉及工作区文档时加入文档修订或内容身份；不能让历史 OID 缓存与可变工作区缓存混用。
- 快速切换查询、文件、项目或关闭窗口后，取消可取消的任务并丢弃不再匹配的结果。排队容量有界，不依靠无限增加运行预算掩盖过度计算。
- 分页追加保留选择、滚动和既有轨道，未到达查询末尾前不能把“当前页没有匹配”当成“全部历史没有匹配”。
- 先使用现有 Git 查询、缓存和增量发布。持久化全文或路径索引不是本轮前置架构；仅在测量证明需要时另行评估。
- 沿用编辑器已有文件变更分发与仓库失效通知，不另建全目录轮询系统。刷新范围与查询范围对应，写操作之后的失效继续走现有协调流程。

### 10. UI、输入和国际化

- 新增组合键以映射文件声明，交给宿主 Leader 程序显示、匹配、回退与取消；不新增隐藏按键前缀状态机。
- 搜索、日期、路径和跳转输入启用系统输入法；列表、菜单及命令模式禁用组合并取消残留预编辑。中文输入结束后第一个命令必须有效。
- 底部按键提示仍为“操作名: 按键”，分隔符及半透明样式沿用宿主。菜单和按钮文字进入现有多语言资源，助记键使用既有标记约定。
- 新区域使用既有网格窗口间距、透明背景、可见行裁剪和横纵向平滑滚动。焦点变化不得影响未聚焦编辑器的滚动。
- 加载、无结果、不可追溯和失败都不能作为额外正文行写入文件或历史内容；必要提示通过 GridToast，当前查询条件和版本来源可作为正常工具栏或标题信息。

## Testing Decisions

### 1. 主测试接缝（用户已确认）

使用一个主要外部行为接缝：**真实 Git 插件 ZIP → 隔离宿主安装 → Workspace 原生键鼠输入 → Session → 临时真实 Git 仓库 → 可见视图与仓库状态**。

用户于 2026-12-06 明确确认采用此入口，随后要求按垂直切片拆分工单；不再重复询问本项。

该接缝沿用现有真实插件安装、拓扑分页、大文件预览和原生 Git 面板输入测试。用同一条用户路径核验查询到的数据、最终画面、焦点和返回，以及仓库是否保持原状；不创建仅供测试使用的新查询或绘制接口。

算法边界、协议兼容与旧请求失效可使用现有低层测试作快速补充，但不能替代主流程。实际颜色、图线、输入法、窗口尺寸和大仓库交互需要原生界面验证，不以模型返回成功代替。

### 2. 良好测试的判据

- 只断言用户可观察的提交、路径、版本、顺序、关系、标记、焦点、响应和仓库结果，不把私有状态字段或具体缓存布局写成验收契约。
- 夹具使用真实 Git 对象和已知 DAG，预期结果由固定提交关系与内容构造，不用被测查询本身生成相同预期。
- 浏览、搜索、定位、Blame、历史比较前后核对 HEAD、引用、index、工作区字节及未保存缓冲区；除允许的 UI 状态/缓存更新外，没有仓库写入。
- 新功能验证与既有导航、共享文档、语言高亮、Leader 和旧包兼容回归分清，不能通过增加一次移动键或强制刷新使结果才出现。
- 尚未安装、未验证的能力如实保留未完成状态。打包成功不等于功能或实际界面验收成功。

### 3. 功能验收矩阵

| 验收项 | 对应功能 | 必须可观察的结果 |
| --- | --- | --- |
| AC01 提交类型 | F01 | 普通消息包含 Merge 不被误判；无 Merge 文案的双父及多父提交仍被识别；首提交基准正确；淡化开关和选中态可读 |
| AC02 多引用范围 | F02 | 未合入分支、远程跟踪分支、标签独有提交及 detached HEAD 可见，共同祖先去重；只读打开不触发 Fetch |
| AC03 排序和简化 | F03 | 拓扑、时间优先、第一父链、隐藏合并输出符合各自语义；不会遗漏应保留的合入分支提交 |
| AC04 折叠与省略 | F03 | 线性段可还原；重要节点可访问；过滤、折叠与未加载边界可区分；图形不伪造直接父子关系 |
| AC05 组合筛选 | F04 | 作者/日期/路径/引用跨条件取交集，组内多项取并集；单项清除与全部清除正确；覆盖时间边界与显示时区 |
| AC06 消息搜索 | F04 | 完整消息和 Unicode 可搜索，大小写和正则选项有效；无效正则提示且不破坏原查询；首屏无命中不提前结束整个查询 |
| AC07 跳转 | F05 | 完整及唯一缩写 OID、分支、标签准确定位；歧义、筛选外、缺失对象各有正确处理 |
| AC08 父子导航 | F05 | 时间与列表顺序不一致时仍跳转真实关系；多父、多子选择及跨分页定位正确；返回原查询位置 |
| AC09 路径上下文 | F06 | 文件、目录、多选及旧修订入口均查询正确仓库和路径；当前已删除文件可查；不混入本地历史检查点 |
| AC10 重命名 | F07 | 纯改名、改名并修改、多次改名、删除后同名新建正确区分；双侧内容按各自旧/新路径读取 |
| AC11 追踪歧义 | F07 | 相似文件、复制、目录移动及无法识别的匹配不被强制宣称为同一文件；限制明确且原始记录不丢失 |
| AC12 行范围 | F08 | 有选区和无选区分别查询覆盖行和光标行；折叠占位不成为源行号；结果固定到正确版本 |
| AC13 未提交映射 | F08、F09 | 插入导致行号偏移、删除、混合替换和纯新增均不归属到错误提交；文档改变后旧结果失效 |
| AC14 Blame 浏览 | F09 | 作者/日期/OID 对齐正确；可跳转提交、查看变化、追溯前一版本；滚动、软换行及关闭不破坏原编辑器 |
| AC15 合并双栏 | F10 | 真实父组与文件清单正确；切换组不会显示旧差异；选择真实父与选择列表上一条有明确区分 |
| AC16 历史三栏 | F10 | 两侧父版本和中间最终结果准确；三栏不可编辑，无冲突应用按钮；多父可选择，缺侧和非文本文件处理明确 |
| AC17 任意提交对 | F11 | 非相邻、非祖先提交可比较；基准和方向明确；交换端点后变化方向正确；两个快照保持只读 |
| AC18 本地比较 | F11 | 使用现有共享文档，未保存内容可见，进入不保存；本规格不破坏原有编辑/撤销契约 |
| AC19 完整修订树 | F12 | 包含未改动文件，目录按需展开；当前同名文件被修改或删除时仍显示正确历史内容；打开不覆盖真实文件 |
| AC20 查询竞态 | F02–F12 | 连续切换条件、文件、项目和关闭重开时，旧结果不覆盖当前上下文；失败不冒充成功或显示错误归属 |
| AC21 分页一致性 | F02–F06 | 页面间移动/删除引用或新增提交时旧快照不重不漏；刷新后才形成新查询，滚动及选择保留策略正确 |
| AC22 UI 回归 | 全部 | Enter、双击、单击、m、Esc、q 和 Leader 恢复正确；行内详情、底部三条、拓扑右侧布局、紧凑间距保留 |
| AC23 输入与提示 | 全部 | 中文输入法切换后首个单键有效；提示只在所属窗口右上角显示并自动消失；不夺焦点或改变内容布局 |
| AC24 性能与资源 | 全部 | 大历史、大文件、冷/热缓存、连续筛选和多次开关的耗时与峰值有记录；纯导航不全量重算，任务与缓存有界 |
| AC25 特殊仓库 | 全部 | 空仓库、浅克隆、缺失对象、非提交标签、Unicode/空格/特殊字符路径、二进制、符号链接和子模块不误展示或挂起 |
| AC26 兼容与恢复 | 全部 | 匹配新包、原始旧包、不支持能力宿主及旧导航缓存行为明确；重启后条件和上下文恢复且会检查新鲜度 |
| AC27 只读不变量 | 全部只读入口 | 查询前后 HEAD、引用、index、工作区和未保存正文一致；不运行提交、重置、合并或隐式保存 |

### 4. 性能和交付验证

先记录相同硬件、构建模式、字体、窗口和仓库的现有基线，再对比新增查询、图形及行历史。记录首屏、分页、缓存命中、筛选切换、差异出现的时间，以及输入到可见更新的 P50/P95、异常停顿和资源峰值；现有可复用流程不能出现未解释的回退。后台查询期间原生输入、取消、切换和滚动应持续有效。

真实 DAG 夹具覆盖双父合并、多父合并、非父相邻行、交错时间、跨页长边和过滤空洞。行历史夹具覆盖未保存插入/删除与改名后的版本映射。大型开源仓库可作补充性能样本，但固定夹具承担可重复的正确性判据。

实施完成时以最终插件 ZIP 和匹配宿主验收，记录产物版本、摘要、测试命令和未覆盖事项。涉及 Windows 便携版的代码或内嵌资源变更时执行项目发布流程，并确认最终运行实例；本轮仅整理文档，不触发构建、安装或功能测试。

## Out of Scope

- 不在本规格重新设计 Cherry-pick、Revert、Reset、交互式 Rebase、Squash、提交消息编辑、分支写操作及工作树创建；这些由已经批准的菜单规格负责。
- 不重新实现本地历史存储、检查点、恢复，或把未保存检查点加入 Git 提交列表。
- 不新增 GitHub/GitLab PR 审核、评论、状态检查或评审服务；提交消息中的 PR 文本只是消息，不能当成完整 PR 元数据。
- 不新增 reflog 恢复浏览器、stash/shelf 历史窗口、跨多个独立仓库合并时间线或任意外部仓库日志入口。
- 不承诺恢复 Git 没有保存的冲突处理过程，不自动 Fetch、展开子模块仓库或下载历史文件依赖。
- 不承诺跨复制和相似文件精确推断永久文件身份，也不新增持久化全仓库搜索索引作为首版前置条件。
- 不复制 IDEA 的布局、资源或实现源码，不新增另一套差异算法、文件树、光标或输入系统。
- 本次确认形成正式规格和工单方案，实施状态仍为待实施；不在文档定稿过程中修改功能代码、其他批次工单状态或提交 Git，也不将方案确认视为功能已经通过验收。

## Further Notes

### 1. 分阶段完成顺序

| 阶段 | 交付范围 | 阶段完成判据 |
| --- | --- | --- |
| 第一阶段：历史总览和定位 | F01–F05；统一查询上下文、工具栏、基础图形选项及导航复用 | 用户能浏览所有可达引用，筛选并定位提交，准确识别合并且分页与拓扑不失真；线性段/长边折叠可留到第三阶段 |
| 第二阶段：路径与版本调查 | F06、F07、F11、F12；复用共享文档、比较页和完整修订树 | 用户能沿路径和改名历史追踪，比较指定版本并浏览历史完整项目，现有本地编辑能力不回退 |
| 第三阶段：代码归属与合并审阅 | F08–F10；完成 F03 长边和线性段折叠，统一性能和兼容验收 | 行历史、Blame、合并三栏及全部 AC 通过，最终安装实例验证完成 |

分阶段只是实施顺序，不能将后续阶段视为可不交付的建议。全部 F01–F12 及相关验收通过后才可宣布本方案完成。

### 2. 与已有工作同步

制定本规格时，Git 插件已存在单引用分页、真实父关系、增量图形、自动预览、UI 状态恢复和原生差异能力。菜单改造工单 08（修订树）、09（引用与父子导航）、11（本地比较）已有代码，执行记录仍要求最终联合验收。状态可能继续变化，实施前应复核当前产物，不能再次将这些能力全部标成“从零实现”。

如另一条工作流先完成复用项，本规格保留相应用户验收，并改为集成验证，不重复实现。已有“与本地比较可编辑”的明确决定优先于此前概述中泛指的“只读历史浏览”；两个历史版本比较和历史合并三栏仍为只读。

跨批次执行遵守[正式工单方案第 3.1 节](Git历史功能完善工单拆分方案.md#31-与现有-33-张工单的执行协调)：优先完成现有菜单工单 33 的基线验收，再推进新增功能；提前推进时隔离工作目录与测试环境，统一共享接口，串行执行共享环境的打包安装。GH25 对新增历史与既有写操作、可编辑比较及持久化开展组合回归。排期建议与真实功能依赖分别记录。

本轮没有发现独立 GLOSSARY 或统一 ADR 索引。沿用项目源码组织、插件系统规格和原始架构决策中的 Workspace、Session、Document、View、GridTree、GridToast、Comparison、OID、引用和工作区等术语。

相关本地依据：

- [Git 菜单与差异编辑完整改造规格](Git菜单与差异编辑完整改造规格.md)
- [菜单与差异编辑执行工单](tickets/git-menu-diff/README.md)
- [原有 Git 插件实现规格](Git插件实现规格.md)
- [源码组织](使用指南.md#源码组织)
- [插件系统规格](插件系统初版实现规格.md)与[插件架构决策](research/2026-11-08-plugin-architecture.md)
- [公共 Comparison](ui_components/comparison.md)、[原生插件面板](ui_components/native_panel.md)、[本地历史窗口](ui_components/file_history.md)

### 3. IDEA 对照依据

官方文档用于核对能力范围；本规格的布局、快捷键、模块归属和完成条件来自本次对话及 Nanobug 既有约定。查询日期：2026-12-06。

- [IDEA Log tab](https://www.jetbrains.com/help/idea/log-tab.html)：全分支日志、组合过滤、图形模式、合并提交淡化、引用和父子导航。
- [IDEA Investigate changes](https://www.jetbrains.com/help/idea/investigate-changes.html)：Git 文件/目录/选区历史、Blame、重命名、提交比较、修订快照和合并结果审阅。
- 本规格未据此承诺 IDEA 的全部 Git 功能；明确排除项及已归属其他规格的写操作不在本次重复扩展。

### 4. 正式确认和发布状态

用户于 2026-12-06 要求“将草案变为正式方案”。本规格与配套工单方案据此确认为正式版本 1.0：覆盖 F01–F12、52 条用户故事、规格 AC01–AC27，以及 GH01–GH25 的 102 项逐单验收标准。后续实施与验收结果见 [执行记录](Git历史功能完善执行记录.md)。

Testing Decisions 中的主测试接缝以及垂直切片模式沿用已确认决策；本次已完成具体拆分方案的确认，不再要求重复审阅同一版本。功能范围、直接依赖、复用关系和验证要求以两份正式文档为准。

2026-12-07 已完成 GH01–GH25 功能实现、自动回归、最终构建和正式安装；人工矩阵的未覆盖项保留在执行记录中。未发布远端议题。远端发布目标仍为 [Nanobug V2 GitHub Issues](https://github.com/Nanobug-Editor/nanobug-v2/issues)，后续发布时复核配置并记录真实议题链接。没有远端父议题时不虚构关联，远端分诊配置不影响本地方案已确认的状态。
