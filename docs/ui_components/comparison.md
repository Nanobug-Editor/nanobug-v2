# Comparison 双栏比较与三栏合并

宿主通过 `crate::ui::components::comparison`，外部插件通过 `nanobug_plugin_sdk::comparison` 使用同一套原生窗口构建接口。实现复用 `Panel`、`Pane`、`Layout`、`TextDocument` 和现有 native panel 绘制，不新增协议字段。

## 双栏比较

```rust
use nanobug_plugin_sdk::comparison::{ComparisonPane, two_way};
use nanobug_plugin_sdk::panel::TextDocument;

let comparison = nanobug_comparison::compare(old_text, new_text);
let new = ComparisonPane::new("new", "当前内容", TextDocument {
    id: "new:version-2".into(), text: new_text.into(), ..Default::default()
});
let old = ComparisonPane::new("old", "旧版本", TextDocument {
    id: "old:version-1".into(), text: old_text.into(), ..Default::default()
});
let view = two_way(new, old, &comparison.rows, "file-comparison");
let layout = view.append_to(&mut panel.panes);
```

左侧新版本、右侧旧版本均只读，行号朝向两栏中间。占位行只存在于显示映射，原始文本不插入空行。连续同色差异合为行范围，所有列使用同一 `scroll_group` 按显示行同步纵向平滑滚动，横向滚动独立。

比较窗行号在靠边框一侧保留约一个字符的空白：右侧行号槽的数字右对齐，左侧行号槽的数字左对齐，避免短行号被长文件的预留位数推离中间边框。该调整复用普通编辑器的折叠标记预留列，保持行号槽总宽、正文原点及点击坐标不变；比较窗不绘制折叠或诊断标记。

`rows` 必须属于传入的确切新旧文本。选择性暂存或提交必须继续使用同一个 `Comparison` 的 `changes` 和 `fingerprint`，不要重新计算另一组变化 ID。没有文件写入、仓库操作或命令权限附着在 UI 构建结果上。

## 三栏合并

先调用 `nanobug_comparison::merge(base, ours, theirs)`，取得共同祖先驱动的初始 `result` 和冲突块。用三个 `ComparisonPane` 调用 `three_way(ours, result, theirs, scroll_group)`：左、右来源只读，中间结果保留调用方的编辑属性。它按当前结果建立三栏行映射，来源中已被结果删除的行仍有相应占位；无需将 Git 冲突标记作为使用合并功能的前置条件。

`three_way` 每次构建都需要三个文档的完整文本，以当前结果为共同锚点计算映射。结果的 `revision`、`expected_revision`、`draft`、`read_only`、`on_change`、`reveal_line` 与 `reveal_revision` 均由调用方提供并保留。编辑或冲突选择后，调用方更新结果文本，再构建下一份声明；过期版本的替换继续由宿主拒绝。冲突转换使用公共 `nanobug_comparison` 操作，不放入 UI 或插件自己的另一套算法。

宿主在原生结果编辑后可调用 `three_way_presentations(current, result, incoming, scroll_group)`，取得同一算法生成的三份 `TextPresentation`，立即更新当前真实文本的行映射与差异标记，不必等待插件往返或重建窗口身份。

## 身份、动作与宿主职责

磁盘冲突入口位于 `grid/windows/file_conflict/`，复用同一双栏/三栏组件；`grid/workspace/file_changes/conflict.rs` 负责捕获当前草稿、真实磁盘版本及共同基线，处理保留、采用和合并。来源是固定快照，不订阅后续磁盘变化。应用决定前仍校验缓冲与磁盘版本，过期决定不写入；合并结果经文档正常编辑接口形成可撤销操作。组件本身不访问文件系统或决定覆盖策略。

- `ComparisonPane` 保留调用方的 pane ID、标题、文档 ID、文本 revision、路径、焦点回调及按键绑定。来源窗口强制只读，清除 draft 和编辑回调。
- `ComparisonFooter` 接受按钮、按键绑定、独立 pane ID 和 1–8 行高度，复用 `PaneWithFooter` 将操作放入窗口边框内部。助记键文案和业务动作由调用方提供。
- `ComparisonView` 返回布局子树及其引用的 panes，可通过 `append_to` 嵌入现有布局。父 panel 的 ID、revision、focus、notice、menu、锁定和 Escape 行为仍由调用方维护。
- 双栏的不可变来源可用 `retain_content` 重用**同一文档 ID 与 revision**。构建器不重发该文档的文本、行映射或标记；宿主复用原状态。该模式不能用于变更了文本或展示映射的版本。三栏即使保留来源，也必须提供全文供对齐使用；结果变化可能改变来源映射，此时来源须发布新的 revision，而非保留旧映射。
- native panel 和普通编辑窗口负责布局、焦点、Vim 输入、IME、选区、光标、绘制、裁剪及平滑滚动。UI 构建器不维护第二套编辑器状态。调用方仍应执行 `Panel::validate()` 并遵守原生文档的传输预算。
- Git 只提供 Git 对象文本、版本身份、暂存/提交/合并业务动作和相应菜单；本地历史只提供历史文本、版本身份与恢复动作。二者共用差异算法与本组件。

公开行为测试位于 `plugins/sdk/src/comparison.rs`，验证插入行映射、源文档身份与回调、轻量保留更新、内嵌操作栏和共同祖先合并后的三栏可编辑结果。
