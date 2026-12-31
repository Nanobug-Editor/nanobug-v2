# GridDialog 对话框

工作区自动处理弹窗的原位淡入淡出。调用方只提交实际布局和状态，关闭时立即结束输入。遮挡区域通过 `PopupMask::motion` 跟随内容，中心使用底层视图的透明度，边缘沿圆角轮廓留空。无需额外绘制底色。

快捷键帮助、设置、界面语言选择和插件管理器用 `GridDialog` 布局。按 `<leader>?` 打开帮助后，方向键浏览帮助内容，`Esc` 返回原窗口。插件管理器内的详情、安装审阅、文档大纲和语言服务结果沿用插件窗口的对话框布局。

## 放置和绘制

`viewport` 是对话框可以占用的字符网格矩形。先扣除需要一直可见的状态栏或标签行，然后把返回的 `area` 同时交给绘制、滚动裁剪和鼠标命中。

```rust
use crate::grid::render::Frame;
use crate::ui::components::grid_dialog::GridDialog;

let dialog = GridDialog::new(viewport);
let area = dialog.centered(72, 24);
let frame = Frame::titled(area, title, spacing);
```

- `centered(width, height)` 在视口内水平、垂直居中。宽高超过视口时按可用格数裁剪。插件列表和详情在 `ManagerWindow::area` 内统一限制最大宽高，再用它居中。
- `centered_on_row(row, width, height)` 水平居中，顶部尽量靠近给定的工作区行。
- `bottom_right(width, height)` 对齐视口右下角。语言选择器用它放在状态栏上方。

简单标题用 `Frame::titled`。帮助窗口的标题包含标签和关闭按钮，用 `Frame::with_title` 在可用列范围内绘制，并返回已占用的右边界。焦点、文本输入、滚动和关闭动作由相应窗口处理。

网格弹窗的遮挡轮廓包含标题。上沿对齐到所在字符行的顶部，下沿对齐到所在字符行的底部，已经对齐时不再多遮一行。左右各留半个字符宽度，圆角收在两侧留空区内。留空区内隐藏下层文字、图形和底色，区域外直接显示原内容，不做渐变或模糊。弹窗位置、焦点和鼠标命中区域保持不变。

调用方先准备帧，再通过 `panel.popup_mask(area.pixels(metrics), window, cx)` 取得裁剪范围。顶部从标题与图标的最高点起算，无标题时从上边框起算。其余三边按边框外沿和边缘控件确定。

在 **设置 → 外观 → 弹窗留空** 中可以分别开关以下三组的留空方向。

| 类型 | 默认留空边 | 配置前缀 |
| --- | --- | --- |
| 普通弹窗、菜单、选择列表、悬停详情和活动栏提示 | 上、右、下、左 | `popup` |
| 右上角消息 | 上、右、下、左，顶部和右侧最远到窗格边框内沿 | `toast` |
| 右下角 Leader、按键序列和语言加载提示 | 上、左 | `hint` |

配置保存在界面设置文件的 `[ui]` 中，沿用各组的 `_feather_top`、`_feather_right`、`_feather_bottom` 和 `_feather_left`。旧版的 `_feather_width` 不再生效。

在标题与边缘控件测量完成后，用 `with_feather` 选择方向。底层有字符网格时，将弹窗轮廓交给每个 `GridLayer` 的 `outside`，单个轮廓也可用 `excluding`。每层按自己的实际绘制起点和行高调用 `align_rows`，再与固定视口相交。平滑滚动的偏移已经包含在 `bounds.top()` 中。多个窗口被同一弹窗覆盖时，各自独立对齐。非网格内容沿用默认网格的可见区。

命令问题与警告一起关闭时，工作区只重放上一帧可见的弹窗片段。普通片段保留裁剪范围和透明度。圆角留空区通过 [`FeatherClip::picture`](../../crates/nanobug/src/ui/components/grid_dialog/backdrop.rs) 复用已绘制的窄条图像。调用方传入裁剪范围、字形系统、窗口、应用上下文和绘制回调，首次绘制和淡出使用同一份结果。没有可见内容的窄条无需保存。按键与鼠标从关闭时起交还原窗口。

间隙不足时，留空范围止于邻近弹窗外沿或窗格边框内沿。重新对齐时保留这些限制和关闭的方向。弹窗跨越分隔线时，主体仍遮住下层，留空区内的窗格边框和标题保持清晰。

对话框内有接收焦点的子窗口时，外框用 `Frame::with_title` 的普通边框色，子窗口用焦点色。插件浏览器的列表边框是这一用法，描述框使用说明文字的边框色。

[组件入口](../../crates/nanobug/src/ui/components/grid_dialog/mod.rs) · [快捷键帮助](../../crates/nanobug/src/grid/windows/help/view.rs) · [设置](../../crates/nanobug/src/grid/windows/settings/view.rs) · [语言选择](../../crates/nanobug/src/grid/workspace/language.rs) · [插件管理器](../../crates/nanobug/src/grid/workspace/plugins/presentation.rs)
