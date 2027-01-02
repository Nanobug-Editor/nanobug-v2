# GridKeyHints

`GridKeyHints` 在一行内显示当前模式的按键提示，例如 `返回: Esc | 移动: j/k`。每条提示都包含完整的操作名和按键。窗口缩窄时，分隔符和它后面的提示一起隐藏。

[组件入口](../../crates/nanobug/src/ui/components/grid_key_hints/mod.rs) · [布局](../../crates/nanobug/src/ui/components/grid_key_hints/layout.rs) · [字符帧绘制](../../crates/nanobug/src/grid/render/components.rs)

## 按顺序保留提示

[最近项目](../../crates/nanobug/src/grid/windows/start/projects.rs)按当前焦点排列操作。`fit` 跳过空操作名和空按键，遇到第一条放不下的有效提示时停止。调用前先从可用列数中扣除边框、留白和其他控件占用的列。

```rust
use crate::ui::components::grid_key_hints::GridKeyHints;
use nanobug::i18n;

let hints = GridKeyHints::fit(
    columns.len(),
    [
        (i18n::text("picker.hint_back"), "Esc"),
        (i18n::text("picker.hint_move"), "j/k"),
    ],
    spacing,
);
frame.key_hints(row, columns.start, &hints, (TEXT, MUTED), spacing);
```

## 动态按键和窄窗口

[命令面板](../../crates/nanobug/src/grid/windows/palette/view.rs)按优先顺序逐项尝试。若移动键太长，仍可显示后面的关闭键。

```rust
let mut hints = GridKeyHints::new(columns.len())
    .with_unbound(i18n::text("palette.unbound"));
hints.push_keys(
    i18n::text("palette.navigate"),
    [previous.as_deref(), next.as_deref()],
    spacing,
);
hints.push_keys(i18n::text("palette.close"), [close.as_deref()], spacing);
frame.key_hints(row, columns.start, &hints, (TEXT, TEXT), spacing);
```

- `push(action, key, spacing)` 添加单条提示。`push_keys` 接收一组可选按键，按顺序用 `/` 连接，保留 `Ctrl+K Ctrl+S` 这样的多段按键。两者在提示为空、包含换行或宽度不足时返回 `false`，已排好的内容保持原样。
- 默认省略缺失或空白按键。调用 `with_unbound` 可指定本地化占位文字。例如一组方向键只绑定了上键时显示 `移动: Up/未绑定`，全部解绑时显示 `移动: 未绑定`。空数组始终跳过。
- `len()` 返回排入的条数。[快捷键帮助](../../crates/nanobug/src/grid/windows/help/view.rs)先尝试完整布局，放不下时重新排列，让关闭和筛选优先。
- `width()` 返回整行占用的列数。布局按 `TextSpacing` 累加文字和分隔符的实际字宽，最后向上取整一次。[文件预览](../../crates/nanobug/src/grid/workspace/file_picker/focused.rs)据此给同一行的命令输入框留出空间。
- `Frame::key_hints` 从指定行和起始列绘制，两个颜色分别用于提示和分隔符，均使用 `LabelStyle::Dimmed`（50% 不透明度）。绘制前通过 `visible(columns)` 再核对帧内剩余宽度，仅绘制放得下的完整提示。

## 键鼠交互与调用方责任

提示只用于展示，不接收焦点、按键或鼠标点击。工作区查询当前生效的绑定并分派命令，窗口决定操作名、顺序和解绑时的显示方式。焦点、模式、绑定、语言、字体或可用宽度变化后，使用当前帧的 `TextSpacing` 重新布局和绘制。
