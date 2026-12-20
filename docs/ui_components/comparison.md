# Comparison 双栏比较与三栏合并

宿主通过 `crate::ui::components::comparison`，外部插件通过 `nanobug_plugin_sdk::comparison` 使用同一套原生窗口构建接口。实现复用 `Panel`、`Pane`、`Layout`、`TextDocument` 和现有 native panel 绘制。

## 双栏比较

### 文件查看插件

宿主在首帧布局前确定 `Diff` 或 `Merge` 上下文。内置功能和插件遵循同一套[视图能力规则](../../plugins/sdk/README.md#视图上下文与能力协商)。比较区域保留完整列宽，统一管理折叠、行对齐和同步滚动。语法着色可以独立生效。工作区可编辑文件使用原文，普通文本查看器即使在编辑器里已激活，也不会替换比较源。

只读快照可由宿主匹配媒体查看器或明确申请 `compare_text` 的比较查看器。调用方只向宿主提供文件身份和快照，不查询其他插件，也无需按文件名维护例外清单。

宿主在调用原生比较工具时，通过环境变量 `NANOBUG_COMPARISON_PREVIEW_EXTENSIONS` 提供当前项目可用的查看插件扩展名列表（JSON 数组）。工具按两侧各自的文件名匹配。命中时可以在 `pair_pointer` 指向的对象中增加 `files`，例如 `{"left":"","right":"","files":[{"extension":"png","base64":"…"},null]}`。使用标准 Base64 编码完整快照，每侧最多 64 MiB，对应文本字段必须为空。缺失侧用 `null` 并保留空文本，普通文本侧仍可传正文。环境变量不存在时沿用旧协议。

宿主先移出文件内容，再向调用方返回句柄。查看插件仅接收该版本的字节，不能通过快照读取工作区路径。原生面板用同一套 `ComparisonSnapshot` 引用文件和文本。文件预览不参与行折叠、对齐和改动应用。

### 差异缓存和相邻预读

普通比较、文件历史和原生工具都通过 `comparison_service` 复用对齐结果。宿主按新旧两份完整 UTF-8 文本的有序摘要缓存行区间，最多 32 组、32 MiB。命中只共享数字区间。当前文档、编辑历史、光标、折叠和写入校验归各自窗口管理。

- 宿主功能用 `PreviewCache::new(条数, 字节数)` 建立限定范围的缓存，用 `get` 和 `insert` 读写完整结果。调用方提供版本键和占用字节。最近最少使用的条目先淘汰，过大的结果只展示。文件历史在校验历史身份后复用同一逻辑文件的原始版本，最多 8 个、64 MiB，每次都重新获取当前缓冲区或磁盘内容。
- 选中项变化时调用 `focus` 撤销过期计划。只在后台线程通过 `wait_for` 合并已经开始的同版本读取。前台结果发布后用 `preload` 提交按优先级排列的相邻项，单个后台线程至多预读四项。失败不提示，选中时可正常重试。项目关闭、撤权或运行时更换时通过 `retain` 移除失效数据并取消任务。
- 插件用 `Service::PreviewComparison` 选择上述行为。宿主按项目、插件实例、运行代际、工具配置、预览扩展名、响应指针、参数和完整输入隔离缓存，当前会话合计最多 16 组、192 MiB。每次命中重新授予句柄。缓存只在内存中，不能代替项目授权或写入前检查。每个来源的控制元数据超过 512 KiB 时仍按常规通道显示，不保留预览条目。

### 完整大文件的异步入口

普通比较和文件历史使用 `comparison::two_way_async(new, old, group)`，再按需要调用 `.with_unchanged_folding("Alt+z", 3)`。构建器只声明布局和 `host_compare`；原生窗口绑定两份真实文档后，把不可变 `Arc<DocumentContent>` 交给后台 `comparison_service::prepare`。宿主库也可直接在自己的后台工作线程调用该接口，不要在输入或绘制回调里计算。

结果为 `Prepared { sources, alignment: Arc<CompactComparison> }`。`alignment.spans()` 存储连续行与占位区间，`alignment.rows(visible_range)` 只展开查询范围。`TextPresentation.row_spans` 是对应的 UI 表示，不与旧 `rows` 同时声明。折叠、行号、光标转移和滚动使用这份投影，滚动不重新计算差异。编辑本地文档后合并后台任务，旧版本结果不能发布或用于应用改动。

原生工具通过 `Service::CaptureComparison` 返回完整来源。插件用 `pair_pointer` 指向工具响应中单独的 [CaptureInput](../../plugins/sdk/src/comparison/capture.rs) 对象，例如 `/sources` 指向 `{"left":"当前内容","right":"基准内容"}`。宿主只把这个值替换成 `CaptureResult { handle, runs }`。省略该值或设为 `null` 时不创建快照。其他字段、二进制内容处理、路径和版本语义归插件所有。插件用 `TextDocument.snapshot = Some(ComparisonSnapshot { handle, side })` 引用，`side = 0` 为新/左侧，`1` 为旧/右侧。正文保持空，快照只读。宿主按插件、项目和运行代际验证句柄。关闭或重载后的持久缓存必须重新获取授权。近期授权有容量上限，返回较早比较时应按原文件身份重新请求。

当前完整比较限制为**每侧 64 MiB、200 万物理行**；超过上限返回错误并用所属窗口 GridToast 提示，不把截断结果当作完整差异。每个插件/项目最多保留 4 个近期授权，授权缓存原文字节预算为 192 MiB；此预算不代表进程总内存，仍显示的面板持有自己的共享引用。切换文件会取消原生采集；已进入差异算法的任务在返回后丢弃过期结果。三栏合并仍使用原有接口。

长行宽度、光标和绘制复用惰性检查点，按横向视口推进扫描，避免每帧扫描整行。大文本语法在后台保留完整解析上下文，只返回可见物理行范围；当前大文本路径支持宿主内置语法及 Markdown，原有小文本语言插件通道保持不变。解析超时或语法不可用时仍可查看完整文本。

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

左侧新版本、右侧旧版本均只读，行号朝向两栏中间。占位行只存在于显示映射，原始文本不插入空行。连续同色差异合为行范围，双栏使用同一 `scroll_group` 按显示行和网格列同步平滑滚动。横向可滚动距离取两栏可见行溢出列数的较大值。在短行或占位侧输入横向滚轮也能查看另一侧的长行，键盘焦点保持原位。

同组等权比较列按完整字符格等宽分配，不能平分的余量留在分栏外侧，不给右侧增加一个正文字符。行号槽按完整对齐映射的行数统一预留数字宽度，显示的数字仍为各自源行号或相对距离；两份文件行号位数不同、展开/折叠和窗口缩放都保持正文字符容量一致。普通分栏及调用方明确设置的不同权重继续按原规则分配。

普通模式采用混合相对行号：光标行显示真实源行号，其他行显示到光标的可导航行距离，与 `j/k` 的计数一致。关闭的折叠段只算一行，不可落光标的对齐占位不计入距离；可视选择和编辑等其他模式显示真实源行号。增删改分别使用亮绿、亮红和浅黄色的约 28% 不透明底色；`None` 对齐占位以约 35% 不透明度的主题文字色斜线显示，真实空行及文档结束后的留白不加斜线。斜线只在当前正文视口绘制，连续占位合并为一个裁剪区域，保留行号槽和源文本。

比较窗行号在靠边框一侧保留约一个字符的空白：右侧行号槽的数字右对齐，左侧行号槽的数字左对齐，避免短行号被长文件的预留位数推离中间边框。该调整复用普通编辑器的折叠标记预留列，保持行号槽总宽、正文原点及点击坐标不变；比较窗不绘制折叠或诊断标记。

`rows` 必须属于传入的确切新旧文本。选择性暂存或提交必须继续使用同一个 `Comparison` 的 `changes` 和 `fingerprint`，不要重新计算另一组变化 ID。没有文件写入、仓库操作或命令权限附着在 UI 构建结果上。

### 折叠未更改段落

在 `two_way(...)` 后调用 `.with_unchanged_folding("Alt+z", 3)`，再调用 `append_to`。它通过 `TextPresentation.unchanged_folding` 声明按键与上下文行数，要求 `native-panel-2026-12-04-3`；宿主按焦点处理该声明，无插件回调或 Git 请求。仅对同组、同长度映射的只读比较生效，编辑中的三栏合并结果不启用。

首次进入默认折叠。两侧同时将较长未更改段落压缩为一行 `⋯ 行数 ⋯`，每段两端各保留 3 行；改动、对齐占位与不足以压缩的短段保留。Alt+z 手动展开后，后续文件和冷恢复沿用该选择；旧快照未保存明确展开偏好时使用新的折叠默认值。原始文本、版本、语法高亮位置和源行映射不变。Vim 上下移动跳过收起正文；光标在折叠行时按 Enter，两侧立即展开该段并保留光标源位置；搜索命中时也一起显露对应段落。折叠后两轴仍同步平滑滚动。折叠切换属于显示坐标变更：重新映射当前焦点的源行锚点、确保光标可见，再将两侧定位到同一显示起点，避免占位或光标跳转造成瞬时错位；后续按键与滚轮继续使用平滑滚动。

候选段只随文档身份/版本或配置变化重建；原生投影保存源行到显示行的直接索引，滚动和按键复用它。源文档不重复分配，不重新运行差异算法。Alt+z 的展开/折叠偏好按稳定的 `scroll_group` 独立保存，切换文件经过加载空帧、短文件或无可折叠内容后仍然有效；Enter 或搜索临时展开某段不改变后续文件的偏好。宿主导航快照保存该偏好，即使保存时没有源文件，冷恢复后的新内容也会应用。调用方负责保持组 ID 稳定，将声明用于确切的有序对齐数据，并在自己的快捷键配置中提供按键。

Alt+z、Enter 或搜索改变折叠时，窗口递增本地比较视图版本，工作区在本次按键处理结束前发布两侧可见绘制层并使缓存失效；不依赖光标移动、滚动动画或下一次输入才显示结果。普通移动不触发这条额外发布路径。

## 三栏合并

先调用 `nanobug_comparison::merge(base, ours, theirs)`，取得共同祖先驱动的初始 `result` 和冲突块。用三个 `ComparisonPane` 调用 `three_way(ours, result, theirs, scroll_group)`：左、右来源只读，中间结果保留调用方的编辑属性。它按当前结果建立三栏行映射，来源中已被结果删除的行仍有相应占位；无需将 Git 冲突标记作为使用合并功能的前置条件。

`three_way` 每次构建都需要三个文档的完整文本，以当前结果为共同锚点计算映射。结果的 `revision`、`expected_revision`、`draft`、`read_only`、`on_change`、`reveal_line` 与 `reveal_revision` 均由调用方提供并保留。编辑或冲突选择后，调用方更新结果文本，再构建下一份声明；过期版本的替换继续由宿主拒绝。冲突转换使用公共 `nanobug_comparison` 操作，不放入 UI 或插件自己的另一套算法。

宿主在原生结果编辑后可调用 `three_way_presentations(current, result, incoming, scroll_group)`，取得同一算法生成的三份 `TextPresentation`，立即更新当前真实文本的行映射与差异标记，不必等待插件往返或重建窗口身份。

固定版本的三栏审阅可在后台用 `three_way_presentations` 计算一次，将结果传给 `three_way_with_presentations(ours, result, theirs, presentations)`。调用方将结果文档也设为 `read_only: true`，即可复用布局、行映射、高亮与同步滚动，而不引入合并写入行为。保留内容时传入空的展示声明，宿主按同一文档身份保留原映射；任一侧文本或父版本改变时，三侧身份都必须变化，禁止复用旧映射。此接口避免在普通焦点、菜单和滚动更新时重新计算差异。

## 身份、动作与宿主职责

磁盘冲突入口位于 `grid/windows/file_conflict/`，复用同一双栏/三栏组件；`grid/workspace/file_changes/conflict.rs` 负责捕获当前草稿、真实磁盘版本及共同基线，处理保留、采用和合并。来源是固定快照，不订阅后续磁盘变化。应用决定前仍校验缓冲与磁盘版本，过期决定不写入；合并结果经文档正常编辑接口形成可撤销操作。组件本身不访问文件系统或决定覆盖策略。

- `ComparisonPane` 保留调用方的 pane ID、标题、文档 ID、文本 revision、路径、焦点回调及按键绑定。来源窗口强制只读，清除 draft 和编辑回调。
- `ComparisonFooter` 接受按钮、按键绑定、独立 pane ID 和 1–8 行高度，复用 `PaneWithFooter` 将操作放入窗口边框内部。助记键文案和业务动作由调用方提供。
- `ComparisonView` 返回布局子树及其引用的 panes，可通过 `append_to` 嵌入现有布局。父 panel 的 ID、revision、focus、notice、menu、锁定和 Escape 行为仍由调用方维护。
- 双栏的不可变来源可用 `retain_content` 重用**同一文档 ID 与 revision**。构建器不重发该文档的文本、行映射或标记；宿主复用原状态。该模式不能用于变更了文本或展示映射的版本。三栏即使保留来源，也必须提供全文供对齐使用；结果变化可能改变来源映射，此时来源须发布新的 revision，而非保留旧映射。
- native panel 和普通编辑窗口负责布局、焦点、Vim 输入、IME、选区、光标、绘制、裁剪及平滑滚动。UI 构建器不维护第二套编辑器状态。调用方仍应执行 `Panel::validate()` 并遵守原生文档的传输预算。
- Git 只提供 Git 对象文本、版本身份、暂存/提交/合并业务动作和相应菜单；本地历史只提供历史文本、版本身份与恢复动作。二者共用差异算法与本组件。

公开行为测试位于 `plugins/sdk/src/comparison.rs`，验证插入行映射、源文档身份与回调、轻量保留更新、内嵌操作栏和共同祖先合并后的三栏可编辑结果。
