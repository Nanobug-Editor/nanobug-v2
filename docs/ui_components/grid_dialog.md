# GridDialog 对话框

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

独立对话框（帮助、设置、插件管理及其结果、语言选择和确认窗口）共用 `DialogBackdrop`。对话框不绘制额外背景色，也不叠加暗色或半透明遮罩；内部保持清晰并使用原有窗口材质，外围已有的文字和图案通过保留透明度与原色的高斯模糊处理。表单选中行、输入框和按钮仍可绘制各自的交互状态。普通按键提示和语言加载提示继续使用轻量弹层。

调用方提供当前可见的网格图层、项目标签、图片和 Markdown 等内容及其版本，用同一个对话框区域裁出清晰的内部。`DialogBackdrop` 以内容版本、位置、视口和设备缩放缓存图像；内容、主题或 DPI 变化时更新，关闭对话框时释放图像。调用方不应在模糊图像上再次绘制清晰的底层内容，也不应额外填色。

对话框内有接收焦点的子窗口时，外框用 `Frame::with_title` 的普通边框色，子窗口用焦点色。插件浏览器的列表边框是这一用法，描述框使用说明文字的边框色。

[组件入口](../../src/ui/components/grid_dialog/mod.rs) · [快捷键帮助](../../src/grid/windows/help/view.rs) · [设置](../../src/grid/windows/settings/view.rs) · [语言选择](../../src/grid/workspace/language.rs) · [插件管理器](../../src/grid/workspace/plugins/presentation.rs)
