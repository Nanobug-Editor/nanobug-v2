# GridCheckbox

公共三态复选框位于 `crates/nanobug/src/ui/components/grid_checkbox/`，由宿主现有 Canvas 使用路径绘制方框、勾和横杠，不使用字体字符、图片或额外窗口。

`path` 返回宿主的 `nanobug::path::Path`。网格渲染器调用 `to_gpui` 提交给窗口，弹窗边缘的圆角裁剪使用同一路径的三角形数据。调用方只需传入槽位和字号，无需指定渲染后端或手工换算 DPI。

`GridCheckbox { state, enabled }` 接受 `CheckState::Unchecked`、`Checked`、`Mixed`。`path(slot, font_size)` 在调用方预留的区域内生成居中正方形路径，包含描边的框高为正文字号的三分之二，描边宽度随尺寸缩放并限制在 0.8–1.2 逻辑像素；空间不足时缩至区域以内。`ink()` 返回主题颜色角色，`alpha()` 在禁用时返回 50% 不透明度。普通网格调用 `Frame::checkbox(column, row, checkbox)`，实时绘制及弹窗背景捕获使用同一几何，沿用所属面板的裁剪和平滑滚动。

调用方负责状态、聚合及输入。组件不持有文件路径、子节点或当前光标，不替调用方修改业务选择。目录全选表示所有后代文件完整选中；部分文件或文件内部分改动选中时显示 `Mixed`；零选择及空目录显示 `Unchecked`。混合状态点击后应全选，全选后点击应取消全选。

插件通过 `Row.checkbox = Some(CheckState::Unchecked)` 声明前置控制，使用 `ListSnapshot.row_states[index].checkbox` 更新状态。目录聚合应在完整树上完成，再交给宿主折叠投影，以包含隐藏子节点。行尾 `current` 继续用于当前分支等独立标记。设置 pane 的 `Checkbox` 绑定接收控制区域单击，参数包含当前 pane/id；点击名称仍执行原列表动作，复选框点击不额外执行目录展开或双击进入。禁用行不分发点击。

Canvas 复选框预留 `GridCheckbox::COLUMNS`（两列），缩小后的方框仍使用完整两列作为点击目标；不足两列时不绘制或响应复选框。待提交树中，后续文件或目录图标与名称额外右移四分之一列，使用固定精度网格坐标，状态文字保持独立裁剪。长名称临时展开使用同样的四分之一列偏移，不覆盖复选框。协议要求 `native-panel-2026-12-05-3`；旧 `Row.checked` 字符标记保持兼容，不能与 `checkbox` 同行使用。
