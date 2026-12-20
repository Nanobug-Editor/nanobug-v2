# GridTextField

`GridTextField` 为单行输入维护光标、选区和横向显示起点。文件选择器的过滤、搜索、跳转、新建和重命名，最近项目过滤、设置单行值、插件管理器搜索和开发路径，以及插件宿主绘制的网格输入都使用它。

```rust
use crate::ui::components::grid_text_field::GridTextField;

let mut field = GridTextField::with_limit(usize::MAX);
let mut value = String::from("项目.rs");
field.select_prefix(&value, "项目".len());
field.insert(&mut value, "笔记");
let layout = field.layout(&value, composition, columns.len(), spacing);
frame.text_field(row, columns.clone(), &layout, spacing);
let caret_x = columns.start as f32 + layout.caret_columns();
```

窗口保存 `String`、`GridTextField` 和原生输入法的 `Composition`。按键交给 `edit(&mut value, keystroke)`，返回 `Some(true)` 时更新依赖文本的搜索结果或校验结果。系统上屏和粘贴通过 `insert` 替换选区。默认上限为 64 KiB，调用方可以通过 `with_limit` 指定字节上限。超限时保持草稿和选区。

绘制和定位使用同一次测量的 `FieldLayout`。中文预编辑临时替换选中部分，窗口在提交时写入草稿。鼠标位置先换算成相对于输入区左边的列数，再通过 `layout.byte_at(x, spacing)` 得到字节边界，交给 `field.place(&value, byte, extend)`。按住 Shift 时传入 `true` 扩展选区。窗口负责焦点、输入法启停、单行校验及提交后的业务动作。

## 带边框的单行输入

使用 `BorderedField` 给同一套输入状态增加圆角实线边框。传入的 `area` 使用当前窗口的网格坐标，通常给输入框预留 `BorderedField::ROWS` 行。传入 `Some(SEARCH_ICON)` 显示搜索图标，普通文本输入传 `None`。

```rust
use crate::ui::components::grid_text_field::{BorderedField, FieldContent};

let input = BorderedField::new(area, Some(SEARCH_ICON));
let content = if focused {
    FieldContent::Editing(input.layout(&field, &draft, composition, spacing))
} else {
    FieldContent::Value(&committed)
};
frame.bordered_text_field(&input, content, placeholder, spacing);
```

- `bounds()` 返回包括边框和图标的点击范围。后续内容从这个区域下方开始。高度不足三行时输入框退化为单行，宽度不足时优先保留文字。
- `text_area()` 是扣除边框和图标后的单行区域，光标与输入法都使用这个区域。横向光标位置为 `text_area().x as f32 + layout.caret_columns()`。
- 输入时使用 `input.byte_at(&layout, x, spacing)` 把窗口内的浮点列坐标换算为字节位置，再交给 `field.place`。组件已扣除边框与图标所占列。
- `Value` 显示已确认的文本，`Editing` 高亮边框并显示选区和预编辑。空值显示调用方提供的本地化占位文本。窗口负责焦点切换、输入法启停、确认和取消。内嵌输入框只处理自身范围内的点击。点到其他控件时，窗口在同一次事件中结束输入并执行目标操作，避免用户重复点击。

[插件管理器示例](../../crates/nanobug/src/grid/windows/plugin_manager/layout.rs) · [组件入口](../../crates/nanobug/src/ui/components/grid_text_field/mod.rs) · [文件选择器](../../crates/nanobug/src/grid/windows/file_picker/view.rs) · [最近项目](../../crates/nanobug/src/grid/windows/start/projects.rs) · [插件输入](../../crates/nanobug/src/grid/workspace/plugins/field.rs)
