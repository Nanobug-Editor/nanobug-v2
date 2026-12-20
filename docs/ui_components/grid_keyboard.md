# GridKeyboard

组合键视图中 `Alt+H` 对应文件历史，`Alt+K` 对应上一个项目标签。`Ctrl+Alt+H` 仍向左移动标签。

`ui::components::grid_keyboard` 保留六排键帽、组合键检查和示例绘制。当前快捷键帮助使用列表，不创建键盘实例。

调用方持有 `Keyboard::new()` 创建的状态，按 `KEYBOARD_COLUMNS` 和 `KEYBOARD_BODY_ROWS` 预留空间。使用相同的正文矩形和字体度量调用 `element` 绘制键帽、`frame` 绘制说明、`Keyboard::caret` 定位光标、`press` 处理点击。

用 `update_modifiers` 同步修饰键。失焦时传入 false，其他操作占用修饰键时调用 `cancel_modifier_tap`。按键交给 `key`，由调用方根据 `KeyboardAction` 决定是否刷新、关闭或分发组合键。组件不持有工作区。
