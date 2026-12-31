# 源码组织

仓库根目录是 Cargo 虚拟工作区。[根清单](../../Cargo.toml) 统一管理工作区成员、构建配置和依赖补丁。[主程序包](../../crates/nanobug/) 包含可执行程序、同名库、构建脚本、集成测试和示例。共享资源 `assets/`、插件 `plugins/`、`Cargo.lock` 和打包脚本留在仓库根目录。

## 模块边界

依赖方向为 `app → grid::workspace → grid::windows + grid::render`。窗口使用 `vim`、`document`、`filesystem`、插件会话模型和通用 `ui` 能力。`vim` 返回保存、打开、关闭等动作，由工作区执行；它不依赖 GPUI 或网格窗口。`document` 不依赖 Vim，`filesystem` 不依赖任何窗口，文件选择器和文件管理器分别管理自己的交互状态并复用目录读取与文件搬移。通用 `ui` 和 `grid::render` 不反向依赖具体窗口或工作区。

| 需求 | 从这里开始 | 维护责任 |
| --- | --- | --- |
| 应用入口、系统集成 | [app](../../crates/nanobug/src/app/) | 打开项目、窗口和平台生命周期 |
| 多窗格协调 | [workspace](../../crates/nanobug/src/grid/workspace/) | 路由输入、焦点、布局和跨窗口事务 |
| 单窗口行为 | [windows](../../crates/nanobug/src/grid/windows/) | 保存局部状态，处理输入、布局和绘制 |
| 网格绘制 | [render](../../crates/nanobug/src/grid/render/) · [通用组件](../ui_components/README.md) | 复用几何、测量、命中和绘制 |
| 文本与命令 | [document](../../crates/document/) · [vim](../../crates/vim/) | 文档拥有文本及版本，Vim 拥有模式与命令 |
| 文件操作 | [filesystem](../../crates/filesystem/) · [file_history](../../crates/file_history/) | 统一路径、搬移、变更观察与历史持久化 |
| 宿主与插件交互 | [宿主](../../crates/nanobug/src/plugins/) · [SDK](../../plugins/sdk/) · [运行时](../../plugins/runtime/) | 权限、契约和隔离执行各自独立 |
| 界面发布 | [ui_model](../../crates/ui_model/) · [宿主适配](../../crates/nanobug/src/ui/update/) | 共享展示模型不依赖具体窗口 |

启动时，`app` 通过 `grid::PluginStartup` 把插件会话选项、启动跟踪和可选的 `plugin-probe` 配置一起交给 `Workspace::new`。工作区按启动选项决定数据隔离范围，再初始化插件协调器。

新增网格窗口放在 `grid/windows/<功能>/`，其状态、输入、视图和专属辅助代码放在一起；实际复用的能力再提升到相应公共模块。模块入口只导出调用方需要的类型与操作，网格内部可见性限制在 `pub(in crate::grid)`，窗口内部字段尽量私有，不通过 `#[path]` 绕过目录结构。局部测试随功能放置，窗口协作测试在 `grid/windows/tests.rs`，原生插件适配测试随 `workspace/plugins` 放置，跨库行为测试在 `crates/nanobug/tests/`；绘制缓存不持有可编辑文档副本。

## 共享操作

主程序包 `nanobug` 负责启动、窗口、插件宿主与跨模块协调。`crates/` 下的其他库通过 Cargo 路径依赖相互调用，均不依赖主程序包或 GPUI。`crates/nanobug/src/lib.rs` 重新导出这些库的宿主接口，原有的 `nanobug::document`、`nanobug::vim` 等路径继续可用。通用控件及绘制逻辑留在 `crates/nanobug/src/ui/components/`。

- `vim` 使用 `document` 编辑文本。文档库负责内容、视图、标记和撤销，Vim 命令与文档的联动测试放在 `crates/vim/tests/`。
- `filesystem` 通过 `TransferHistory` 在文件操作前准备备份，成功后提交记录。`file_history` 实现该接口，宿主的 `nanobug::filesystem::FileTransfers` 使用这份持久化实现。
- 窗口标题、提示、列表和复制路径统一调用 `nanobug::filesystem::display_path(&path)`。插件可用 [`nanobug_plugin_sdk::files::display_path`](../../plugins/sdk/README.md#显示文件路径)。两者复用 [同一份格式化逻辑](../../crates/ui_model/src/path.rs)，无需访问磁盘。文件读写、协议传输和持久化保留原路径，比较路径时使用 `normalized_path`。
- 在仓库根目录运行 `cargo run --locked` 启动编辑器。`cargo test` 默认覆盖 `crates/` 下的所有包。用 `cargo test -p nanobug` 单测主程序包，用 `cargo test -p nanobug-vim` 单测 Vim，或用 `cargo test --workspace` 同时验证 SDK、插件运行时及其他工作区成员。

`crates/nanobug/src/software_update/` 负责正式版查询、包校验和更新交接。`PackageStrategy` 以当前版本和发行方式选择附件，并将已校验的包准备成可安装内容；当前只启用 `FullPackage`。将来差分策略可在临时目录内根据原文件合成新版本，复用相同的安装和回滚流程。`grid/workspace/software_update.rs` 管理菜单状态和后台任务。只有独立的 `CloseTarget::Update` 获准关闭后，`app` 才会向更新进程传递重启参数。

内置快捷键在 `crates/shortcuts/src/` 按输入场景注册。新增命令时，在对应场景的 `commands!` 中声明动作名、按键和说明翻译键，在按键处理器中匹配生成的同名常量，并补齐中英文说明。同一行内的按键按说明顺序用斜杠合并。新增模式时将其 `GROUPS` 加入对应的 `TABLES`。固定多键序列用 `sequence!` 组合已有按键，次数、文本对象等语法仍由 Vim 解析。示例在 `crates/shortcuts/src/examples.rs` 引用同一批常量。帮助直接读取这些分组、Vim 前缀表、窗口命令表及当前映射和插件绑定，Leader 组合留在前缀菜单中。

普通文本文档、历史恢复与文件观察共用 `filesystem::MAX_TEXT_FILE_BYTES` 的完整文件上限。Markdown 即时布局与后台布局从同一份布局键计算文本列、字号和边距。发布快照、命中检测与绘制共用不可变的 `Arc<PreviewLayout>`。大 Markdown 的全文导航索引由 `editor/markdown/preparation.rs` 在后台测量，`editor/markdown/render/viewport.rs` 只为视口准备原生字形；`publication.rs` 提交页面资源并阻止相同失败布局反复发布。`editor/wrap/incremental.rs` 维护单次文本替换的物理行区间，复用未变化的软换行行，并在拆行/合并行后平移后缀行号。

## 如何选择修改位置

- 增加窗口时先看[窗口生命周期](workspace.md)，通用交互优先复用[组件目录](../ui_components/README.md)。
- [本地文件历史](file_history.md)由 `file_history` 管理操作、文件身份、比较基准与清理。文档提供保存、草稿和批量编辑前的内容。宿主 [file_history 工作区](../../crates/nanobug/src/grid/workspace/file_history/) 调度后台查询与恢复，协调编辑事务和磁盘校验。[历史窗口](../../crates/nanobug/src/grid/windows/file_history/) 管理筛选、勾选、比较、确认和原生面板布局，设置窗口通过工作区请求用量与清理预估。
- 接入新文件消费者时使用[文件监听](file_watch.md)。需要可恢复的磁盘版本时再接入[历史存储](file_history.md)。
- 新插件能力先核对[插件系统](plugin_system.md)和[公开 SDK](../../plugins/sdk/README.md)。领域规则留在插件，宿主负责通用权限、资源和版本。
- 构建、测试和平台升级见[构建指南](../development/building.md)与[验证入口](../development/testing.md)。
