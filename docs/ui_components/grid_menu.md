# GridMenu 公共级联菜单

宿主菜单和插件原生菜单共用原位淡入淡出过渡。`owns_layer` 用于区分菜单和被裁剪的底层面板。插件按原流程发布菜单即可，不需要发送动画帧。选择、关闭和焦点交还均即时执行。

`GridMenu` 位于 `crates/nanobug/src/ui/components/grid_menu/`，供宿主及插件原生面板复用；不执行 Git 或文件操作。声明使用共享的 `nanobug_ui_model::menu::MenuTree`。宿主 Vim 菜单通过 `grid/windows/vim_menu.rs` 保留原有定义。

## 声明与所有权

- `MenuTree.root` 指定根菜单 ID；`levels` 保存各级菜单。每项有稳定 ID、本地化文案、启用条件、可选助记键/图标/已注册快捷键、动作或子菜单引用。
- 构造时验证最多 8 层、2048 项，拒绝循环、缺失引用和重复条目身份。空菜单、全禁用菜单允许展示和退出。
- `GridMenu` 拥有本地选择、各级滚动、旁侧位置和悬停代次。调用方拥有来源窗口、固定操作目标、权限及动作执行；光标移动不产生业务请求。
- 菜单用 [GridShortcut](grid_shortcut.md) 同时计算标题列宽和绘制助记键。`MenuEntry` 的 `mnemonic` 单独指定，英文在词内加下划线，中文缺少对应字母时补上标。数字助记键使用上标。未声明助记键的菜单保留原文和右侧快捷键提示。
- 既有 `panel::MenuItem` 继续用 `&` 标注。宿主负责适配，无需重新打包插件。每一级只匹配唯一且启用的选项。助记键优先于同名字母导航，例如文件历史的 `K` 可以创建检查点。未占用的 `h/j/k/l` 和方向键仍可导航。

## 调用流程

工作区为各级菜单共用一个动画光标。展开子菜单、悬停切换或返回父菜单时，调用方在刷新后通过 `cursor_viewport()` 绑定当前层的行面板和滚动视口。光标随选中行跨层移动，父级保留选中行的高亮。关闭菜单后光标交还原窗口。

1. `GridMenu::new(tree, anchor, hint)` 打开菜单。纯输入状态不需要 GPUI 上下文；锚点为字符格坐标，调用方提供扣除项目 Tab 和底部提示的内容视口。
2. `refresh(viewport, spacing, metrics, cx)` 首次绘制时创建保留层，随后调用 `layers(viewport, spacing, metrics, window, cx)`。子菜单优先靠右，空间不足靠左，纵向限制在内容区内。原生插件将底层网格交给 `layers_over(underlay, viewport, spacing, metrics, window, cx)`，宿主合成器通过 `masks(metrics, window, cx)` 获取各级菜单的可见轮廓。每级菜单的标题和边框共用一个外接矩形。子菜单与父菜单分开时，双方的文字与边框保持完整，间隙内的底层内容沿[普通弹窗配置](grid_dialog.md)启用的方向按每个底层面板的实际行高和滚动位置对齐到字符行边界，左右留空半个字符宽度。间隙不足时以相邻菜单边框为限。向左翻开时规则相同。空间不足而发生重叠时，子菜单主体仍遮挡下面的内容。
3. 上下键调用 `move_selection`。Enter 或单击检查 `selected`，子菜单调用 `open_submenu`，叶子交给业务层。右方向键只调用 `open_submenu`。调用方需要允许用户改键时，用 `active_level()` 找到当前层声明，只给本层可选项注册命令。执行时再次调用 `select_entry(id)`，返回 `true` 才能继续激活选中项。父级、禁用或已删除项不能通过旧命令选中。
4. Esc 调用 `back`，无父级才关闭。Left 在根级仍被消费。外部单击关闭整组菜单且必须消费本次事件。调用方只在 `root_active()` 返回真时处理根菜单专属快捷键，例如文件管理器的 `Delete`。
5. 指针调用 `hover`，收到新令牌后在可取消任务中调用 `ticket.wait(cx.background_executor()).await`，再用当前单调时间调用 `finish_hover`。系统计时器提前唤醒时，令牌会按距原 200 ms 截止时刻的剩余时间重新等待。关闭、移出或换项后，即使旧令牌迟到也不会展开菜单。短暂三角通道允许斜向进入子菜单。
6. 将按行换算的滚轮增量传给 `wheel_rows`，每层独立累积。只有命中可滚动层且累积到整行时才返回行数。调用方同步发出导航命令，用 `pending_wheel()` 核对本次命中和行数，返回后调用 `finish_wheel()` 清理，拒绝时也要清理。命令用 `advance(ScrollInput::Wheel(rows), …)` 启动动画，后续帧继续用 `Advance`。比较帧前后的 `navigation_target()`，选中行或活动层改变时清理旧快捷键前缀。底层视图保持原位。

调用方浏览菜单时关闭输入法组合，进入表单后重新启用文本输入；关闭菜单恢复来源焦点。Vim 适配器保留定义、分隔、模式和动作路径。同次动作只派发一次，操作结果继续走所属窗口的 GridToast。

## 已打开菜单的按键变化

`set_hint(String)` 接收底部导航提示，空文本隐藏提示。调用方按当前菜单层级与助记键占用情况解析有效的移动、选择和关闭键，解绑后移除对应提示。组件按实际字宽为提示留出两侧边距，在视口宽度内显示。指针命中和绘制复用同一布局。

按键方案或覆盖项改变时，调用 `update_shortcuts`，为每个菜单项的稳定 ID 返回新键名或 `None`。它保留菜单层级、选中项和滚动位置。菜单项的快捷键发生变化时，撤销旧的悬停计时。若键表更新后菜单上的快捷键都没变，指针停在原项即可按原截止时间展开。随后调用 `refresh` 重新测量宽度和点击区域。上层用打开菜单前的焦点查询当前绑定，键盘和鼠标仍由菜单原有动作处理。

```rust
menu.update_shortcuts(|item| labels.get(item).cloned());
menu.set_hint(navigation_hint);
menu.refresh(viewport, spacing, metrics, cx);
```

## 验证入口

声明约束测试在 `nanobug-ui-model`。原生 Windows 测试 `grid::workspace::vim_menu::tests` 验证实际键鼠、模式、旁侧展开、逐级返回、悬停和外部点击。[文件管理器悬停测试](../../crates/nanobug/src/grid/workspace/explorer/tests/hover.rs)覆盖首次会话发布、无关快捷键刷新、移出菜单和关闭重开后的迟到回调。

## 宿主菜单动作

原生插件菜单支持 `@clipboard { text }` 和 `@open-url { url }`。动作只由实际菜单激活触发，完成后关闭菜单并恢复来源焦点。网页入口只接受带主机、无凭据的 HTTP(S) URL；不能借助菜单启动本地文件或自定义 URI 程序。
