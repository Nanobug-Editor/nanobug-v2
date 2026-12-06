# GridTabBar

编辑区文件标签、工作区项目标签和编号 Tabpage 共用 `GridTabBar`。给它标签数量、每项占用的列数、当前索引和可用列范围，它会返回连续可见的标签、分隔符、两端的溢出计数以及点击范围。

```rust
use crate::ui::components::grid_tab_bar::{GridTabBar, TabAlign, TabGrowth, TabKind, TabOptions};

let bar = GridTabBar::fit(widths.len(), |i| widths[i], active, available, TabOptions {
    gap: spacing.columns(" | "),
    hit_padding: 1,
    minimum: 1,
    growth: TabGrowth::Narrowest,
    align: TabAlign::Start,
});
for slot in &bar.slots {
    if let TabKind::Tab(index) = slot.kind {
        paint_tab(index, slot.columns.clone());
    }
}
let destination = bar.slots.iter()
    .find(|slot| slot.hit.contains(&column))
    .and_then(|slot| slot.target());
```

| 用途 | 适配方式 |
| --- | --- |
| 编辑区文件标签 | `Narrowest` 优先纳入较短的相邻标签。编辑器为图标预留空间，并绘制文件名和修改标记。 |
| 工作区项目标签 | `Retain(first)` 尽量保留原来的首项，`Fill` 将右端溢出箭头放到分配区边缘。每侧内边距约为 2/3 个字符宽。首项距窗口左边、标签距窗口顶部均为 5 个逻辑像素。工作区绘制选中项动画，背景使用 5 个逻辑像素的圆角；标签按实际字形及阴影的上下边界垂直居中。弹窗背景采样沿用相同圆角与文字基线。 |
| 编号 Tabpage | `LeftFirst` 优先填入左侧相邻页，`End` 将整组对齐到标题栏右侧。页号与项目标签共用每侧约 2/3 个字符宽的内边距、圆角选中块、深色选中文字和切换动画。工作区把不足一列的剩余宽度补到该组的横向偏移，使最右侧标签槽距窗口右边保持 5 个逻辑像素；绘制、点击区域和弹窗背景采样使用同一偏移与选中块几何。 |

`TabKind::Before` 和 `After` 提供隐藏数量和紧邻的目标索引。绘制使用 `columns`，点击使用 `hit`，标签旁的留白按配置计入点击区，分隔符没有目标。窗口负责把索引转换成文件、项目或页的实际动作。

需要不足一列的内边距时，使用 `GridTabBar::fit_in_units`，将宽度、可用范围和 `TabOptions` 中的距离都换算为相同单位，并传入每列包含的单位数。返回的标签与点击范围也采用该单位；溢出计数和分隔符会同步换算。工作区项目标签与页号均使用 `UNITS_PER_COLUMN` 文本单位，绘制与鼠标命中保留相同精度。

快捷键帮助和插件页签还可用同模块的 `TitleTabs::new(columns, captions, compact, spacing)` 排列固定标题。用 `visible()` 绘制并用 `tab_at(column)` 命中，空标题保留其索引。

窗口标题采用两列分隔槽，紧凑标题采用一列。用 `separator_columns()` 获取槽宽，并交给 `Frame::title_separator` 居中绘制 `|`，不要用带左右空格的普通文本替代。编辑区文件标签也使用两列分隔槽。分隔槽全部保持不可点击，整组标题最外侧各保留一列可点击留白；底部快捷提示和工作区项目栏沿用各自的分隔规则。

[组件入口](../../src/ui/components/grid_tab_bar/mod.rs) · [编辑区](../../src/grid/windows/editor/header.rs) · [项目标题栏](../../src/grid/workspace/tabs.rs) · [编号页](../../src/grid/workspace/tabs/pages.rs)

编辑区文件标题的原生鼠标命中使用 `EditorHeader::target_at_position`：分隔槽内竖线左侧空白归左侧文件，右侧空白归右侧文件，仅竖线的细窄区域无动作。此判断在像素坐标下完成，不能使用整列 `hit` 范围排除整个分隔槽；左键切换和中键关闭共用此规则。
