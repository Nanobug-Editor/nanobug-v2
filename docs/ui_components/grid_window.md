# GridWindow 网格窗口

`GridWindow` 给带一格边框的窗格划分四个区域。标题占上边框，固定顶部行在标题下方，固定底部行在下边框上方，中间的正文视口可以独立滚动。所有矩形沿用传入外框的字符网格坐标。

## 使用

用外框矩形与固定行数构造布局。编辑区和文件管理器都使用 `GridWindow::new(area, 0, 0)`。编辑区文件标签直接画在标题行；文件管理器项目名称是目录树的第一层根节点，随子项一起滚动，不占用 GridWindow 的独立标题行。

```rust
use crate::grid::render::Frame;
use crate::ui::{components::grid_window::GridWindow, theme::ThemeComponent};

let window = GridWindow::new(area, 1, 0);
let chrome = Frame::grid_window(window, ThemeComponent::Explorer, selected, |frame, columns, ink| {
    Some(frame.label(0, columns, nanobug::i18n::text("manager.title"), ink, spacing))
});
let body = window.body();
```

| 区域 | 调用方用途 |
| --- | --- |
| `window.bounds()` | 放置固定窗框层。 |
| `window.title()` | 绘制标题和判断标题点击。外框宽或高不足两格时标题区域为空。标题回调接收帧内列范围和焦点色，返回标题右侧的开区间端点。无可见标题时返回 `None`，上边框连续。 |
| `window.header()`、`window.footer()` | 放置始终可见的行。画进窗框帧时，将坐标减去 `window.bounds()` 的原点。 |
| `window.body()` | 提供正文绘制、滚动裁剪、鼠标命中和光标定位的同一块视口。空间不足时先分配边框和顶部固定行，再分配底部行，正文高度可为零。 |

网格渲染器的 `Frame::grid_window` 设置窗框主题，给标题留出边框缺口，并让正文区域由独立内容层着色。窗口自行排布文件标签、行号或目录项，并持有自己的滚动与选择状态。工作区负责窗格分屏、焦点及相邻边框的像素偏移。

标题左右到上边框端点各留一个字符宽，绘制时以文字字形和图标非透明部分的可见边缘为准，避免整列取整或字形侧边留白造成左右不对称。普通标题分隔槽占两列，竖线居中。`Frame::outline_title` 为自定义位置的标题复用同一规则；调用方传入标题列范围，无需额外添加空格。测不到字形时退回网格范围。

左对齐标题的布局起列为第 4 列，绘制整体左偏半列，使缩小留白后的完整标题区域比原来向右增加一列。编辑区点击先还原相同的半列偏移，再按布局范围命中，不能先将鼠标位置取整为网格列。绘制与命中共用 `BORDER_TITLE_SHIFT`；工作区先还原相邻窗格边框的纵向偏移，左键切换和中键关闭共用标题命中入口。角落控件与底部按钮的间距独立计算。

单标题的 `Panel::title_at` 默认覆盖文字和左右各一格留白。多页签窗口用 [GridTabBar](grid_tab_bar.md) 模块的 `TitleTabs` 测量可见标题，通过 `visible()` 绘制，再用 `tab_at(column)` 或 `hit_columns(index)` 处理各自的点击。标题组最外侧留白属于点击范围；中间分隔槽始终不触发页签动作，常规布局占两列，紧凑布局占一列。

组件入口在 [grid_window/mod.rs](../../crates/nanobug/src/ui/components/grid_window/mod.rs)。实际接入见[编辑区](../../crates/nanobug/src/grid/windows/editor/view.rs)和[文件管理器](../../crates/nanobug/src/grid/windows/manager/view.rs)。
