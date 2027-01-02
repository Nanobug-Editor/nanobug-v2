# Nanobug 插件 SDK

当前原生面板契约为 `native-panel-2026-12-19-1`。插件可通过 `Panel.frame_toolbars` 将按钮栏放进窗口顶边并强调生效项。旧契约仍支持完整大文件快照、紧凑行区间、共享本地文档和上下文菜单。同一模块可用多个 `[[commands]].activity_icon` 注册不同入口，发布面板时用 `Panel.activity_command` 标明当前命令 ID。可用图标包含 `branch`、`commit` 和 `file_check`。使用完整 `Panel` 结构体字面量的调用方请补充 `frame_toolbars: Default::default()` 和 `activity_command: None`。详见[原生面板](../../docs/ui_components/native_panel.md)。

大文件使用 `Service::CaptureComparison { tool, args, stdin, pair_pointer }`。在工具输出的 JSON 中，`pair_pointer` 指向独立的 `CaptureInput { left, right }` 值。宿主取走两份原文并计算全局差异，用 `CaptureResult { handle, runs }` 替换该值。其他元数据由插件解释。工具及项目执行权限与普通调用一致。使用 `TextDocument.snapshot` 引用左右来源。已有文本可以调用 `comparison::two_way_async`。见 [Comparison](../../docs/ui_components/comparison.md)。

### 缓存和预读只读比较

`Service::PreviewComparison { request: comparison::PreviewRequest }` 复用上述工具和结果格式，适用于无副作用的比较读取。宿主先核对原生工具与项目授权，再按版本复用完整快照。应用、暂存或提交改动仍须重新检查实时版本。不可复用的请求保留 `CaptureComparison`。

- `stdin` 标识目标，`preload` 为至多四份同格式输入，按距离从近到远排列。每份不超过 256 KiB。同一请求的工具、参数和 `pair_pointer` 相同。预读设置 `SPECULATIVE_ENV=1`，工具只能读取，不能弹窗、写文件或执行外部过滤器。失败的预读在实际选中时可重试。
- 不可变版本将完整来源标识放进 `stdin`，设置 `revalidate: false`。可变来源设置 `revalidate: true`，每次选中都重新调用工具。完整响应顶层的 `comparison_version` 用 1 到 128 个可见 ASCII 字节标识两侧内容及相关元数据。宿主会在下次调用前设置 `IF_VERSION_ENV`。重新验证相符后可仅返回 `{"comparison_unchanged":"原标识"}`，缺失或不符时返回完整新来源。
- 首个文件已随列表一起送达时，传入 `seed: Some(PreviewSeed { handle, metadata })`。使用本实例收到的授权句柄，`metadata` 为该文件单独请求的响应，在 `pair_pointer` 处填 `null`。服务返回 `{"seeded":true}` 或 `{"seeded":false}`，不重新读取文件。普通读取传 `seed: None`，每次使用返回的新句柄。
- 工具看到 `TEXT_FRAME_ENV=1` 时可用 `CaptureInput::write_frame(writer, &metadata)` 发送纯文本。元数据中的比较位置须为 `null`。SDK 写入长度、元数据和两段原始 UTF-8，省去大文本的 JSON 转义。未协商或包含文件预览时仍发送完整 JSON。环境变量常量由 `nanobug_plugin_sdk::comparison` 导出。

原生面板 `native-panel-2026-12-05-4` 的 `Panel.metadata_actions` 声明仅需导航上下文的动作。宿主保留焦点、文档身份／版本、选中行范围，省略完整正文；键盘、按钮、菜单使用同一规则，文本变更通知不受影响。关闭等动作应声明此策略，避免每次按键重传大文件。详见 [原生面板](../../docs/ui_components/native_panel.md)。

## 插件可用的接口

插件只需依赖 `nanobug-plugin-sdk`。`Input.document` 存在时是完整的 `DocumentSnapshot`，用 `opening` 和 `revision` 标识当前打开的文件及其修订。普通快照和格式化替换文本各自最多 `MAX_DOCUMENT_BYTES`（120 KiB，含上限），用 `text.len()` 计算 UTF-8 字节数。超限时返回 `Output.format_error` 并留空编辑集合。原生面板和大型语法服务按各自的契约限制大小。

方言通过 `Input.document_profile` 传递。文档增量、旧包别名和工作进程的指令由宿主与运行时维护。插件用 `ui::UiPublisher`、`ui::UiTransaction`、`ui::UiReceipt` 和 `panel::PanelPublisher` 发布界面并处理回执。需要模拟宿主的本机测试可将 `nanobug-ui-model` 加入 `dev-dependencies`，在 `#[cfg(test)]` 中创建场景。生产代码通过 SDK 的 `ui`、`panel` 和 `preview` 模块声明组件。

## 显示文件路径

插件在标题、列表、提示或复制路径时使用 `files::display_path`。它返回 `Cow<'_, str>`，无需文件存在或读取权限。WebAssembly 插件也能处理宿主传入的 Windows 路径。

```rust
use nanobug_plugin_sdk::files::display_path;
use std::path::Path;

let file = Path::new(r"\\?\C:\项目\AGENTS.md");
assert_eq!(display_path(file), r"C:\项目\AGENTS.md");
```

网络共享路径 `\\?\UNC\server\share` 显示为 `\\server\share`。设备路径、卷标识和相对路径保留原样。读写、身份判断、订阅和提交给宿主的请求继续使用原始路径。

## 文件名状态

面板可在带 `file` 的 `panel::Row` 上设置 `file_status: Some(panel::FileStatus::Added)`、`Modified` 或 `Deleted`。宿主只改变名称前景色，`file.decoration` 留给其他说明。历史行使用自身的状态，不覆盖工作区。

需要为文件管理器和编辑器标题提供状态时，在清单的 `[file_status]` 中设置 `module`、随包工具名 `tool` 和 `watch`。例如 `watch = { path = ".", recursive = true }` 监听整个项目。该监听只触发宿主查询，插件面板如需收到文件变化事件，仍须单独订阅。可选的 `path_setting` 指向非保密的可执行文件设置。

模块须声明下方的文件订阅协议，获得读取项目和运行工具的授权，并由用户允许项目执行。宿主在订阅生效及合并磁盘变化后于项目根目录异步调用包内工具，唯一参数为 `--file-status`。标准输入为 JSON 格式的可执行文件绝对路径或 `null`。

标准输出为 `files::StatusSnapshot`，例如 `{"src/new.rs":"added","old.rs":"deleted","doc.md":"modified"}`。每次完整替换本项目快照，使用相对路径，可包含已删除路径。最多 100000 项、8 MiB，每条路径不超过 4096 字节。查询应只读取状态，避免修改工作区或依赖面板已打开。

## 磁盘文件变化订阅

清单显式声明 `[experiments] file_changes = "file-changes-2026-12-05-1"`，并沿用现有 `ReadProject` 权限。宿主通过 `Input.file_changes_contract` 提供能力；未提供时保留旧宿主行为。`Output.file_subscriptions = Some(Vec<files::Watch>)` 替换模块订阅，`Some(vec![])` 取消，`None` 保留当前订阅。路径相对项目根，`.` 表示根；可配置递归、事件类型及相对排除前缀，每模块最多 32 个范围，禁止路径逃逸。

通过 `PluginEvent::FilesChanged { batch }` 接收磁盘变化。批次是重新查询依据，不是事务日志；重复路径会合并，超过 256 个积压路径或提示丢失时 `rescan` 要求重新查询所订阅范围。此通道独立于文档草稿，不能据此覆盖插件编辑区。保持面板、文档和选择身份稳定；取消、模块重启、项目关闭及权限撤销释放订阅，宿主拒绝旧代次的迟到输出。旧插件原始产物无需重编译，缺少新字段使用旧行为。详见[文件同步实现](../../docs/architecture/file_watch.md)。

统一 UI 更新实验通道声明 `[experiments] ui_update = "ui-update-1"`，由 `Input.ui` 授予 opening，公共 `ui::UiPublisher` 批量发布 `Output.ui`，并处理 `PluginEvent::UiPublication`。Accepted 只确认逻辑基线，按需 Presented 仅由实际窗口 paint 产生，均不代表保存成功。模块只选一种活动发布通道，旧包无需重编译。详见 [UI 更新组件](../../docs/ui_components/ui_update.md) 与 [真实 WASM 示例](examples/ui-publication.rs)。

原生组合面板可使用 `panel::PanelPublisher`：首次 `update` 分离布局和 Rows 资源；勾选调用 `patch_row_states`，传变化行、精确行基线和按钮状态。处理 Receipt 后才推进基线，在途期间合并目标视图。新 `PatchRowStates` 省略行保留、Reset 还原；旧 `ListSnapshot.row_states` 仍是完整覆盖。宿主只对可见行读取覆盖，保持 GridTree 几何与编辑器文档。协商后的 UI 输出独立限制为 16 MiB，其余普通业务字段仍限 512 KiB。

历史追加由 `append_from` 转为 `PatchRows`，不重复传输已有行；正文使用独立 Document 资源，保留时只引用版本。Rust `Content::List.rows` 和 `Content::Text.document` 改用写时复制的 `Shared<T>`，构造时用 `.into()`；旧 JSON 和已编译 WASM 协议形状保持兼容。单次传输预算与 owner 的 64 MiB 资源保留预算分别检查，分页累积不放宽单次传输限制。

原生面板 `native-panel-2026-12-05-3` 支持 `Row.checkbox = Some(CheckState::Unchecked/Checked/Mixed)`，通过 `ListRowState.checkbox` 更新状态。它占树项前一列，由宿主 Canvas 绘制；通过 pane 的 `Checkbox` 绑定处理点击，目录三态由调用方按完整后代集合聚合。已发布基线必须先声明控制，增量状态不能引入新控制，不能与旧 `Row.checked` 或表格列混用。详见 [GridCheckbox](../../docs/ui_components/grid_checkbox.md)。

原生面板 `native-panel-2026-12-05-2` 支持 `ListSnapshot.row_states`：以从零开始的完整基线行索引映射到 `ListRowState { current, decoration }`，覆盖持久标记及文件状态文本。索引与当前 `revision` 绑定；每帧提供完整覆盖集合，空集合恢复基线。由 `ListSnapshotCache::resolve` 校验并投影，不能把解析后的显示帧重新当作插件基线输入。普通光标移动及批量选择无需重新传输文件树。详见 [原生面板](../../docs/ui_components/native_panel.md)。

## 插件 UI 本地状态

在 manifest 的 `[experiments]` 中声明 `ui_state = "ui-state-1"`，可使用编辑器管理的本地存储。宿主按插件命名空间、规范项目路径和模块隔离数据，插件不提供文件路径。`Input.ui_state_enabled` 表示本次调用支持该服务；仅 `PluginEvent::Open` 携带 `Input.ui_state: Option<ui_state::Snapshot>`，普通 UI 调用不重传缓存。

`Output.ui_state` 是键值补丁：设置 JSON 值更新该键，`null` 删除该键，省略键则保留。键限 128 字节的 ASCII 字母、数字及 `._-`；每个作用域最多 64 键、16 MiB。小型导航状态与大型列表、文档数据应使用不同键，只在数据发生变化时发布大值。宿主先写入不可变数据文件，再原子切换索引；重复值复用文件，保存失败保留重试，不阻塞草稿保存或退出。

此存储是可重建的 UI 缓存，不保存凭据、执行许可或待执行写操作。插件负责数据版本、缓存失效和后台校验；旧版本或不可解析数据应回退到正常读取。缓存不会自动授予工具权限。原生面板的光标、滚动和焦点由宿主项目会话独立保存；插件应保持 pane/document 身份稳定，以便恢复后匹配。

当前原生面板契约为 `native-panel-2026-12-05-1`。`TextDocument.placeholder` 为可选的单行占位提示（最多 1024 字节，无控制字符），由宿主在文档和输入法预编辑均为空时以 50% 不透明度绘制，不写入文本或草稿。更新提示无需修改文档 revision，输入后立即隐藏，清空后重新显示。新宿主兼容此前契约，详情见 [原生面板](../../docs/ui_components/native_panel.md)。

双栏只读比较可调用 `comparison::two_way(...).with_unchanged_folding("Alt+z", 3)`，通过 `TextPresentation.unchanged_folding` 向宿主声明快捷键与上下文行数（自 `native-panel-2026-12-04-3` 支持）。宿主同步折叠同组未改行、保存导航状态，保留原文与真实源行坐标；按键无需插件回调。调用方随包提供对应按键配置，详情见 [Comparison](../../docs/ui_components/comparison.md)。

契约 `native-panel-2026-12-04-2` 的 `TextDocument.normal_mode = NormalMode::Navigation`（JSON `"navigation"`）限制普通模式为方向、行首尾及翻页移动，并允许 `i`/Insert 进入输入；忽略数字次数、Vim 操作符与普通模式映射。插入模式、面板声明的 bindings 与 Esc 返回流程保留。默认 `Vim` 省略该字段。

契约 `native-panel-2026-12-04-1` 的 `TextPresentation.gutter = GutterSide::Hidden`（JSON `"hidden"`）隐藏整个行号、标记和折叠槽，正文、软换行、光标与点击定位共同使用释放的宽度。默认仍为 `Left`，差异窗格仍可选 `Left` 或 `Right`。

契约 `native-panel-2026-12-03-5` 的 `Panel.retained_selections` 声明失焦后继续显示所选行背景的列表 pane id（最多 64 个），光标、边框和展开名称仍只跟随当前焦点；默认空集合保留原行为。列表元数据更新继续复用不可变行快照。

契约 `native-panel-2026-12-03-3` 支持 `TextPresentation.soft_wrap`：非对齐文本可按窗格宽度软换行，保持原始文本不变；不能同时设置对齐 `rows` 或 `scroll_group`。默认关闭。

契约 `native-panel-2026-12-03-2` 支持 `ListSnapshot.collapsed`：首次发布完整树基线，普通交互只引用相同版本并发送收起目录的行 ID。宿主恢复完整行后投影可见树，选择项仍必须可见；折叠不改基线版本。`ListSnapshotCache::resolve` 只处理原始插件发布，投影后的自足面板用于绘制，不回送同一缓存。详情见宿主 `docs/ui_components/native_panel.md`。

原生面板契约 `native-panel-2026-12-03-1` 支持 `Panel.svg_icons` 图标表与 `Row.svg_icon` 引用。插件提供已填充颜色的基本 SVG 矢量，宿主负责缓存和树行绘制；目录仍可使用 `Row.icon = Some(HostIcon::Folder)`。每个面板最多 32 个 SVG，每个最多 4096 字节，禁止脚本及外部资源。详见宿主 `docs/ui_components/native_panel.md`。

原生面板契约 `native-panel-2026-12-02-5` 向插件开放宿主图标。目录行设置
`Row { icon: Some(panel::HostIcon::Folder), expanded: Some(open), text: name, ..Default::default() }`，
即可使用编辑器的普通文件夹开合图标；不按名称匹配目录类型，不复制 SVG，也不访问文件系统。
该字段用于普通目录树行，不能与文件元数据、拓扑图或表格列混用；省略时保留原样式。

为本插件的用户命令设置默认键，可以使用清单的 `commands.key`。要声明 Leader 分组和绑定，用清单顶层的 `keymaps` 引用[包内按键文件](../../docs/plugins/keymaps.md)。同一命令以文件中的绑定为准。编辑器统一处理提示、回退、取消及冲突。要为其他插件或宿主的公开命令设置按键，请提供[可选方案](../../docs/plugins/keymaps.md#用户主动选择的按键方案)，由用户主动选择。

原生面板的 `TextDocument.path` 可提供语言识别文件名。宿主会用已安装且启用的 `Provider::Document` 语言插件为各文本窗独立请求语法颜色，包含可编辑合并结果；不授予真实文件读写权限，不启动语言服务器，不应用插件返回的折叠、诊断或编辑操作。未安装对应插件或文本超过插件通道的 120 KiB 上限时保持普通文本。

插件以 ZIP 交付，根目录使用 `nanobug-plugin.toml`。清单的规范名称和 ID 共同标识插件。业务模块使用 WASM，激活条件可以使用单独的 JS 文件。当前公开 API 标记为 `1.0`。宿主与运行时使用独立的[内部通信协议](../wire/src/lib.rs)，请配套更新这两个程序。UI SDK 和[模块命令](#模块命令)分别通过各自的实验契约启用。

## 在 Windows 测试示例

在工作区根目录执行以下命令。发布目录里的编辑器和插件运行程序需要放在一起。

```powershell
rustup target add wasm32-unknown-unknown
& .\Build.ps1
cargo build --locked --offline --release --target wasm32-unknown-unknown -p nanobug-plugin-sdk --example workspace-panel
$demo = Join-Path $PWD 'test-output/workspace-panel'
New-Item -ItemType Directory -Path $demo -Force | Out-Null
Copy-Item plugins/sdk/examples/nanobug-plugin.toml,plugins/sdk/examples/detect.js,target/wasm32-unknown-unknown/release/examples/workspace_panel.wasm -Destination $demo
& .\dist\Nanobug.exe --plugin-dev-profile (Join-Path $PWD 'test-output/dev-profile') $PWD
```

打开[插件管理](../../docs/guide/plugins.md#插件管理)，在开发配置的插件列表按 `b`，输入示例目录并按 `Enter`。审核并确认安装后，在「已安装」中选中 Workspace Panel，按 `6` 打开「信息」，展开「模块状态」。当前项目根目录含 `README.md` 时，规则会激活 `notes`。等模块发布界面后，选中该项目的 `notes` 并按 `Enter` 打开面板。若要用 ZIP 安装，把示例目录里的三个文件放在 ZIP 根目录，按 `Z` 选择安装包。

字符网格示例使用同一个入口。构建 `workspace-grid`，把 `examples/workspace-grid.toml` 复制到新示例目录并命名为 `nanobug-plugin.toml`，再放入 `detect.js` 和构建所得的 `workspace_grid.wasm`。两种面板都能在宿主输入区打字并保存草稿。

开发环境有自己的插件安装、配置和草稿。上面的 `test-output/dev-profile` 已被 Git 忽略，清理 Cargo 产物后仍可继续使用。也可用 `--plugin-dev-profile <目录>` 指定其他开发配置。**Settings** 的 **All projects** 允许为本地构建配置 Cargo 项目，手动构建或开启自动构建。编译目标为 `wasm32-unknown-unknown`，产物文件名需要与清单中的 WASM 文件名对应。自动构建关注 `Cargo.toml`、`src` 和 `build.rs`。编辑器对开发环境中打开的项目仍使用同一份项目文件。

用 `--plugin-profile <目录>` 可选择普通插件配置。用 `--no-plugins` 启动时，管理面板仍可查看安装记录。测试市场读取配置目录下的 `marketplace.json`，相对 ZIP 路径从该目录解析。

```json
[
  {
    "identity": { "name": "Example", "id": "example" },
    "version": "1.0.0",
    "description": "A local test package",
    "zip": "example.zip"
  }
]
```

## 调用与数据

- 发布原生上下文菜单后，保留该 `ContextMenu`，收到菜单动作或关闭通知时直接用 `menu.validates_action(&action, &argument)` 校验。顶层的 `pane` 和 `panel_revision` 由宿主写入，读取原始业务字段请用 `argument["menu_payload"]`。菜单项和关闭通知同名时，`menu_entry` 是条目 ID 或 `null`。即使动作名是 `close`，菜单项的 `focus` 仍由插件声明。详见[原生面板的菜单回调](../../docs/ui_components/native_panel.md#批量勾选与关闭恢复)。
- Rust 插件用 `export_plugin!(handler)` 导出入口。回调接收 `Input`，返回 `Output`。宿主核对模块导出和导入。安装流程在发布安装记录前检查 WASM 并准备编译缓存。
- 规则是一个异步 JS 函数体，可以返回布尔值，或返回 `{ active: true, startLanguageServer: true }`，激活模块并请求为已打开的项目提前启动该模块声明的语言服务器。布尔值沿用按文档启动的行为。宿主在执行前仍检查模块权限和项目工具执行授权。跨版本插件可用 `host.supportsLanguageServerStartup` 判断运行时是否支持对象结果。
- 激活规则也可以通过对象中的 `excludeDirs` 提供语言服务器的自动排除目录，例如 `excludeDirs: ["coverage"]`。填写从项目根目录出发的具体目录路径。支持排除选项的服务器适配器会把它与项目手动名单一起应用。
- 通过 `[[languages]]` 声明文件类型、注释、代码块别名、语法和高亮角色。插件可携带 Tree-sitter WASM 文法。字段和边界见[语言插件接口](../../docs/plugins/language_profiles.md)。
- 插件可通过 `[profiles]` 声明配置选项、专用后缀、切换命令、目录规则和本地化文案。匹配已保存项目选项的模块可读取 `host.context.projectProfile`，用于规则判断和预启动。缓冲区临时选择仅作用于当前文档。
- 当前文档所选的模块 ID 通过 `Input.document_profile` 交给具有读取权限的插件。未匹配配置或没有可读文档时可省略该字段。选择顺序和完整示例见[语言插件配置](../../docs/plugins/language_profiles.md)。
- 多个模块可以把 `rule` 指向同一个 JS 文件。该文件用扁平的 `export default { document: async host => …, complete: async host => … }` 导出规则，键与清单的 `[[modules]].id` 一一对应。宿主每次只调用当前模块的函数，同步和异步函数均可使用。原有直接写 `return` 的异步函数体也继续支持。
- `host.documentExtension()` 返回不含点号且 ASCII 字母转为小写的当前文档扩展名，无扩展名时返回 `null`。该查询只追踪扩展名变化，所以改名或切换到同类型文件时可继续沿用原判断。
- 声明 `document_filetypes = ["python"]` 的模块可以用 `host.documentFiletype()` 读取当前缓冲区显式指定的文件类型，未指定时得到 `null`。规则随显式类型变更重新评估。类型匹配且具备 `read_document` 权限时，WASM 回调通过 `Input.document_filetype` 得到该值。模块仍可用 `document_extensions` 处理自动匹配，并使用 `DocumentSnapshot.path` 处理真实路径。
- 可以通过 `host.exists`、`host.readFile`、`host.readBytes`、`host.scanText`、`host.readDocument`、`host.list` 查询已授权数据。分段读取返回下一位置及是否结束。`readFile` 和 `scanText` 使用 UTF-8，二进制文件可分段用 `readBytes`。文件接口读取磁盘内容，文档接口读取宿主正文。
- 激活规则需要读取项目外文件时，在清单顶层声明 `permissions = ["read_rule_paths"]` 和 `rule_paths`。例如 Windows 本地包可以填写 `rule_paths = ['C:\LocalFixture\status.txt']`。最多列出四个准确的绝对文件路径。JS 调用时传入与清单相同的路径字符串，可查询存在、读取文本或字节、扫描文本。目录列出、正文、写入和业务 WASM 均使用各自的权限。编辑器先显示清单中的路径，用户确认后才访问这些路径并在本机保存授权。文件更新、创建和删除会触发重算。父目录被替换后，可重新安装当前版本并确认路径来恢复授权。规则文件查询拒绝路径中的 `..`、符号链接和 Windows 目录联接，并支持获准的网络共享文件。主动联网接口由业务模块的权限控制。
- 文档位置使用 UTF-8 字节偏移。每次打开和每次正文修改都有独立的标识。编辑结果需要使用同一次输入里的版本。宿主核对整个编辑组，再写入正文。未打开的 UTF-8 项目文件可以用 `ReadProjectText` 读取，显式命令将返回的路径和版本放入 `project_file_edits`。提议修改未打开的文件需要 `read_project` 和 `edit_document` 权限。同一预览可包含打开和未打开的文件。确认后，未打开的文件会成为未保存的缓冲区。写盘仍由用户保存。
- 自动刷新交互模块时，编辑器可以在内部只发送正文变动。运行进程缺少旧版本会请求补发正文，插件回调始终收到原格式的 `Input`。
- 常规设置由清单声明。自定义设置界面使用 `settings_ui` 模块与 `StageSettings` 准备草稿，按宿主设置页的 Apply 后生效。共享项目设置保存到 `.nb/plugins.json`，仅本机的项目设置保存在当前配置环境。
- 模块在 `Open` 或 `SettingsChanged` 无法使用已保存设置时，返回 `Output.settings_error` 说明原因。宿主保留已保存的值，并在设置页提供重试和恢复旧值的入口。
- 命令清单可通过 `contexts` 指定 `editor_normal`、`editor_visual`（字符或行选区）和 `explorer`。省略时适用于这三个位置。关闭 Vim 后，可从命令面板显式调用适用于 `editor_normal` 的命令，原普通模式的默认键不会接管常规文本输入。
- 在 `nanobug-plugin.toml` 中为用户命令声明 `context_menu = true` 和 `contexts = ["explorer"]`，即可在文件管理器的右键菜单和 `m` 菜单末尾添加命令。只显示已启用插件中已就绪模块的命令。空白处没有选中项，因此不显示这些命令。以下片段适用于旧清单，选择 `commands-1` 后还要在同一条命令下加上 `api.access = "user"`。

  ```toml
  [[commands]]
  id = "inspect-selection"
  module = "main"
  title = "Inspect selection"
  contexts = ["explorer"]
  context_menu = true
  ```

  默认沿用插件命令的授权和项目信任检查。获得 `ReadProject` 授权时，命令参数中的 `context` 包含 `source = "explorer"`、项目根目录 `project`、打开菜单时的绝对路径数组 `paths` 和单文件标记 `single_file`。未授权时旧命令收到 `null`，`commands-1` 命令收到不含 `context` 的参数对象。文件内容仍须通过已授权的文件接口读取。
- 设置等价改名时可用 `renamed_from` 指出同类型的旧键。宿主读取旧值，保存新键需先在设置页准备修改再按 Apply。旧键和无法转换的值会保留，值类型或保存范围发生变化时在设置页提示。
- 工具和凭据等操作使用 `Output.services`，回调通过 `ServiceResult` 返回。工具需要插件安装权限和项目执行许可。可选协作只访问对方已声明且已经就绪的服务。
- 普通 `ServiceResult` 使用 60M 有界业务预算，普通交互事件保持 6M。大文档原生面板的数据回调按实际输入字节分配预算（每字节 128 fuel，至少 60M、最多 1.2B），仍使用原模块实例和队列，不重试工具操作。全文首次发布，后续交互使用同版本 `retain_content` 引用。
- `native-panel-2026-12-02-1` 至 `native-panel-2026-12-02-3` 的完整面板输出上限为 16 MiB，带 stdin 的已声明工具 stdout 上限为 8 MiB；stdin 仍为 256 KiB、stderr 为 64 KiB。普通插件输入/输出仍为 1 MiB/512 KiB。私有管道预留 32 MiB 信封以容纳 JSON 转义；WASM 内存仍为 64 MiB。
- `native-panel-2026-12-02-2` 增加 `Row.graph: Option<GraphRow>`，在普通列表文字列前绘制节点和拓扑连接；`lanes`、`node`、`color` 以及 `incoming`/`outgoing` 两组 `GraphEdge { from, to, color }` 描述一行。轨道数为 1–64、颜色为 0–7、每组连接最多 128；所有图形行使用相同轨道宽度，摘要也保留该宽度。宿主负责矢量绘制、主题色、裁剪和滚动，插件负责父关系与轨道分配。旧契约继续受支持，大文档预算不会因契约升级而下降。
- `native-panel-2026-12-02-3` 增加 `Layout::ExpandedRow { row, next, child }`，`native-panel-2026-12-02-4` 将底部 `next` 列表扩展为 1–3 条完整记录。上方仍为完整单行列表，可带表头；底部不得带表头，后续记录不存在时 `next = None`。全部记录的列权重、图轨道数及每对相邻图边界必须一致。宿主按底部实际条数预留高度，将 child 放在上下记录之间且位于图槽右侧，沿上方 outgoing 的终点轨道延长连线，不推断提交关系。使用方提供列表顺序中的后续记录，差异基准仍由其独立指定。新版宿主继续兼容单行底部的版本 3。
- 同一契约的 `Panel.list_snapshots` 可用 `ListSnapshot { revision, retain_rows }` 引用不可变列表行：完整发布后，普通按键发送空 `rows` 和相同版本的引用，其余列表元数据照常声明。SDK `ListSnapshotCache` 提供原子恢复、同版内容一致性和完整面板预算检查；Session 跨暂时隐藏 pane 保留最多 64 pane/16 MiB 基线，按实例代隔离并在关闭或移除时清空。最新可见快照始终自包含，普通按键仍保持原有 6M fuel 上限。
- 声明 `credential_events = true` 的模块会在自己的凭据变更后收到 `CredentialChanged`。通知仅含设置键和修订，使用 `ReadCredential` 读取新值。处理该服务回复时可通过 `Output.credential_rejected` 报告认证失败，宿主显示固定提示并保留新值。

## 模块命令

旧包继续通过 `[[commands]]` 声明面向用户的动作，保留原来的 `PluginEvent::Command { id, argument }`。未获项目读取权限时旧动作的 `argument` 仍为 `null`。

宿主根据插件规范名和插件 ID 生成由 64 个十六进制字符组成的命名空间。完整命令 ID 由命名空间、点号和局部 ID 组成，例如 `<namespace>.inspect`。安装顺序、语言、版本、项目、模块和进程重启都不改变完整 ID。不同插件可使用相同的局部 ID。局部 ID 和别名只能用小写 ASCII 字母、数字及非首尾的连字符，`commands-1` 限制每个 ID 或别名最多 96 字节。

旧版 WASM 无须重新编译。重新编译使用穷举匹配的 SDK 客户端时，补上 `Service::Command`、`Permission::{ExecuteCommands, ObserveCommands, BeforeSave}`、`commands::Request::{SetContext, Subscribe, Unsubscribe}` 和 `PluginEvent::{CommandCompleted, BeforeSave}` 分支。

新包使用 `experiments.commands = "commands-1"`。选择契约后，未声明 `api.access` 的动作默认仅限本插件使用，不得设置用户键、活动栏图标或菜单。公开给用户的动作仍可没有默认键。每个别名只在本插件命名空间内有效，调用别名时插件收到原局部 ID。

```toml
# 在清单顶层选择契约
experiments.commands = "commands-1"

[[commands]]
id = "inspect"
title = "Inspect"
module = "main"
contexts = ["editor_normal", "editor_visual"]
key = "F12"

[commands.api]
access = "user"
aliases = ["details"]
parameters = [{ name = "lines", kind = "unsigned", default = 3 }]
result = "json"
```

新版命令的 `argument` 是宿主校验并补齐默认值后的对象。项目和文档上下文沿用已有授权范围，宿主独立写入 `context`，调用方不能传入该字段。参数支持 `bool`、`string`、`integer`、`unsigned`、`number` 与 `json`。未设置 `optional = true` 或默认值的字段为必填。结果在 `Output.service_value` 返回，默认类型 `unit` 对应空值。宿主校验返回类型，消息文案不作为业务返回值。

### 实例注册和调用

模块可在状态变化时发送 `commands::Request::SetContext { name: "ready".into(), value: Some(true) }`。传入 `Some(false)` 发布明确的假值，`None` 撤销该变量。宿主将变量限定在当前项目、插件命名空间和模块实例。无需在处理每个按键时查询插件。名称、容量限制和签名见[实例上下文](../../docs/plugins/keymaps.md#实例上下文)。

动态注册使用 [`Service::Command`](src/commands.rs)。模块可以在 `Open` 的 `Output.services` 中提交 `Request::Register { id, title, key, contexts, api }`，也可以在命令中等待注册结果。注销用 `Request::Unregister { id }`。静态命令、动态命令及别名在同一项目的插件内不能重名。只有注册的模块实例能删除自己的动态命令。停用、卸载、更新或实例退出会移除注册，恢复后须重新发布。每个实例最多注册 64 条动态命令。

| `api.access` | 宿主入口 | 插件调用 |
| --- | --- | --- |
| `internal` 或省略 | 不列入用户操作 | 仅本插件内部 |
| `user` | 用户触发，宏回放不可用 | 调用链必须由用户发起 |
| `background` | 用户、宏或获授权的后台流程 | 可保留宏或后台来源 |

`public = true` 额外向获授权的其他插件公开 `user` 或 `background` 命令。使用已有专用能力时继续通过该能力的服务接口调用。调用命令需选择 `commands-1` 并在清单顶层声明 `permissions = ["execute_commands"]`，由用户授权。调用其他插件还需要 `collaborate` 和足以覆盖目标命令的实际权限。安装权限、项目执行授权、风险确认各自独立。宿主不接受插件传入的调用者、项目、权限或风险等级。

命令处理函数设置 `Output.await_service = true` 并只提交一个 `Request::Execute { target, arguments }`。在收到 `PluginEvent::ServiceResult` 之前不要复用该令牌。参数必须为对象。

- `Target::Host { id }` 只接受公开的宿主命令。已授权 `read_document` 和 `execute_commands` 时，可用 `buffer.pin` 和 `{}` 固定当前文档标签。用 `file.save` 保存当前文档还需要 `edit_document` 和 `change_files`，不能另指定路径、强制覆盖或同时关闭。
- `Target::Local { id }` 使用本插件的局部命令 ID 或别名，可以调用本插件的内部命令。
- `Target::Peer { name, plugin, id }` 使用对方清单里的规范名称、插件 ID 和公开命令的局部 ID 或别名。宿主按整条调用链检查授权。受委派的插件只能返回数据或继续等待经过检查的命令调用。

成功的 `ServiceResult.value` 携带 `Ok({"status":"success","value":…})`，失败携带 `Ok({"status":"denied","code":"permission_denied"})` 等结构化结果。还有 `unavailable`、`cancelled` 和 `failed` 三种失败状态。实例已退出、原目标失效或操作被取消时，宿主可以直接结束整次调用。命令请求和返回数据各限 64 KiB。插件不能借用其他插件的权限、循环调用、要求用户确认高风险步骤或传递受保护值。完整示例见 [command-bridge](examples/command-bridge.rs)。

### 命令通知和保存前检查

使用 `commands-1` 的模块可单独申请 `observe_commands` 或 `before_save`。两者都不授予执行命令、读取文档、编辑或写盘的权限。把下面的请求放入 `Open` 的 `Output.services`，也可以在命令中等待单个请求的 `ServiceResult`。

```rust
use nanobug_plugin_sdk::{Service, ServiceRequest, commands::{Filter, Request, Status}};

let requests = vec![
    ServiceRequest {
        token: 1,
        operation: Service::Command { request: Request::Subscribe {
            id: "saved".into(),
            filter: Filter::Completed {
                command: "file.save".into(), status: Some(Status::Success),
            },
        }},
    },
    ServiceRequest {
        token: 2,
        operation: Service::Command { request: Request::Subscribe {
            id: "check".into(),
            filter: Filter::BeforeSave { order: 10, timeout_ms: 200 },
        }},
    },
];
```

订阅名使用小写字母、数字和内部连字符，最多 64 字节。每实例最多 64 项，每会话最多 1024 项。用 `Request::Unsubscribe { id: "saved".into() }` 退订。同名替换先退订再注册。关闭、更新、停用或卸载后，新的实例须重新订阅。宿主在实际投递时复核原注册序号，已发给运行时的回调可能仍在结束。

- `Completed` 按公开命令的完整规范 ID 匹配。通过别名执行时按规范 ID 通知。`status: None` 接收全部终态，包括 `success`、`failed`、`cancelled`、`unavailable`、`denied`。监听其他插件的公开命令还需 `collaborate`。带敏感参数或敏感结果的命令、自己发布的命令和自己发起的调用链均不回送。不存在通配监听。
- `PluginEvent::CommandCompleted` 只含订阅名、命令 ID、终态和可选的文档打开编号。仅在拥有 `read_document` 且宿主能确定目标时提供编号。参数、返回值、错误文本、路径、文档内容均不作为完成通知发送。回调返回的操作无效。事件异步投递，文件类通知有独立的队列容量和发送优先级。过载或退出时不保证送达。插件日志会记录队列溢出时的模块和丢弃数量。需要可靠等待的调用方使用原命令的 `ServiceResult`。
- `PluginEvent::BeforeSave` 收到订阅名。拥有 `read_document` 时，`Input.document` 是写前脚本执行后的目标快照，路径还需 `read_project`。回调是只读的。只返回 `Output { save_decision: Some(commands::SaveDecision::Allow), ..Default::default() }` 即可放行。`Warn` 警告后继续，`Veto` 拒绝写盘和后续关闭。编辑、界面发布、服务或嵌套命令都不能在此阶段生效。要修改待保存文本，请接入独立的格式化器。
- 按 `order` 从小到大依次执行，同序时按命名空间、模块和订阅名排序。每项超时限 1 到 1000 毫秒，单次文档保存共等待最多 3 秒。以宿主后台收到决定的时间为准。界面延迟恢复仍采纳按时送达的否决，迟到的决定无效。超时、未返回决定或可选检查执行失败时，宿主显示包含检查名称的警告并继续。取消、文档版本冲突或原保存权限失效时中止保存。用户可从插件设置单独关闭每项检查。
- 用户在文件历史中选择恢复并保存时，宿主也会等待已授权的保存前检查。为避免额外改写所选文本，此次恢复跳过自动格式化和 Vim 写入脚本。检查否决后，恢复出的内容仍是未保存的草稿。

## 文档语言功能

- 模块可以声明 `provides = ["document", "complete", "diagnose"]`，并用 `document_extensions = ["rs"]` 限定语言入口。JS 的 `host.documentPath()` 依赖文件名，正文修改时可以复用规则结果。
- `document` 提供者收到 `Open` 和 `DocumentChanged`，返回 `Output.document_features`。高亮使用主题角色，折叠返回 UTF-8 范围，大纲返回名称和跳转字节。宿主按文档打开代次、修订和运行代次检查结果。声明该能力需要 `read_document`。
- `Output.completion_items` 可以提供标签和单个替换范围，范围需包含请求的光标位置。原有 `Output.completions` 仍按字符串插入。
- 声明 `diagnose` 的模块在打开文件或停止输入片刻后，会收到后台 `PluginEvent::Diagnose`。通过 `Output.diagnostics` 返回当前快照的全部诊断，空数组会清除该模块的标记。同一模块的语言服务器为当前版本发布诊断后，编辑器使用服务器的结果。
- 每条诊断的 `start` 和 `end` 是左闭右开的 UTF-8 字节偏移，两者相等表示插入位置。`severity` 支持 `"warning"`（橙黄色波浪线）、`"error"`（红色波浪线）、`"information"` 和 `"hint"`。旧插件省略该字段时按错误处理。
- `definition` 由项目授权的原生语言服务处理。宿主用 `Output.definitions` 传递目标文件及从零开始的行号和 UTF-16 列号。
- `hover` 由项目授权的原生语言服务处理。`PluginEvent::Hover.offset` 指定当前文档中的 UTF-8 字节位置，宿主将语言服务器返回的签名、类型和文档转为有长度上限的 Markdown，放入 `Output.hover`。服务端标为纯文本的内容按字面显示。
- 在 `[modules.language_server.client]` 中声明启动候选、选项、诊断与协同服务。需要定制协议时，在同一模块中用 `export_language_adapter!` 导出隔离回调。已归档旧包的开关由宿主兼容层处理。
- 新语言模块在 `[modules.language_server]` 中通过 [`LanguageServer`](src/profiles.rs) 声明可执行文件、参数、文档类型和诊断坐标等。补全、诊断、定义跳转和符号详情继续由 `provides` 声明。宿主在项目授权后启动对应语言服务器，并把未保存的文档通过 LSP 同步。提供者可用普通 WASM 回调实现基础补全和语法诊断。
- 语言插件可在用于展示的查询前加 `language::HIGHLIGHT_QUERY_PREFIX`，让运行时合并内置语法捕获，并用 `DocumentFeatures::from_captures(&snapshot.text, captures)` 保留高亮、折叠和大纲。例子包括 `@function.method`、`@variable.parameter` 和 `@string.escape`。精确的子范围可嵌在字符串或注释内。直接构造结果时使用 `Highlight::new(range, kind)`，并可通过 `modifiers` 叠加只读、静态或已弃用标记。
- `QuerySyntax` 在公共解析进程中对当前正文执行 Tree-sitter 查询，返回捕获范围和语法错误。查询和旧的 `ParseDocument` 共用文档语法树。使用 `await_service = true` 及一条服务请求，`ServiceResult` 的输出将完成原调用，受原调用的截止时间和文档版本约束。
- `ReadProjectAncestors` 使用相同的等待方式，从当前文档目录向上读取指定文件，边界为打开的项目根，要求 `read_project`。返回按距离排序的项目相对路径和 UTF-8 正文。
- `format` 提供者收到 `Format` 后，可以用 `Output.edits` 返回文本修改，或用 `Output.format_error` 报告失败。保存到新路径时，事件的可选 `path` 字段会提供目标，但编辑范围仍以当前缓冲区为准。
- 通过 `[modules.formatter]` 和 `Service::FormatLanguage` 调用标准输入格式化工具。需要文档读写、本机工具权限和项目执行许可。已归档安装包的旧请求由运行时转换。完整字段和查询策略见[语言插件接口](../../docs/plugins/language_profiles.md)。
- 纯 WASM 格式化器只需读取和编辑文档权限，可直接在 `Format` 事件中返回结果。

### 语言适配器的诊断响应

在语言服务器的 `client.hooks` 声明 `"diagnostic"`，用 `export_language_adapter!` 导出 `fn(serde_json::Value) -> serde_json::Value`。`language::adapter::Request::Diagnostic` 首轮给出 URI、当前文本、可用的磁盘文本和缓存。续发请求会带回上一轮的 `state` 及服务器的 `result`。语法节点的范围用 UTF-8 字节表示，返回的 LSP 诊断范围用 UTF-16 列表示。

`text_nodes` 和 `saved_nodes` 是只读声明列表。Rust 侧用 `Option<Box<[Declaration]>>` 保存，可用 `.as_deref()` 借用切片。手动构造请求时，可用 `Some(nodes.into_boxed_slice())` 传入已有向量。JSON 中仍使用数组，缺省字段与空数组的含义保持不变。

| `DiagnosticResponse` 字段 | 省略 | 显式 `null` | 其他值 |
| --- | --- | --- | --- |
| `cache` | 保持缓存 | 清空缓存 | 替换缓存，可为布尔值 |
| `item` | 保持补充诊断 | 移除补充诊断 | 用一个 LSP 诊断对象替换 |
| `method` | 结束 | 结束 | 请求清单 `client.methods` 允许的方法 |
| `params`、`state` | 默认 `null` | 传入 `null` | 前者给服务器，后者随下一次回调原样带回 |

整个响应为 `null` 或 `{}` 时保持原值。Rust 的 `None` 对应省略，`Some(Value::Null)` 可显式清空。宿主只接受同一文档版本和截止时间内的响应，最多续发 4 次。以下片段在首次回调请求一个已声明的方法，第二次用返回的诊断对象更新补充诊断。约定示例方法在没有诊断时返回 `null`。

```rust
use nanobug_plugin_sdk::language::adapter::{DiagnosticResponse, Request};
use serde_json::{Value, json};

nanobug_plugin_sdk::export_language_adapter!(adapt);

fn adapt(input: Value) -> Value {
    let Ok(Request::Diagnostic { uri, state, result, .. }) = serde_json::from_value(input)
    else { return Value::Null };
    if state.is_null() {
        return json!(DiagnosticResponse::follow_up(
            "sample/check", json!({"uri": uri}), json!("checking")
        ));
    }
    json!(DiagnosticResponse {
        item: Some(result.unwrap_or(Value::Null)),
        ..Default::default()
    })
}
```

### 由插件解析格式化配置

`profiles::FormatterResolver` 在清单中声明可读取的文件名及选项到固定参数的映射。`Request::Formatter` 给出项目相对目录、上次请求的文件和不透明状态。用 `FormatterResolution::Read` 请求下一个文件，`Ready` 选择一个选项或沿用原参数，`Error` 报告解析失败。此入口需要 `read_project` 及已有的格式化授权。宿主负责路径和额度校验，插件负责文件格式和继承顺序。详见[协议与示例](../../docs/plugins/language_profiles.md#全文格式化)。

## 视图上下文与能力协商

宿主为每个窗格确定 `view::ViewContext`。同一文件可以同时处于不同上下文。插件声明能处理的场景和所需能力，宿主先检查安装状态、权限、模块类型和文件匹配，再取请求与当前场景允许能力的交集。声明本身不会授予文件读写、项目执行或其他模块权限。

| 上下文 | 用途 | 可申请的视图能力 |
| --- | --- | --- |
| `editor` | 普通编辑区 | 语法高亮、诊断、分栏、软换行、折叠、自定义滚动、媒体预览、文本替代视图 |
| `preview` | 独立只读预览 | 语法高亮、软换行、折叠、媒体预览、文本替代视图 |
| `embedded` | 面板内嵌内容 | 与独立预览相同 |
| `diff`、`merge` | 双栏差异、三栏合并 | 语法高亮、按需诊断、媒体预览、明确声明的只读文本比较视图 |

例如，一个 CSV 模块可以在编辑器中显示表格，并支持只读差异快照。在已声明 `read_document` 的清单中加入以下模块。

```toml
[[modules]]
id = "table"
wasm = "table.wasm"
provides = ["preview"]
document_extensions = ["csv"]
[modules.view]
contexts = ["editor", "diff"]
capabilities = ["replace_text", "compare_text"]
```

使用 `nanobug_plugin_sdk::export_preview!(render, with_view)`，回调的第三个参数为 `Option<view::ViewGrant>`。此例在普通编辑区获得 `replace_text`，在差异快照中获得 `compare_text`。合并不匹配，保留源码。省略整个 `[modules.view]` 时沿用旧版 `Update` 和双参数回调，普通文本查看器不会自动接管比较。宿主保留的媒体格式使用 `file_preview`，旧版图片插件仍可查看快照。可编辑的本地比较源始终保留文本和保存链路。

语法、文档和诊断模块也可用同一声明限定 `syntax_highlight`、`folding`、`diagnostics`。宿主在请求和应用结果时校验上下文。比较视图统一管理行对齐和滚动，不向提供者开放 `split`、`soft_wrap`、`folding` 或 `custom_scroll`。能力只限制已有接口的使用范围。

可用 `cargo build --release -p nanobug-plugin-sdk --target wasm32-unknown-unknown --example view-preview` 构建[协商示例](examples/view-preview.rs)，随后执行 `cargo test -p nanobug-plugin-runtime --test session -- negotiated_surface_grant_crosses_the_installed_wasm_worker --ignored` 验证实际加载与绘制。

## 编辑区文件预览

普通插件可声明 `provides = ["preview"]`、非空 `document_extensions`、WASM 入口与 `read_document` 权限。宿主对每个匹配的已打开文件发送 `PluginEvent::Preview`，包括未聚焦的分屏；此能力在普通配置环境可用，不需要 `interactive` 或 Canvas 实验契约。

回调用 `Output.file_preview = Some(FilePreview::Surface { version: preview::VERSION })` 申请只读文件视口。在同一 WASM 模块中使用 `nanobug_plugin_sdk::export_plugin!(handle)` 和 `nanobug_plugin_sdk::export_preview!(render)` 导出两个入口。后者签名为 `fn render(update: preview::Update, source: Option<&[u8]>) -> Result<preview::Drawing, String>`。

- 每个文件源有独立的无导入 WASM 实例。首帧收到 `Some(bytes)`，后续收到 `None`。分屏可共用该实例。视口全部隐藏后实例可被回收，再次创建会重新交付源数据。单个文件最大 128 MiB。
- `Update` 提供逻辑像素视口、屏幕倍率、语言、单调秒数、扩展名、有序事件，以及上次的 `state` 和 `retained`。事件坐标相对视口左上角。每个窗格独立回传插件状态，最长 16 KiB。动画可使用 `scroll::GridScroll` 和 `scroll::ScrollViewport`。
- 在清单的 `[[commands]]` 中声明 `preview` 后，按 `preview::Event::Command(id)` 分发本地动作，用 `preview::Event::Shortcuts(labels)` 显示当前有效按键。该模块不会再收到 `Event::Key`。接口沿用原预览协议，旧版模块仍可运行。详见[视图快捷键与清单示例](../../docs/plugins/keymaps.md#视图快捷键)。
- 插件在 `Frame` 中选择纹理、图层、逻辑像素目标矩形 `[x, y, width, height]`、单行提示、状态和是否请求下一帧。宿主裁剪并合成画面。纹理由自定编号、像素宽高和层数标识，像素内容变化时必须改变标识。与 `retained` 相同时返回空 `pixels`，否则依次提供所有非预乘 BGRA8 图层。单边不超过 16384 像素，最多 512 层，合计不超过 256 MiB。控制消息最大 128 KiB，一批最多 256 个事件。
- 在 `document_filetypes` 中明确声明可绘制的内嵌快照类型。面板持有者用 `panel::PreviewDocument { bytes, format }` 提交只读快照，沿用 `TextDocument.image` 字段以兼容现有面板，快照上限为 1 MiB。快照使用 `embedded = true` 和匹配的类型标识，只接收面板已提供的字节，无法指定磁盘路径。

`Input.document` 是本次请求的唯一文件身份，预览文件的正文为空占位，不包含二进制内容。宿主绑定 opening、revision、路径与插件运行代次，校验结果并独立保存各文件的预览。插件不能提交另一文件的路径。文件关闭或改名、权限撤销、插件禁用或运行进程失效后，旧预览策略会被移除。`Preview` 回调只采纳 `file_preview`；编辑、服务调用、文件操作与面板输出均被丢弃。

Rust 实例参见主仓库旁的 `nanobug-image-plugin`，通过正常 ZIP 安装流程交付。

## Canvas 自绘

- `Canvas.draw` 按顺序描述一帧。坐标使用逻辑像素。`Viewport` 提供区域尺寸、设备缩放和布局编号。依赖区域尺寸的画面应带上该编号。标准文本输入通过 `Canvas.input` 放入宿主字符网格。点击定位、拖动或用 Shift 加方向键选字、输入法选词和草稿均由宿主处理。绘制、选区和全局光标共用同一份字符位置。
- 自绘文本框可用 `Canvas.text_input` 指定精确矩形、字体、字号和颜色。插件仍可自绘背景、边框和其他内容。宿主用同一份原生排版处理字形、命中、选区、光标及输入法位置，并自动应用全局光标及文字波纹。初始文字可从 `GridSurface.input` 给出，之后的确认输入保存在宿主。`Canvas.input` 与 `Canvas.text_input` 每幅画面择一使用。
- 需要更新部分画面时，先提交带有非零 `Canvas.sequence` 的完整帧，并使用宿主当前的 `Viewport.id`。随后的调用从 `Input.canvas_sync` 获取已准备成功的序号、宿主基线编号、视口和运行代次。`Output.canvas_delta` 回传这些标识，`base` 用已确认序号，`sequence` 加一。同一回复只能提交完整帧或增量之一。缺帧或资源无效时，宿主保留最后一幅有效画面并发出 `CanvasResync`。收到该事件或新视口后，重新提交完整帧，等待宿主确认后再送增量。
- `Canvas.interaction` 可声明鼠标样式和按下、松开、移动、滚动回调。每种事件取最后一个命中的声明，宿主文字框优先。现有 `Canvas.hits` 左键行为仍可使用。点击自绘区后，可用 `keys` 中的按键和修饰键组合操作它。全局快捷键和宿主文字输入优先，Esc 或点击面板外会交还焦点。
- 回调继续使用 `PluginEvent::Ui`，`action` 是声明中的名字。`argument.event` 给出回调类型。鼠标事件包含相对坐标 `x` 和 `y`，滚动另含逻辑像素 `delta_x`、`delta_y`。键盘事件含 `key`、`held` 和修饰键。`next_frame` 每个显示中的有效画面最多派发一次，移动、滚动和帧回调在忙时可能合并或跳过。提交正文和运行外部命令仍需明确的用户操作。自绘示例用鼠标或 F2 显示回调状态。用户改绑 `Canvas.interaction.keys` 后，`action` 仍为声明名，`key` 和修饰键对应实际按下的键。重叠区域优先派发声明的 `mouse_down`，没有该回调时才派发旧式 `hits` 按钮。独立的 `mouse_up` 仍按松开处命中。
- 路径的 `style` 可选择填充规则或指定描边的线宽、起止端点、转角、尖角限制与曲线误差。旧的 `stroke` 字段仍可指定默认描边的宽度。`Group` 支持裁剪、批次、相对或绝对偏移和嵌套透明度。位图和彩色字形沿用 GPUI 的元素透明度。
- `Draw::Text.layout` 可指定对齐、对齐宽度和最多绘制的行数。系统文字、单字形及其测量共用 `font_options`，可指定字重、倾斜、OpenType 特性和回退字体。SVG 支持围绕中心的缩放和旋转，也可指定 `[a,b,c,d,tx,ty]` 仿射变换。旋转用弧度，平移用逻辑像素。
- 单行文字需要控制下划线时，使用 `Draw::ShapedLine`（JSON `op: "shaped_line"`）。沿用现有的 `ui-2026-11-12-1` 实验契约。收到 `Input.viewport.shaped_line == true` 后才提交；视口未到达或字段为假时，使用 `Draw::Text` 绘制普通文字。新画面可使用视口的 `id`，并在收到 `Layout` 时按新尺寸重绘。
- `Viewport.appearance` 提供编辑器语言、默认字号、界面缩放和主题色。新宿主还提供 `base_font_size`、内置 `font`、当前 `theme` 及边框和错误色；旧宿主可省略它们。`font_size` 是乘过用户缩放后的逻辑像素字号，`Viewport.scale` 仍表示系统设备缩放。`Language::text` 按每条业务文案选择译文，缺译文时使用英文。字体名省略时使用编辑器默认字体。已打开的界面通过布局事件接收新外观，显式设置的局部字体和颜色仍由插件决定。
- 自带的 TTF、OTF 或 TTC 可用 `Draw::PackageText` 绘制。提供包内路径、字形所在的 face 编号、字号、单行文本和基线。`MeasureText` 的 `package_font` 选项使用同样的字体和布局，返回宽度、纵向尺寸和 UTF-8 字素位置。系统字体行和包内字体行可在同一个请求中测量。包内字体准备完成后只保留可绘制的轮廓。
- 当 `Viewport.apple_surface` 为真时，可以用 `Draw::AppleSurface` 提交包内的全范围 NV12 数据。文件由紧密排列的 Y 行和交错 CbCr 行组成，宽高均为 2 至 2048 范围内的偶数。宿主创建 IOSurface 支持的 CoreVideo 缓冲区，再交给原生 GPUI。其他平台可用 `Draw::Image` 提供同一内容的位图版本。[Apple CoreVideo 像素缓冲区](https://developer.apple.com/documentation/corevideo/cvpixelbuffer?language=objc)

### 单行文字的下划线

`ShapedLine` 接受 `origin`、`text`、`size`、`line_height`、`runs`，以及可选的 `layout`（对齐方式和对齐宽度）。单行最多 512 个 UTF-8 字节和 16 个样式段。先给 `runs` 中需要下划线的文字段设置 `underline`，再用可选的 `underlines` 指定调整规则。

```json
{
  "op": "shaped_line",
  "origin": [12, 8],
  "text": "中A",
  "size": 15,
  "line_height": 22,
  "runs": [{"length": 4, "color": 4294967295, "underline": {"thickness": 1}}],
  "underlines": [{"range": [0, 4], "style": {"thickness": 2, "wavy": true}, "exclusions": [[6, 9]]}],
  "underline_tag": 17
}
```

`range` 使用原文字的 UTF-8 字节偏移，右端点不包含在内。每条规则匹配 GPUI 排版后生成的整个下划线段，相同样式可能合并成一段。可用 `skip: true` 跳过这一段，或用 `style` 改变线宽、颜色和波浪样式。替换样式时省略 `color` 会保留原色。`exclusions` 从这一段下划线的起点向右量，以逻辑像素留出空白。每行最多 16 条按字节范围排序的互不重叠规则，每条最多 16 个留空区间。

需要坐标时，同时填写 `underline_tag` 和 `Canvas.interaction.next_frame`。每幅画面（含所有嵌套组）可填写最多 16 个互不重复的标签。宿主在实际绘制后通过 `PluginEvent::Ui` 发送 `argument.underlines`，其内容可解码成 `Vec<LineUnderlines>`。每个标签附带原生的 `range`、相对画布的 `origin`、`width`、`thickness`、`color` 和 `wavy`，坐标包含组偏移，颜色是 0 至 1 的 RGBA。数据取自样式覆盖、裁剪和设备像素对齐之前。根据坐标补画的内容放在下一幅画面里。同一画面最多回调一次，宿主忙时可跳过回调。仍需获取坐标时，在当前视口提交一幅新画面再次请求。

## 当前测试范围

Windows 已用原生 GPUI 路径对照验证描边与填充，也用实际安装的 WASM 和包内字体验证了测量、轮廓准备和项目关闭后的释放。Apple 端还需实际显示验证。语言结果与格式化使用有界的打开文档快照。`ReadProjectText` 单文件上限为 120 KiB。JS 规则的分段读取仍支持更大的文件。

启用 Vim 时，编辑器提供 `:complete`、`:diagnose`、`:outline`、`:fold`、`:plugin <命令 ID>`、`:format`、`:formatcancel` 和 `:undo-plugin`。视觉选区进入 `:format` 时，宿主会保留选区并检查结果。保存时格式化在设置里开启，按 Apply 生效。

[编辑组示例](examples/edit-group.rs)为每个打开的文档返回带打开实例和版本的 `DocumentEdits`。用户确认后可用 `:undo-plugin` 撤销本项目最近的插件编辑组，也可通过宿主命令 `workspace.undo_group` 与 `workspace.redo_group` 指定 `kind = "plugin"`。若成员被关闭、修改或保存，整组操作停止。撤销只还原缓冲区内容，插件引发的外部副作用仍然保留。

## 原生工具

工具需要 `run_tool` 权限，下载额外需要 `network`。运行本机工具还需要[项目信任](../../docs/guide/plugins.md#项目信任)。可右击项目标签，选择「管理项目信任」查看当前授权。工具使用编辑器当前的系统权限。

```toml
[settings.helper-path]
title = "Existing helper path"
default = ""

[tools.helper]
path_setting = "helper-path"

[tools.helper.downloads.windows-x86_64]
url = "https://example.org/helper.zip"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
executable = "bin/helper.exe"
```

本机程序路径字段可以额外声明 `executable = { name = "git", version_args = ["--version"], version_prefix = "git version " }`。该元数据写在对应 `[settings.git-path]` 下，字段仍是普通字符串，且必须有 `[tools.git] path_setting = "git-path"` 及 `run_tool` 权限。原生设置提供内置文件浏览器和单次识别按钮；识别搜索当前 PATH，以及 Windows 上 Git 的常见安装位置，不下载、不定时扫描。选择后的版本检查只更新草稿；Apply 再次异步验证，失败保留已保存配置，取消按现有设置事务恢复打开时的配置。版本检查要求成功退出、匹配输出前缀、输出不超过 16 KiB，并限制单个程序运行时间为五秒。普通字符串字段省略此元数据，保留原有输入行为。

填写实际 ZIP 的 SHA-256。平台键为操作系统与架构，例如 `windows-x86_64`。用户指定的已有工具路径优先，其次是工具声明的随包 `executable`，最后选择当前平台的下载项。宿主调用系统 HTTPS 下载程序，校验并解包到编辑器配置目录。同一 SHA-256 可以复用缓存。ZIP 上限为 128 MiB。下载缓存的软额度为 512 MiB 或 32 个归档，超出时优先清理最久未使用的闲置归档。工具启动和运行期间保留整份归档及其依赖。

一次性命令通过 `RunTool` 提交。宿主保存执行记录，插件详情的 **External operations** 可查看最近的工具和文件操作结果。中断后无法确认的记录显示为「结果待确认」。工具退出码只描述进程结果，外部副作用需要按对应业务核对。

可从快照安全重建的工具可以在 `[tools.helper]` 内声明 `background = { args = ["--nanobug-stdio"] }`。插件在用户命令中发送 `StartBackgroundTool`。工具逐行从标准输入读取 JSON 格式的 `ToolSnapshot`，处理后向标准输出写一条 `ToolSnapshotReply`。每条回复必须带上对应的 `revision`，可以附带少量可重建的 `result`。日志应使用标准错误流。

宿主向持有 `read_document` 权限的服务发送该项目的当前正文，包括未保存的修改。单次同步最多 16 份文档和 120 KiB 文本，`omitted_documents` 指示未送出的快照数量。插件用 `BackgroundToolStatus` 取得当前状态和仍有效的结果。工具必须先确认一次快照才会自动恢复，恢复时只发送最新快照。Windows 发现进程持续超出 384 MiB 私有内存时会先通过 `discard_rebuildable_cache` 请求释放可重建缓存，再暂停超额服务。用户可以从模块状态发起重试。

语法高亮：调用 Service::HighlightSyntax，使用 syntax::SyntaxRequest / SyntaxResponse。无需打开普通编辑文档或启动 LSP；原生 TextDocument 通过 path/filetype 自动接入。示例 examples/syntax-client.rs，完整契约见 ../../docs/architecture/syntax.md。

Negotiated Canvas publishers can register `ui::canvas_content(&canvas)` under a `ResourceKind::Canvas` reference and bind it to `NodeKind::Canvas` / `ResourceSlot::Content`. One complete Canvas owns the native region; package assets and hit targets are prepared asynchronously and accepted atomically. Rebinding unchanged references reuses prepared assets. Observe `Presented` only for actual paint; `Accepted` does not mean pixels have been drawn. See `examples/ui-canvas.rs` for resource replacement and property-only reuse. Encoded scenes are limited to 8 MiB; failed preparation retains the prior scene. Use current viewport and guard versions so delayed work cannot replace a resized view.

`ui-update-1` 的显式打开文件行为使用 `Output.open_file: Option<String>`，传入来源项目内路径。它独立于 `Output.ui`；即使 PanelPublisher 正等待 Accepted 或 Busy/Ready，也应在最初用户调用中返回该业务字段。控制回执、后台刷新和维护回调没有文件导航权限。不要将新协议的导航放进可合并的 `Panel.open_file`，该旧字段只供旧协议兼容。
## 程序检测与保存后执行

[原生工具契约](src/native_tools.rs)允许在可执行文件设置中声明 `windows_search = { directories = ["Example/bin"] }`。用户主动检测时，在 PATH 后查找系统和用户安装位置中的相对目录。路径不得包含绝对路径或上级目录。

```toml
[tools.helper.repository]
marker = ".example"
missing_marker = "缺少工作区标记"
save_failure = "文档保存失败，已取消操作。"
```

`marker` 必须是单个文件或目录名。宿主校验根目录归属和标记，确认全部相关文档保存成功后才启动工具。插件接收声明的失败信息，负责业务处理。


`Service::RunRepositoryTool { root, tool, args, stdin, operation_id_field }` saves dirty documents in the calling project's repository before starting the declared tool. It requires `ChangeFiles`, normal `RunTool` permission and project execution authorization. The host rejects a repository outside the owning project ancestry, unnamed dirty documents, external save conflicts, retired owners and duplicate acknowledgements. Other projects are not saved.

The JSON Pointer `operation_id_field` must address an existing string in `stdin`. The host replaces it with a unique invocation ID; callers can use it for durable at-most-once operation records. A failed save returns a normal failed service result and never starts the tool. The immutable request stays attached to its original project when tabs change or its panel is hidden. The Git helper additionally checks repository/common-directory, HEAD, branch and selected ref versions under its common-directory write lock. Restart probes actual repository state; it never resubmits this queue.
