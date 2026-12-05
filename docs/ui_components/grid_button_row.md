# GridButtonRow

`GridButtonRow<A>` 把本地化的字符按钮和业务动作配对。设置页用它排列五个底部动作，快捷键帮助和插件搜索输入用它绘制 Enter、Esc 按钮，各种确认提示通过 `GridConfirm` 复用同一套测量与命中规则。

```rust
use crate::ui::{components::grid_button_row::GridButtonRow, mnemonic::Mnemonic};
use nanobug::i18n;

let actions = GridButtonRow::new([
    (false, Mnemonic::parse(i18n::text("settings.cancel"))),
    (true, Mnemonic::parse(i18n::text("settings.confirm"))),
]);
let slots = actions.trailing(1..width.saturating_sub(2), footer_rows, 1, spacing);
for slot in &slots {
    frame.button(slot.row, slot, TEXT, spacing);
}
let clicked = GridButtonRow::hit_at(&slots, local_x, local_y);
let keyed = actions.key(&keystroke.key);
```

`slots` 提供单行左对齐或居中布局，`trailing` 把最后一个动作放在右下方，空间不足时把前面的按钮向上换行。两者都返回可见列范围。`hit_at` 接收帧内行列，按钮间隔没有动作。物理键按钮可直接用 `GridButtonRow::enter_escape()`。

调用方决定动作顺序、可用区域以及重复按键的处理方式。译文通过 `&` 指定助记字母，英文如 `&Yes`，中文如 `是(&Y)`。绘制下划线与匹配按键使用同一份解析结果。

网格绘制适配器提供 `frame.button_enabled(row, slot, ink, spacing, enabled)`。`enabled = false` 时所有文案片段以 50% 不透明度绘制，并保留助记字母下划线；原生插件 `Content::Buttons` 自动采用此样式。禁用状态不改变尺寸和命中区域，调用方仍须在鼠标和助记键入口拒绝触发禁用动作。

动态插件文案使用 `BorrowedMnemonic::parse(&label)` 和 `BorrowedButtonRow<'_, A>`。它们与静态 `Mnemonic`、`GridButtonRow<A>` 共用同一实现，借用发布帧中的字符串，不需要泄漏动态文本来伪造静态生命周期。调用方负责在键盘与点击入口检查业务禁用状态，并在绘制时区分禁用项。原生插件面板的按钮和菜单均使用此入口。

设置窗口的程序路径字段也复用单行 `slots`：路径下一行放置“浏览 B / 识别安装位置 F”，与设置底部的 C、D、R、A、O 助记键互不冲突。设置窗口负责将行内坐标换成按钮的局部列，工作区负责暂停设置绘制、打开内置文件浏览器、恢复同一份草稿，并把后台验证结果送回原字段。按钮组件不拥有程序执行或设置持久化。

[组件入口](../../src/ui/components/grid_button_row/mod.rs) · [设置页](../../src/grid/windows/settings/view.rs) · [搜索输入的按钮](../../src/grid/render/prompt.rs) · [GridConfirm](grid_confirm.md)
