# 组件索引

每个组件的标题链接到用法，源码链接到参数定义。表中给出典型接入方式和调用方需要处理的交互。[工作区](../architecture/workspace.md)协调焦点和原生输入，[动画](../architecture/animation.md)统一推进显示状态。

## 窗口与导航

| 用法 | 源码 | 接入示例 | 交互与调用方职责 |
| --- | --- | --- | --- |
| [网格窗口](grid_window.md) | [grid_window](../../crates/nanobug/src/ui/components/grid_window/mod.rs) | 传入外框与标题，按返回的内容区布局。 | 分屏后不要让滚轮命中相邻窗口。 |
| [滚动视口](grid_view.md) | [grid_view](../../crates/nanobug/src/ui/components/grid_view/mod.rs) | 默认纵向按需滚动，横向关闭。逐帧读取可见偏移。 | 换向后保持原输入归属，在首尾停靠。 |
| [标题组与标签](grid_tab_bar.md) | [grid_tab_bar](../../crates/nanobug/src/ui/components/grid_tab_bar/mod.rs) | 按有效按键和实际字宽布局标题，保留独立的关闭热区。 | 切换、拖动和悬停使用相同的标签身份。 |
| [列表](grid_list.md) | [grid_list](../../crates/nanobug/src/ui/components/grid_list/mod.rs) | 给出可见行和选中项，例如打开项目列表。 | 按键移动和鼠标定位都映射到业务项。 |
| [树形结构](grid_tree.md) | [grid_tree](../../crates/nanobug/src/ui/components/grid_tree/mod.rs) | 构建可见行时计算缩进，按需指定吸顶节点。 | 分别处理展开图标和行选择，折叠后修正焦点。 |
| [文件行](grid_file_row.md) | [grid_file_row](../../crates/nanobug/src/ui/components/grid_file_row/mod.rs) | 文件选择器与历史树共用路径、图标和状态颜色。 | 导航与打开由外层列表处理。 |

## 输入与命令

| 用法 | 源码 | 接入示例 | 交互与调用方职责 |
| --- | --- | --- | --- |
| [表单字段行](grid_form_row.md) | [grid_form_row](../../crates/nanobug/src/ui/components/grid_form_row/mod.rs) | 分配标签和值两个插槽，按需预留输入装饰。 | 绘制、点击与光标共用列范围，窗口维护选中行、草稿和提交规则。 |
| [单行输入](grid_text_field.md) | [grid_text_field](../../crates/nanobug/src/ui/components/grid_text_field/mod.rs) | 用 `apply` 执行字段命令，按字素维护光标、选区和横向偏移。 | 窗口按焦点切换输入法，校验粘贴权限，按需用 `insert_filtered` 过滤控制字符。 |
| [按钮组](grid_button_row.md) | [grid_button_row](../../crates/nanobug/src/ui/components/grid_button_row/mod.rs) | 将本地化标签和动作配对，保留禁用状态。 | 显示有效主键，由工作区把按键与点击路由到同一动作。 |
| [三态选择框](grid_checkbox.md) | [grid_checkbox](../../crates/nanobug/src/ui/components/grid_checkbox/mod.rs) | 把子项聚合为选中、未选或部分选中。 | 由调用方更新子项，再提交新状态。 |
| [助记键](grid_shortcut.md) | [grid_shortcut](../../crates/nanobug/src/ui/components/grid_shortcut/mod.rs) | 从译文提取助记键或保留临时查询的命令主键，按文字和样式逐段测量与绘制。 | 校验同一作用域的键位冲突，解绑后同步更新测量和点击位置。 |
| [底部按键提示](grid_key_hints.md) | [grid_key_hints](../../crates/nanobug/src/ui/components/grid_key_hints/mod.rs) | 按实际字宽排列完整提示，支持多键和未绑定占位。 | 提供当前绑定和优先顺序，选择窄窗口下的取舍，负责键鼠处理。 |
| [键盘示意](grid_keyboard.md) | [grid_keyboard](../../crates/nanobug/src/ui/components/grid_keyboard/mod.rs) | 演示修饰键组合或检查键帽显示。 | 键帽示例不负责实际按键分派。 |

## 浮层与反馈

| 用法 | 源码 | 接入示例 | 交互与调用方职责 |
| --- | --- | --- | --- |
| [级联菜单](grid_menu.md) | [grid_menu](../../crates/nanobug/src/ui/components/grid_menu/mod.rs) | 用锚点和菜单项布局多级操作，支持原位更新行快捷键和底部导航提示。 | 滚轮命中层按整行提交导航，按当前层的可选项确认命令。快捷键未变时保留悬停截止时间，关闭后恢复父项，避免点击穿透。 |
| [临时弹窗](grid_popup.md) | [grid_popup](../../crates/nanobug/src/ui/components/grid_popup/mod.rs) | 在所属窗口内展示临时内容。 | 打开与关闭由业务状态控制。 |
| [锚定浮层](grid_popover.md) | [grid_popover](../../crates/nanobug/src/ui/components/grid_popover/mod.rs) | 以光标或控件为锚点，限制在可用区域。 | 移动锚点时更新命中区。 |
| [模态对话框](grid_dialog.md) | [grid_dialog](../../crates/nanobug/src/ui/components/grid_dialog/mod.rs) | 保存原焦点，使用布局结果绘制内容。 | 关闭时立即恢复输入归属，与警告同时淡出时只保留可见片段。 |
| [操作确认](grid_confirm.md) | [grid_confirm](../../crates/nanobug/src/ui/components/grid_confirm/mod.rs) | 将确认按钮放在指定行或底部，绘制和点击共用布局。 | 传入工作区网格坐标和点击次数。窗口统一校验键鼠动作，解绑后保留可点击的选项。 |
| [短时通知](grid_toast.md) | [grid_toast](../../crates/nanobug/src/ui/components/grid_toast/mod.rs) | 通过工作区将消息发到目标窗口或当前弹窗。 | 按所属消息轮廓裁剪下层内容，保持布局和焦点，超时或关闭所属弹窗时消失。 |

## 复合视图与发布

| 用法 | 源码 | 接入示例 | 交互与调用方职责 |
| --- | --- | --- | --- |
| [差异与合并](comparison.md) | [comparison](../../crates/nanobug/src/ui/components/comparison/mod.rs) | 将带版本的源文档投影到双栏或三栏。 | 应用前校验目标版本。 |
| [本地历史](file_history.md) | [file_history](../../crates/nanobug/src/grid/windows/file_history/) | 按操作列出历史，筛选并比较前后版本。 | 树内勾选与范围决定恢复清单，应用前核对文档、路径和磁盘。 |
| [插件原生面板](native_panel.md) | [native_panel](../../crates/nanobug/src/grid/windows/native_panel/) | 声明窗格、控件和资源，按版本发布。 | 面板接管输入时按当前窗格生成有效按键，指针命中依据实际绘制版本。多选排除禁用行，菜单固定来源，文本同步回执不授予用户操作权限。 |
| [文本投影](native_text_presentation.md) | [native_text_presentation](../../crates/nanobug/src/grid/windows/editor/native_presentation.rs) | 为原生文本窗指定行标记和行号槽。 | 保持文档、撤销和真实选区不变。 |
| [界面更新协议](ui_update.md) | [ui_update](../../crates/nanobug/src/ui/update/) | 按已接受序号提交增量与资源。 | 区分逻辑接受和实际绘制。 |
