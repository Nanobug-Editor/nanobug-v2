# 插件宿主与隔离运行时

公共接口位于 `plugins/sdk`。`crates/nanobug/src/plugins` 负责授权、安装、状态和服务调度，`plugins/runtime` 隔离执行插件和解析任务。两者通过独立的 `plugins/wire` 通信，内部请求、应答、计时和协议版本只在宿主与运行时之间使用。开发插件无需依赖内部通信库。执行 `cargo test --test plugin_boundaries` 可检查已知专属字段、类型和依赖是否重新进入公共代码。`experiments/plugin-probe` 及其 `wire` crate 保留实验探针用途。保持这些边界，不把原生窗口状态放入插件引擎，也不让共用文件操作承担某个窗口的导航和提示逻辑。

## 安装、激活与卸载

宿主校验安装包、清单、授权和项目范围。规则脚本只判断适用条件并选择模块。业务模块在运行时执行，工具由宿主检查声明、权限和项目信任后启动。项目关闭时停止相应的请求，迟到消息通过项目、实例和运行代次过滤。重新启用时由会话重新发布有效视图。

- [引擎](../../crates/nanobug/src/plugins/session/engine/)处理安装、热重载、运行实例、调用和资源释放。
- [工作区适配](../../crates/nanobug/src/grid/workspace/plugins/)把窗口上下文和用户动作转交会话。
- [运行时](../../plugins/runtime/)隔离执行。公开能力与示例以 [SDK](../../plugins/sdk/README.md) 为准。

## 视图和工具

宿主的[视图策略](../../crates/nanobug/src/view.rs)统一处理普通编辑、只读预览、内嵌面板、差异和合并的能力协商。[SDK 视图契约](../../plugins/sdk/src/view.rs)定义上下文、请求和授权结果。内置功能在布局和绘制前查询策略，插件通过[模块声明](../../plugins/sdk/README.md#视图上下文与能力协商)参与。调用方与提供方通过宿主通信，新增文件查看器无需修改比较功能或 Git 插件。

[文件状态服务](../../crates/nanobug/src/plugins/session/engine/file_status.rs)根据插件订阅的磁盘变化异步更新项目快照。文件管理器和编辑器标题只查询已发布的快照。插件面板的文件行可以单独指定历史状态。配色由 [GridFileRow](../ui_components/grid_file_row.md) 统一处理。

插件公共契约位于 `plugins/sdk/`。普通文档共享 `MAX_DOCUMENT_BYTES` 字节上限，宿主与运行时的增量传输位于 `plugins/wire/src/document.rs`。旧包匹配归入 `crates/nanobug/src/plugins/profiles/archive.rs`，兼容字段在 `plugins/runtime/src/wasm.rs` 的输入边界处理。`plugins/sdk/src/language/adapter.rs` 定义诊断和格式化回调，`crates/nanobug/src/plugins/tools/lsp/protocol.rs` 管理诊断续发，`crates/nanobug/src/plugins/tools/language/resolver.rs` 管理受限配置读取和固定参数选择。插件自行解释项目配置。详见[语言插件接口](../plugins/language_profiles.md)。

插件包内说明文档由 `crates/nanobug/src/plugins/package/readme.rs` 识别和选择，`pack.rs` 与开发热重载共用文档收集逻辑。命令行入口位于 `crates/nanobug/src/app/plugin_pack.rs`。插件窗口的 `inspector/summary.rs` 绘制右栏顶部信息并计算按钮点击区域，`inspector/overview.rs` 复用编辑器 `MarkdownSnippet` 测量、缓存和绘制 README，`inspector/render.rs` 绘制页签、滚动条和列表。`rows/modules.rs` 管理信息页的模块折叠与异常行，`commands.rs` 保留命令菜单和返回位置。`manager_browser.rs` 将窗口的操作交给工作区和会话。`crates/nanobug/src/grid/workspace/plugins/readme_syntax.rs` 为当前概览异步请求 Markdown 语法数据，切换文档或语言插件配置时丢弃旧结果。

Git 历史调查入口的宿主上下文捕获位于 `crates/nanobug/src/grid/workspace/plugins/command_context.rs`，只负责权限、项目与当前文档/资源管理器路径，不包含 Git 业务查询。版本绑定的行旁注释位于 `crates/nanobug/src/grid/windows/editor/line_annotations.rs`，复用编辑器物理行、软换行和可见区绘制；Session 在 `document_binding.rs` 校验并发布注释，插件提供行归属数据。契约与限额见 [原生插件组合面板](../ui_components/native_panel.md)。

`plugins/sdk/src/profiles.rs` 定义[语言配置和标准输入输出语言服务接口](../plugins/language_profiles.md)。各插件在包内提供配置和语言规则。以 SQL 为例，同级 `nanobug-sql-plugin` 的 `nanobug-plugin.toml` 声明方言和后端，`sql.scm` 声明语法角色，`src/format.rs` 实现离线格式化。同级 `nanobug-rust-plugin/src/adapter.rs`、`nanobug-vue-plugin/src/adapter.rs` 和 `nanobug-language-plugins/support/src/typescript.rs` 实现各自的协议转换。每个语言插件的 `queries/` 提供查询和上下文角色，嵌入语法片段由插件共享库随包编译。插件在 `[[languages]]` 声明后缀、别名、注释、解释器、文法和扩展高亮角色。`crates/syntax/src/registry.rs` 将生效的声明与离线默认值合并，供 Vim、编辑窗口、Markdown 代码块及预览使用。`crates/nanobug/src/plugins/session/engine/syntax/parsers.rs` 核验包内文法文件并维护工作进程的加载状态。`plugins/runtime/src/syntax/` 在隔离进程中解析文本，接受插件的 Tree-sitter WASM 文法。`plugins/bundled/languages/` 是独立编译的离线语言包，保留内置文法和未安装插件时的基础行为。`plugins/languages/` 保存离线数据、旧包的冻结声明、兼容查询和隔离模块。

`plugins/sdk/src/native_tools.rs` 定义程序搜索目录和保存后执行工具的契约。Git 插件在自己的清单中声明候选目录、仓库标记和失败提示。宿主通过 `crates/nanobug/src/plugins/session/engine/repository_tool.rs` 检查授权、所属项目和保存结果，操作的具体语义由插件的 helper 处理。

宿主固定的文件状态查询不写入操作回执。由插件提交的工具请求即使使用相同参数，也走记录路径。关注执行中断时，应区分尚未启动、已退出、结果尚未交付等状态。

## 开发与验证

见[插件开发指南](../plugins/overview.md)、[界面发布](ui_update.md)和[跨进程验证](../development/testing.md#插件与原生窗口)。
