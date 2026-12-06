# Git 菜单与差异编辑完整改造规格

日期：2026-12-06。状态：用户已批准规格、测试接缝及 33 张工单依次实施；进展见[执行索引](tickets/git-menu-diff/README.md)。本文件不代表功能已经实现或验收通过。

本规格覆盖本轮讨论的 Git 上下文菜单、公共级联菜单、提交批量操作、比较与修订浏览、本地文件差异编辑、工作树创建，以及这些操作共用的保存、冲突和恢复流程。业务依据为用户最终确认的“全部参考 IDEA 的做法，只不过布局用我们自己的布局方式”；已经明确确认的 Nanobug 键鼠操作和保存规则继续有效。

## Problem Statement

目前 Git 菜单没有完整区分当前签出的本地分支、其他本地分支、远程分支和提交记录，菜单目标、动作方向与 IDEA 的对应操作不一致。用户无法仅凭菜单文案可靠判断将切换哪个分支、合并到哪里、修改哪些提交，以及动作何时可用。

现有插件原生菜单协议主要承载扁平动作。宿主右键菜单、插件菜单和按钮各有既有实现，缺少共同的多级菜单展示、边界定位和键鼠导航能力。直接把更多 Git 动作塞入现有菜单，会放大鼠标切换焦点后 Enter 无效、菜单目标漂移、关闭菜单后误触底层窗口等问题。

比较本地文件时，用户需要直接编辑工作区内容、通过差异箭头应用一个改动块，并在普通编辑器中看到同一份内容和撤销历史。现有公共双栏比较默认两侧只读；插件文档的路径提示也不等于真实文件的写入授权。若仅把只读标志改成可写，会形成重复文档、覆盖未保存内容或误改 Git 快照的风险。

新增操作必须继续适应复杂拓扑、大提交历史、大文件、异步插件和多个项目。菜单操作不能导致全量历史重载，文档编辑不能阻塞滚动，失败的 Git 操作不能丢失用户的本地改动，也不能让恢复入口和当前焦点失去关联。

## Solution

### 目标体验

用户在分支或提交项上按 `m`，或者鼠标右键，即可得到针对该对象的 IDEA 语义菜单。菜单由编辑器公共组件绘制，支持键盘导航、单击执行和旁侧二级菜单；插件只声明菜单、动作和业务状态。

菜单操作使用 Nanobug 现有网格窗口：左侧保留标签、本地分支、远程分支和提交框；右侧承载提交历史、临时比较页或修订浏览页。提交详情继续在历史列表内部展开，不新增一层“提交详情”外框。合并冲突继续使用横向三栏。

本地工作区内容通过宿主的共享文档进入差异窗口。Git 快照保持不可变；差异箭头只指向可编辑的本地一侧。编辑、箭头应用、撤销和保存与普通编辑器使用同一个文档状态。

### 主要页面示意

比较分支与当前分支时，右侧先显示提交范围比较；“显示与工作树的差异”或“与本地比较”进入文件比较页。这两种操作不能混为一个页面。

```text
项目 Tab 栏
┌ 左侧既有区域 ┐ ┌ 右侧：提交范围比较 ────────────────────────────┐
│ 标签        │ │ 被选分支相对当前分支的提交             [交换] │
│ 本地分支    │ │ 拓扑 │ 哈希 │ 描述 │ 标签 │ 作者 │ 时间       │
│ 远程分支    │ │ 当前提交                                      │
│ 提交框      │ │ 拓扑 │ 改动文件/完整信息 │ 当前快照 │ 父快照   │
│             │ │ 后续三个提交                                  │
└─────────────┘ └───────────────────────────────────────────────┘
底部：当前上下文的按键提示
```

```text
项目 Tab 栏
┌ 左侧既有区域 ┐ ┌ 右侧：与本地比较 ──────────────────────────────┐
│ 标签        │ │ 来源引用 / 固定修订 / 本地工作区               │
│ 本地分支    │ ├ 改动文件树 ┬ 本地工作区（可编辑）┬ Git 快照    │
│ 远程分支    │ │ 文件/目录  │ 共享编辑器文档       │ 只读        │
│ 提交框      │ │           │ ← 应用改动块         │             │
└─────────────┘ └────────────┴────────────────────┴─────────────┘
```

```text
右侧：修订版仓库浏览                 右侧：冲突解决（横向三栏）
┌ 完整目录树 ┬ 文件预览（只读）┐     ┌ 当前侧 ┬ 合并结果 ┬ 合入侧 ┐
│ 按需加载   │ 固定修订内容    │     │ 只读   │ 可编辑   │ 只读   │
└────────────┴───────────────┘     └────────┴──────────┴────────┘
                                   自动解决 / 接受一侧 / 手动编辑 / 应用
```

示意图表达功能区域，不新增固定像素尺寸。真实窗口沿用现有半字符内边距、网格间距、窗口调宽、主题、光标和滚动体系。动作确认、文件浏览器和输入表单使用 Nanobug 自己的组件。

### 完成条件

- 三类分支菜单和提交菜单具备完整动作及适用条件，截图中灰显的操作在满足条件时能够执行。
- 键盘与鼠标使用同一个固定操作目标；级联菜单在窗口边缘仍可访问，关闭后焦点正确恢复。
- 本地差异编辑与普通编辑器共享文档、未保存状态和撤销历史；只读快照无法被写入。
- Git 写操作具有明确的方向、保存前置步骤、进行中状态和失败恢复入口；冲突处理按具体操作继续或中止。
- 复杂历史、异步回包、缓存恢复和快速滚动保留现有性能能力；无需额外按一次移动键才能更新视图。
- 通过真实插件包、宿主输入、临时真实仓库的完整流程验证，而非仅验证菜单文案或内部函数。

## User Stories

以下故事遵循 `As an …, I want …, so that …` 格式；具体业务和验收约束以后文中文决策为准。

1. As a Git user, I want the checked-out local branch to have its own menu, so that its operations match my current working branch.
2. As a Git user, I want another local branch to expose applicable branch operations, so that I can act on it without confusing it with HEAD.
3. As a Git user, I want remote branches to keep remote-specific semantics, so that an upstream marker does not make them appear checked out locally.
4. As a Git user, I want to open a menu with m on the selected item, so that I can work entirely with the keyboard.
5. As a Git user, I want a right-click to target the pointed item without entering it, so that opening a menu does not trigger another action.
6. As a Git user, I want the menu target to stay fixed while background data changes, so that an operation cannot silently affect another item.
7. As a menu user, I want j/k and arrow keys to select enabled entries, so that separators and disabled actions do not interrupt navigation.
8. As a menu user, I want Enter or right movement to open a submenu and Enter to execute a leaf, so that nested menus have predictable keyboard behavior.
9. As a menu user, I want left movement and Esc to return through menu levels, so that I can recover the original window focus.
10. As a menu user, I want hover and single-click to operate submenus, so that mouse use is as complete as keyboard use.
11. As a menu user, I want submenus to flip and fit within available content space, so that edge placement does not hide actions.
12. As a menu user, I want an outside click to close the menu without activating underlying content, so that dismissal is safe and predictable.
13. As a menu user, I want long menus to scroll smoothly, so that every action remains accessible in a small window.
14. As an editor user, I want host and plugin menus to share interaction rules, so that I do not have to learn separate menu systems.
15. As a plugin author, I want a public menu declaration and action interface, so that I do not implement placement, input handling or drawing myself.
16. As an editor user, I want existing Vim menu definitions and mode bindings to keep working, so that the shared component does not remove custom behavior.
17. As a Git user, I want to create a branch from the chosen reference, so that its starting revision is explicit.
18. As a Git user, I want checkout to distinguish local and remote references, so that local tracking branches are handled correctly.
19. As a Git user, I want checkout-and-rebase to state both branches, so that I understand which branch will be moved onto which base.
20. As a Git user, I want to compare a selected branch with the current branch and swap direction, so that I can inspect commits unique to either side.
21. As a Git user, I want to compare a reference with the working tree, so that I can inspect and edit local differences.
22. As a Git user, I want merge and rebase actions to name their source and destination, so that their effects are unambiguous.
23. As a Git user, I want remote pull-by-merge and pull-by-rebase actions, so that fetching and integration follow the selected operation.
24. As a Git user, I want Update and Push on the current branch, so that synchronization follows its tracking configuration.
25. As a Git user, I want the tracked-branch submenu to expose the upstream branch's actions, so that it behaves like the IDEA reference menu.
26. As a Git user, I want rename and delete to respect branch kind and eligibility, so that local and remote changes are not conflated.
27. As a Git user, I want inapplicable actions to be disabled with an available explanation, so that menu availability reflects repository state.
28. As a Git user, I want tags and branch directories to retain their distinct identities, so that a folder cannot accidentally become a Git operation target.
29. As a history user, I want single-click, Ctrl-click and Shift-click selection, so that I can select one commit or a group of commits.
30. As a history user, I want V and j/k to select a continuous range, so that batch actions are available without a mouse.
31. As a history user, I want right-click within a selected group to preserve the group, so that the menu operates on the intended commits.
32. As a history user, I want Enter and double-click to open the cursor commit, so that selection and detail navigation remain separate.
33. As a history user, I want to copy full revision identifiers, so that abbreviated display hashes do not lose information.
34. As a history user, I want to create a patch from selected changes, so that I can export them to a file or clipboard.
35. As a history user, I want to cherry-pick eligible commits, so that I can apply their changes to my current branch.
36. As a history user, I want checkout of a revision to indicate detached HEAD, so that I understand the resulting repository state.
37. As a history user, I want to browse the entire repository at a revision, so that I can inspect files unchanged by that commit as well.
38. As a history user, I want to compare a revision with local content, so that I can inspect and selectively apply its differences.
39. As a history user, I want reset modes to describe their index and working-tree effects, so that I can choose the intended result.
40. As a history user, I want Revert to create inverse commits, so that I can undo changes while preserving history.
41. As a history user, I want Undo Commit to return eligible latest-commit changes to local changes, so that I can revise the commit.
42. As a history user, I want to edit an eligible commit message, so that I can correct it without changing its file content.
43. As a history user, I want Fixup and Squash Into to add selected local changes to a target commit, so that I can amend earlier work with the intended message behavior.
44. As a history user, I want to squash selected commits, so that related existing commits can become one commit.
45. As a history user, I want Drop Commit to be distinct from Revert, so that I can deliberately choose whether to rewrite history.
46. As a history user, I want interactive rebase from a clearly defined boundary, so that the planned operations match the chosen commit range.
47. As a history user, I want to push only through a selected revision, so that later local commits are not included accidentally.
48. As a history user, I want a commit's branch submenu to identify references pointing to it, so that it does not misrepresent all containing branches as tips.
49. As a history user, I want to create branches and tags at a selected commit, so that their starting object is explicit.
50. As a history user, I want parent and child navigation, so that I can follow topology across merge commits and pagination.
51. As a history user, I want to open a revision on a supported repository website, so that I can inspect its remote representation.
52. As a Git user, I want batch actions to follow actual history and IDEA eligibility rules, so that visual sorting does not change operation semantics.
53. As a comparison user, I want file selection to load its preview automatically, so that browsing does not require repeated Enter presses.
54. As a comparison user, I want Enter and Esc to move through history, files and diff, so that the existing navigation hierarchy remains intact.
55. As a comparison user, I want branch comparison to retain the inline detail layout and three following commits, so that topology remains understandable.
56. As a revision browser user, I want lazy directory loading and a read-only preview, so that large snapshots remain responsive and immutable.
57. As a diff user, I want only working-tree content to be editable, so that index and historical snapshots cannot be overwritten.
58. As a diff user, I want a hunk arrow to apply changes only to an editable side, so that it cannot reverse the intended write direction.
59. As a diff user, I want each hunk application to be undoable, so that I can recover from an unwanted replacement.
60. As an editor user, I want the same file to share text, dirty state and undo history across views, so that the diff and editor cannot diverge.
61. As an editor user, I want ordinary diff edits to remain unsaved until a save trigger, so that editing does not unexpectedly write every keystroke to disk.
62. As an editor user, I want file and panel navigation to preserve unsaved edits, so that browsing does not discard work.
63. As a Git user, I want pending repository documents saved before worktree-changing Git operations, so that Git sees the content I have been editing.
64. As a Git user, I want save failure to stop the Git operation, so that disk errors cannot produce a misleading operation result.
65. As a diff user, I want stale hunk actions to be rejected or recomputed, so that an external or editor change cannot redirect a replacement.
66. As a diff user, I want folds and alignment placeholders to remain display-only, so that they never become file text.
67. As a diff user, I want syntax highlighting from the host service, so that installed language plugins and built-in Markdown work in every comparison view.
68. As a diff user, I want fast scrolling and folding while editing large files, so that editing does not reintroduce full-file work on every frame.
69. As a Git user, I want Smart Checkout to preserve and restore blocking changes, so that I can switch branches without manually reconstructing them.
70. As a Git user, I want checkout force behavior to be explicit and confined to that operation, so that it is not confused with Smart Merge or rebase.
71. As a Git user, I want merge, rebase and update to preserve local changes according to their own workflows, so that all operations do not inherit an incorrect generic dialog.
72. As a Git user, I want preserved changes to remain recoverable when restoration fails, so that aborting an operation does not lose them.
73. As a conflict resolver user, I want a horizontal three-pane layout with an editable result, so that I can resolve conflicts using Nanobug's established layout.
74. As a conflict resolver user, I want applying one file to be separate from finishing the Git operation, so that unresolved files cannot be silently skipped.
75. As a Git user, I want Continue and Abort to reflect the active operation, so that merge, rebase and cherry-pick recovery do not execute the wrong command.
76. As a Git user, I want to create a worktree from a chosen reference, so that I can work on another branch without replacing the current project.
77. As a Git user, I want to choose an existing or new branch and preview the destination path, so that worktree creation is concrete before execution.
78. As a Git user, I want occupied-branch handling to follow IDEA, so that intentional shared-branch worktrees remain possible with the appropriate confirmation.
79. As an editor user, I want a created worktree to open in a new project tab, so that the previous project's Git state remains available.
80. As a Git user, I want layouts to appear before background data finishes, so that opening a page does not look frozen.
81. As a Git user, I want menu movement and focus changes to remain local to the host, so that plugin latency cannot block basic navigation.
82. As a Git user, I want history and references to update incrementally, so that a completed operation does not clear and rebuild the entire panel.
83. As a Git user, I want q to close the panel while keeping its state, so that reopening restores my location and drafts.
84. As a Git user, I want restart recovery to restore state without replaying writes, so that cached UI cannot repeat a Git operation.
85. As an editor user, I want notices in the owning window's top-right toast area, so that results and errors do not alter content layout or focus.
86. As an editor user, I want menu navigation and text-entry forms to switch IME correctly, so that the first command after leaving Chinese input works.
87. As an editor user, I want shortcut declarations and hints to use the host mapping system, so that custom combinations remain discoverable and consistent.
88. As a plugin author, I want explicit capability negotiation and compatibility adapters, so that old plugin packages continue to work and new requirements cannot silently disappear.
89. As a maintainer, I want complete workflows verified through the installed plugin and real repositories, so that tests detect input routing, publication and operation failures together.
90. As a maintainer, I want reproducible cold, warm and large-data performance measurements, so that regressions are detected before installing a release.

## Implementation Decisions

### 1. 依据、范围与当前能力

优先级为：用户明确确认的 Nanobug 行为 → 本规格 → 对应 IDEA 业务行为证据。IDEA 用于菜单动作、默认值、条件、批量语义和恢复流程；不照搬它的窗口布局、工具栏或快捷键。用户未单独采纳的早期建议不视为已确认规则。

IDEA 参照基线为本轮核对的 2026.3 帮助及开源实现。文档与源码存在差异时，先锁定具体版本并确认可观察行为，再编写实现和测试；不能凭菜单译名猜测 Git 命令。该核对属于实施工作，不重新向用户逐项询问 IDEA 已有规则。

| 区域 | 当前已核对能力 | 本次改造 |
| --- | --- | --- |
| 公共菜单声明 | 原生菜单和按钮共用扁平动作项 | 增加级联、分隔、定位、动作可用性及稳定身份；保留按钮兼容 |
| 宿主右键 | 已有 Vim PopUp 与 Canvas 回调路径 | 原生插件面板接入；宿主与插件统一公共菜单呈现 |
| Git 菜单 | 部分签出、建分支、同步和合并动作 | 完整的分支分类、提交动作及业务条件 |
| 公共比较 | 双栏默认两侧只读；三栏有结果编辑能力 | 显式工作区文档绑定、可编辑双栏与改动块应用 |
| 文档与 UI | 宿主文档、草稿、统一 UI 发布、保留状态已存在 | 复用所有权与更新机制，不另建插件文本真源或渲染系统 |
| Git 后端 | 系统 Git、后台 helper、读写请求、版本检查、部分写操作 | 扩充有类型的操作、预检查、保存协调及恢复状态 |
| 验收 | 真实插件 ZIP、原生输入、Session、临时仓库入口 | 在同一条流程扩展菜单和可编辑比较验证 |

本规格不把现有能力误列为重新开发任务，也不把尚缺的共享文件绑定、级联协议和高级 Git 操作描述为已经具备。

### 2. 模块边界与状态所有权

| 模块或职责 | 持有的状态与责任 | 对外边界 |
| --- | --- | --- |
| 共享 UI 模型 | 菜单声明、条目身份、可用性、锚点意图、动作参数 | 不依赖 Git、文件系统、GPUI 或 Workspace |
| 公共级联菜单组件 | 计算几何、可见项、菜单栈、局部选择、悬停计时、平滑滚动 | 接收声明和输入，输出用户动作意图；不执行 Git |
| Workspace 输入协调 | 原生事件分发、焦点恢复、IME、关闭范围、快捷键 | 与已有窗口交互，不把 Workspace 反向交给窗口 |
| 宿主 Document 与事务 | 工作区文件文本、版本、未保存状态、撤销、保存与外部变更协调 | 授予受限文档句柄；统一校验后执行编辑 |
| 公共 Comparison | 差异计算、对齐、折叠、改动块模型、只读快照、文档绑定适配 | 根据显式能力构建只读或可编辑比较；不自行获得文件权限 |
| Git 插件 | 分支/提交业务上下文、选择集合、动作条件、操作计划、页面导航 | 发布菜单/页面并请求宿主能力及 Git 操作 |
| Session 与运行时 | 实例身份、权限、协议校验、后台任务、取消及回包归属 | 不把任意 UI 参数当作文件写入授权 |
| Git helper | 仓库查询、Git 执行、共同仓库写锁、前置检查和结果 | 不负责菜单布局、宿主光标或编辑器缓冲区 |

宿主和插件沿用同一 UI 发布与保留机制。共享菜单组件可以由宿主直接调用，也可由插件通过声明调用；二者最终进入相同的组件和输入路径。Git 业务条件不进入公共组件。

### 3. 公共菜单接口

接口以概念契约定义，具体类型名由实现阶段按现有模块命名确定。

| 契约 | 必须表达的信息 |
| --- | --- |
| 菜单声明 | 菜单实例 ID、来源窗口身份、条目树、目标上下文引用、版本、关闭意图 |
| 条目 | 稳定条目 ID；动作、子菜单或分隔线；本地化文案；可选图标、助记键和已注册快捷键；启用状态与原因 |
| 子菜单 | 已知条目或受限延迟提供者；响应需绑定菜单实例和目标；不允许循环或无限深声明 |
| 锚点 | 当前行矩形或指针坐标、所属内容区域、首选展开方向；宿主决定最终位置 |
| 动作意图 | 菜单实例、条目 ID、固定目标、来源上下文、激活事件 ID；不携带不必要的整份正文 |
| 宿主本地状态 | 当前级、各级选中项与滚动、悬停任务、来源焦点；不往返插件执行每次移动 |
| 生命周期 | 打开、更新、关闭、激活；所属窗口消失、实例替换或目标失效时退休旧菜单 |

已显示条目的更新以稳定 ID 调和。纯绘制、光标或无关列表更新不能让已经显示的菜单动作永久失效；目标身份变化、实例退休和必要业务前提变化必须使旧动作失效。输入命中与所见帧使用同一套几何和身份。

公共组件不把点击动作、重复键事件和后台结果混成一个事件。同一次激活仅派发一次业务意图；主动重试创建新的动作请求，不能靠重放旧点击补执行。

旧扁平菜单通过适配器转换为单级菜单；已有字符按钮继续使用其按钮语义，不被升级成可展开菜单。现有 Vim 菜单的定义、分隔、模式绑定、禁用条件和用户配置通过适配器保留，子菜单改为旁侧展开。

### 4. 菜单目标、输入与位置

#### 4.1 固定目标

- `m` 使用当前键盘选中项，靠该行弹出；右键先选中命中项，靠指针弹出，不能顺带执行 Enter、展开目录或签出。
- 提交多选时，右键命中集合内成员则保留集合；命中集合外则先变为单选。菜单打开后不因光标、列表刷新或异步排序自动改目标。
- 目标记录仓库/工作树身份、共同仓库身份、实际 HEAD 与签出分支、完整引用名及解析 OID，或选中提交 OID 集合，以及来源窗口和实例代次。
- “当前分支”只由实际签出的本地引用判定。远程跟踪标记、选中背景和光标不参与分类；detached HEAD 下不存在当前签出的本地分支。
- 执行前重验相关前提。引用删除或移动、仓库切换等使操作计划过期时，保留当前内容并通过 GridToast 要求重新选择；不暗中把旧操作应用到新 OID。
- 分支树目录是导航节点，不能套用叶子分支操作。标签保持自己的引用类型；适用的标签操作按 IDEA 处理，不能假装成本地或远程分支。

#### 4.2 导航

| 输入 | 行为 |
| --- | --- |
| `j/k`、`↑/↓` | 移动当前级选择，跳过分隔线和禁用项 |
| `l/→` | 有子菜单时进入子菜单；叶子不触发业务操作 |
| `Enter` | 打开子菜单，或执行当前可用叶子动作 |
| `h/←` | 返回父菜单；主菜单不触发底层窗口导航 |
| `Esc` | 先关当前子菜单，再关主菜单并恢复来源焦点；不继续关闭 Git 面板 |
| 鼠标悬停 | 选中可用项，约 200 ms 后打开对应子菜单；离开或切换项取消旧计时 |
| 鼠标左键 | 单击可用叶子执行；单击子菜单项立即展开 |
| 外部单击 | 关闭整组菜单并消费本次点击，避免透传到底层 |
| 滚轮、翻页 | 仅滚动命中的菜单级；到首尾仍消费输入，不滚动底层历史或差异 |

在父项与子菜单之间移动鼠标时保持可达通道，不能因为跨越间隙立即关闭子菜单。窗口缩放后重新计算整组几何，原有选择仍按 ID 保留。

主菜单限制在所属窗口内容区域，避免覆盖项目 Tab 和底部提示；子菜单优先贴父菜单右侧，空间不足向左，纵向移入可用区。仍无法完整容纳时限制高度并平滑滚动，名称按布局裁剪或省略；不得把菜单移到不可点击的屏幕外。

浏览菜单时禁用输入法组合；打开名称、路径、提交信息等输入表单后恢复文本输入法。菜单键和操作表单键各自只被消费一次。快捷键来自宿主映射，不能把 IDEA 截图中的快捷键直接写成没有实际绑定的提示。

### 5. 分支菜单目录与操作方向

菜单按 IDEA 的分组和相对顺序组织；文案动态填入真实引用名。下表中的“当前”是打开菜单时解析的签出分支，“选中”是固定菜单目标。

#### 5.1 当前签出的本地分支

| 顺序组 | 菜单动作 | 语义 |
| --- | --- | --- |
| A | 从当前分支新建分支… | 起点固定为当前引用解析的修订，是否签出采用 IDEA 对应表单行为 |
| B | 显示与工作树的差异 | 当前引用快照与本地工作区比较，进入可编辑本地侧页面 |
| C | 从当前分支新建工作树… | 进入工作树创建表单 |
| D | 更新 | 按该本地分支跟踪关系及更新策略获取并整合，不硬编码为只允许快进 |
| D | 推送… | 打开可审阅的推送计划，使用正确的本地和远程引用 |
| D | 跟踪的分支“远程引用” › | 进入该上游远程引用的动作子菜单；不是“设置上游”的替代文案 |
| E | 重命名… | 重命名本地引用；不隐式重命名远程分支 |

#### 5.2 其他本地分支与远程分支

| 顺序组 | 菜单动作 | 其他本地分支 | 远程分支 |
| --- | --- | --- | --- |
| A | 签出 | 切到选中本地分支 | 按 IDEA 规则选择/创建本地跟踪分支，不能直接当成本地已签出 |
| A | 从选中引用新建分支… | 固定起点 | 固定起点，明确本地新分支名称 |
| A | 签出并变基到“当前” | 先切到选中分支，再将它变基到原当前分支 | 先完成远程引用对应的本地签出流程，再执行对应变基 |
| B | 与“当前”比较 | 提交范围比较 | 提交范围比较 |
| B | 显示与工作树的差异 | 选中引用快照与本地工作区比较 | 同左 |
| C | 将“当前”变基到“选中” | 保持当前为被修改分支，选中为新基底 | 同左；此动作本身不等同于先 fetch 的拉取 |
| C | 将“选中”合并到“当前”中 | 当前接收选中引用的改动 | 同左 |
| D | 从选中引用新建工作树… | 工作树表单 | 工作树表单，明确对应的本地分支 |
| E | 使用“变基”拉入“当前” | 不借用远程专用条目；按 IDEA 本地菜单条件组织 | 获取指定远程引用，再向当前分支按变基整合 |
| E | 使用“合并”拉入“当前” | 同上 | 获取指定远程引用，再向当前分支按合并整合 |
| F | 重命名… / 删除 | 本地重命名、删除按各自条件出现 | 不提供本地式重命名；删除明确为远程删除及相应跟踪更新 |

删除的确认、未合并提示、恢复能力按 IDEA 对应路径实现；不能沿用现有后端的单一删除命令而声称行为相同。当前分支、被其他工作树占用的引用、受保护目标和正在进行的操作各自参与可用性计算。

跟踪分支子菜单按真实上游重新生成适用动作，排除递归的跟踪分支项。无上游时沿用 IDEA 的条件和配置入口。异步查询能力时先显示已知菜单结构，不插入“读取中”正文行，也不临时把不确定的写动作设为可用。

分支比较、签出、同步的主要语义依据：[分支管理](https://www.jetbrains.com/help/idea/manage-branches.html)、[应用分支间更改](https://www.jetbrains.com/help/idea/apply-changes-from-one-branch-to-another.html)、[远程同步](https://www.jetbrains.com/help/idea/sync-with-a-remote-repository.html)。

### 6. 提交菜单、批量选择与条件

#### 6.1 完整动作目录

| 组 | 动作 | 必须保持的语义与条件 |
| --- | --- | --- |
| A | 复制修订号 | 复制完整 OID；多选的顺序和分隔有确定规则，不复制界面八位缩写 |
| A | 创建补丁… | 导出选中提交的变化，提供文件/剪贴板、基准目录、反向和编码选项 |
| A | 优选（Cherry-pick） | 把选中提交的变化应用到实际当前分支；冲突进入对应继续/中止流程 |
| B | 签出修订 | 明确进入 detached HEAD，不能伪装为新建分支 |
| B | 在修订版中显示仓库 | 浏览该修订完整树，而非只显示该提交改动文件 |
| B | 与本地比较 | 固定 Git 修订与当前工作区比较，本地侧可编辑 |
| C | 将当前分支重置到此处… | 提供 IDEA 对应的 Soft、Mixed、Hard、Keep；清楚区分对分支、索引和工作区的影响 |
| C | 还原提交（Revert） | 产生反向变更的提交，保留原历史；多选不是默认合并成一次反向提交 |
| C | 撤消提交（Undo Commit）… | 仅针对符合条件的当前分支末次提交，恢复为本地待提交改动，并保留相应提交说明 |
| D | 编辑提交消息… | 按当前分支归属、发布情况和保护规则判断，修改对应提交消息 |
| D | Fixup… | 把选定本地改动加入目标旧提交，保留目标消息；不是合并选中的既有提交 |
| D | 压缩到（Squash Into）… | 把选定本地改动加入目标旧提交，并按流程编辑合并后的消息 |
| D | 删除提交（Drop） | 重写历史去掉该提交，不能等同于产生反向提交的 Revert |
| D | 压缩提交（Squash Commits）… | 合并选中的既有提交，与上一种“压缩到”分开实现 |
| D | 从这里进行交互式变基… | 显示将处理的准确提交集合及操作计划；按 IDEA 边界和限制执行 |
| D | 推送此前所有提交… | 推送计划截止于所选提交，不把其后的本地提交一起推送 |
| E | 分支 › | 子菜单对象为尖端指向该提交的引用；不能直接列出所有包含该提交的分支 |
| E | 新建分支… | 从选中提交创建分支 |
| E | 新建标记… | 从选中提交创建标签，按 IDEA 表单处理标签参数和重名 |
| F | 转到子提交 / 转到父提交 | 按真实父子边导航；多个候选提供选择，分页外按需定位 |
| G | 在浏览器中查看 | 使用支持的远程托管地址映射；无适用远程时不可用，不拼接任意命令 |

菜单顺序、分隔和灰显状态应与用户截图对应，文案采用项目本地化。截图中暂时禁用的动作仍属于完整实现范围，不能用永久禁用条目代替功能。

#### 6.2 选择与执行集合

单击单选；`Ctrl+单击` 切换成员；`Shift+单击` 从稳定锚点选择连续范围；`V` 进入连续选择，`j/k` 扩展范围，`Esc` 先退出多选。集合使用 OID 身份，不能以会随分页和排序改变的行号作为持久身份。

`Enter` 和双击仍打开光标所在提交的详情；详情展开的顶部提交双击折叠，单击只选中。菜单关闭恢复当前选择集合。多选时只有 IDEA 适用的动作可执行，单修订操作不能默默选集合中的第一项。

Cherry-pick、Revert、Drop、Squash 等批量操作分别按其业务语义生成有序计划。不能用提交时间或界面倒序替代祖先关系；遇到 merge commit，按对应操作核对支持条件和主线选择，不默认第一父提交就一定正确。

创建多提交补丁应采用 IDEA 收集并合并变化的语义，不擅自改成一串 format-patch 邮件。非连续选中的补丁不能被描述为“自动排除所有中间提交影响的净差异”；针对跨分支、重命名、同一路径多次修改和二进制文件用实际产物验证。

条件至少覆盖：选择数量、提交是否在当前分支、是否为 HEAD、引用是否受保护、已发布情况、是否有本地待提交改动、是否有进行中的 Git 操作和后端能力。不能仅依据作者、列表位置或是否存在远程名推断权限。

保护分支采用可配置的 Git 业务规则；只有存在可信托管信息时才能合并服务端规则，不能声称离线 Git 已自动知道全部远程保护设置。重写已发布历史后的推送仍进入明确的推送计划，不能自动强推。

提交菜单与改写语义依据：[Log 菜单](https://www.jetbrains.com/help/idea/log-tab.html)、[撤销与还原](https://www.jetbrains.com/help/idea/undo-changes.html)、[编辑历史](https://www.jetbrains.com/help/idea/edit-project-history.html)、[补丁](https://www.jetbrains.com/help/idea/using-patches.html)。

### 7. 比较页、修订浏览页与导航

#### 7.1 提交范围比较

“与当前分支比较”显示选中分支可达、当前分支不可达的提交；交换方向后重新表达范围和标题。页面保留拓扑、八位哈希、描述、标签、提交者和标准时间列。数据采用分页和缓存；切换范围不先清空整页。

进入提交详情时继续使用选中提交在上、详情在中、后续三个提交在下的布局。拓扑只表达当前可见提交所需的真实连接，沿详情高度延长，不绘制无关贯穿轨道。历史快照与父快照保持只读，merge commit 的父项选择沿用现有模型。

返回顺序为差异 → 改动文件 → 比较提交列表 → 原页面；恢复原引用、光标、选择、分页位置和滚动锚点。比较页是临时导航状态，不替换仓库的签出状态。

#### 7.2 与本地比较

“显示与工作树的差异”和提交菜单“与本地比较”共用右侧文件比较布局：改动文件树、左侧本地工作区、右侧固定 Git 快照。进入时选择第一个实际改动文件并异步载入预览；光标移动到其他文件自动更新预览，`Enter` 才把焦点移入差异。

引用解析到 OID 后，本次比较使用该快照。后台发现引用移动可以更新可用性并提供刷新入口，但不能无提示地替换正在应用改动块的源内容。目录折叠、文件选择、溢出项展开、选中背景和窗口尺寸继续复用 GridTree 与宿主规则。

#### 7.3 修订版仓库浏览

完整目录树按固定提交的 tree 对象分层读取；只加载已展开目录。右侧单栏显示文件内容，文件光标移动自动预览，`Enter` 进入内容，`Esc` 先回树再回来源历史。标题表达短 OID 和提交描述。

文件内容只读；图片、二进制、符号链接和子模块按现有类型能力预览，不能当文本写回。语言识别和高亮使用宿主服务。不存在的路径、超预算对象和不支持的类型通过窗口通知说明，不把提示伪装成文件正文。

### 8. 可编辑差异与公共文档接口

#### 8.1 可写范围

| 比较场景 | 左侧 | 右侧 | 改动块箭头 |
| --- | --- | --- | --- |
| 本地工作区与选中引用/提交 | 本地共享文档，可编辑 | Git 对象快照，只读 | 仅从右侧应用到本地侧 |
| 未暂存工作区与索引 | 本地共享文档，可编辑 | 索引快照，只读 | 仅应用到本地侧；不等同于暂存 |
| 已暂存索引与 HEAD | 索引快照，只读 | HEAD 快照，只读 | 不提供写箭头 |
| 提交与父提交 | 当前提交快照，只读 | 父提交快照，只读 | 不提供写箭头 |
| 修订版仓库预览 | 固定修订内容，只读 | 无 | 无 |
| 三栏冲突解决 | 当前侧只读，中央结果可编辑 | 合入侧只读 | 应用到中央结果，按冲突流程保存 |

暂存继续使用独立操作，不能因点击应用箭头而自动改变索引。文件添加、删除、重命名和二进制替换是文件级操作；普通文本改动块把内容删空不等于删除整个文件。缺失本地文件的创建/恢复必须进入可校验的文件操作流程，不能对无效缓冲区强行编辑。

#### 8.2 同一文件只有一份可编辑状态

宿主提供受限的共享文档访问接口：请求绑定 → 校验项目、真实路径及访问能力 → 返回不透明文档句柄及版本 → 通过该句柄订阅变化、提交编辑事务和请求保存 → 释放视图引用。插件不获得宿主内部对象，也不能自行伪造句柄。

普通编辑器、可编辑比较和其他获授权的插件视图绑定同一文档，分享文本、dirty 状态和撤销/重做；光标、选区、折叠投影和横向滚动由各视图保持。未打开的工作区文件由宿主创建文档，后续普通编辑器打开时复用它。

现有原生文本声明的路径字段仅用于来源或语言识别，不能当成写授权。本次需要新增显式文件绑定能力；默认没有该能力的声明仍是独立文档或只读内容。Git 快照按仓库、OID、路径和内容版本标识，不能因路径同名被合并到本地可编辑文档。

本地路径规范化、项目访问权限、符号链接边界及文档生命周期由宿主统一处理。文件从外部改变时复用编辑器现有同步/冲突机制；不能使用新差异回包覆盖 dirty 文档。

#### 8.3 编辑、箭头与版本约束

公共比较模型区分源快照、目标文档、对齐投影和改动块。一个可应用改动块必须绑定源内容版本、目标文档版本及源/目标范围；可见行号只是投影，不是直接编辑偏移。

- 只读侧无文本输入和写入操作；可编辑侧沿用宿主普通编辑能力、语法服务和撤销系统。
- 普通箭头把源块替换到目标对应范围；目标范围为空时插入，源范围为空时删除。箭头方向由目标可写能力决定。
- IDEA 差异工具中适用的追加等变体，须依据对应块类型核对语义，并通过 Nanobug 已注册动作表示；不得让修饰键悄悄改变未提示的方向。
- 点击箭头提交一次宿主编辑事务，对应一次可撤销操作。应用后本地预览和普通编辑器立即同步，差异在后台按新版本重算。
- 输入到达时重验文档版本和块身份；已经过期的块不执行旧坐标替换。重算完成后恢复可用动作，必要时通过 GridToast 说明。
- 对齐空白、斜线占位、折叠摘要和相对行号不是文本，不能写入、复制为源行或成为删除范围。
- 编辑采用真实文档偏移，保留已有编码、换行约定和无末尾换行状态；覆盖中文、Tab、宽字符和跨行编辑。
- 改动块操作与异步语法、差异结果各自带版本，不因较晚回包把光标移回旧位置。

双栏构建器保持原有只读默认值；显式文档能力才启用编辑。三栏结果编辑继续工作，不通过复制一份本地全文来模拟共享文档。公共比较 API 同时供宿主和其他插件使用。

可编辑侧与宿主文档共享、比较工具行为参考：[比较文件版本](https://www.jetbrains.com/help/idea/comparing-file-versions.html)、[差异查看器](https://www.jetbrains.com/help/idea/differences-viewer.html)、[Document 概念](https://plugins.jetbrains.com/docs/intellij/documents.html)。

### 9. 保存、离开页面与 Git 操作前置步骤

普通差异编辑和箭头应用只产生未保存状态，直到 `:w`、宿主现有保存命令或明确的保存触发。切换文件、按 `Esc` 返回、按 `q` 隐藏 Git 面板不能丢弃这份内容。关闭文件、项目或编辑器仍走统一保存确认。

Git 操作需要修改工作树或使用当前编辑内容生成变化时，先请求宿主保存当前仓库的未保存文件，再执行仓库预检查。保存失败、用户取消或文件外部冲突未处理时，Git 操作不启动。仅浏览、复制哈希、菜单导航等读取动作不因此强制保存。

保存对象为真实工作区文件，不包括只读 Git 快照或单纯的提交消息草稿。提交消息、冲突结果等仍按其所属流程管理。保存流程只覆盖目标仓库，不能顺带保存另一个项目。

保存结束后重新获取索引、工作树及引用的必要状态；不能拿保存前缓存继续执行写操作。若保存期间内容再次变动，继续按文档版本协调或明确中止，不能宣称已包含所有最新修改。

Git 更新磁盘后，宿主通过已有文件同步入口更新文档并重新计算受影响比较；若期间用户再次编辑而形成冲突，保留 dirty 内容并走冲突处理。不会由 Git helper 直接替换编辑器内存中的文本。

普通编辑的显式保存与 Git 操作触发保存遵循本轮已确认规则；IDEA 的 VCS 保存触发可作为业务参照：[保存与还原](https://www.jetbrains.com/help/idea/saving-and-reverting-changes.html)。

### 10. Git 操作协议、预检查与恢复

#### 10.1 有类型的业务请求

继续使用用户配置或已识别的系统 Git 可执行文件，不改用另一套 Git 实现。扩展现有有类型的请求和结果，覆盖比较范围、完整树浏览、标签、补丁、工作树、提交改写及相关继续/中止操作。

请求表达业务意图和参数，不接受菜单拼出来的任意 shell 命令。引用名、路径、分支名、修订和参数分离传入 Git；路径和名称校验不能依赖字符串拼接。对于注释、提交消息等长文本沿用安全的结构化输入或标准输入。

菜单声明中的可用性只服务展示。执行端必须再次检查仓库身份、相关引用、HEAD/分支、工作树状态、进行中操作和权限。对工作区敏感的动作不能只比对 HEAD；必须覆盖实际操作依赖的索引与工作区状态。

所有写操作沿用共同仓库协调机制；不同 worktree 共享的引用变更也需纳入锁和版本检查。外部 Git 不受应用锁控制，因此执行时仍处理 Git 返回的竞争、锁文件和引用变化，不能把应用内锁当成绝对保证。

#### 10.2 操作状态

操作状态至少区分：准备、保存、预检查、临时保留本地改动、执行、等待用户/冲突、恢复本地改动、成功、失败、中止。状态中保留操作 ID、类型、固定目标、已完成步骤、可恢复记录及具体仓库。

前端取消读取可以丢弃结果；写操作开始后，“隐藏面板”“取消等待”和“中止 Git 操作”必须区分。不能把取消 UI 回包当作 Git 已回滚。需要用户选择的步骤使用对应操作表单；一般结果通过 GridToast 通知。

失败后保留旧内容和可恢复状态。是否重试、继续、清理还是中止由当前实际 Git 状态判断；启动后先查询仓库，不能直接重放缓存中的最后一个写请求。批量动作中途失败要记录已完成成员，恢复不能重复创建提交。

读取任务和动作任务分开管理。关闭页面或改变目标会使旧读取结果失效，但不能吞掉已经启动的写操作结果。控制消息、正文资源和长时间执行分别使用受限预算，不能通过无限增大普通消息或 UI 线程等待解决大数据问题。

### 11. 本地改动保留与 IDEA 智能操作

不能给所有操作套同一个“智能/强制/取消”弹窗。保存缓冲区与保留 Git 本地改动也是两个步骤：保存使内存内容落盘，Stash/Shelve 等机制才负责跨 Git 操作暂时移走和恢复变化。

| 操作情境 | 对齐的业务流程 | 恢复边界 |
| --- | --- | --- |
| 签出未受本地变化阻挡 | 直接签出 | 正常刷新受影响状态 |
| 签出被本地变化阻挡 | 展示阻挡文件；Smart Checkout、Force Checkout、取消按 IDEA 条件提供 | Smart 路径保留后签出并恢复；Force 明确其覆盖效果 |
| 合并被本地变化阻挡 | Smart Merge 或取消；不虚构 Force Merge | 按策略保留后合并，达到可恢复条件后恢复 |
| 变基需干净工作区 | 按变基流程自动保留适用的本地改动 | 冲突暂停期间保留恢复记录；完成或符合未启动条件时恢复 |
| 更新需保留变化 | 按当前 merge/rebase 更新策略进行预处理 | 完成且成功后恢复；失败不能删除保留记录 |
| 恢复本地变化发生冲突 | 单独进入恢复冲突状态 | 用户可以查看、处理并重试恢复，不能等同于操作本身已成功收尾 |

保留策略按 IDEA 的 Stash/Shelve 设置语义实现；不能把所有路径统一硬编码为一次 stash。若宿主还没有 Shelf 或本地改动集能力，本次补齐操作所需的持久记录和恢复接口，公用服务与 Git 业务适配分离。

保留记录至少可辨识仓库、来源分支、操作、创建时间、包含的文件及恢复状态，并持久保存真实恢复材料。成功恢复且确认完成后才退休临时记录；中止合并、编辑器退出或恢复失败不能静默删掉它。临时 Git 对象使用可识别的独立身份，不能误取或弹出用户自己的 stash。

Stash 与 Shelve 对未跟踪文件、二进制、部分暂存内容等的支持不完全相同。实施时核对对应 IDEA 路径并明确纳入范围；不承诺所有路径都恢复完全相同的暂存分布。不能保留或会被覆盖的内容必须在启动操作前暴露，不能尝试后丢弃。

Undo Commit 需要的目标本地改动集、消息保留和活动集合语义通过 Nanobug 表单及待提交区域表达，不把它简化成没有后续状态的 reset。现有 `s/S` 勾选集合与 `a` 暂存语义保持；本地改动集并不替代 Git 索引，也不使用户未选择的文件自动参与提交。

依据：[Git 设置](https://www.jetbrains.com/help/idea/settings-version-control-git.html)、[Shelve/Unshelve](https://www.jetbrains.com/help/idea/shelving-and-unshelving-changes.html)、[智能操作中止后的恢复说明](https://support.jetbrains.com/hc/en-us/articles/40159102651154-Uncommitted-changes-are-lost-after-aborting-Smart-Checkout-merge)。

### 12. 冲突解决与后续操作

保留 Nanobug 横向三栏：左侧当前内容、中央结果、右侧合入内容。显示标题必须携带实际修订或操作含义；变基场景中不能只用含混的“我的/他们的”名称误导来源。真实 base 参与三方合并，不能只靠解析冲突标记推断文件版本。

提供 IDEA 对应的自动处理非冲突部分、接受当前/合入侧、逐块应用、手动编辑和应用结果。左右源内容只读，中央使用宿主编辑与撤销能力。文件级“应用”确认该文件结果，不自动结束整个 Git 操作。

所有相关文件都达到可继续条件后，按当前操作提供继续或完成。merge、rebase、cherry-pick、revert 与保留改动恢复分别持有自己的继续/中止语义；不能在任意冲突结束后固定执行一次普通 commit。

用户放弃当前编辑与中止整个 Git 操作分开表达。中止完成后重新检查引用、索引、工作树和临时保留记录，恢复必要的本地改动；失败时保留可恢复材料并明确说明实际状态。

### 13. 工作树创建与项目 Tab

入口继承菜单固定引用。表单提供已有本地分支或新建分支、名称、父目录浏览器及完整目标路径预览；远程引用按 IDEA 创建或关联本地分支，不能把 remote-tracking ref 当作可编辑分支。

默认目录遵循 IDEA 的记忆/推荐逻辑，使用 Nanobug 内置文件浏览器选择。执行前校验路径、非空目录、名称冲突、仓库权限和实际占用情况；不使用拼接 shell 处理路径。

分支已由另一工作树签出时，按 IDEA 提供相应选择和确认，包括明确允许的 Create Anyway 路径。该路径共享分支引用，但不会自动同步另一工作树文件。不能把“必须创建新分支”写成用户已采纳的规则，也不能默认强制创建。

创建在后台执行，完成后作为新项目 Tab 打开并激活；原项目及其 Git 面板保留引用、滚动和草稿。创建成功而项目打开失败时，要报告已创建的实际路径并允许重新打开，不能为掩盖失败自动删除工作树。

依据：[IDEA Git worktrees](https://www.jetbrains.com/help/idea/use-git-worktrees.html)。项目布局映射为 Nanobug Tab，而非复制 IDEA 的项目窗口形式。

### 14. UI 发布、性能与状态记忆

#### 14.1 同一套更新机制

复用共享 UI 模型、发布器、保留运行时和现有原生窗口适配。菜单局部选择、焦点、滚动、输入法、尺寸和悬停计时由宿主立即处理，通过局部失效进入现有逐帧路径，不为每次 `j/k`、鼠标移动或动画调用插件。

业务结果以受版本约束的事务发布；完整校验后原子接受，不合法的候选保留旧画面。逻辑接受与实际绘制完成继续区分。新命中区域不能先于对应像素生效，旧区域也不能对新身份误触发动作。

菜单和新页面先显示结构，再并行载入相互独立的数据；不等待整份历史、整棵目录树和语法结果齐备。加载过程不添加占位提示正文；已有内容可复用时先显示，结果只有仍属于当前目标才更新。

#### 14.2 有界工作量

- 历史按需分页，引用切换复用已有提交和拓扑；比较方向或菜单开关不清空完整历史。
- 完整修订树按目录加载。文件正文、语法结果和差异资源按版本缓存，遵守已有传输和 owner 资源预算。
- 保留 gix-imara-diff 计算通道。键盘/鼠标导航、菜单展示和逐帧绘制不重新计算整份差异。
- 本地编辑只使对应文档版本和相关比较失效，后台任务可合并尚未开始的过时计算；业务写动作不被 UI 合并策略丢弃。
- 对齐和折叠索引按数据版本构建。可见行滚动复用索引，处理快速换向、折叠状态切换和短暂空白区域时不反复跟随旧光标拉回。
- 暂时没有新差异时保持可用布局和真实文本；针对过期块禁用写箭头，不能用旧块范围执行编辑。
- 关闭、返回、菜单打开等元数据动作只传必要上下文，不复制大文件全文。
- 每条读取流按仓库、页面目标、文档版本和实例代次验收结果；无关菜单更新不能取消另一个独立读取，旧请求也不能复活关闭的面板。

性能验收报告记录冷/热状态、数据规模、处理耗时、实际帧间隔、峰值资源和 Git 请求。采用同环境基线比较和随规模增长的工作量约束，不用未经测量的“零卡顿”或固定延迟数字代替结果。

#### 14.3 本地记忆

导航与 UI 偏好通过宿主项目级状态存储：当前页、引用、提交位置、树折叠、选择、滚动锚点、窗口宽度、差异折叠及比较来源。文档草稿通过宿主文档/草稿机制保存；Git 操作恢复记录另行保存，不能塞进纯 UI 缓存。

`q` 在面板普通浏览状态下隐藏面板并保留状态；文本输入中的 `q` 仍为字符，菜单和表单先按所属输入规则处理。`Esc` 只沿当前导航层级返回，不关闭 Git 面板。

再次打开先恢复有效缓存，再后台检查变化并增量刷新。进程重启后重新建立发布基线和文档授权，不能复用已过期的运行时句柄；菜单栈和待执行点击不恢复，仓库写操作不自动重放。未结束操作仅通过实际仓库检查恢复成可审阅状态。

### 15. 兼容、布局和不可回退的既有行为

菜单、文档访问和比较扩展通过明确的能力协商发布。宿主、共享模型、SDK、运行时和 Git 插件同步升级；老包经兼容适配继续工作，声明新必需能力的包在旧宿主上给出明确的不支持结果，不静默删去写保护或级联能力。

公共菜单适配不要求所有旧插件立即重写。不要改变旧字符按钮的助记键解析、旧只读比较的默认权限或旧独立草稿的归属。公共文档能力也向其他宿主功能与插件开放，但依然逐次验证权限和句柄生命周期。

本次改造必须保留以下约束：

- 项目 Tab 与底部按键栏保留；Git 内容区沿用编辑器背景，不新增整块遮罩背景。
- 标签、分支和文件使用 GridTree；目录折叠与文件管理器一致，右端当前引用标记保留对称边距。
- 引用、提交和文件的选中状态与焦点分离。进入子窗口仍保留来源项背景，激活窗口边框按当前焦点显示。
- 分支 → 历史 → 文件 → 差异的 Enter/Esc 顺序，双击进入和双击折叠详情保持；随机点击后仍可继续导航。
- 默认载入选中引用历史；展开提交先绘制布局并选中第一个真实改动文件，自动读取差异。删除文件和空一侧不能导致死循环或无法返回。
- 描述省略、八位哈希、标准日期、既有列间距、半字符窗口内边距、详情下方三个提交和局部拓扑布局保持。
- 差异两侧正文字符容量相同、行号槽向内；普通模式使用相对可导航行数，折叠段算一行，Enter 展开，Alt+z 默认折叠且跨文件记忆。
- 空白对齐区用半透明斜线；折叠和编辑后立即更新，Esc 不失效。Ctrl+h/l 在同一比较组保持相近可见行列，遇占位落到最近真实行。
- 提交框和完整信息无行号槽，完整信息软换行；提交框正常提示词不属于文件正文。提交框普通模式保留基本导航及区域数字键。
- 待提交树使用公共三态复选框；`s` 切换文件或当前目录全选，`S` 切换当前目录全选状态，`a` 暂存。无勾选文件时提交按钮保持禁用。
- 窗口调宽、平滑滚动、语言插件及内置 Markdown 高亮复用宿主，不启动语言服务器作为高亮前提。
- 操作结果、错误与引导使用所属窗口内容区右上角 GridToast，不写入正文、不额外占行、不夺焦点。
- 底部提示采用“操作名: 按键 | 操作名: 按键”并以 50% 不透明度绘制。按钮助记键和文案使用现有多语言约定。

### 16. 分阶段迁移与交付依赖

每个阶段交付可运行的完整流程和对应证据。分阶段不削减最终功能范围，不能在公共组件完成后把所有未接通的操作长期置灰视为交付。

| 阶段 | 交付内容 | 依赖 | 进入下一阶段的验证条件 |
| --- | --- | --- | --- |
| P0：行为与接口基线 | 锁定 IDEA 证据版本；逐动作方向/条件/输入输出表；现状和性能基线；共享菜单及文档能力契约 | 本规格 | 截图动作全部有对应行为；模糊边界已以文档/源码或可观察行为澄清 |
| P1：公共级联菜单 | 宿主直接调用、插件声明、扁平兼容及 Vim 菜单适配；位置/导航/焦点/IME | P0 | 真实窗口中宿主菜单和插件菜单共用行为；窄窗口、边缘和旧包通过 |
| P2：固定目标与只读导航 | 三类分支菜单、提交多选及条件；复制/定位/完整树/范围比较；既有基本动作接入同一执行入口 | P1 | 右键与 m 目标一致；随机焦点切换和迟到回复不误操作；布局先显示 |
| P3：共享文档可编辑比较 | 文档授予/绑定、普通编辑、改动块箭头、共享撤销、保存、折叠与外部变化协调 | P1、P2 的比较入口 | 编辑器与差异内容一致；只读侧不可写；版本竞争、删除文件、大文件通过 |
| P4：完整操作与恢复 | 高级分支/提交动作、批量语义、推送计划、补丁、目标改动集、Stash/Shelve、智能流程和操作专属冲突恢复 | P2、P3 的保存协调 | 真实 refs/index/worktree 符合计划；失败可恢复；不重复执行已完成成员 |
| P5：工作树与项目协作 | 创建表单、占用分支处理、后台创建、新 Tab 打开及旧 Tab 恢复 | P2、P4 的仓库协调能力 | 共用仓库竞争、目录失败、创建成功打开失败等情况可恢复 |
| P6：兼容与性能交付 | 全菜单能力检查、旧包兼容、跨窗口回归、基准、便携版与插件打包/安装/重启验证 | P1–P5 | 场景矩阵与实际窗口证据齐全；无关键功能残留为占位动作 |

P0 特别核对交互式变基的包含边界、历史改写的实际可用性、批量合并提交的主线处理、多提交补丁聚合、跟踪分支子菜单的动作目标、Stash/Shelve 纳入范围和工作树占用处理。它们是外部业务事实核对项，不是等待用户重新设计的产品问题。

每阶段同步公共组件/API 使用说明、兼容契约、本地化、声明式按键和验收记录。实施阶段若影响 Windows 便携版，按项目发布脚本自动打包并核实产物、正常关闭和新版启动；遇未保存关闭确认仍由用户选择。本轮只整理文档，不执行上述发布步骤。

## Testing Decisions

### 1. 主测试接缝

采用一条现有的最高层流程作为主要验收入口：

**构建出的真实 Git 插件 ZIP → 隔离的宿主配置与安装入口 → Workspace 原生键盘/鼠标输入 → Session 与生产运行时 → 临时真实 Git 仓库/本地 bare 远程 → 可见 UI、文档内容及真实 Git 状态。**

这条路径已经用于原生 Git 面板、焦点切换、工作区导航、删除文件和复选框即时发布的测试。扩展现有入口，不新增专用测试命令服务或另一套模拟插件。端到端测试通过真实输入打开菜单、进入子菜单、确认表单、编辑或返回；不能先调用内部状态修改函数，再只截取一个看起来正确的结果。

主接缝确认状态：**待用户确认**。该确认是 to-spec 工作流的测试边界确认，不重新讨论已经确定的产品行为。

辅助的菜单几何、声明校验、版本校验和操作计划单元测试，仅用于穷举主流程难以覆盖的边界。它们复用生产模型，不成为第二套业务实现，也不能代替真实插件与原生窗口验收。现有 Session 测试可用于更快定位后端或协议失败。

### 2. 仓库和数据夹具

- 使用临时仓库构造当前本地分支、其他本地分支、多个远程、上游标记、标签、detached HEAD、普通提交、分叉、合并提交和已发布/未发布关系。
- 需要远程写入的测试使用本地 bare 仓库；需要历史改写或 Force Checkout 的测试只作用于可销毁夹具。不得用用户真实工作区验证破坏性效果。
- 工作区覆盖已跟踪修改、部分暂存、未跟踪、删除、新增、重命名、二进制、无末尾换行、中文路径和符号链接等适用情况。
- 文档夹具同时在编辑器和差异页打开同一文件，加入未保存内容、外部修改、保存失败和版本竞争。
- 工作树夹具覆盖共享 common-dir、已占用分支、目标目录存在/非空、路径含空格与中文、创建后项目打开失败。
- 性能夹具分级增长：多分支/标签、大量分页历史、多层文件树、少量改动的大文本、密集改动文本及超预算内容。数据规模、随机种子和构造方式写入报告，不依赖随时间变化的远程仓库。
- libgit2 用于复杂拓扑、标签和真实内容的补充浏览验收；其当前工作区保持不被测试写操作改变。

### 3. 行为验收矩阵

| 编号 | 场景 | 可观察断言 |
| --- | --- | --- |
| T01 | 当前本地、其他本地、远程和 detached HEAD | 菜单分组、动作条件和目标准确；绿色上游标记不改变远程身份 |
| T02 | m、右键、背景刷新、引用移动 | 键盘靠行、鼠标靠指针；目标保持；过期写操作被拒绝且未修改其他引用 |
| T03 | 主菜单与二/多级菜单 | j/k、方向键、Enter、Esc、hover、单击一致；无双重执行；外部点击不透传 |
| T04 | 四周边缘、极小窗口、DPI/字体变化、长菜单 | 菜单及子菜单可访问、按空间翻转/滚动、焦点和命中跟随同一几何 |
| T05 | 插件菜单、宿主 Vim 菜单、旧扁平菜单与字符按钮 | 原操作/配置保留；公共组件导航一致；按钮没有协议回退错误 |
| T06 | 中文输入法与菜单/名称表单切换 | 离开输入框后的首个字母命令直接生效，重新输入能正常选词上屏 |
| T07 | 单选、Ctrl/Shift 多选、V、分页与行更新 | 集合按 OID 保留；右键集合内外规则正确；Enter/双击打开光标提交 |
| T08 | 分支比较、方向交换、提交详情及返回 | 提交集合符合可达性；三条底部历史和局部拓扑正确；Esc 恢复原位置 |
| T09 | 完整修订树、懒加载、删除/二进制文件 | 可浏览未改动文件；按需加载；只读和通知规则正确，无卡死或内容伪装 |
| T10 | 可编辑/只读场景矩阵 | 只有允许的文档可编辑，箭头只指向可写侧；索引与快照不被误写 |
| T11 | 普通编辑器与差异页同文件 | 文本、dirty、撤销/重做共享；两边交替编辑无分叉；切换文件不丢草稿 |
| T12 | 增/删/改块应用、短行、宽字符、无末尾换行 | 真实文本与预期一致，一次箭头可一次撤销；文件级删除与删空区分 |
| T13 | 旧箭头点击、外部修改、连续编辑、迟到差异结果 | 旧范围不误写；当前文本不回退；正常新结果到达后可继续操作 |
| T14 | Alt+z、Enter 展开、Ctrl+h/l、鼠标滚轮/触控板快速换向 | 折叠立即生效且记忆；占位不成为文本；相近行列切换；不抽搐、不破坏 Esc 返回 |
| T15 | 保存、q、项目切换、退出/重启、保存失败 | 普通编辑不逐键落盘；必要保存触发正确；失败阻止 Git；恢复不重放写操作 |
| T16 | 签出、创建/重命名/删除、当前分支同步及上游子菜单 | 实际 HEAD、refs、upstream 和工作区符合明确方向；无附带的远程修改 |
| T17 | 合并/变基方向、checkout-and-rebase、远程两种拉取 | 执行后提交图和分支位置符合各自语义，不混淆先签出、先 fetch 和当前目标 |
| T18 | 复制哈希、标签、完整树、父子导航、浏览器链接 | 外部产物和导航对象正确；多父/子和不支持远程有可用处理方式 |
| T19 | 单/多提交补丁、非连续变化、重命名与二进制 | 导出内容、编码、基准路径及反向效果正确；不能只断言文件存在 |
| T20 | Cherry-pick、Revert、多选与合并提交 | 真实提交内容、数量、顺序及冲突路径符合动作语义；不误用列表顺序 |
| T21 | 四类 Reset、Undo Commit、Drop、Edit Message | 分支、索引、工作区与消息分别符合模式；保护/当前分支限制正确 |
| T22 | Fixup、Squash Into、Squash Commits、交互式变基 | 前两者使用本地改动，后一者使用既有提交；消息、边界和计划准确 |
| T23 | 推送、仅推到指定提交、受保护或拒绝的远程 | 本地 bare 远程仅收到计划中的引用/OID；失败无暗中强推 |
| T24 | Smart Checkout、Force Checkout、Smart Merge、Rebase、Update | 操作各有正确分支流程；临时材料按纳入范围保留；不同操作不共用错误按钮 |
| T25 | 保留失败、执行冲突、恢复冲突、中止与进程重启 | 未保存/保留数据可恢复，操作专属继续/中止正确；中途完成成员不重复执行 |
| T26 | 三栏手动/自动解决、应用单文件、剩余冲突 | 结果正确；应用一个文件不会错误结束整个操作；源侧始终只读 |
| T27 | 工作树创建、占用确认、失败和新项目 Tab | 实际 worktree 与引用正确；共享分支语义明确；旧项目状态保留；不误删已创建目录 |
| T28 | UI 任意窗口点击后 m、Enter、双击、Esc、q | 焦点、选中背景和菜单栈一致；无“预览正常但无法进入”的流程死锁 |
| T29 | 历史增量、打开菜单、后台语法和大正文 | 纯导航没有全量重载；布局先出现；菜单元数据不夹带整份正文 |
| T30 | 连续勾选、目录部分选中、禁用提交按钮 | 同一输入后直接显示；无需 j/k 刷新；选择操作不重新读取 Git 差异 |
| T31 | 旧插件包、新能力包、运行时替换、项目切换 | 兼容适配准确；不支持能力明确拒绝；过期实例不覆盖新视图或草稿 |
| T32 | 操作成功/失败/引导提示 | GridToast 位于所属窗口内容区右上角；无额外正文行；不夺焦点且正常消失 |

### 4. 性能与失效条件

主接缝测量使用相同构建配置、窗口尺寸、字体、仓库和硬件环境，对比改造前基线和改造后结果，分别记录首次进入、缓存进入、持续交互及重启恢复。

| 热路径 | 验证方式与通过条件 |
| --- | --- |
| 菜单打开与导航 | 能力缓存有效时不等待 Git 或插件往返；单次输入产生的局部更新在后续正常绘制中出现，无额外按键或轮询才能刷新 |
| 树与历史浏览 | 增加已加载数据规模时，每帧工作仍限定在可见内容与必要索引访问；只在到达分页条件时请求更多历史 |
| 差异编辑 | 输入和光标更新不等待完整差异重算；计算结果按文档版本接受，待处理任务数量有上界 |
| 折叠后滚动 | 快速滚轮/触控板换向不反复跳回旧光标，不逐帧重建全文投影或查询 Git |
| 资源使用 | 超预算资源有可预期拒绝或分批/淘汰行为，保留最后有效画面；多次打开/关闭后资源不持续增长 |
| 帧和延迟统计 | 报告输入到可见结果的 P50/P95、最大异常停顿、帧间隔及资源峰值；回退必须定位并解决，不能只报告模型测试耗时 |

测试失败不得通过增加跟随输入、测试前强制 reconcile 或无限延长等待掩盖。允许等待真实后台操作完成，但需要有边界并观测实际画面/结果。没有新的性能问题或代码变化时不重复全量基准。

### 5. 发布验收

实施完成后使用最终构建出的插件 ZIP 经正常安装入口验收。宿主与插件涉及契约变更时，验证匹配的新组合、原始旧包与不支持新契约的宿主行为。

Windows 便携版使用项目规定的发布脚本，检查编辑器、插件运行时和分发 ZIP 产物，并确认新版窗口实际启动。依次完成菜单流程、编辑箭头、保存/撤销、q 重开、编辑器重启恢复与 libgit2 浏览检查。记录实际插件/宿主版本、产物摘要、测试命令、结果和未覆盖项，不以“已打包”代替“已安装并验证”。

本轮为文档整理，仅验证规格结构、覆盖和链接；未运行上述功能测试，也不声明当前版本已经满足本规格。

## Out of Scope

- 本轮不直接修改 Rust、SDK、运行时或插件代码，不执行 Git 业务写操作，不打包、安装、重启或发布软件版本。
- 不复刻 IDEA 整个外观、工具窗口体系、全套快捷键或其他开发功能；只对齐本规格所列 Git 菜单和相关操作的业务行为。
- 不用 libgit2 或其他 Git 实现替换现有系统 Git 调用，不引入另一套 UI 渲染/视图 diff 引擎。
- 不为高亮要求运行语言服务器，不让插件自行维护与宿主重复的可编辑文件缓冲区。
- 不在本次扩展为独立的全套工作树管理中心或环境配置系统；创建所需的引用、占用、路径、项目打开和失败恢复在范围内。
- 不自动执行远程删除、强推、历史改写、签出或工作树创建来验证用户真实项目。实施测试使用隔离夹具，真实项目仅作已授权的浏览验证。
- 截图中的灰显动作、所需恢复机制、旧菜单兼容和性能回归不属于排除项，必须随最终功能完成。

## Further Notes

### 1. 需求收敛记录

- 用户已经采纳三类分支区分、菜单目标与位置、级联导航、公共组件、提交多选、比较页和修订浏览等规则。
- 用户明确采纳“本地工作区文件可编辑，Git 版本快照只读，箭头只应用到可编辑一侧”。普通编辑与箭头共享未保存状态，Git 改写工作树前按保存流程协调。
- 分支提交范围比较的粗略布局先按讨论方案纳入；后续全部以 IDEA 业务和 Nanobug 布局的最终决定为准。
- 后期对工作树占用等细节的统一答复是参考 IDEA；不把此前助手提出的自定义默认选项误记为用户已采纳。
- 横向三栏冲突布局、原有 Git 焦点流程、q 关闭并保留状态等既定规则继续适用。
- 产品问题已经收敛。需要核实的 IDEA 细节列入 P0 的证据工作，不能重新形成冗长的逐项询问。

### 2. 项目依据与当前快照

本轮已核对源码组织、公共比较、原生插件面板、统一 UI 更新说明，以及 Git 插件菜单和 helper 请求边界。未发现独立的项目 GLOSSARY 或统一 ADR 索引，本规格使用现有文档和代码中的 Document、Workspace、Session、GridTree、GridToast、Comparison、worktree 等术语。

参考项目文档：

- [源码组织与使用指南](使用指南.md#源码组织)
- [原有 Git 插件实现规格](Git插件实现规格.md)
- [插件系统初版实现规格](插件系统初版实现规格.md)
- [公共 Comparison](ui_components/comparison.md)
- [原生插件组合面板](ui_components/native_panel.md)
- [统一 UI 更新组件](ui_components/ui_update.md)
- [统一 UI 更新机制方案](统一UI更新机制设计方案.md)
- [GridToast](ui_components/grid_toast.md)
- [光标与滚动](光标与滚动动效.md)

当前核对的 Git 插件版本为 0.1.42，原生面板声明为 `native-panel-2026-12-05-4`。这些只标明调研基线，不预先指定本次未来发布版本，也不证明用户当前运行的二进制已经更新。

现有主接缝可从原生 Git 面板测试、Git 导航测试、工作区导航测试和运行时 Session 的真实插件包测试进入。具体实现位置留在项目源码组织及测试模块中，避免在接口决策里锁死易迁移的文件路径。

### 3. IDEA 证据与使用边界

功能说明主要依据 JetBrains 官方帮助，细节用官方开源仓库补充。以下链接是行为依据，不是复制外部代码进入项目的授权或要求。

| 主题 | 来源 |
| --- | --- |
| 分支菜单与比较 | [Manage branches](https://www.jetbrains.com/help/idea/manage-branches.html) |
| 合并、变基与拉取方向 | [Apply changes from one branch to another](https://www.jetbrains.com/help/idea/apply-changes-from-one-branch-to-another.html) |
| 提交菜单 | [Log tab](https://www.jetbrains.com/help/idea/log-tab.html) |
| 历史改写 | [Edit project history](https://www.jetbrains.com/help/idea/edit-project-history.html) |
| Reset、Undo、Revert | [Undo changes](https://www.jetbrains.com/help/idea/undo-changes.html) |
| 推送计划 | [Commit and push](https://www.jetbrains.com/help/idea/commit-and-push-changes.html) |
| 标签 | [Use tags](https://www.jetbrains.com/help/idea/use-tags-to-mark-specific-commits.html) |
| 补丁导出 | [Use patches](https://www.jetbrains.com/help/idea/using-patches.html) |
| 差异编辑 | [Differences viewer](https://www.jetbrains.com/help/idea/differences-viewer.html) |
| 共享文档 | [IntelliJ Platform documents](https://plugins.jetbrains.com/docs/intellij/documents.html) |
| 工作树 | [Use Git worktrees](https://www.jetbrains.com/help/idea/use-git-worktrees.html) |
| 保留策略 | [Git settings](https://www.jetbrains.com/help/idea/settings-version-control-git.html)、[Shelving](https://www.jetbrains.com/help/idea/shelving-and-unshelving-changes.html) |

跟踪分支子菜单已对照固定源码修订 `b59090240d7d1f187faeb625d08e58a1e4c6ec4a` 的 [GitTrackedBranchActionGroup](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/plugins/git4idea/backend/src/actions/branch/GitTrackedBranchActionGroup.kt)：重新针对上游引用组织分支动作，并排除自身递归。多提交补丁的聚合依据同一修订的 [VcsLogCreatePatchActionProvider](https://github.com/JetBrains/intellij-community/blob/b59090240d7d1f187faeb625d08e58a1e4c6ec4a/platform/vcs-log/impl/src/com/intellij/vcs/log/ui/actions/VcsLogCreatePatchActionProvider.java) 及其变化收集调用链。

其他已参考的 master 源码可能继续变化，因此 P0 仍须把实际用于实现的行为证据锁定到具体修订。官方帮助没有解释的精确边界，不能在本规格之外悄悄用经验替代；实现记录须说明取证来源与验证结果。

### 4. 发布状态与下一步

目标议题跟踪器为 [Nanobug-Editor/nanobug-v2 Issues](https://github.com/Nanobug-Editor/nanobug-v2/issues)。2026-12-06 查询现有标签，未找到 `ready-for-agent`；本轮尚未创建议题，也未以其他默认标签替代。

所调用的 [to-spec 技能](C:/Projects/AI/codex-skills-zh/skills/planning/to-spec/SKILL.md) 要求“向用户确认这些接缝是否符合其预期”，并要求发布时应用 `ready-for-agent`。因此先提供完整本地规格供审阅，待主测试接缝确认后进入议题发布；发布前补齐对应分诊配置。技能对缺少跟踪器/分诊词汇的设置入口为 `/setup-matt-pocock-skills`。

本规格不自动拆工单或开始实施。后续拆分时以 P0–P6 的依赖及 T01–T32 的行为验收为依据，不以“增加若干菜单项”代替完整的端到端交付。
