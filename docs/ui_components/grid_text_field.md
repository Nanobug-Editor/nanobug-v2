# GridTextField

`GridTextField` 维护光标、选区和横向显示起点。命令面板、快捷键表单、命令补参、定义详情搜索、文件名、最近项目筛选、设置和插件输入都使用它。窗口决定输入内容、校验规则和提交操作。

```rust
use crate::ui::components::grid_text_field::{FieldEdit, GridTextField};

let mut field = GridTextField::with_limit(usize::MAX);
let mut value = String::from("项目.rs");
field.select_prefix(&value, "项目".len());
field.insert(&mut value, "笔记");
field.apply(&mut value, FieldEdit::Left, true); // 选中“记”
let layout = field.layout(&value, composition, columns.len(), spacing);
frame.text_field(row, columns.clone(), &layout, spacing);
let caret_x = columns.start as f32 + layout.caret_columns();
```

窗口保存 `String`、`GridTextField` 和原生输入法的 `Composition`。在[字段命令](../../crates/nanobug/src/grid/workspace/input_fields.rs)中声明当前上下文的绑定，确认输入焦点和来源后，把解析得到的 `FieldEdit` 和 `extend` 交给 `apply`。左右键以字素为单位移动，Home 和 End 跳到两端，按住 Shift 时扩选。Ctrl+A 或 Cmd+A 全选，Backspace 和 Delete 优先删除选区。`apply` 返回 `true` 表示文字有变化，此时再更新搜索或校验。移动和扩选只需刷新光标与选区。未匹配或已解绑的按键不再由组件处理。

系统上屏和获准粘贴的正文通过 `insert` 替换选区。单行框需要丢弃控制字符时可用 `insert_filtered`，过滤后为空时保留原选区。`insert` 的空字符串则可用于删除选区。默认上限为 64 KiB，`with_limit` 可指定字节上限。超限时保留草稿和选区。剪贴板读写由所属窗口命令授权，命令参数只描述操作，不携带剪贴板正文。敏感补参只绘制遮罩，[受保护输入](../../crates/nanobug/src/grid/workspace/input_fields/protected.rs)只解析非打印按键序列。确认和取消由弹窗核对当前可用操作及本地键鼠来源。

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
