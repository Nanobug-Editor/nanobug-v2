# GridView

`GridView` 是公共 UI 滚动视图，入口为 `crates/nanobug/src/ui/components/grid_view/mod.rs`。内部调用不依赖窗口、文档或 GPUI 的内置 `ScrollViewport`，后者位于 `plugins/sdk/src/scroll/viewport.rs`，由 `crates/animation/src/scroll.rs` 重新导出，持有两个独立的 `GridScroll` 动画轴。编辑器通过 `x_mut()` 和 `y_mut()` 操作视图。插件可以直接使用 SDK 的 `scroll` 模块，按宿主提供的单调时间推进动画。

每个独立内容视口持有自己的 `GridView`，不在绘制时重新创建。编辑区的横向、纵向偏移属于同一个视图；Markdown 预览、列表、树和弹层分别持有实例。

## 方向属性

`GridView::default()` 在创建时为两个轴指定下表的默认策略。只需为要覆盖的方向调用 `scroll_x` 或 `scroll_y`。

| 属性 | 默认值 | 可选值 |
| --- | --- | --- |
| `scroll_x` | `none` | `none` / `auto` / `scroll` |
| `scroll_y` | `auto` | `none` / `auto` / `scroll` |

- `none`：禁用该方向，偏移归零、停止动画，内容仍在视口内裁剪。滚轮、光标跟随、会话恢复与联动请求均不能移动禁用轴。
- `auto`：实际内容超出可用视口时，该轴接受滚动。
- `scroll`：该轴始终接受滚动，即使内容未溢出。滚动距离仍受内容边界限制，普通滚轮操作不产生额外空白。

这些属性只控制滚动能力，**不绘制滚动条，也不预留滚动条空间**。Rust 使用 `ScrollMode::{None, Auto, Scroll}`；序列化名称为小写。`accepts_scroll()` 根据最近一次内容测量返回能力；模态弹层在首尾仍消费自己的滚动键，事件不得穿透到编辑区。

```rust
use crate::ui::components::grid_view::{GridView, ScrollMode};
use nanobug::animation::scroll::ScrollInput;

let mut view = GridView::default().scroll_x(ScrollMode::Auto);

let (next_row, row_delta) = view.y_mut().track_rows(
    ScrollInput::Reveal, Some(selected_row), height, total_rows, now,
);
let column_delta = view.x_mut().track_columns(
    ScrollInput::Reveal, Some(glyph_start..glyph_end), width, Some(total_columns), now,
);
let visible = view.rows(total_rows, height);
for index in visible.range() { /* 绘制可见行，包括动画过渡行 */ }
let clicked = visible.hit(pointer_y_in_rows);
```

`now` 使用工作区统一的单调动画时钟。运行中用 `set_scroll_x(mode, now)` / `set_scroll_y(mode, now)` 更新属性。构造器样式的属性方法用于初始配置。

## 跟随与滚轮

默认在越过上、下第 4 行或左、右第 8 个显示列时跟随：完整保留 3 行、7 列上下文。很小的视口自动收缩边距，内容边界不强行填充空白。列按显示宽度计算，宽字符作为完整范围传入，不按 UTF-8 字节计数。

滚轮更新目标位置，工作区逐帧推进连续可视位置，结束后对齐整行或整列。编辑区和导航列表须接收纵向滚轮返回的新光标/选中行，在整个动画及最后停靠帧保留上下边距。目录树的固定祖先修正只用于主动导航，不能用尚未到达的目标视口拉回滚轮位置。横向滚轮保留逻辑光标；`track_rows_with_margin` 支持 Vim `scrolloff`，不会覆盖用户显式设置。

连续同向滚轮输入累积目标；反向输入取消尚未完成的旧方向，从当前可见位置重新计步并清除反向速度。零位移事件不改变方向。纵向、横向使用同一规则，保留原有步长、边界裁剪和整行／整列停靠。

独立动画的联动视图通过 `ScrollInput::Follow(first)` 接收已经算好的目标行或列。视图按本地内容范围裁剪目标，纵向滚动时光标随画面移动。即使上一次动画尚未结束，新的目标也按绝对位置处理。

差异预览在有焦点且由滚轮驱动时移动真实文档光标，遇到对齐占位优先选择视口内最近的真实行；被动同步窗口不使用旧光标限制滚动目标。相同显示行坐标的双栏通过 `GridScroll::synchronize(&source)` 传递两个轴的当前位置、速度、目标与滚轮归属，保留各自光标；不能把目标差再当作新滚轮输入。调用方须保证共享行投影并在尺寸变化后重新校验边界。光标随动画移动只更新宿主本地选择，不在每帧发送插件选择事件或请求新的文件差异。

Vim `zt/zz/zb` 使用显式的 `PositionWithTail`，允许原有的文档末尾留白；这与普通滚轮越界不同。Markdown 预览使用像素单位及源文映射，图片平移使用有界的图片坐标；它们仍由各自视图解释内容坐标。图片缩放是独立的比例动画，不属于滚动偏移。

## 调用方负责的内容

- 文档光标、选区、树节点 ID、展开状态、过滤和业务操作仍由窗口拥有。
- 将折叠行、软换行、树可见行或差异占位映射为显示行；树的固定祖先行由 `GridTree::track_scroll(&mut view, ...)` 扣除。
- 内容宽高排除标题、边框、固定行和行号槽；动画层按 `x().fraction()` / `y().fraction()` 平移并在同一内容矩形内裁剪。`ViewRows`/`GridList` 的绘制与命中共用浮点坐标。
- 将光标位移交给工作区现有动画协调。以 `view.is_active()` 判断是否请求下一帧，停止后不再循环调度。
- 鼠标像素/触控板增量换算成该视图的单位，保留既有步长和事件归属。不要每帧把光标当作新导航事件，导致滚轮位置被拉回。

## 当前接入范围

编辑区（含只读预览、命令历史、Quickfix、原生差异）、资源管理器及 GridTree、GridList 列表、Git 等原生面板、菜单、帮助列表、设置树/表单/选择器/代码窗、项目列表及预览、插件管理器、补全和定义详情、Markdown 预览、终端、图片平移，以及文件选择器的目录列和预览列。

单行输入框内部的字素裁切、标签栏的项目分页和图片缩放不作为内容滚动视口迁移；它们分别保留 `GridTextField`、`GridTabBar` 和比例动画的职责。插件自行绘制的 Canvas 坐标仍由插件协议定义；宿主提供的原生列表和编辑视图统一使用 `GridView`。
