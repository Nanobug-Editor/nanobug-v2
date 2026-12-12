# GridMenu 公共级联菜单

`GridMenu` 位于 `src/ui/components/grid_menu/`，供宿主及插件原生面板复用；不执行 Git 或文件操作。声明使用共享的 `nanobug_ui_model::menu::MenuTree`。宿主 Vim 菜单通过 `grid/windows/vim_menu.rs` 保留原有定义。

## 声明与所有权

- `MenuTree.root` 指定根菜单 ID；`levels` 保存各级菜单。每项有稳定 ID、本地化文案、启用条件、可选助记键/图标/已注册快捷键、动作或子菜单引用。
- 构造时验证最多 8 层、2048 项，拒绝循环、缺失引用和重复条目身份。空菜单、全禁用菜单允许展示和退出。
- `GridMenu` 拥有本地选择、各级滚动、旁侧位置和悬停代次。调用方拥有来源窗口、固定操作目标、权限及动作执行；光标移动不产生业务请求。
- 菜单用 [GridShortcut](grid_shortcut.md) 同时计算标题列宽和绘制助记键。`MenuEntry` 的 `mnemonic` 单独指定，英文在词内加下划线，中文缺少对应字母时补上标。数字助记键使用上标。未声明助记键的菜单保留原文和右侧快捷键提示。
- 既有 `panel::MenuItem` 继续用 `&` 标注。宿主负责适配，无需重新打包插件。每一级只匹配唯一且启用的选项。助记键优先于同名字母导航，例如文件历史的 `K` 可以创建检查点。未占用的 `h/j/k/l` 和方向键仍可导航。

## 调用流程

1. `GridMenu::new(tree, anchor, hint)` 打开菜单。纯输入状态不需要 GPUI 上下文；锚点为字符格坐标，调用方提供扣除项目 Tab 和底部提示的内容视口。
2. `refresh(viewport, spacing, metrics, cx)` 首次绘制时创建保留层，与 `layers(viewport, spacing, metrics)` 使用同一套矩形绘制和裁剪。子菜单优先靠右，空间不足靠左，纵向限制在内容区内。原生插件将底层网格交给 `layers_over(underlay, ...)`，自动裁掉所有菜单覆盖的内容；宿主合成器按 `areas(...)` 裁掉所有主/子菜单矩形。菜单之间也逐层裁剪，保留窗口原有背景，不能透出底层文字。
3. 上下键调用 `move_selection`。Enter 或单击检查 `selected`，子菜单调用 `open_submenu`，叶子交给业务层；右方向键只调用 `open_submenu`。
4. Esc 调用 `back`，无父级才关闭；Left 在根级仍被消费。外部单击关闭整组菜单且必须消费本次事件。
5. 指针调用 `hover`，收到新令牌后建立一个可取消的 200 ms 定时任务，再调用 `finish_hover`。旧实例、移出或换项令牌失效。短暂三角通道允许斜向进入子菜单。
6. 滚轮用 `wheel_rows` 确定所属菜单；`advance` 接入现有逐帧滚动路径。仅滚动命中的层级，不滚动底层视图。

调用方浏览菜单时关闭输入法组合，进入表单后重新启用文本输入；关闭菜单恢复来源焦点。Vim 适配器保留定义、分隔、模式和动作路径。同次动作只派发一次，操作结果继续走所属窗口的 GridToast。

## 验证入口

声明约束测试在 `nanobug-ui-model`。原生 Windows 测试 `grid::workspace::vim_menu::tests` 验证实际键鼠、模式、旁侧展开、逐级返回、悬停和外部点击。
# 宿主菜单动作

原生插件菜单支持 `@clipboard { text }` 和 `@open-url { url }`。动作只由实际菜单激活触发，完成后关闭菜单并恢复来源焦点。网页入口只接受带主机、无凭据的 HTTP(S) URL；不能借助菜单启动本地文件或自定义 URI 程序。
