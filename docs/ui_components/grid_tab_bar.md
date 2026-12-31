# GridTabBar

## 显示有效按键的边框标题

用 `TitleTabs::assigned(columns, captions, compact, spacing, &keys)` 为每个标题传入当前上下文的有效按键。`keys` 和标题数组按相同索引排列，空标题不占列，隐藏标题不改变后续索引。单个数字显示为上标，改绑后按实际键名测量。解绑传 `None`，保留标题和点击范围。调用方遍历 `visible()`，通过 `shortcut(index)` 取得 [GridShortcut](grid_shortcut.md) 并绘制到对应列。用 `tab_at(column)` 处理点击，首尾空白可点，分隔符保持无操作。普通标题仍用 `TitleTabs::new`。

例如插件管理器用 `TitleTabs::assigned(1..30, ["Installed", "Market"], false, spacing, &[Some("1".into()), Some("F8".into())])` 绘制来源选择栏。调用方负责根据当前焦点重新取得按键，并把点击命中的索引和按键都交给同一个命令。

## 连续标签栏

编辑区文件标签、工作区项目标签和编号 Tabpage 共用 `GridTabBar`。给它标签数量、每项占用的列数、当前索引和可用列范围，它会返回连续可见的标签、分隔符、两端的溢出计数以及点击范围。

`TabGrowth::RetainRange` 保留调用方选择的可见范围。预算不足时会裁到活动标签，预算有余时也不会自动向两侧补齐。其余策略按各自的方向逐项扩展到可用宽度。

```rust
use crate::ui::components::grid_tab_bar::{GridTabBar, TabAlign, TabGrowth, TabKind, TabOptions};

let bar = GridTabBar::fit(widths.len(), |i| widths[i], active, available, TabOptions {
    gap: spacing.columns(" | "),
    hit_padding: 1,
    minimum: 1,
    growth: TabGrowth::Narrowest,
    align: TabAlign::Start,
}, 1);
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
| 编辑区文件标签 | 首次布局使用 `Narrowest`，后续用 `RetainRange` 保留已完整移入的标题范围。箭头或 `[b` / `]b` 越过可见边缘时只纳入一个相邻隐藏标题。`Fill` 将右侧隐藏提示固定在可用区右端，`fit_with_counter` 箭头与数字间隔半列，按实际文案和间距测量 `3← ` / ` →4`。编辑器按 buffer ID 保存两端；Shift＋滚轮的浏览锚点独立于选中 buffer，之后切换 buffer 恢复跟随选中项。 |
| 工作区项目标签 | 当前项目固定显示在菜单按钮右侧，名称后为最近项目箭头预留两列。其余项目按原顺序排列，点击目标使用原始项目索引。每侧内边距约为 2/3 个字符宽。项目名和箭头在正常、悬停时均无底色，文字和图标在顶栏内垂直居中。 |
| 编号 Tabpage | `LeftFirst` 优先填入左侧相邻页，`End` 将整组对齐到窗口控制按钮左侧，间隔 5 个逻辑像素。页号与项目标签共用内边距和垂直中心线。当前页使用半径为 5 个逻辑像素的圆角选中块、深色文字和切换动画。绘制、点击和弹窗背景采样共用同一横向偏移。 |

`TabKind::Before` 和 `After` 提供隐藏数量和紧邻的目标索引。绘制使用 `columns`，点击使用 `hit`，标签旁的留白按配置计入点击区，分隔符没有目标。窗口负责把索引转换成文件、项目或页的实际动作。

调用 `TabGrowth::RetainRange(previous)` 时，传入上次返回的 `visible` 范围；组件只扩展到当前活动标签，不额外吸收后续标签。调用方负责在标签增删时通过稳定 ID 重定位范围，并在可用宽度改变时选择初始布局策略。不同长度的标题可能需要从另一侧收起多个旧标题，操作方向每次只显示一个新标题。

`fit_with_counter` 接收与布局相同单位的隐藏计数宽度函数，数量为零时必须返回零；标题文案仍由调用方绘制，其他窗口可继续使用默认的紧凑计数。编辑器标题栏将半字符绘制偏移与两端空白一起计算：窗口宽 `W`、含空白的左侧距离 `d`，整个可用标题区域宽为 `W - 2d`。没有隐藏内容的一侧不绘制计数。

编辑器的 `header/edges.rs` 将剩余空间用于相邻标题的局部显示：左侧保留原文件名尾部，右侧保留原图标及文件名开头。隐藏数量包含这些尚未完整移入的标题；箭头或下一档滚轮将相邻标题移入完整范围。省略号使用单个 `…`（U+2026），箭头使用 `←` / `→`。`render/clipping.rs` 为文字和 SVG 保留原始位置并施加同一水平裁剪，包含边缘处的部分字形或图标；原生绘制、弹窗背景采样和点击范围保持一致。

鼠标位于编辑窗口标题栏（包括留白）时，Shift＋滚轮每档浏览一个相邻隐藏标题，上滚向左、下滚向右，不更改 buffer、正文滚动或键盘焦点。Windows 原生滚轮的字符倍率在工作区路由中归一化；分数输入在所属窗格积累。标题动画由 `editor/header/motion.rs` 复用 `GridScroll`，工作区逐帧推进，绘制和命中共用分数字符位置。达到边界后继续消费事件，避免传递给正文。

最后一个参数 `units_per_column` 表示每列包含的布局单位数。按整列布局时传 `1`。需要不足一列的内边距时，将宽度、可用范围和 `TabOptions` 中的距离都换算为相同单位，并传入正的单位数。返回的标签与点击范围也采用该单位，溢出计数和分隔符同步换算。工作区项目标签与页号均使用 `UNITS_PER_COLUMN`，绘制与鼠标命中保留相同精度。

快捷键帮助和插件页签还可用同模块的 `TitleTabs::new(columns, captions, compact, spacing)` 排列固定标题。用 `visible()` 绘制并用 `tab_at(column)` 命中，空标题保留其索引。

窗口标题采用两列分隔槽，紧凑标题采用一列。用 `separator_columns()` 获取槽宽，并交给 `Frame::title_separator` 居中绘制 `|`，不要用带左右空格的普通文本替代。编辑区文件标签也使用两列分隔槽。分隔槽全部保持不可点击，整组标题最外侧各保留一列可点击留白；底部快捷提示和工作区项目栏沿用各自的分隔规则。

[组件入口](../../crates/nanobug/src/ui/components/grid_tab_bar/mod.rs) · [编辑区](../../crates/nanobug/src/grid/windows/editor/header.rs) · [项目标题栏](../../crates/nanobug/src/grid/workspace/tabs.rs) · [编号页](../../crates/nanobug/src/grid/workspace/tabs/pages.rs)

编辑区文件标题的原生鼠标命中使用 `EditorHeader::target_at_position`：分隔槽内竖线左侧空白归左侧文件，右侧空白归右侧文件，仅竖线的细窄区域无动作。此判断在像素坐标下完成，不能使用整列 `hit` 范围排除整个分隔槽；左键切换和中键关闭共用此规则。
