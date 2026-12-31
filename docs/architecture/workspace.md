# 工作区与窗口生命周期

打开项目会创建独立的工作区状态。窗口在自身模块内维护选择、导航和滚动位置。跨窗格切换、保存确认、文档事务和平台输入由工作区协调。以下相对源码路径以 `crates/nanobug/src/` 为起点。

## 启动和输入

启动页由 `grid/windows/start.rs` 按可见网格和字格尺寸布置标题、吉祥物与菜单。标题区最大为 75 列、8 行，空间不足时等比缩小。菜单独立居中，绘制、光标和点击共用同一组坐标。

顶部栏由 `crates/nanobug/src/grid/workspace/tabs.rs` 分配项目和编号页签的位置，`tabs/caption.rs` 负责应用图标、SVG 按钮和原生窗口控制区域。应用图标复用 `assets/nanobug.ico`。项目菜单和最近项目列表复用 `GridMenu` 的鼠标、键盘及滚动处理。`workspace/vim_menu.rs` 按项目名的文字起点定位最近项目列表，绘制、点击和 `workspace/viewport.rs` 中的共享光标使用同一套菜单坐标。关闭请求统一经过 `editor_close.rs` 和 `projects.rs` 的保存确认与会话写入流程。

`crates/nanobug/src/grid/workspace/activity/` 负责活动栏的绘制、滚动、点击、拖动和排序。`activity/shortcuts.rs` 根据命令和模块标识分配字母，绘制与键盘匹配共用 `GridShortcut`。插件在 `nanobug-plugin.toml` 的对应 `[[commands]]` 中添加 `activity_icon = "branch"` 即可注册上组按钮。可选图标由 SDK 的 `ActivityIcon` 定义，包括 `branch`、`commit`、`file_check`、`search`、`database`、`terminal`、`code` 和 `puzzle`。同一模块提供多个活动栏入口时，插件发布的 `Panel.activity_command` 指定当前入口的命令 ID。悬停提示使用命令的本地化标题。`workspace/plugins/command_context.rs` 按项目和模块筛选命令，点击和键盘激活沿用相同的命令上下文和项目信任检查。

项目信任的公开选择和只读状态位于 `crates/nanobug/src/plugins/session/trust.rs`。`session/engine/trust.rs` 统一维护规范化目录、旧记录迁移、目录继承、持久化和撤权后的进程取消。`grid/workspace/projects.rs` 按项目或文件的打开方式初始化标签的询问时机。`grid/windows/project_trust/` 维护首次确认、管理和范围确认的布局、绘制、助记键和鼠标命中。`grid/workspace/plugins/trust.rs` 协调项目标签、状态栏、命令与宿主授权，保存前重新核对路径与规则。插件管理器仅展示实际插件。

## 文档与窗口

编辑区页签由 `crates/nanobug/src/grid/windows/editor/header.rs` 布局并处理命中和固定顺序。`crates/nanobug/src/grid/windows/vim_menu/tabs.rs` 组装页签菜单，复用 `GridMenu` 和 `GridShortcut`。`crates/nanobug/src/grid/workspace/tab_menu.rs` 捕获项目、分屏和缓冲区标识，`tab_menu/actions.rs` 执行操作，`tab_menu/history.rs` 管理项目内关闭记录和视图移动。批量关闭通过 `buffer_management.rs` 选取范围，和 `editor_close.rs` 共用未保存确认。

`grid/windows/manager/menu.rs` 管理文件菜单的选中路径、可用操作与助记键，`manager/dialog.rs` 负责文件名输入和回收站确认。`grid/workspace/explorer/` 把键盘、鼠标及文件动作接入工作区。文件管理器和文件选择器共用 `grid/workspace/file_operations.rs` 中的后台操作、未保存缓冲区检查和历史记录。文件菜单复用 `GridMenu` 及插件命令分发。

`EditorWindow` 和 `ManagerWindow` 共用 [GridWindow](../ui_components/grid_window.md) 划分标题、固定行和正文视口。编辑区的缓冲区集合、活动索引、寄存器和输入状态保持私有，调用方通过只读查询、编辑操作和版本校验后的批量事务完成工作。文件管理器同样封装目录树、选择、滚动、文件操作历史和延迟按键状态。跨窗口协调通过操作接口进行，例如编辑文档后使文件历史失效、移动文件后同步缓冲区路径。原生输入法仍由 `workspace/ime.rs` 统一按焦点和模式切换，各窗口保留自身的预编辑或文本状态。

编辑窗口在 `editor/header.rs` 保存 buffer 标题的完整可见范围与独立浏览锚点，`editor/header/edges.rs` 暴露相邻标题的局部内容，`editor/header/motion.rs` 复用 `GridScroll` 插值标题的原始位置与可见范围。公共 `render/clipping.rs` 保留完整字形和图标几何并裁剪，原生绘制与弹窗背景采样沿用相同遮裁。`workspace/pointer/header.rs` 归一化 Shift＋滚轮并路由到鼠标悬停的窗格，`workspace/viewport.rs` 和 `frames.rs` 推进活动与非活动窗格的标题动画。

插件管理窗口拥有浏览状态、行构造、配置比较和绘制几何；插件窗口拥有草稿、选择、原生文本布局和 Canvas 绘制。它们接收只读会话快照及必要的展示数据，不依赖 `Workspace`。`workspace/plugins` 负责会话消息、编辑器操作、原生事件和窗口之间的连接。插件引擎保留顺序执行的监管循环，安装、开发构建、运行实例和请求各有独立状态，外部继续通过 `Session` 和发布的 `View` 交互。

`grid/windows/native_panel/` 管理内置功能与插件共用的声明式原生组合面板，按输入、布局、绘制和视口滚动拆分；`cursor.rs` 提供光标位置、绘制层和视口，由工作区统一驱动动画；`graph.rs` 将声明的拓扑轨道转换为列表前置槽位中的图形；`expanded.rs` 分配记录之间的详情与拓扑续线，边界行仍由普通列表绘制。`grid/render/graph.rs` 保留通用半格坐标的线段和圆节点，并为正常绘制与背景采样提供同一矢量路径。`grid/render/pane_geometry.rs` 统一编辑器与原生窗格的列间距、上下边框接缝和底部留白。`workspace/plugins/native_panel.rs` 负责完整工作区覆盖、输入法与原生事件桥接，将内置历史动作交给 `workspace/file_history/`、插件动作交给 Session。差异展示使用 `grid/windows/editor/native_presentation.rs` 的视图行映射与低透明标记。

## 布局、命中与提示

公共滚动视图 [GridView](../ui_components/grid_view.md) 位于 `crates/nanobug/src/ui/components/grid_view/`，通过 `crates/animation/src/scroll.rs` 复用 `plugins/sdk/src/scroll/viewport.rs` 的 `ScrollViewport`。编辑区、列表、树、预览和弹层各自持有视图，统一配置 `scroll_x` / `scroll_y` 的 `none`、`auto`、`scroll` 策略；内容模型保留选择和坐标映射，工作区负责逐帧调度。插件管理的[分栏滚动](../../crates/nanobug/src/grid/windows/plugin_manager/inspector/scroll.rs)按鼠标位置选择视图，分别累计滚动量，使用键盘导航时恢复跟随选中行。

文件管理器、文件选择器和启动页项目预览共用 [GridFileRow](../ui_components/grid_file_row.md) 绘制图标、名称和行状态。文件管理器、设置页左侧树和插件文件树共用 [GridTree](../ui_components/grid_tree.md) 计算可见节点的顺序、缩进、连接线和鼠标命中：一级节点不连线，子级及后辈层级按兄弟关系绘制。`GridTree` 的树项内容通过闭包插槽提供，图标、文字和业务动作由各调用方组合，文件树在插槽内使用 `GridFileRow`。组件内的 `viewport.rs` 统一处理任意层级节点的吸顶位置、滚动可见范围与点击坐标；调用方保有滚动状态并按需配置吸顶节点，文件管理器不启用吸顶，项目根节点随子项一起滚动。

单行输入通过 [GridTextField](../ui_components/grid_text_field.md) 共享选区、输入法预编辑和光标测量。需要边框的单行输入使用同一组件的 `BorderedField`，由 `grid::render` 绘制边框、图标和文字。底部快捷提示和可点击按钮分别使用 [GridKeyHints](../ui_components/grid_key_hints.md) 和 [GridButtonRow](../ui_components/grid_button_row.md)。最近项目、插件、设置选项和补全候选通过 [GridList](../ui_components/grid_list.md) 计算可见条目及点击位置。编辑区文件标签、工作区项目标签和编号 Tabpage 使用 [GridTabBar](../ui_components/grid_tab_bar.md) 分配空间并定位溢出箭头。

网格窗口按交互用途选取公共组件。快捷键帮助和设置使用 [GridDialog](../ui_components/grid_dialog.md)，按键序列提示和菜单使用 [GridPopup](../ui_components/grid_popup.md)，光标旁的定义详情、补全及表单下拉列表使用 [GridPopover](../ui_components/grid_popover.md)。需要用户作出选择的提示使用 [GridConfirm](../ui_components/grid_confirm.md)，文件选择器的限时反馈使用 [GridToast](../ui_components/grid_toast.md)。

标题、选择栏、菜单和字符按钮的助记键由 [GridShortcut](../ui_components/grid_shortcut.md) 解析、测量和绘制。确认框和设置页通过 [GridButtonRow](../ui_components/grid_button_row.md) 计算点击区域，文件历史、文件冲突和插件原生面板复用同一套按钮与菜单。窗口负责处理焦点、禁用状态和业务动作。

[工作区通知](../../crates/nanobug/src/grid/workspace/notifications.rs)统一管理右上角消息的来源、去重、独立计时和堆叠位置。[通知动效](../../crates/nanobug/src/grid/workspace/motion/toasts.rs)按消息面板身份跟踪原位淡入和淡出。调用方式见 [GridToast](../ui_components/grid_toast.md)。

原生插件鼠标命中额外使用 `hit_geometry` 的 pane 分配和分数滚动快照。插件显式文件导航的主管授权与有界操作队列在 `plugins/session/engine/navigation.rs`，原生确认和项目路由在 `grid/workspace/plugins/navigation.rs`；业务操作不加入可合并的 UI 事务。

## 焦点与输入法

[原生输入路由](../../crates/nanobug/src/grid/workspace/ime.rs)根据焦点和模式启停输入法。插入、搜索、命令行和文件名允许组合输入。退出时先撤销未提交的预编辑，再处理普通模式的首个单键。退场动画不再拥有命中区域。

验证时覆盖中文输入法选词、切换到列表后的首个命令、项目切换及关闭脏文档。视觉过渡规则见[光标与滚动](animation.md)。
