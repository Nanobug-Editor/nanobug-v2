# GridPopup 临时弹窗

完整的多级交互使用 [GridMenu](grid_menu.md)，其各级矩形继续复用 `GridPopup` 位置约束。`GridPopup` 自身只负责几何，不保存菜单选择或执行动作。

按下 `<leader>` 后出现的下一键提示使用 `GridPopup`。Vim 前缀、自定义映射和拼写候选复用同一提示窗口。Vim `:popup` 菜单、文件选择器的搜索和过滤输入框，以及语言服务加载提示也使用这个组件。语言加载提示由工作区提供当前项目的加载状态，限制为最多 6 行正文，并在加载结束后移除；它使用独立的绘制面板，不接管焦点、按键或输入法。

右下角按键提示和语言加载提示共用[弹窗留空设置](grid_dialog.md)，默认仅顶部、左侧启用，顶部对齐到所在字符行的上沿，左侧留空半个字符宽度。调用方用 `with_feather` 选择提示配置，位置计算仍由 `GridPopup` 负责。

## 选择位置

传入可用的字符网格 `viewport`，把固定的标签、状态栏和命令历史区域预先扣除。以下写法把宽 34 列、高 10 行的提示放在右下角。

```rust
use crate::grid::render::Frame;
use crate::ui::components::grid_popup::GridPopup;

let area = GridPopup::new(viewport).bottom_right(34, 10);
let frame = Frame::titled(area, title, spacing);
```

| 入口 | 适用位置 |
| --- | --- |
| `bottom_right(width, height)` | 按键序列提示，对齐剩余工作区的右下角。 |
| `at(rect)` | Vim 菜单，优先采用鼠标或光标给出的起点。 |
| `centered_on_row(row, width, height)` | 搜索和过滤框，水平居中并尽量贴近指定行。 |

所有入口均返回工作区坐标，先限制宽高，再把矩形平移到视口内。窗口用同一个矩形放置正文和判断点击。裁剪下层内容时使用[弹窗轮廓](grid_dialog.md)，保留边框外侧的内容。提示延时、翻页、选择菜单项或输入法组合由调用方处理。例如搜索框打开时接受文本输入，按键序列提示继续把下一键交给原有的按键分派。

[组件入口](../../crates/nanobug/src/ui/components/grid_popup/mod.rs) · [按键序列提示](../../crates/nanobug/src/grid/workspace/leader_hint.rs) · [Vim 菜单](../../crates/nanobug/src/grid/windows/vim_menu.rs) · [文件选择器搜索和过滤](../../crates/nanobug/src/grid/windows/file_picker/view.rs)
