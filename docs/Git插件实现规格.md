# Nanobug V2 Git 插件实现规格

整理日期：2026-12-01。适用项目：Nanobug V2。

状态：用户已要求按本规格和垂直切片工单执行全部实现，采用工单列出的主测试接缝。本文记录需求基线，不代表功能已经实现或通过验收；实际结果见《Git插件工单执行记录》。

## Problem Statement

用户希望在 Nanobug 内完成分支浏览、提交历史查看、差异阅读、选择性提交和分支合并，无需离开当前项目或重新适应另一套窗口与编辑操作。

这项功能需要同时解决三个问题：

- Git 面板应复用 Nanobug 的原生网格窗口、焦点、Vim 编辑模型、输入法和滚动行为，并保留项目切换入口。
- 浏览分支、暂存文件、选择提交内容和实际执行 Git 操作具有不同含义，界面必须清楚区分，避免浏览时切换分支、提交未选改动或因重试产生重复提交。
- 合并冲突需要可直接编辑最终结果的三栏界面，并具有逐文件处理到完成整个合并的完整流程。

当前宿主已有网格组件、只读编辑模型和插件会话，但公开插件界面契约还不足以承载本规格的全屏原生组合视图、双栏差异与三栏合并。实现范围因此包含 Git 插件本身及必要的通用宿主、SDK 和运行时扩展。

## Solution

提供一个以 Rust 实现的 Git 插件，通过 <code>&lt;leader&gt;gg</code> 打开项目级 Git 面板。面板保留项目 Tab 栏，使用快捷键提示栏替换底部状态栏，并覆盖其余编辑区域。所有窗口使用现有原生窗口组件。

Git 操作调用电脑上已安装的 Git 程序。用户可在设置窗口的 Git 插件页面配置程序路径，通过内置文件浏览器选择；也可使用一次性的自动识别操作查找 Git 安装目录并定位程序。

左侧由标签、本地分支、远程分支和提交四个区域组成。标签和分支列表只展开其中一个；提交窗口首次打开后独立保持展开，最多 12 行（含边框与按钮），可与一个列表同时显示。右侧根据用户当前任务展示以下视图：

| 任务 | 左侧区域 | 右侧内容 | 编辑权限 |
| --- | --- | --- | --- |
| 浏览历史 | 标签或分支树 | 提交历史列表 | 列表导航 |
| 查看某次提交 | 保持选中的标签或分支区域 | 历史窗口保留表头与当前提交行，下方内嵌详情子窗口：改动文件树、完整提交信息、双栏差异 | 双栏只读 |
| 选择并提交改动 | 提交文本编辑器 | 已暂存与未暂存文件树、双栏差异 | 提交文本可编辑；双栏只读 |
| 解决合并冲突 | 保持 Git 面板整体导航 | 冲突文件列表；当前版本、合并结果、合入版本横向三栏 | 两侧只读；中间可编辑 |

普通差异统一使用“左侧新版本、右侧旧版本”。冲突解决采用 IDEA 式横向三栏：“左侧当前版本、中间合并结果、右侧合入版本”。两种视图分别表达历史比较和构造合并结果，不能互相套用版本含义。

用户通过键盘或相应点击操作完成浏览，通过明确菜单或按钮执行 Git 写操作。普通提交只包含用户明确选择的改动；从插件发起的分支合并按 IDEA 流程处理，全部冲突解决后由“接受并完成”生成合并提交，推送单独执行。

## User Stories

1. As a Nanobug user, I want to open the Git panel with the leader-gg shortcut, so that I can enter Git workflows from the keyboard.
2. As a Nanobug user, I want to retain the project tab bar while using Git, so that I can keep my project context.
3. As a keyboard user, I want contextual shortcuts in the bottom bar, so that I can discover available actions.
4. As a Nanobug user, I want native windows and editing behavior, so that navigation remains familiar.
5. As a repository user, I want the first opening to expand local branches and select the checked-out branch, so that I start from the current state.
6. As a repository user, I want only one left-side section expanded, so that the active task has enough space.
7. As a repository user, I want collapsed sections to retain one-line labels and counts, so that I can identify their contents.
8. As a repository user, I want the selected left section to stay expanded while I work on the right, so that changing focus preserves context.
9. As a branch user, I want slash-separated local and remote branch names displayed as trees, so that grouped branches remain navigable.
10. As a branch user, I want moving through branches to change only selection, so that browsing never checks out a branch.
11. As a branch user, I want Enter or l to load and focus the selected reference's history, so that entering history is deliberate.
12. As a branch user, I want the checked-out branch marked independently from selection, so that I know where writes will occur.
13. As a repository user, I want an m menu for Git actions, so that operations have an explicit entry point.
14. As a history reader, I want commit descriptions, references, authors and times in the list, so that I can identify the relevant commit.
15. As a history reader, I want Enter or a corresponding click to open a commit, so that I can inspect its files and complete message.
16. As a history reader, I want the selected summary retained in the detail view, so that I retain the commit context.
17. As a history reader, I want Esc to restore my previous selection and scroll position, so that inspection does not interrupt browsing.
18. As a diff reader, I want file-tree movement to select and Enter or l to open a diff, so that I control when focus enters the code.
19. As a diff reader, I want the new version on the left and the old version on the right, so that comparison direction stays consistent.
20. As a history reader, I want a commit compared with its parent, so that the diff represents that commit's changes.
21. As a history reader, I want to choose a parent for a merge commit, so that I can inspect it relative to either parent.
22. As a working-tree user, I want unstaged changes compared with the index and staged changes with HEAD, so that each list has a clear meaning.
23. As a diff reader, I want line-number gutters facing the center, so that corresponding lines are easy to compare.
24. As a diff reader, I want aligned rows and unnumbered spacers, so that additions and deletions do not misalign the comparison.
25. As a diff reader, I want synchronized smooth vertical scrolling and independent horizontal scrolling, so that I can compare code and inspect long lines.
26. As a diff reader, I want translucent red, green and pale-yellow backgrounds, so that deletions, additions and modifications are distinguishable.
27. As a Vim user, I want movement, search, selection, copying and change navigation in read-only diffs, so that I can use familiar operations.
28. As a code editor, I want to open the real file from the diff menu and refresh on return, so that edits use the ordinary editor.
29. As a committer, I want the left commit section used only for my message, so that file selection and message entry have separate spaces.
30. As a committer, I want staged and unstaged files on the right without history metadata, so that the view serves the pending commit.
31. As a committer, I want s and its menu equivalent to stage or unstage a file, so that I can manage the index explicitly.
32. As a committer, I want cursor focus, persistent commit selection and temporary visual selection distinguished, so that navigation does not change commit scope.
33. As a committer, I want to check staged and unstaged files, so that I can choose the commit regardless of staging status.
34. As a committer, I want to select changed lines with V and add or remove them through the menu, so that I can commit only relevant parts.
35. As a committer, I want multiple selected ranges to persist across files, so that one commit can contain a deliberate set of changes.
36. As a committer, I want matching old and new lines of a modification selected together, so that a replacement is not split accidentally.
37. As a committer, I want pure additions and deletions selected independently, so that unrelated changes can remain pending.
38. As a committer, I want commit actions disabled without a selection, so that the panel never guesses my commit scope.
39. As a committer, I want selected unstaged changes committed without a separate staging step, so that selection is sufficient to express intent.
40. As a committer, I want unselected changes preserved, so that a partial commit neither includes nor discards unrelated work.
41. As a committer, I want inseparable dependencies reported before committing, so that I can explicitly select required related changes.
42. As a committer, I want external content or index changes to invalidate only the affected file's selections, so that stale selections cannot commit different code.
43. As a Vim user, I want normal and insert modes in the commit message, so that Enter and Esc retain their text-editing roles.
44. As a committer, I want a per-project draft restored after closure or restart, so that unfinished messages survive interruptions.
45. As a committer, I want the draft cleared only after local commit success, so that failures preserve my text.
46. As a committer, I want Commit and Push to use the checked-out branch's upstream, so that browsing another branch cannot redirect my push.
47. As a committer, I want to choose a remote and branch beforehand when no upstream exists, so that the destination is explicit.
48. As a committer, I want a failed push retried independently after commit success, so that retries never create duplicate commits.
49. As a branch user, I want to create, rename, delete and check out local branches explicitly, so that branch management stays inside the panel.
50. As a branch user, I want remote checkout to reuse a tracking branch or create one, so that local tracking is predictable.
51. As a branch user, I want a conflicting local name reported, so that an existing branch is not repurposed silently.
52. As a repository user, I want fetch, push and fast-forward-only pull, so that synchronization has a predictable effect.
53. As a branch user, I want the merge menu to name its source and checked-out target, so that merge direction is unambiguous.
54. As a conflict resolver, I want an IDEA-style horizontal three-pane view, so that I can compare both sources while editing the result.
55. As a conflict resolver, I want source versions read-only and the result editable, so that editing is confined to the output.
56. As a conflict resolver, I want simple-conflict automation separated from applying non-conflicting changes, so that automatic actions have clear limits.
57. As a conflict resolver, I want to choose changes from either side or edit manually, so that I can express the intended resolution.
58. As a conflict resolver, I want Apply Changes to save one file and advance, so that I can resolve multiple files efficiently.
59. As a conflict resolver, I want Save and Close to return to the conflict list, so that I can pause without finishing the entire merge.
60. As a conflict resolver, I want Accept and Finish enabled only after all conflicts are resolved, so that an incomplete result cannot finish the merge.
61. As a branch user, I want Accept and Finish to create the merge commit for a plugin-initiated merge, so that the workflow matches IDEA.
62. As a repository user, I want pushing a completed merge to remain separate, so that local resolution does not implicitly publish changes.
63. As a keyboard user, I want Esc to respect menus and editing modes first, so that local cancellation does not unexpectedly close the panel.
64. As a Nanobug user, I want reopening in the same application run to restore my position, so that I can resume the task.
65. As a Nanobug user, I want closing the panel to restore the original layout and focus, so that Git remains integrated with editing.
66. As a Chinese-input user, I want text areas and command modes to switch input-method behavior correctly, so that the first command after typing works.
67. As a Nanobug user, I want existing themes, grids, scrolling and localized controls, so that the plugin remains consistent with the host.
68. As a plugin maintainer, I want reusable native-view and tool-execution capabilities, so that the Git plugin does not duplicate the editor.
69. As a repository user, I want the plugin to use Git already installed on my computer, so that it uses my existing Git environment.
70. As a repository user, I want to configure the Git executable in the settings window's Git plugin page, so that I can choose the installed program to use.
71. As a repository user, I want to select the Git executable through the built-in file browser, so that I can locate it without typing its path.
72. As a repository user, I want a one-time automatic detection action for the Git installation, so that I can populate the same path setting conveniently.

## Implementation Decisions

### D01. 插件边界与通用能力

- Git 数据读取、分支与提交操作、比较对象、提交选择和冲突处理的业务状态由 Git 插件负责。
- 宿主负责原生网格绘制、窗口组合、输入和焦点、文档及 Vim 视图、主题、输入法、滚动，以及插件生命周期和受控外部工具执行。
- 以 Rust 实现功能。JavaScript 仅用于现有插件规则所允许的条件判断和模块选择。
- 复用现有 GridWindow、GridTree、GridList、编辑窗口及 Vim 只读模型，不能重新实现另一套自绘窗口或 Vim 模拟器。
- 现有 GridSurface 主要表达标题、文本行、输入和画布，工作区插件面板主要面向局部区域。需扩展正式宿主/SDK 契约，让插件组合原生树、列表、只读或可编辑文本视图，并占用约定的全屏区域。
- 补齐插件命令接入 Leader 序列、上下文按键提示和焦点恢复的通用能力。行号方向、差异对齐行及跨视图滚动需要相应扩展。
- 当前 RunTool 的工具名和参数接口不足以完整表达可靠的 Git 交互。执行边界须承载必要的输入、输出、错误、结束状态、项目归属与取消语义，避免将截断或超时误判为成功。具体字段和编码在实施中按现有契约设计，不在此冻结。
- Git 执行统一使用本机已安装程序，并通过现有外部工具路径配置能力接入；具体设置行为见 D15。
- 延续既有宿主、SDK、运行时职责和兼容规则。界面与文档真源仍由宿主持有；业务通过数据和操作接口参与协调，窗口不反向依赖整个工作区。

### D02. 面板范围与初始状态

- 通过 <code>&lt;leader&gt;gg</code> 打开 Git 面板。
- 保留顶部项目 Tab 栏；底部状态栏改为上下文快捷键提示栏；剩余区域由 Git 面板覆盖。
- 每次应用启动后的首次打开，默认展开本地分支区域，定位并选中当前实际使用的分支。
- 同一次应用运行中关闭后重开，恢复上次区域、文件、焦点和滚动位置。
- Git 面板退出后恢复原编辑区布局和焦点。

### D03. 左侧区域、分支树与导航

- 左侧依次保留标签、本地分支、远程分支、提交四个区域。
- 标签、本地分支与远程分支仅展开其中一个；其余保留普通窗口的边框与标题，内部文本区高度为 0。折叠窗口由上下两行边框组成，标题继续显示区域名称及数量或提示。
- 提交窗口初始折叠，首次打开后与最后展开的列表共存，切换列表不折叠提交窗口。窗口总高度最多 12 行，正文超出时滚动；提交和提交并推送按钮固定在外框内右下角，不参与正文滚动。
- 整个 Git 面板不使用独立背景填色，沿用应用材质；底层编辑器及预览暂停绘制，避免内容透出。
- 选中区域与输入焦点分开维护。焦点进入右侧后，左侧当前区域仍保持展开。
- 本地、远程分支均按名称中的斜杠形成目录结构。例如 feat/xiaoming/v1.0.8 显示为三层。
- 标签和分支列表的上下移动只改变当前项。Enter 或 l 才进入对应引用的提交历史，并将焦点移到历史列表。
- 当前实际检出的分支拥有独立标记，不与列表选中项混淆。
- m 打开上下文操作菜单。浏览、展开目录和进入历史不触发签出。

### D04. 历史列表与提交详情

- 历史列表显示提交描述、引用/标签信息、提交者和提交时间。
- 在历史项上按 Enter，或执行对应点击操作，在原提交历史窗口内部、当前提交行下方展开详情子窗口。
- 外层历史窗口边框、提交描述/标签或引用/提交者/提交时间四列表头及当前提交行始终保留；其余历史项在展开期间隐藏。详情具有自己的边框和内边距，全部内容被包含在历史窗口内部。
- 详情子窗口左侧为较窄的上下两区：上方改动文件树，下方完整提交信息；中间与右侧为等宽、贯穿详情内容高度的双栏差异。整数网格分配允许两栏相差一列。
- 改动文件树复用资源管理器的目录连接线、层级缩进、目录展开图标、文件类型图标、选中样式及文件名省略规则。Git 改动状态单独显示在行右侧，不拼进文件名。
- 文件树上下移动只选择；Enter 或 l 加载文件差异并将焦点移到左侧差异区。
- 从详情返回时恢复历史列表原先的选中项和滚动位置。

### D05. 普通差异的比较对象

| 场景 | 左侧：新版本 | 右侧：旧版本 |
| --- | --- | --- |
| 普通历史提交 | 选中提交中的文件 | 该提交父提交中的文件 |
| 合并提交历史 | 选中合并提交中的文件 | 所选父提交中的文件 |
| 未暂存改动 | 磁盘工作区文件 | 暂存区文件 |
| 已暂存改动 | 暂存区文件 | HEAD 中的文件 |

- 历史比较基准是父提交，不能用历史列表中恰好相邻的一项替代。
- 合并提交默认与第一父提交比较，并提供切换其他父提交的入口；切换后同时刷新改动文件列表与差异。
- 工程边界：文件不存在的一侧表达为空版本，不制造虚构内容；首提交等无父版本情况按空基线表达实际新增内容。

### D06. 普通差异的原生编辑体验

- 两侧使用原生编辑视图并保持只读；支持现有 Vim/Neovim 习惯中的移动、搜索、选择、复制及差异块跳转。
- 左侧行号槽位于右边，右侧行号槽位于左边，即两个行号槽朝向中线。
- 按差异映射对齐显示行；补齐空白行不显示虚构行号，也不改变真实文档行号。
- 双栏纵向和横向均平滑同步滚动；键盘、滚轮与跟随光标均遵循现有平滑滚动行为。
- 删除使用红色、新增使用绿色、修改使用浅黄色的低不透明度背景；文字保持可读，并适配现有主题。
- 普通历史、暂存区和工作区差异不直接改写内容。需要修改时，通过 m 菜单在普通编辑区打开实际文件，返回 Git 面板后刷新。

### D07. 提交模式的布局与暂存操作

- 左侧“提交”区域只用于填写提交文本，不承担文件列表职责。
- 右侧展示已暂存和未暂存文件目录及双栏差异。
- 两组中的文件树沿用同一资源管理器样式；勾选标记和 Git 状态在行右侧独立显示，部分选中的改动数量仍可见。
- 去掉历史列表、历史摘要和完整历史提交信息，保留详情内部的文件树与差异布局；文件树使用可用的完整高度。
- 已暂存和未暂存两类文件均允许勾选。
- 在文件项上按 s 执行暂存或取消暂存；m 菜单提供等价操作。
- 暂存状态是 Git 状态；提交勾选是本次提交范围，二者不是同一个开关。

### D08. 提交选择与选择性提交

- 区分当前光标项、持久提交选择、临时 Vim 可视选区。光标移动不改变持久提交范围。
- 文件可按整文件选入；也可在差异内容中用 V 选择多行，再通过 m 菜单“加入提交选择”或“移出提交选择”。
- 允许一个文件中的多个不连续范围，以及跨文件保留的多个范围。
- 修改对应的新旧内容构成一个替换整体；选择旧侧或新侧的对应修改，均包含该替换。纯新增和纯删除可以单独选择。
- 没有持久提交选择时，“提交”和“提交并推送”均禁用。仅将光标停在文件上或留下临时可视选区不能启用提交。
- 仅提交明确选择的文件或改动；允许直接选择未暂存内容，无需先手动暂存。
- 未选的工作区和暂存区改动必须保留，不能被带入提交、删除或悄悄改变暂存归属。
- 所选未暂存改动若依赖未选的已暂存改动，且不能独立应用，则阻止提交并列出所需关联改动，由用户补选；不得静默扩大范围。
- 文件磁盘内容或暂存区版本变化时，刷新内容并清除该文件的提交选择；其他文件的选择保留。
- 工程约束：写操作前验证选择所依据的版本仍有效；失败或状态不确定时不继续使用过期范围，也不盲目重放提交。

### D09. 提交文本、草稿与推送

- 提交文本使用 Vim 普通/插入模式；插入模式 Enter 换行、Esc 返回普通模式，提交由明确按钮触发。
- 草稿按项目保存，在切换区域、关闭面板和重启应用后保留。
- 本地提交成功才清空相应普通提交草稿；本地提交失败时保留。
- “提交并推送”的目标取当前实际检出分支的 upstream，与当前浏览的分支无关。
- 无 upstream 时，在提交并推送开始前选择远端及目标分支并建立关联，不能先提交再决定目的地。
- 本地提交成功但推送失败时，保留已创建提交并明确显示推送失败；提供独立重试推送，不能再次创建同一提交。
- 独立推送也是菜单中的正式操作。

### D10. 分支与远端操作

- 已确认菜单范围：签出、创建/重命名/删除本地分支、fetch、pull、push，以及将所选分支合并到当前分支。
- pull 使用 ff-only；分叉时停止并说明无法快进，不自动选择 merge 或 rebase。
- 签出远程分支时，优先使用已有跟踪该远程分支的本地分支；否则创建同名本地跟踪分支并切换。
- 本地名称冲突时要求另选名称，不能覆盖或改绑已有本地分支。
- 合并菜单明确源和目标，例如“将 feat/theme 合并到 main”。源为列表选中分支，目标为当前实际检出分支。
- 刷新不改变操作方向，也不能将进行中的 Git 操作绑定到后来切换的项目。

### D11. IDEA 式冲突界面

- 横向三栏：左侧当前版本只读，中间合并结果可编辑，右侧合入版本只读。
- “合入版本”不等同于远程仓库版本，源分支可以是本地分支。
- 三栏复用原生窗口和编辑能力；编辑中间结果不修改两侧来源。
- 提供冲突文件列表、手动解决入口，以及针对对应冲突块采用来源内容的操作。
- “应用无冲突更改”和“一键解决简单冲突”作用不同。简单冲突自动处理仅覆盖能够确定结果的情况，真正需要语义选择的重叠冲突保留给用户。
- 用户可以保留双方需要的内容并手动调整结果。自动处理不能替用户猜测代码意图。
- 按 IDEA 区分单侧接受/忽略与明确使用某一侧解决当前块；具体按钮及菜单文案遵循项目组件约定。
- 原型只示意布局和交互，不冻结尺寸、示例行数、颜色常量或按钮坐标，也不将演示限制写入产品要求。例如：不要求强制应用全部无冲突改动，不因手改一次就清空全部解决状态，不强制使用额外的自定义逐处确认按钮。

### D12. 逐文件处理与完成合并

| 操作 | 文件级作用 | 整体合并状态 |
| --- | --- | --- |
| 应用更改 | 保存当前文件解决结果，并进入下一个冲突文件 | 继续处理剩余冲突 |
| 保存并关闭 | 保存当前文件结果，返回冲突文件列表 | 保留未完成的合并 |
| 接受并完成 | 接受全部已处理文件的结果 | 所有冲突解决后可执行，完成本次合并 |

- 从插件分支菜单发起的合并，在全部冲突解决后启用“接受并完成”。
- 点击后使用默认合并说明自动创建所需的 merge commit，不增加一轮返回普通提交区域的文件勾选和提交确认。
- 推送由独立操作触发，完成冲突处理不隐含推送。
- 合并结果作为一次合并提交记录，不套用普通选择性提交的部分文件、部分行拆分规则。
- 关闭解决界面保留已应用结果和未完成合并状态，可以继续处理；明确的“中止合并”与关闭界面不同。
- 对外部操作留下的冲突，读取实际 Git 状态，不能仅因三栏冲突清空就假设必须创建 merge commit。自动完成提交的契约限定于本规格的分支合并流程。

### D13. Esc、项目上下文与恢复

- Esc 优先关闭菜单或退出插入、搜索、可视模式；不越级关闭面板。
- 历史浏览返回层级：提交详情 → 历史列表 → 左侧标签/分支列表 → 关闭 Git 面板。
- 提交模式的普通模式下 Esc 关闭面板；处于插入等局部模式时先退出该模式。
- 关闭面板不清空草稿，也不等于中止未完成合并。
- 同次运行的浏览位置恢复和跨重启的文本草稿恢复是不同承诺，不增加“提交勾选跨重启持久化”的要求。

### D14. 现有项目约定

- 保持应用、工作区、窗口/渲染层的既有依赖方向；Vim 模型独立于 GPUI，文档模型独立于 Vim。
- 通用组件能力在相应边界演进，调用方负责业务选择和提示；新增或修改通用组件时同步用法文档。
- 所有可滚动区域使用现有模型和逐帧路径，保持视口裁剪、边界停靠及滚动归属。
- 命令模式和列表浏览禁用输入法组合；文本插入模式及搜索恢复系统输入法，离开文本输入时清理预编辑。
- 底部提示采用“操作名: 按键 | 操作名: 按键”，使用现有半透明提示样式。
- 字符按钮复用本地化助记键、下划线和大小写无关匹配，点击与按键触发同一动作。
- 异步结果遵循项目、插件实例、调用代次和内容版本的有效性检查；耗时 Git 操作不阻塞原生输入和绘制。

### D15. 本机 Git 程序与路径设置

**已确认要求：**

- Git 调用使用电脑上已安装的 Git 程序。
- 设置入口位于现有设置窗口的 Git 插件页面，提供 Git 程序路径配置。
- 手动配置时复用内置文件浏览器选择 Git 可执行程序，将所选路径填入设置。
- 同时提供“自动识别”操作：执行一次 Git 安装目录检测，定位对应可执行程序，并填入同一个路径设置。

**工程约束与落地方式：**

- 配置保存的是可实际调用的程序路径，而不只是安装目录；所有 Git 操作统一使用当前有效配置。
- 路径修改、保存、应用及取消沿用现有插件设置的行为，已应用配置按现有设置机制保留。
- 自动识别按单次操作执行，不持续扫描，也不在后台覆盖已配置路径；用户仍可通过文件浏览器重新选择。
- 选择或识别的路径应验证为可用的 Git 程序。识别失败、文件不存在或程序不可用时，在设置页明确显示结果并允许重新选择；失败不能抹掉已有有效配置。
- 复用宿主的外部工具声明及路径设置边界、原生文件浏览器和设置窗口，具体检测来源与搜索顺序不在本规格冻结。

## Testing Decisions

### T01. 主验收接缝（待确认）

建议复用一个最高层主验收接缝：**在隔离的插件配置目录安装真实 Git 插件包，在临时真实 Git 仓库中，通过正常工作区输入和插件会话交互，观察发布的界面状态、原生窗口行为与实际 Git 结果。**

- 复用已有原生工作区测试运行器、真实插件 ZIP 安装、Session 的项目/命令/视图接口及只读 View 快照。
- 从真实快捷键、菜单、按钮或对应正式操作进入；断言用户可见状态与仓库内容，不断言内部函数调用次数、私有字段组织或绘制实现顺序。
- 新增临时 Git 仓库与本地裸远端夹具，生成提交、分支、暂存/未暂存改动、分叉和冲突；不使用用户工作仓库或公网远端承担破坏性测试。
- 所需能力通过正式宿主/SDK 契约暴露，不另建仅供测试使用的 Git 控制接口。
- 少量必要的纯算法测试可覆盖差异映射、部分选择依赖和版本失效边界，补充而不替代主验收。
- 已有可借鉴先例包括原生测试运行器、真实外置插件集成、跨进程会话、只读 Vim、中文输入法和同步滚动测试；Git 专用仓库夹具与完整 Git 面板验收仍需新增。

### T02. 外部行为验收矩阵

| 编号 | 情景 | 可观察结果 |
| --- | --- | --- |
| A01 | 打开和关闭面板 | Tab 保留、提示栏正确、其余区域覆盖；退出恢复原布局与焦点 |
| A02 | 首开与同次运行重开 | 首开定位当前本地分支；重开恢复区域、文件、焦点和滚动 |
| A03 | 左侧区域和分支树 | 一个标签或分支列表展开；提交窗口打开后可同时保留，最多 12 行且按钮位于内部右下角；其余保留边框及标题且正文高度为 0；右侧聚焦不折叠它；斜杠名称按层级呈现 |
| A04 | 分支移动、Enter/l、m 签出 | 移动只选中；进入正确历史；仅明确签出改变实际分支 |
| A05 | 历史列表内部展开和返回 | 外层历史框、四列表头和当前提交行保留；详情框嵌套且包含左侧上下两区与等宽全高双栏差异；焦点正确；Esc 恢复原选中项和滚动位置 |
| A06 | 各类普通差异 | 比较对象、父提交切换、左新右旧及文件列表均正确 |
| A07 | 行号与补齐行 | 行号朝中线；补齐行无虚构行号；新增、删除、修改对齐 |
| A08 | 普通差异输入 | 导航、搜索、选择和复制有效；禁止编辑；原文件编辑后刷新 |
| A09 | 双栏平滑滚动 | 纵向按映射同步、横向按列同步；连续滚动、换向和首尾正确 |
| A10 | 提交布局与 s | 左侧只有消息；右侧为文件及差异；暂存不冒充提交勾选 |
| A11 | 空提交选择 | 提交和提交并推送禁用；光标项与临时选区不启用它们 |
| A12 | 混合暂存状态的文件与多行选择 | 实际提交树仅含明确选择；未选改动保留；多文件和范围正确 |
| A13 | 替换与纯增删 | 新旧替换成对处理；纯新增和删除可独立选择 |
| A14 | 未选依赖 | 阻止提交并显示关联改动；无新提交，不静默扩大范围 |
| A15 | 磁盘或暂存区变化 | 仅受影响文件选择失效；其他选择保留；过期请求不能落地 |
| A16 | 提交文本与草稿 | Enter/Esc 符合模式；跨切区、关闭及重启恢复；失败保留、成功清空 |
| A17 | upstream 缺失和推送失败 | 先明确目的地；提交与推送结果分开；重试不重复提交 |
| A18 | 远程分支签出 | 复用或创建跟踪分支；名称冲突不覆盖、不悄悄改绑 |
| A19 | fetch、push、ff-only pull | 裸远端引用正确；分叉 pull 停止，不自动合并或变基 |
| A20 | 显式合并方向 | 所选分支合入实际检出分支；菜单和生成历史方向一致 |
| A21 | 三栏权限与动作 | 两侧只读、中间可编辑；自动动作分别处理；复杂冲突不被猜测 |
| A22 | 多文件冲突 | 应用后进入下一文件；保存关闭回列表；未解决时不能接受并完成 |
| A23 | 合并提交与推送 | 全部处理后产生正确 merge commit；单文件应用不提前提交；远端待显式推送 |
| A24 | 模式、菜单与 Esc | 先退出局部状态，再按层级返回；关闭界面不误中止合并 |
| A25 | 中文输入、主题与本地化 | 首个命令键有效；重新插入可选词上屏；按钮点击和助记键一致 |
| A26 | 项目切换、迟到结果与失败 | 结果归属正确；恢复不重复成功操作；错误不伪装为成功 |
| A27 | 手动选择 Git 程序 | 从设置窗口的 Git 插件页打开内置文件浏览器；应用后保留所选程序路径，后续 Git 操作使用该程序 |
| A28 | 单次自动识别与无效路径 | 自动识别定位已安装 Git 并填入同一设置；不持续扫描或后台覆盖配置；识别/验证失败有明确结果且保留原有效配置 |

### T03. 执行与证据要求

- 原生测试依赖 Windows、实际 runtime 和插件产物，部分用例默认忽略；普通单元测试通过不等于原生验收已执行。
- 检查真实提交树、父提交关系、当前分支、暂存区/工作区内容、跟踪关系及本地裸远端引用，不只看界面提示。
- 行号朝向、差异底色、网格布局、输入法和平滑滚动需要原生界面验证；可见界面验收与模型测试分别记录。
- 将来改动影响 Windows 便携版时，按项目要求运行标准构建和发布验收。本次只整理规格，不实现功能或打包。

## Out of Scope

下列行为不属于本规格：

- 使用另一套窗口库或独立 Vim 实现替代现有原生能力。
- 在普通历史或工作区/暂存区双栏差异中直接编辑。
- 浏览时自动签出，或 pull 分叉时自动 merge/rebase。
- 自动补选依赖改动、提交未选内容，或推送重试时重复生成提交。
- 合并完成后自动推送，或将全部冲突来源一概作为 merge 自动提交。
- 因布局原型而冻结示例数据、尺寸或演示限制。

以下能力尚未纳入本轮需求，不视为用户永久拒绝：rebase、cherry-pick、stash 管理、提交图谱、托管平台 PR/Issue 操作、标签创建/删除、强制推送，以及一般 Git 操作面板的全量覆盖。

本规格不要求提交勾选跨应用重启持久化，不新建独立测试控制协议，不在文档整理阶段执行源代码实现、提交或发布应用。

## Further Notes

- 以对话中的最终明确决定为准。此前推荐的“上方双来源、下方结果”已被横向三栏覆盖；“冲突后返回专用提交确认页”已被 IDEA 的“接受并完成”覆盖。
- 草图和交互原型只用于理解布局。正式实现受原生组件约定约束，原型可点击不代表生产功能已实现。
- 已检查当前仓库，未发现独立领域词汇表或 ADR 索引。沿用现有规格、源码组织及组件文档中的工作区、窗口、会话、视图、草稿和运行时等术语，不自行建立新的领域含义。
- 区分已确认产品行为与实现所需工程约束。具体内部类型、编码、调度和夹具形式依现有架构及验证结果确定，不冒充用户逐项批准的设计。
- IDEA 参考：[冲突解决流程](https://www.jetbrains.com/help/idea/resolve-conflicts.html)、[分支合并教程](https://www.jetbrains.com/help/idea/working-with-git-tutorial.html)、[合并提交实现](https://github.com/JetBrains/intellij-community/blob/master/plugins/git4idea/backend/src/merge/GitMerger.java)。仅用于三栏角色、逐文件动作及分支合并后的完成逻辑，不表示复制其全部功能或外观。
- Git 语义参考：[差异比较](https://git-scm.com/docs/git-diff)、[合并](https://git-scm.com/docs/git-merge)、[合并结果提交](https://git-scm.com/docs/git-commit#_examples)。
- 议题跟踪器已核实为 Nanobug-Editor/nanobug-v2 的 GitHub Issues。当前尚未配置本流程要求的 ready-for-agent 标签；发布时需使用该标签。
