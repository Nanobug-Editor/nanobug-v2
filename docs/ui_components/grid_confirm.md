# GridConfirm 操作确认

[`GridConfirm<A>`](../../crates/nanobug/src/ui/components/grid_confirm/mod.rs) 把本地化按钮和动作配对。[行布局](../../crates/nanobug/src/ui/components/grid_confirm/layout.rs)同时给出绘制位置和点击范围，适用于独立确认框、窗口底边和表单内的确认行。动作 `A` 可以是布尔值或实现了 `Copy` 的枚举。

## 绘制与点击

`area` 是当前帧在工作区内的网格矩形，`spacing` 是绘制文字用的字宽信息。下面把两个按钮放在下边框上方，使用工作区传入的当前按键 `keys`。

```rust
use crate::ui::components::{
    grid_confirm::{ConfirmRow, GridConfirm},
    grid_shortcut::GridShortcut,
};
use nanobug::i18n;

let choices = GridConfirm::new([
    (true, GridShortcut::assigned_label(i18n::text("start.remove_yes"), keys[0].as_deref())),
    (false, GridShortcut::assigned_label(i18n::text("start.remove_no"), keys[1].as_deref())),
]);
let layout = choices.layout(area, ConfirmRow::bottom(1).centered(), spacing);
frame.confirm_buttons(&layout, TEXT, spacing);

// 在左键按下的处理函数中使用同一布局。
let cell = metrics.cell(event.position);
let answer = layout.click(cell, event.click_count);
```

`layout.buttons()` 中的 `row` 和 `columns` 相对于帧左上角。[`Frame::confirm_buttons`](../../crates/nanobug/src/grid/render/components.rs) 适合所有选项都可用、颜色相同的情况。需要单独着色、禁用或在边框留空时，遍历可见按钮，用 `button.row` 和 `button.columns` 绘制。

`layout.hit((x, y))` 接收**工作区网格坐标**，内部扣除帧的原点。边界外、行间和按钮间隔均返回 `None`。`layout.click(cell, click_count)` 还要求 `click_count == 1`，防止双击的第二次按下回答下一个弹窗。分开处理绘制与鼠标事件时，使用同一个布局函数，在窗口尺寸、内容、语言或绑定变化后重新测量。

## 放置按钮

| 写法 | 位置与用法 |
| --- | --- |
| `ConfirmRow::bottom(0)` | 帧的最后一行。[移除最近项目](../../crates/nanobug/src/grid/windows/start/remove_project.rs) 用 `.columns(0..area.w).centered().gap(8)` 在底边居中，并让边框避开按钮。 |
| `ConfirmRow::bottom(1)` | 底部预留一行边框，用于[保存确认](../../crates/nanobug/src/grid/workspace/editor_close.rs)、[文件删除](../../crates/nanobug/src/grid/windows/file_picker/view.rs)和[命令确认](../../crates/nanobug/src/grid/workspace/command_bus/prompt/controls.rs)。 |
| `ConfirmRow::bottom(2)` | 另留一行按键提示，见[文件管理器筛选](../../crates/nanobug/src/grid/windows/manager/dialog.rs)。 |
| `ConfirmRow::at(row)` | 从 0 开始指定帧内行号，见[插件管理器输入](../../crates/nanobug/src/grid/windows/plugin_manager/layout.rs)。 |

每行默认左对齐，两侧各留两列，按钮之间隔两列。`columns(start..end)` 指定帧内可用列，右端不包含在内。`centered()` 将整组按钮居中，`gap(n)` 改变按钮之间的空白列数。行超出帧时不生成按钮。宽度不足时按 [GridButtonRow](grid_button_row.md) 的顺序裁剪，部分可见的按钮只保留可见列，完全不可见的按钮不参与命中。

需要在同一帧的多个区域放置操作时，用 `ConfirmLayout::new(area)` 创建空布局，再按绘制顺序调用 `layout.add(&choices, row, spacing)`。窗口为各组分配互不重叠的范围。例如[项目信任](../../crates/nanobug/src/grid/windows/project_trust/mod.rs)在窗口过矮时隐藏会盖住标题或范围说明的操作，保留 Esc 退出。

## 按键与调用方责任

- [GridShortcut](grid_shortcut.md) 处理译文中的助记键。英文 `&Yes` 标出词内下划线，中文 `是(&Y)` 显示上标。默认物理键可用 `GridConfirm::enter_escape()`。改绑后传入实际主键，解绑后保留可点击的标题或符号，见[插件安装审阅与卸载确认](../../crates/nanobug/src/grid/workspace/plugins/manager_input.rs)。
- 工作区按当前焦点解析键盘命令，过滤长按、修饰键和非左键事件。按键与点击进入同一动作，执行前复核当前请求和操作权限。只接收命令的确认框沿用[工作区输入法路由](../../crates/nanobug/src/grid/workspace/ime.rs)。
- 布局只判断位置。窗口用同一可用性判断控制 `frame.button_enabled(button.row, button, ink, spacing, enabled)` 和动作派发。禁用项保留位置，不能触发。确认框覆盖其他控件时优先处理确认输入，见[历史清理确认](../../crates/nanobug/src/grid/windows/settings/confirmation.rs)。
