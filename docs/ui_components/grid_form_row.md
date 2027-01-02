# GridFormRow 表单字段行

[`GridFormRow`](../../crates/nanobug/src/ui/components/grid_form_row/mod.rs) 将一行分为标签和值两个插槽。两侧都能绘制自定义内容。相同宽度的字段行可共用一份[布局](../../crates/nanobug/src/ui/components/grid_form_row/layout.rs)，窗口调整大小后重新计算。

## 布局与绘制

`GridFormRow::new(columns, split, gap)` 使用当前内容帧内从 0 开始的列坐标。`columns` 是扣除外侧留白后的可用范围，右端不包含在内。`split` 是值列的起点，`gap` 是它前面的留白列数。空间不足时先缩短标签，只要还有一列就留给值。空范围产生两个空插槽。

```rust
use crate::ui::components::grid_form_row::GridFormRow;

let row = GridFormRow::new(1..width.saturating_sub(1), 12, 1);
frame.form_row(
    y,
    &row,
    selected.then_some(SELECTION),
    spacing,
    |label| label.text(caption, if selected { GOLD } else { TEXT }),
    |value| {
        if editing {
            value.field(&row.layout(field, draft, composition, spacing));
        } else {
            value.text(committed, TEXT);
        }
    },
);
```

[`Frame::form_row`](../../crates/nanobug/src/grid/render/components/form_row.rs) 先给第 `y` 行绘制可选的整行背景，再依次调用两个插槽。传入 `None` 保留已有背景。选区可以覆盖行背景。两个插槽都支持以下绘制方式。

| 方法 | 用途 |
| --- | --- |
| `text(text, ink)` | 保留文本开头，超宽时在末尾显示省略号。 |
| `suffix(text, ink)` | 保留文本末尾，适用于路径或长命令名。 |
| `field(&layout)` | 绘制单行输入框的可见文本、选区和预编辑。值列用 `row.layout(...)` 测量。 |
| `into_parts()` | 取得可写帧和当前插槽的列范围。自绘图标、开关或组合文字时，由调用方检查空范围并限制绘制宽度。 |

例如，[系统设置](../../crates/nanobug/src/grid/windows/settings/view.rs) 在行首留出修改标记，在标签旁追加选项名，值列中放置开关、选项或带方括号的文本框。用 `with_input_insets(1, 2)` 为左方括号和右侧的空格、右方括号留位。`row.value()` 仍覆盖完整控件，`row.input()` 只包含可输入的部分。装饰由窗口绘制。

## 键鼠与输入法

窗口用当前滚动位置确定目标行，用 `row.label()` 和 `row.value()` 区分点击位置。进入编辑后，将指针换算为相对内容帧的浮点列坐标 `x`，保留小数部分。以下示例只在输入法预编辑结束后响应输入区内的点击，避免将预编辑文本的字节位置用于草稿。

```rust
let input = row.input();
if composition.is_empty() && (input.start as f32..input.end as f32).contains(&x) {
    let layout = row.layout(field, draft, composition, spacing);
    let byte = layout.byte_at(row.input_offset(x), spacing);
    field.place(draft, byte, false);
}
```

光标移动后重新测量。将 `row.caret_column(&layout)` 加上内容帧在窗口中的起始列，得到光标和输入法的横向位置。窗口决定点到标签或括号时是否进入编辑或移动光标，并负责切换焦点、结束预编辑、上下移动、确认和取消。文本编辑沿用 [GridTextField](grid_text_field.md) 和[工作区输入法路由](../../crates/nanobug/src/grid/workspace/ime.rs)。

[快捷键编辑](../../crates/nanobug/src/grid/windows/palette/center/view.rs) 保留字段名称和空值提示，[组合命令](../../crates/nanobug/src/grid/windows/palette/center/sequences/view.rs) 保留值的末尾，[导入导出](../../crates/nanobug/src/grid/windows/palette/center/transfer.rs) 用同一值列宽度为[冲突详情换行](../../crates/nanobug/src/grid/windows/palette/center/transfer/comparison.rs)。
