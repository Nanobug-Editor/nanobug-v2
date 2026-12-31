# GridShortcut

[组件入口](../../crates/nanobug/src/ui/components/grid_shortcut/mod.rs)用于网格标题、确认框、字符按钮、菜单和临时选择栏。用同一个对象测量、绘制和匹配按键。窗口负责分配不冲突的按键、命中区域和实际动作。

```rust
let title = GridShortcut::numbered("README", 3);
let button = GridShortcut::localized_button(i18n::text("plugin_manager.action_settings"));
let slot = x..x + button.columns(spacing);
button.draw(frame, row, slot.clone(), TEXT, spacing);
let activate = button.matches(key) || (pointer_row == row && slot.contains(&pointer_x));
```

可换绑按钮由工作区传入当前焦点解析出的主键。图标按钮使用 `assigned_button`，带标题的按钮使用 `assigned_label`。下例中，中文的“是”在默认键 Y 下保留助记上标。改为 F9 后显示完整的 F9 下划线，解除全部绑定后只保留可点击的标题或符号。

```rust
let key = hints.primary("files.confirm");
let icon = GridShortcut::assigned_button("✓", key.clone());
let title = GridShortcut::assigned_label(i18n::text("picker.yes"), key.as_deref());
```

程序可把临时查询到的 `Option<&str>` 交给 `assigned_label`。组件保存需要显示的键名，调用方无需另外保存键名字符串。最近项目的移除确认框重读当前「移除」和「取消」的绑定后，重新生成两枚按钮并测量各自的命中区域。

两种按钮都由同一个 `GridButtonRow` 或 `GridConfirm` 计算绘制与鼠标命中槽位。物理按键交给工作区解析，不能用旧译文中的助记字母补派发。多键序列完整显示在按钮上。

- `numbered(caption, digit)` 在标题后为 0 到 9 的单个数字保留一列，绘制金色上标。
- 纯图标按钮用 `GridShortcut::menu("", Some(letter))` 创建助记键，按住修饰键时把 `legend()` 作为金色上标放在图标右上角。调用方校验修饰键，再用同一项的 `matches(key)` 匹配字母。
- 标题、助记键和括号使用同一条连续的排版坐标。每段文字与对应的 `LabelStyle` 一起交给绘制层，按实际字宽衔接，整项测量完才向上取整到网格列。点击范围沿用整项占用的列。
- `localized` 使用一个 `&` 标记字母。英文 `&Settings` 给词内 S 画金色下划线，中文 `设置(&S)` 将同一字母画成上标。中文文案含有合适的字母时也可写 `本地 &ZIP 安装`。旧插件的纯英文按钮如 `Save(&S)` 会复用词内已有的字母，避免重复显示。
- `localized_button(caption)` 等价于 `localized(caption).button()`，保留外层方括号。动态标签如 `范围(&R): 本项目` 保留上标后的值。窄窗口优先显示助记键，空间允许时保留成对的方括号。`key_only()` 可用于紧凑按钮栏。按键匹配忽略 ASCII 大小写。
- [GridButtonRow](grid_button_row.md) 和 [GridConfirm](grid_confirm.md) 共享按钮槽位。通过 `draw_enabled` 绘制禁用项时，上标、下划线及普通文字一起变淡。物理键按钮用 `GridButtonRow::enter_escape()`，完整保留键名、符号和原生事件名。
- [GridMenu](grid_menu.md) 用 `menu(caption, mnemonic)` 处理单独声明的键。标题中有同名英文字母时标在词内，中文没有该字母时在末尾补上标。旧插件的 `MenuItem` 由宿主用 `menu_parts` 转为菜单声明。
- 可改绑的操作使用 `GridShortcut::assigned(i18n::text("language.apply"), hints.primary("ui.set_locale")).button()`。主键与译文助记键相同时保留原上标或下划线，改绑后显示实际按键，解绑后仅保留可点击的操作名。调用方通过同一键表派发命令，重算按钮槽位后再响应点击。
- 调用方负责本地化文本、同一作用域内的键位唯一性、可见范围与焦点。输入框和模态选择栏优先接收输入。标题的左右留白和分隔符命中交给 [TitleTabs](grid_tab_bar.md)。
- 绘制层使用 `LabelStyle::Superscript` 缩小字形并抬高基线。下划线沿用 `LabelStyle::Key`。两种样式都保持网格的行高和列宽。
