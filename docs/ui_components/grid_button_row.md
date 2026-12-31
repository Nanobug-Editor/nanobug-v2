# GridButtonRow

使用 `Frame::button_enabled` 绘制时，宿主按按钮实际占用的行列给启用项添加悬停与选中底色过渡。禁用按钮不会注册悬停效果。调用方仍负责按原有布局处理命中和激活。

`GridButtonRow<A>` 把本地化的字符按钮和业务动作配对。设置页用它排列五个底部动作，快捷键帮助和插件搜索输入用它绘制 Enter、Esc 按钮，各种确认提示通过 `GridConfirm` 复用同一套测量与命中规则。

```rust
use crate::ui::components::{grid_button_row::GridButtonRow, grid_shortcut::GridShortcut};
use nanobug::i18n;

let actions = GridButtonRow::new([
    (false, GridShortcut::localized_button(i18n::text("settings.cancel"))),
    (true, GridShortcut::localized_button(i18n::text("settings.confirm"))),
]);
let slots = actions.trailing(1..width.saturating_sub(2), footer_rows, 1, spacing);
for slot in &slots {
    frame.button(slot.row, slot, TEXT, spacing);
}
let clicked = GridButtonRow::hit_at(&slots, local_x, local_y);
```

`slots` 提供单行左对齐或居中布局，`trailing` 把最后一个动作放在右下方，空间不足时把前面的按钮向上换行。两者都返回可见列范围。`hit_at` 接收帧内行列，按钮间隔没有动作。物理键按钮可直接用 `GridButtonRow::enter_escape()`。

调用方决定动作顺序、可用区域以及重复按键的处理方式。[GridShortcut](grid_shortcut.md) 将 `&Yes` 的 Y 画为词内下划线，将 `是(&Y)` 的 Y 画为上标。可改键的按钮用 `GridShortcut::assigned_label` 或 `assigned_button` 显示生效主键，键盘交给工作区解析。点击命中后调用相同命令，解绑时保留点击区域。

网格绘制适配器提供 `frame.button_enabled(row, slot, ink, spacing, enabled)`。`enabled = false` 时所有文案片段以 50% 不透明度绘制，并保留上标或下划线。原生插件 `Content::Buttons` 自动采用此样式。禁用状态不改变尺寸和命中区域，调用方仍须在鼠标和助记键入口拒绝触发禁用动作。

动态插件文案使用 `GridShortcut::localized_button(&label)` 和 `BorrowedButtonRow<'_, A>`，直接借用当前发布帧的字符串。菜单的声明和测量见 [GridMenu](grid_menu.md)。

设置窗口的程序路径字段也复用单行 `slots`：路径下一行放置“浏览 B / 识别安装位置 F”，与设置底部的 C、D、R、A、O 助记键互不冲突。设置窗口负责将行内坐标换成按钮的局部列，工作区负责暂停设置绘制、打开内置文件浏览器、恢复同一份草稿，并把后台验证结果送回原字段。按钮组件不拥有程序执行或设置持久化。

[组件入口](../../crates/nanobug/src/ui/components/grid_button_row/mod.rs) · [设置页](../../crates/nanobug/src/grid/windows/settings/view.rs) · [搜索输入的按钮](../../crates/nanobug/src/grid/render/prompt.rs) · [GridConfirm](grid_confirm.md)
