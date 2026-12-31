# 原生文本窗的显示投影

原生插件面板的文本窗复用 `EditorWindow`，通过 `set_native_presentation(TextPresentation)` 提供行号槽、行标记和显示行映射。普通编辑窗不设置此元数据，沿用原有显示行为。元数据由窗口持有，不改写 `Document`、撤销记录、选择范围或 Vim 模式。

## 调用与数据约定

```rust
use nanobug_plugin_sdk::panel::{GutterSide, TextPresentation};

editor.set_native_presentation(TextPresentation {
    gutter: GutterSide::Right,
    rows: vec![Some(0), None, Some(1)],
    marks: Vec::new(),
    scroll_group: Some("comparison".into()),
});
```

`rows` 的索引是显示行，`Some(n)` 指向从零开始的真实文档行，`None` 是无文本、无行号的对齐占位。空映射采用普通文档行。调用方应覆盖需要展示的真实行，并在文本更新后同步更新映射；SDK 校验源行范围。占位不参与复制、搜索和提交内容，鼠标落在占位时选取最近的真实行。

`gutter` 指定行号槽在左侧或右侧。差异左窗使用右槽、右窗使用左槽，行号均朝向中间；差异窗始终显示真实绝对行号。投影视图不软换行，横向滚动由各窗单独维护。

`marks` 中的 `start..end` 采用真实文档行范围。`Added`、`Deleted`、`Modified` 分别使用绿色、红色、浅黄色，背景不透明度约为 14%。有重叠时采用第一条标记，调用方应避免重叠的不同类型范围。高亮和行号不影响语法着色、Vim 选择与搜索。

## 滚动与输入分工

编辑窗复用 `GridScroll` 在显示行上平滑滚动。光标显露、分页和鼠标坐标使用同一映射。真实 Vim 光标始终是文档字节偏移；对齐空白不会形成可编辑的虚构行。键盘导航后使用 `Reveal` 显露真实光标，单纯动画推进使用 `Advance`。

工作区负责按 `scroll_group` 协调多个窗格：从主动窗取得纵向目标显示行，对其他窗应用 `ScrollInput::Position(target)`，横向使用 `Advance`。被同步窗不使用自己的旧光标限制纵向目标，也不为同步滚动修改光标。滚动经过一段完全空白的对齐区域时允许光标暂时离开视口，后续真实导航会再次显露。

插件负责版本、映射和业务状态；工作区负责焦点、IME 路由和滚动组；编辑窗负责布局、绘制、真实文本导航与滚动。只读差异窗用 `EditorWindow::read_only`，可编辑的合并结果窗使用正常编辑器路径。设置默认的空 `TextPresentation` 可移除投影。

实现入口：[native_presentation.rs](../../crates/nanobug/src/grid/windows/editor/native_presentation.rs)。相关说明：[GridWindow](grid_window.md)、[滚动与网格布局](../architecture/animation.md#滚动与网格布局)。
