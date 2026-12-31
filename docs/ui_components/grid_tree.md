# GridTree 网格树

`GridTree` 负责树的可见行、层级缩进、连接线、节点吸顶布局和鼠标命中。树项通过内容插槽绘制，图标、文本、展开标记、选择背景和业务动作都由调用方提供。文件管理器、设置页左侧树和插件文件树共用这份布局。

一级节点的深度为 0，前面不绘制连接线；连接线从子级开始，按兄弟关系延伸至后辈层级，不连接不同的一级节点。内容默认从第 1 列开始，每深入一级增加两列缩进。

`GridTree::parent(visible_index)` 在常数时间内返回可见父节点的调用方 ID；根节点或越界返回 `None`。调用方拥有选择和折叠状态，组件只提供已有层级索引。原生插件树沿用文件管理器的规则：`Right` 展开目录，`Left/h` 折叠已展开目录，否则选择并折叠父目录；`Enter/l` 激活当前项。

## 构建可见行

| 输入 | 构造方式 | 现有调用方 |
| --- | --- | --- |
| 已经按显示顺序排列的 `(节点 ID, 深度)` | `GridTree::from_preorder(rows)`。根层深度为 0，每次下探一层。 | 文件管理器在目录读取成功后，按这次扫描的条目下标构建；插件文件树使用插件提供的深度。 |
| 按稳定节点下标排列的 `(父节点 ID, 已展开)` | `GridTree::from_parents(nodes)`。父节点先于子节点，顶层的父节点是 `None`。不同分类的子节点可以交错传入，各分类内部保持插入顺序。 | 设置页在分支展开、收起或插件追加页面时重建可见行。 |

两种构造方式都使用一级无连接线的规则。文件管理器将项目名称作为深度 0 的根节点，默认展开，其直接子项深度为 1；根节点使用纯文本内容插槽，参与选择、展开折叠，并随子项一起滚动，不固定在内容区顶部。文件管理器在重新扫描后按路径恢复选择，设置页直接沿用稳定节点下标。

## 任意层级吸顶

需要吸顶时，用 `GridTree::from_preorder_with_sticky(rows, ids)` 或 `GridTree::from_parents_with_sticky(nodes, ids)` 构建树。构建索引时按节点 ID 标记吸顶行。重建树时重新传入这些 ID，折叠后不可见的节点不会占用固定行。文件管理器沿用 `GridTree::from_preorder(rows)`，所有行随内容滚动。

吸顶节点滚到顶部时，排在已固定的祖先下面。滚出节点所属子树后，该节点解除固定，同级分支按各自配置接替。固定行始终使用原节点 ID、缩进和内容插槽，不另建一份选择或展开状态。为了保留至少一行可浏览内容，固定行最多占视口高度减一行；不足两行的视口按普通树滚动。

```rust
let tree = GridTree::from_preorder_with_sticky(rows, [root_id, directory_id]);
let layout = tree.viewport(scroll.y().position(), viewport.h);

// 固定层不施加滚动位移，仍通过相同的内容插槽绘制。
for (y, row) in layout.pinned_rows() {
    paint_row(&mut fixed_frame, y, row);
}
// 返回的 y 相对于 floor(scroll)，该层平移 -scroll.y().fraction() 行。
for (y, row) in layout.scrolling_rows() {
    paint_row(&mut scrolling_frame, y, row);
}
// 滚动层和长名称预览的顶部裁剪向下收缩 layout.pinned_count() 行。
```

`TreeViewport::row_y(id)` 返回节点在视口中的实际行位置，`is_pinned(id)` 区分固定行和滚动行，供光标与效果定位。`GridTree::hit` 自动优先命中固定行；`hit.pinned` 为真时保留原滚动偏移，只有普通行点击才使用 `hit.aligned_first` 对齐整行。

启用吸顶的调用方用 `tree.track_scroll(&mut scroll, input, selected_id, height, now)` 推进公共 `GridView` 的纵轴，由树布局扣除固定区域并保证普通选中项不被遮挡。窗口继续拥有滚动状态和时钟。返回值是新的选中节点 ID 与视口运动造成的行位移；固定节点的光标不跟随正文滚动。显式返回首项可同时传入 `ScrollInput::Position(0)`。

## 内容插槽与点击

`content_columns(right, min_width)` 返回内容可用列范围，`right` 是当前帧内的右边界，`min_width` 是调用方希望保留的最小内容宽度。窄视口会优先减少缩进；总宽度不足时使用全部剩余宽度。传入 `0` 表示保持缩进直到右边界。

`Frame::tree_row` 先绘制止于插槽左边界的连接线，再调用内容闭包，并原样返回闭包结果。插槽不要求文件路径，也不内置图标、名称或展开箭头。闭包负责在给定列范围内安排内容，可自行绘制整行选择背景或左侧标记。

```rust
for (y, row) in tree.visible_rows(scroll.y().first_cell(), viewport.h) {
    let columns = row.content_columns(viewport.w, 4);
    frame.tree_row(y, &row, columns, |frame, slot| {
        // 这里只画文字；也可组合图标、按钮或其他行内容。
        frame.label(y, slot, labels[row.id()], TEXT, spacing);
    });
}

if let Some(hit) = tree.hit(viewport.pixels(metrics), point, metrics.lh, scroll.y().position()) {
    select_node(hit.id);
}
```

`visible_rows` 适用于未启用吸顶的普通树，返回帧内行号，视口非空时会多提供下一行供平滑滚动裁剪；启用吸顶时使用上面的 `viewport` 分别取得两层。调用方用相应视口裁剪图层，并传入动画当前的偏移来命中。点击位于视口外或内容末尾下方的空白时返回 `None`。

文件管理器在插槽内组合 `GridFileRow`，由它绘制文件图标与名称，并保留长文件名的跨窗格预览。设置页在插槽内绘制展开箭头与分类文字，插件文件行还可追加状态与勾选标记。通用布局位于 `crates/nanobug/src/ui/components/grid_tree/`；字符帧绘制适配位于 `crates/nanobug/src/grid/render/components.rs`，通用组件不依赖具体窗口。

按键移动时，用 `position(id)` 查可见行号，再用 `offset(行号, 位移)` 取得目标节点 ID。位移会停在首末行，空树返回 `None`。文件管理器单击选中，双击原路径打开文件或展开目录。设置树单击分类即可折叠或展开，单击叶节点切换设置页面。

文件系统扫描、分支的展开状态、选择、焦点和滚动动画都由窗口持有。[文件管理器](../../crates/nanobug/src/grid/windows/manager/tree.rs) · [设置页](../../crates/nanobug/src/grid/windows/settings/mod.rs) · [滚动与网格布局](../architecture/animation.md#滚动与网格布局)
