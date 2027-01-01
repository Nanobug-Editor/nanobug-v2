# 插件宿主与隔离运行时

用户触发的文件导航由 [Session](../../crates/nanobug/src/plugins/session/engine/navigation.rs) 按运行代次、项目和调用编号排队。只有通过发布校验的面板可以补充导航请求。[工作区](../../crates/nanobug/src/grid/workspace/plugins/navigation.rs) 等待原项目可用。`file.open` 的后台可用性和审查查询只检查会话快照中的项目、实例代次、请求令牌、`ReadProject` 和原请求的路径。实际[执行文件导航](../../crates/nanobug/src/grid/workspace/file_commands/navigation.rs)时再次检查这些条件，并从磁盘重新解析路径，确认仍指向项目内原路径的普通文件。

打开成功才关闭原面板，失败时保留原视图并提示。挂接的面板和会话当前发布都须匹配原实例与发布版本，同一个实例后来发布的面板不会被旧回执关闭或写入错误。打开项目和文件都保留本次请求的命令权限，没有脚本权限时 `BufEnter`、`BufReadPost` 不会以用户身份执行。重绘不执行文件操作。

[工作区请求](../../crates/nanobug/src/grid/workspace/plugins/workspace_request.rs)保留用户动作或其有效续调的项目、模块和代次。监督线程检查 `ReadProject`，使用绝对路径打开已创建的项目还需 `ChangeFiles`。工作区只给该请求一次内部 `plugins.choose_directory` 或 `project.open` 调用，执行时再核对当前项目、运行实例和路径。取消选择返回空路径。实例退出或授权撤回时仅关闭该请求的目录选择器。监督线程为最多 16 个存活请求各保留一个回执位置，与用户操作和通知共用有序队列。

[活动栏](../../crates/nanobug/src/grid/workspace/plugins/command_context.rs)只为第一次点击启动插件命令。重复请求独立检查权限并等待同一结果，不能取走原调用的返回值。命令回执只携带本次调用实际发布的面板标识、运行代次和宿主帧版本。工作区在回执成功后按标识和代次附着对应面板，允许同一面板更新到较新帧。纯数据结果、取消或失效调用都不会让后续后台发布的面板夺取焦点。

对已协商 `ui-update-1` 的实例，[命令派发](../../crates/nanobug/src/plugins/session/engine/commands.rs)会等该实例先前的调用及发布回执处理完，再交付来自交互入口的注册命令。这样快速关闭再重开时，重开命令可以直接返回自己的面板回执。每个插件包最多保留 16 个等待项，等待时间计入原有的 10 秒期限。宿主继续处理其他实例和控制事件，派发前复核项目、文档版本、配置代次、注册和权限。取消、超时、卸载或替换实例都会结束对应的等待。

旧式单行插件输入由 [`surface.submit` 和 `surface.close`](../../crates/nanobug/src/grid/workspace/plugins/surface_commands.rs) 接收提交和关闭。提交要求当前项目、输入焦点、已绘制且仍有效的场景和空预编辑缓冲区。`SurfaceAction` 与 `CanvasAction` 同时携带运行代次和帧号，防止重启后的新场景重复使用旧帧号。视口变化后只接受匹配当前布局的回调。[画布交互](../../crates/nanobug/src/grid/workspace/plugins/surface_commands/canvas.rs)在获得焦点时注册 `surface.control.*`，释放焦点时移除。旧按钮通过 `surface.activate` 使用实际点击位置，调用者不能提供坐标或回调参数。移动、滚轮、绘制和下划线通知沿用原始事件通道。

公共接口位于 `plugins/sdk`。`crates/nanobug/src/plugins` 负责授权、安装、状态和服务调度，`plugins/runtime` 隔离执行插件和解析任务。两者通过独立的 `plugins/wire` 通信，内部请求、应答、计时和协议版本只在宿主与运行时之间使用。开发插件无需依赖内部通信库。执行 `cargo test --test plugin_boundaries` 可检查已知专属字段、类型和依赖是否重新进入公共代码。`experiments/plugin-probe` 及其 `wire` crate 保留实验探针用途。保持这些边界，不把原生窗口状态放入插件引擎，也不让共用文件操作承担某个窗口的导航和提示逻辑。

## 安装、激活与卸载

[会话队列](../../crates/nanobug/src/plugins/session/delivery.rs)分别为用户操作、普通完成通知、文件完成通知和工作区请求回执保留 64、32、16、16 个位置。所有消息按进入队列的次序处理。连续有效的画布尺寸更新只替换队尾尚未取出的同一项目、同一模块、同一运行代次下较旧的视口，按最后一次更新的位置排列。常规操作、通知、回执和无效尺寸都会阻止跨项合并。没有可替换项时，队列满会明确拒绝新操作，调用方保留输入。

[插件管理器](../../crates/nanobug/src/grid/workspace/plugins/manager_commands.rs)按当前行解析设置、规则、开发构建、运行时采样、操作记录和清理命令。`plugins.activate` 和 `plugins.finish_input` 沿用原调用权限，各项写入分别授权。[监督线程](../../crates/nanobug/src/plugins/session/engine/installation/management.rs)在发布匹配的会话视图后回复。草稿和比较页绑定包摘要、配置范围及修订，应用配置时再次核对磁盘上安装的版本。历史记录读取等待工具和文件两份结果，自动刷新可接续同一插件尚未完成的请求。

[管理命令](../../crates/nanobug/src/grid/workspace/plugins/manager_commands/packages.rs)记录请求发起时的项目、管理窗口和所选插件。监督线程把这次操作的结果与提示一起放入 `PackageReceipt`，避免同一轮发布的其他操作覆盖提示。工作区先收集已就绪的回执，再读取会话快照，保证处理回执时已能看到相应变更。只有原窗口仍在显示该插件时才恢复输入、返回比较前的行或发布[右上角提示](../ui_components/grid_toast.md)。具体失败原因已显示时，同一请求的外层命令不再重复弹出通用错误。

凭据输入不进入普通键表和命令参数。保存或删除单槽时复核声明、授权和包摘要。卸载保留数据，清理前确认本地设置与凭据的勾选范围。[安装仓库](../../crates/nanobug/src/plugins/package.rs)在清理期间锁定安装和保留信息索引，确认插件仍未重装。凭据库在独立线程处理，删除结果回到会话后再结束命令。

宿主校验安装包、清单、授权和项目范围。规则脚本只判断适用条件并选择模块。业务模块在运行时执行，工具由宿主检查声明、权限和项目信任后启动。项目关闭时停止相应的请求，迟到消息通过项目、实例和运行代次过滤。重新启用时由会话重新发布有效视图。

[激活规则](../../crates/nanobug/src/plugins/session/rules.rs)发布新判断前，在后台复核本次执行实际读取的依赖。对于成功返回目录项的 `host.list`，[宿主查询](../../crates/nanobug/src/plugins/query.rs)沿用项目读取授权和禁止跟随链接的路径检查，再次枚举同一目录，比较排序后的名称和 `complete` 标志。两次均按最多 1024 项、256 KiB 名称编码预算和本次规则期限截断。即使目录时间戳没有变化，列表不一致也会使本次判断失效并触发重算。

发布后每 350 毫秒安排一次文件依赖检查，通常只核对已列出目录的路径和元数据。每条规则距上次复核满 30 秒后，下一次后台检查会按发布时的限制重新列出它实际读取的目录，核对名称和 `complete`。即使改名后目录时间戳完全相同，结果变化也会触发规则重算。队列繁忙时顺延。复核不递归遍历项目，也不读取目录中文件的正文。只修改同名文件的内容不改变 `host.list` 的结果。

- [引擎](../../crates/nanobug/src/plugins/session/engine/)处理安装、热重载、运行实例、调用和资源释放。
- [工作区适配](../../crates/nanobug/src/grid/workspace/plugins/)把窗口上下文和用户动作转交会话。
- [运行时](../../plugins/runtime/)隔离执行。公开能力与示例以 [SDK](../../plugins/sdk/README.md) 为准。

## 命令注册和调用

[清单校验](../../crates/nanobug/src/plugins/package/commands.rs)与运行实例的动态注册复用[模块命令契约](../../plugins/sdk/README.md#模块命令)。宿主在打开实例时通过内部协议协商 `commands-1`。旧清单仍贡献用户操作，不能以此调用宿主命令。宿主和运行时必须一起更新。

[会话](../../crates/nanobug/src/plugins/session/commands.rs)按插件命名空间、项目、模块、安装摘要、实际授权、运行代次、实例和注册序号绑定声明。稳定 ID 不包含运行代次。[实例管理](../../crates/nanobug/src/plugins/session/engine/commands/registration.rs)在关闭时清理动态注册，同名重注册后旧快照仍然失效。[工作区](../../crates/nanobug/src/grid/workspace/plugins/commands.rs)将活动项目的就绪声明发布到同一份命令注册表。键盘、菜单、活动栏、`:plugin` 和带参数的命令入口都经注册表检查。短名歧义时使用完整 ID。

[宿主引擎](../../crates/nanobug/src/plugins/session/engine/commands.rs)保存等待结果的调用。插件只指定目标和参数。工作区核对来源实例、活动项目与文档，再按原调用链和已授予权限的交集执行。非公开的本地命令使用 `Visibility::Workspace`，允许宿主或所属插件按来源规则调用。只有 `Visibility::Public` 能跨插件使用，仍需合适的来源和权限。工作区不转交受保护参数或返回值。引擎在调用和回传时复查实例身份与取消状态，超时或过期的结果不会提交给替代实例。每个调用最多等待 16 次命令请求，宿主同时最多保留 16 个待完成请求。

[插件默认键和方案](../plugins/keymaps.md)以会话发布的命令、项目和实例为准。工作区在注册变化时重新发布默认键和主动选择的方案。布尔上下文与实例一同释放，解析按键只读本机快照。活动栏按钮由宿主生成 `activity.activate` 的受信绑定，普通插件包无权为宿主命令设置默认键。再次选择正在打开的面板会复用原请求，已打开的面板保留焦点和草稿。

[会话引擎](../../crates/nanobug/src/plugins/session/engine/commands/registration.rs)在读取安装索引时按清单键的持久顺序分配会话序号，后续加载只为新增或变更的默认键分配新序号。动态键使用同一计数器产生的注册序号，随实例或注册失效。工作区将就绪命令的序号交给[键表](../../crates/nanobug/src/grid/workspace/plugins/shortcuts/contributions.rs)，同键和 Leader 前缀冲突使用相同的顺序。切换项目或进入启动页不重排仍然存活的注册。

### 完成通知和保存检查

[命令订阅](../../crates/nanobug/src/plugins/session/command_events.rs)在分派时确定当前项目的订阅者。执行对象只在终态通知一次，宿主不转发参数、返回值和错误内容。只有公开且无敏感参数或结果的命令可被观察。宿主排除发布者、调用链上的插件，跨插件还要复查协作权限。[投递时](../../crates/nanobug/src/plugins/session/engine/commands/subscriptions.rs)再次校验运行代次、模块、注册序号和实际授权。退订、关闭和换代会使尚未发送的旧通知失效。已发送的回调可以运行结束，宿主丢弃其输出。

引擎给每个插件包分别保留 32 个普通完成通知和 16 个文件类通知的待发位置，优先发文件类，同类按入队顺序发送。每包最多同时处理 4 个完成回调，并为常规调用保留容量。过载时只丢弃已满类别的新通知，插件日志按模块汇总丢弃数量。运行时不可用或回调超时也写日志。通知不阻塞 UI，不重试。请求方仍以原命令回执为准。

[保存前检查](../../crates/nanobug/src/grid/workspace/plugins/save_hooks.rs)使用独立权限和每项独立的用户开关。保存准备完成后，在自动格式化和写盘前，工作区按顺序逐项等待。只有已授权的文档快照可以进入回调，只有决定可以返回保存管线。每次恢复都校验原文档版本和取消状态。无有效检查时沿用同步路径。接口、顺序和超时规则见 [SDK](../../plugins/sdk/README.md#模块命令)。

## 视图和工具

过期调用不应用业务结果。若原实例、运行代次和 UI 会话仍存活，宿主只返回一次 `UiReceipt::Stale`，以便发布者继续发送下一笔事务。新会话不会收到旧调用的回执。

原生复选框事件绑定到实际显示的帧、当前焦点和所选行。若后台提前发布了下一帧，[宿主入口](../../crates/nanobug/src/plugins/session/engine/ui_publication/checkbox.rs)验证两帧属于同一在役实例、面板和控件，文档、配置、布局、行版本、内容、勾选状态、回调和参数均未改变。新帧可以确认原来的本地焦点。若紧邻的 `on_select` 已经由宿主校验并发出，新帧也可以确认该请求的同一光标行。未绘制、跨行多选、目标已变或已有其他请求的事件不能跨帧执行。

在同一轮原生键盘输入中，带复选框的单选列表可以连续移动光标。[工作区](../../crates/nanobug/src/grid/workspace/plugins/native_panel/selection.rs)即时更新本地位置，只保留本轮末次单独的 `on_select`，离开当前项目、面板、焦点或原帧即丢弃。窗口通过现有行索引核对目标。若随后在同一行执行动作，且来源、代次、版本和参数完全一致，[会话](../../crates/nanobug/src/plugins/session/panel_input.rs)将选中报告和动作依序交给监督线程，分别校验，再处理新的后台回执。与激活、焦点、分页或按键绑定共用标识符的回调、独立的指针操作以及包含多个效果的按键仍按原顺序单独分派。

宿主的[视图策略](../../crates/nanobug/src/view.rs)统一处理普通编辑、只读预览、内嵌面板、差异和合并的能力协商。[SDK 视图契约](../../plugins/sdk/src/view.rs)定义上下文、请求和授权结果。内置功能在布局和绘制前查询策略，插件通过[模块声明](../../plugins/sdk/README.md#视图上下文与能力协商)参与。调用方与提供方通过宿主通信，新增文件查看器无需修改比较功能或 Git 插件。

[文件状态服务](../../crates/nanobug/src/plugins/session/engine/file_status.rs)根据插件订阅的磁盘变化异步更新项目快照。文件管理器和编辑器标题只查询已发布的快照。插件面板的文件行可以单独指定历史状态。配色由 [GridFileRow](../ui_components/grid_file_row.md) 统一处理。

插件公共契约位于 `plugins/sdk/`。普通文档共享 `MAX_DOCUMENT_BYTES` 字节上限，宿主与运行时的增量传输位于 `plugins/wire/src/document.rs`。旧包匹配归入 `crates/nanobug/src/plugins/profiles/archive.rs`，兼容字段在 `plugins/runtime/src/wasm.rs` 的输入边界处理。`plugins/sdk/src/language/adapter.rs` 定义诊断和格式化回调，`crates/nanobug/src/plugins/tools/lsp/protocol.rs` 管理诊断续发，`crates/nanobug/src/plugins/tools/language/resolver.rs` 管理受限配置读取和固定参数选择。插件自行解释项目配置。详见[语言插件接口](../plugins/language_profiles.md)。

插件包内说明文档由 `crates/nanobug/src/plugins/package/readme.rs` 识别和选择，`pack.rs` 与开发热重载共用文档收集逻辑。命令行入口位于 `crates/nanobug/src/app/plugin_pack.rs`。插件窗口的 `inspector/summary.rs` 绘制右栏顶部信息并计算按钮点击区域，`inspector/overview.rs` 复用编辑器 `MarkdownSnippet` 测量、缓存和绘制 README，`inspector/render.rs` 绘制页签、滚动条和列表。`rows/modules.rs` 管理信息页的模块折叠与异常行，`commands.rs` 保留命令菜单和返回位置。`manager_browser.rs` 将窗口的操作交给工作区和会话。`crates/nanobug/src/grid/workspace/plugins/readme_syntax.rs` 为当前概览异步请求 Markdown 语法数据，切换文档或语言插件配置时丢弃旧结果。

Git 历史调查入口的宿主上下文捕获位于 `crates/nanobug/src/grid/workspace/plugins/command_context.rs`，只负责权限、项目与当前文档/资源管理器路径，不包含 Git 业务查询。版本绑定的行旁注释位于 `crates/nanobug/src/grid/windows/editor/line_annotations.rs`，复用编辑器物理行、软换行和可见区绘制；Session 在 `document_binding.rs` 校验并发布注释，插件提供行归属数据。契约与限额见 [原生插件组合面板](../ui_components/native_panel.md)。

`plugins/sdk/src/profiles.rs` 定义[语言配置和标准输入输出语言服务接口](../plugins/language_profiles.md)。各插件在包内提供配置和语言规则。以 SQL 为例，同级 `nanobug-sql-plugin` 的 `nanobug-plugin.toml` 声明方言和后端，`sql.scm` 声明语法角色，`src/format.rs` 实现离线格式化。同级 `nanobug-rust-plugin/src/adapter.rs`、`nanobug-vue-plugin/src/adapter.rs` 和 `nanobug-language-plugins/support/src/typescript.rs` 实现各自的协议转换。每个语言插件的 `queries/` 提供查询和上下文角色，嵌入语法片段由插件共享库随包编译。插件在 `[[languages]]` 声明后缀、别名、注释、解释器、文法和扩展高亮角色。`crates/syntax/src/registry.rs` 将生效的声明与离线默认值合并，供 Vim、编辑窗口、Markdown 代码块及预览使用。`crates/nanobug/src/plugins/session/engine/syntax/parsers.rs` 核验包内文法文件并维护工作进程的加载状态。`plugins/runtime/src/syntax/` 在隔离进程中解析文本，接受插件的 Tree-sitter WASM 文法。`plugins/bundled/languages/` 是独立编译的离线语言包，保留内置文法和未安装插件时的基础行为。`plugins/languages/` 保存离线数据、旧包的冻结声明、兼容查询和隔离模块。

`plugins/sdk/src/native_tools.rs` 定义程序搜索目录和保存后执行工具的契约。Git 插件在自己的清单中声明候选目录、仓库标记和失败提示。宿主通过 [仓库工具请求](../../crates/nanobug/src/plugins/session/engine/repository_tool.rs) 检查授权、所属项目和保存结果，操作的具体语义由插件的 helper 处理。

每次[仓库保存](../../crates/nanobug/src/grid/workspace/plugins/repository_save.rs)只授权原项目、原仓库内的文档，切换项目不会转移授权。撤销项目信任会同时结束等待保存的工具请求。重新授权或提交同一项目的新请求后，旧请求的回执仍然无效。已完成的写入保留。

宿主固定的文件状态查询不写入操作回执。由插件提交的工具请求即使使用相同参数，也走记录路径。关注执行中断时，应区分尚未启动、已退出、结果尚未交付等状态。

## 开发与验证

见[插件开发指南](../plugins/overview.md)、[界面发布](ui_update.md)和[跨进程验证](../development/testing.md#插件与原生窗口)。
