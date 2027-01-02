# 源码组织

仓库根目录是 Cargo 虚拟工作区。[根清单](../../Cargo.toml) 统一管理工作区成员、构建配置和依赖补丁。[主程序包](../../crates/nanobug/) 包含可执行程序、同名库、构建脚本、集成测试和示例。共享资源 `assets/`、插件 `plugins/`、`Cargo.lock` 和打包脚本留在仓库根目录。

## 模块边界

依赖方向为 `app → grid::workspace → grid::windows + grid::render`。窗口使用 `vim`、`document`、`filesystem`、插件会话模型和通用 `ui` 能力。`vim` 返回保存、打开、关闭等动作，由工作区执行；它不依赖 GPUI 或网格窗口。`document` 不依赖 Vim，`filesystem` 不依赖任何窗口，文件选择器和文件管理器分别管理自己的交互状态并复用目录读取与文件搬移。通用 `ui` 和 `grid::render` 不反向依赖具体窗口或工作区。

| 需求 | 从这里开始 | 维护责任 |
| --- | --- | --- |
| 应用入口、系统集成 | [app](../../crates/nanobug/src/app/) | 打开项目、窗口和平台生命周期 |
| 宿主命令 | [commands](../../crates/commands/src/) · [宿主分域注册](../../crates/nanobug/src/grid/workspace/command_bus/) | 声明参数和结果、校验权限与目标、评估风险和保护敏感字段、跟踪异步完成 |
| 组合命令 | [组合模型与执行](../../crates/commands/src/composites/) · [共享条件](../../crates/conditions/src/) · [宿主调度](../../crates/nanobug/src/grid/workspace/command_bus/composites.rs) | 验证嵌套依赖与字段路径，按实际上下文执行各步，连接文档事务及回滚 |
| Vim 宏 | [寄存器与回放帧](../../crates/vim/src/replay.rs) · [宿主调度](../../crates/nanobug/src/grid/workspace/macros/) | Vim 保留录制事件、次数和点重复，工作区按当前键表执行，负责异步等待、授权、撤销组和中止 |
| 文件与会话 | [文件命令](../../crates/nanobug/src/grid/workspace/file_commands/) · [磁盘变更](../../crates/nanobug/src/grid/workspace/file_changes/) · [关闭确认](../../crates/nanobug/src/grid/workspace/editor_close/) | 捕获文档身份，协调导航、保存、格式化和关闭。重载复查观察版本与授权，详见[文档保存与关闭](workspace.md#文档保存与关闭) |
| 命令面板与快捷键提示 | [面板窗口](../../crates/nanobug/src/grid/windows/palette/) · [工作区调用与诊断](../../crates/nanobug/src/grid/workspace/palette/) · [有效键查询](../../crates/nanobug/src/grid/workspace/keymap/hints.rs) | 窗口持有筛选与滚动，宿主按原始焦点检查命令，诊断只查键表 |
| 多窗格协调 | [workspace](../../crates/nanobug/src/grid/workspace/) | 路由输入、焦点、布局和跨窗口事务 |
| 表单字段行 | [GridFormRow](../ui_components/grid_form_row.md) · [字符帧绘制](../../crates/nanobug/src/grid/render/components/form_row.rs) | 设置和快捷键相关页面共用标签、值与输入区的列范围。窗口提供插槽内容，持有选中行、草稿和校验规则。 |
| 确认按钮 | [GridConfirm](../ui_components/grid_confirm.md) · [布局与命中](../../crates/nanobug/src/ui/components/grid_confirm/layout.rs) · [字符帧绘制](../../crates/nanobug/src/grid/render/components.rs) | 组件按帧内行列放置按钮，用同一布局判断工作区坐标命中了哪个动作。窗口提供当前选项并校验可用性，工作区负责键鼠路由。 |
| 底部按键提示 | [GridKeyHints](../ui_components/grid_key_hints.md) · [布局](../../crates/nanobug/src/ui/components/grid_key_hints/layout.rs) · [字符帧绘制](../../crates/nanobug/src/grid/render/components.rs) | 工作区查询有效绑定，窗口提供操作优先顺序和解绑显示方式。组件累计实际字宽，绘制时按剩余列数保留完整提示。 |
| 网格文本框 | [字段命令](../../crates/nanobug/src/grid/workspace/input_fields.rs) · [GridTextField](../ui_components/grid_text_field.md) | 工作区声明按键、参数和来源限制，窗口持有草稿，组件执行按字素移动、选择与删除 |
| 受保护的弹窗答复 | [本地键鼠输入](../../crates/nanobug/src/grid/workspace/input_fields/protected.rs) · [只读候选](../../crates/nanobug/src/grid/workspace/input_fields/protected/hints.rs) · [命令补参与风险确认](../../crates/nanobug/src/grid/workspace/command_bus/prompt/controls.rs) · [凭据输入与审阅](../../crates/nanobug/src/grid/workspace/plugins/manager_commands/credentials.rs) | 独立保管按键前缀、计时器和本地请求标识。弹窗核对当前可选操作，只向提示层提供按键、操作名和等待时间。原请求负责校验目标、权限及敏感值 |
| 单窗口行为 | [windows](../../crates/nanobug/src/grid/windows/) | 保存局部状态，处理输入、布局和绘制 |
| 网格绘制 | [render](../../crates/nanobug/src/grid/render/) · [通用组件](../ui_components/README.md) | 复用几何、测量、命中和绘制 |
| 文本与命令 | [document](../../crates/document/) · [vim](../../crates/vim/) | 文档拥有文本及版本，Vim 拥有模式与命令 |
| 文件操作 | [filesystem](../../crates/filesystem/) · [file_history](../../crates/file_history/) | 统一路径、搬移、变更观察与历史持久化 |
| 启动页与应用窗口 | [启动页](../../crates/nanobug/src/grid/workspace/start_page/launcher.rs) · [窗口和退出](../../crates/nanobug/src/grid/workspace/app_commands.rs) · [更新](../../crates/nanobug/src/grid/workspace/software_update.rs) | 启动页保留所选项并把调用交给项目、选择器或设置。退出和重启等待文档关闭流程的答复 |
| 菜单与模态输入 | [菜单](../../crates/nanobug/src/grid/workspace/vim_menu/commands.rs) · [序列提示](../../crates/nanobug/src/grid/workspace/leader_hint/controls.rs) · [快捷键帮助](../../crates/nanobug/src/grid/workspace/shortcut_help.rs) · [设置](../../crates/nanobug/src/grid/workspace/settings/commands.rs) | 窗口负责局部状态及命中。工作区按顶层窗口、当前控件与有效绑定解析输入，详见[外壳和模态输入](workspace.md#外壳和模态输入) |
| 语言操作 | [补全与语言查询](../../crates/nanobug/src/grid/workspace/plugins/language/) · [格式化](../../crates/nanobug/src/grid/workspace/plugins/formatting.rs) · [定义详情](../../crates/nanobug/src/grid/workspace/plugins/hover/) · [诊断列表](../../crates/nanobug/src/grid/workspace/quickfix/) | 查询沿用原调用的权限和目标，语言插件会话提供结果，宿主核对文档版本、实例代次和授权。格式化和保存共用待处理任务，分别交付执行结果 |
| 预览操作 | [Markdown](../../crates/nanobug/src/grid/workspace/markdown/commands.rs) · [预览滚动](../../crates/nanobug/src/grid/workspace/preview_scroll.rs) · [文件视图](../../crates/nanobug/src/grid/workspace/plugins/file_surface.rs) | 预览在当前窗格校验已绘制的链接，定义详情和 Markdown 复用滚动目标换算。专属文件视图只接收宿主命令未消费的 SDK 输入事件 |
| 插件管理操作 | [工作区命令](../../crates/nanobug/src/grid/workspace/plugins/manager_commands.rs) · [包操作](../../crates/nanobug/src/plugins/session/engine/installation/management.rs) | 工作区维护请求和审核的对应关系。会话引擎校验目标版本，发布更新后的安装状态并交付结果 |
| 原生面板 | [窗口](../../crates/nanobug/src/grid/windows/native_panel/mod.rs) · [命令](../../crates/nanobug/src/grid/workspace/plugins/native_panel/commands.rs) · [声明的控件](../../crates/nanobug/src/grid/workspace/plugins/native_panel/controls.rs) · [编辑](../../crates/nanobug/src/grid/workspace/plugins/native_panel/editing.rs) | 窗口维护焦点、选区、可见菜单层和命中版本。工作区按当前项目、模块代次和可见控件生成绑定，执行前复核宿主文档授权。历史使用独立的 `history.*` 命令 |
| 文件树、选择器和本地历史命令 | [文件树](../../crates/nanobug/src/grid/workspace/explorer/commands.rs) · [已加载路径筛选](../../crates/nanobug/src/grid/windows/manager/filter.rs) · [选择器命令](../../crates/nanobug/src/grid/workspace/file_picker/commands.rs) · [文件操作](../../crates/nanobug/src/grid/workspace/file_operations/) · [历史](../../crates/nanobug/src/grid/workspace/file_history/commands.rs) | 窗口维护选择与视口。[文件选择器](../../crates/nanobug/src/grid/windows/file_picker/mod.rs)按筛选后的列表处理点击、相对移动和首尾跳转，向工作区提供当前帧的命中与绘制坐标。工作区核对当前项目、路径身份和答复的归属，异步命令等待实际结果 |
| 宿主与插件交互 | [宿主](../../crates/nanobug/src/plugins/) · [SDK](../../plugins/sdk/) · [运行时](../../plugins/runtime/) | 权限、契约和隔离执行各自独立 |
| 界面发布 | [ui_model](../../crates/ui_model/) · [宿主适配](../../crates/nanobug/src/ui/update/) | 共享展示模型不依赖具体窗口 |

启动时，`app` 通过 `grid::PluginStartup` 把插件会话选项、启动跟踪和可选的 `plugin-probe` 配置一起交给 `Workspace::new`。工作区按启动选项决定数据隔离范围，再初始化插件协调器。

新增网格窗口放在 `grid/windows/<功能>/`，其状态、输入、视图和专属辅助代码放在一起；实际复用的能力再提升到相应公共模块。模块入口只导出调用方需要的类型与操作，网格内部可见性限制在 `pub(in crate::grid)`，窗口内部字段尽量私有，不通过 `#[path]` 绕过目录结构。局部测试随功能放置，窗口协作测试在 `grid/windows/tests.rs`，原生插件适配测试随 `workspace/plugins` 放置，跨库行为测试在 `crates/nanobug/tests/`；绘制缓存不持有可编辑文档副本。

## 共享操作

主程序包 `nanobug` 负责启动、窗口、插件宿主与跨模块协调。`crates/` 下的其他库通过 Cargo 路径依赖相互调用，均不依赖主程序包或 GPUI。`crates/nanobug/src/lib.rs` 重新导出这些库的宿主接口，原有的 `nanobug::document`、`nanobug::vim` 等路径继续可用。通用控件及绘制逻辑留在 `crates/nanobug/src/ui/components/`。

- [命令库](../../crates/commands/src/lib.rs)独立于 GPUI、按键和 Vim。各功能用 `register_commands` 提供声明、只读可用性与处理器，由工作区收集成应用的内置表。实际目标由工作区按现有项目与文档身份解析。接入步骤见[工作区命令](workspace.md#工作区命令)。
- [无窗口命令入口](../../crates/nanobug/src/app/headless.rs)把 `--install-plugin` 和 `--pack-plugin` 各自的原生参数留在当前进程。它只为本次请求注册对应操作，和[插件管理窗口](../../crates/nanobug/src/grid/workspace/plugins/manager_commands.rs)共用[安装与打包权限声明](../../crates/nanobug/src/plugins/session.rs)。原生路径、授权检查和输出错误由应用层处理，插件会话负责实际安装。
- [Vim 编辑动作](../../crates/vim/src/editor_command.rs)管理命令角色、操作符范围、文本对象和输入语法，使用 `document` 编辑文本。文档库负责内容、视图、标记和撤销。联动测试放在 `crates/vim/tests/`。[宿主适配](../../crates/nanobug/src/grid/workspace/vim_commands.rs)注册动作，其子目录分别处理绑定、组合查询、外部程序、脚本、跳转、标志、选项与持久化。工作区区分[文字提交](../../crates/nanobug/src/grid/workspace/keyboard/committed.rs)、[指针选区](../../crates/nanobug/src/grid/workspace/pointer/commands.rs)和[命令历史草稿](../../crates/nanobug/src/grid/workspace/command_window/commands.rs)。[脚本续行](../../crates/nanobug/src/grid/workspace/ex_commands/continuation.rs)在宿主操作完成后恢复原调用。入口关系见[Vim 编辑命令](workspace.md#vim-编辑命令)。
- [焦点与撤销](workspace.md#焦点与撤销)由 `grid/workspace/edit_history` 协调。文档保存撤销树和调用分组，编辑窗口的 [transactions](../../crates/nanobug/src/grid/windows/editor/transactions.rs) 预检全部成员并生成反向操作所需的版本记录。
- `filesystem` 通过 `TransferHistory` 在文件操作前准备备份，成功后提交记录。`file_history` 实现该接口，宿主的 `nanobug::filesystem::FileTransfers` 使用这份持久化实现。
- [插件配置日志](../../crates/nanobug/src/plugins/session/engine/config.rs)、[插件界面缓存](../../crates/nanobug/src/plugins/session/engine/ui_state.rs)和[草稿恢复](../../crates/nanobug/src/grid/workspace/recovery/store.rs)共用[独占文件锁](../../crates/filesystem/src/lock.rs)。持有者结束操作时主动解锁，避免并发启动的子进程暂时保留文件描述符而阻塞下一位使用者。插件缓存遇到占用立即返回，未写入的更新留待重试。
- [配置暂存](../../crates/app_data/src/staged.rs)在目标目录内写入并同步临时文件。设置、快捷键、组合和插件状态允许替换目标，快捷键导出仅允许新建。调用方负责加锁、版本校验和分组回滚。暂存和[快捷键监听](../../crates/nanobug/src/grid/workspace/keymap/watch.rs)共用[本机数据路径](../../crates/app_data/src/lib.rs)。Windows 先解析相对路径，再为盘符和网络共享路径添加长路径前缀。该前缀仅用于系统调用。
- 窗口标题、提示、列表和复制路径统一调用 `nanobug::filesystem::display_path(&path)`。插件可用 [`nanobug_plugin_sdk::files::display_path`](../../plugins/sdk/README.md#显示文件路径)。两者复用 [同一份格式化逻辑](../../crates/ui_model/src/path.rs)，无需访问磁盘。文件读写、协议传输和持久化保留原路径，比较路径时使用 `normalized_path`。
- 在仓库根目录运行 `cargo run --locked` 启动编辑器。`cargo test` 默认覆盖 `crates/` 下的所有包。用 `cargo test -p nanobug` 单测主程序包，用 `cargo test -p nanobug-vim` 单测 Vim，或用 `cargo test --workspace` 同时验证 SDK、插件运行时及其他工作区成员。

`crates/nanobug/src/software_update/` 负责正式版查询、包校验和更新交接。`PackageStrategy` 以当前版本和发行方式选择附件，并将已校验的包准备成可安装内容；当前只启用 `FullPackage`。将来差分策略可在临时目录内根据原文件合成新版本，复用相同的安装和回滚流程。`grid/workspace/software_update.rs` 管理菜单状态和后台任务。只有独立的 `CloseTarget::Update` 获准关闭后，`app` 才会向更新进程传递重启参数。

命令声明与默认键位分开维护。新功能在所属域提供 `default_bindings`，由工作区统一解析。命令可以有多个键，也可以无键运行。见[按上下文解析快捷键](workspace.md#按上下文解析快捷键)。[按键库](../../crates/shortcuts/src/bindings/)只处理键名、上下文、条件、冲突和序列状态，不直接执行命令。表达式在加载时解析，按键时使用内存快照。

[操作对照](operation_inventory.md)说明各入口的命令与例外。[分屏和预览](../../crates/nanobug/src/grid/workspace/window_keys/commands/destinations.rs)复用 Ex 原始权限，[选择器编辑](../../crates/nanobug/src/grid/workspace/file_picker/editing.rs)只面向聚焦的预览。[覆盖测试](../../crates/nanobug/src/grid/workspace/command_bus/coverage.rs)核对默认绑定和源码中的直接命令引用，[参考页生成器](../../crates/nanobug/src/grid/workspace/command_bus/reference.rs)从同一注册表生成[内置命令参考](../reference/commands.md)。

[快捷键设置窗口](../../crates/nanobug/src/grid/windows/palette/center/)持有当前范围、筛选、草稿和预览页，[快捷键设置协调](../../crates/nanobug/src/grid/workspace/palette/center/)把操作转换为宿主命令。窗口和配置存储共享[绑定条目与范围](../../crates/nanobug/src/grid/keymap.rs)。

[组合编辑页](../../crates/nanobug/src/grid/windows/palette/center/sequences/)持有字段和选值状态。[组合操作](../../crates/nanobug/src/grid/workspace/palette/center/sequences.rs)连接注册表、绑定页和运行入口。[组合配置](../../crates/nanobug/src/grid/workspace/keymap/config/sequences.rs)管理各层定义及校验，[依赖预览](../../crates/nanobug/src/grid/workspace/keymap/config/sequences/dependencies.rs)与[配置快照](../../crates/nanobug/src/grid/workspace/keymap/config/sequences/profile.rs)共同准备[分组写入](../../crates/nanobug/src/grid/workspace/keymap/config/batch.rs)。

[快捷键导入导出](../../crates/nanobug/src/grid/workspace/keymap/config/transfer.rs)从配置快照收集依赖、校验候选变更并提交。[导入预览](../../crates/nanobug/src/grid/keymap/transfer.rs)按作用域记录决定并改写引用，[设置窗口](../../crates/nanobug/src/grid/windows/palette/center/transfer.rs)保留选择、输入和比较页，[交互入口](../../crates/nanobug/src/grid/workspace/palette/center/transfer.rs)核对直接用户来源和有效代次。[导入审查](../../crates/nanobug/src/grid/workspace/keymap/config/transfer/review.rs)使用宿主命令注册表解析别名、默认值和项目实际调用链。配置发布时保留待审按键并计算已停用组合及其调用者，宿主在提示参数或执行第一步前检查停用状态。[交换文件清理](../../crates/nanobug/src/grid/workspace/keymap/config/transfer/privacy.rs)在序列化和比较前移除敏感值。导入审查、运行确认和插件权限分别管理。

[按键配置](../../crates/nanobug/src/grid/workspace/keymap/)负责本机方案、用户和项目偏好、热重载及工作区键表发布。[方案失效处理](../../crates/nanobug/src/grid/workspace/keymap/config/retirement.rs)在移除或停用后复核全局和各项目的选择。[目录通知](../../crates/filesystem/src/changes/hints.rs)只交付原生文件事件。按键配置接入和校验见[本机按键配置](workspace.md#本机按键配置)。

[工作区文本前缀](../../crates/nanobug/src/grid/workspace/keymap/text.rs)保留原输入目标与实际字符，[输入法路由](../../crates/nanobug/src/grid/workspace/ime.rs)管理预编辑和上屏。[字面输入命令](../../crates/nanobug/src/grid/workspace/literal_input.rs)只负责启动 Vim 的字符参数解析。切换输入目标和刷新键表的调用顺序见[焦点与输入法](workspace.md#焦点与输入法)。

[常规编辑模型](../../crates/vim/src/plain.rs)与 Vim 共享文档、标记和撤销树，保留各视图的选择形状。[工作区常规命令](../../crates/nanobug/src/grid/workspace/plain/)负责默认快捷键、编辑区与原生面板的焦点路由及剪贴板操作。[结果列表命令](../../crates/nanobug/src/grid/workspace/quickfix/commands.rs)按列表身份打开和关闭结果。见[编辑方式切换](workspace.md#编辑方式切换)。

原有 `crates/shortcuts/src/` 场景表的 `commands!` 宏仍提供按键常量、帮助分组和说明翻译键，`sequence!` 组合已有按键，示例在 `examples.rs` 中复用这些常量。迁移时将默认键关联到命令，避免保留第二条硬编码触发路径。次数、文本对象等语法仍由 Vim 解析。

普通文本文档、历史恢复与文件观察共用 `filesystem::MAX_TEXT_FILE_BYTES` 的完整文件上限。Markdown 即时布局与后台布局从同一份布局键计算文本列、字号和边距。发布快照、命中检测与绘制共用不可变的 `Arc<PreviewLayout>`。大 Markdown 的全文导航索引由 `editor/markdown/preparation.rs` 在后台测量，`editor/markdown/render/viewport.rs` 只为视口准备原生字形；`publication.rs` 提交页面资源并阻止相同失败布局反复发布。`editor/wrap/incremental.rs` 维护单次文本替换的物理行区间，复用未变化的软换行行，并在拆行/合并行后平移后缀行号。

[Vim 地址解析与行操作](../../crates/vim/src/ex_batch/operations.rs)用 `LineEdit` 表达编辑意图。[工作区行命令](../../crates/nanobug/src/grid/workspace/vim_commands/lines.rs)统一校验编辑目标并提交，独立 Vim 模型和文档内嵌操作复用同一编辑实现。命令历史保留自己的草稿与撤销树。

[插件预览命令](../../crates/nanobug/src/grid/workspace/plugins/file_surface/commands.rs)核对项目、视图、文档版本及当前提供者。[选择器预览](../../crates/nanobug/src/grid/workspace/file_picker/preview_commands.rs)管理一次文件打开期间的动态键位。[面板视口](../../crates/nanobug/src/grid/workspace/plugins/native_panel/viewport.rs)将宿主历史与插件视图的滚动和选区分开校验。新增入口时同时检查[输入适配及合法例外](operation_inventory.md#反向检查)。

## 如何选择修改位置

- 增加窗口时先看[窗口生命周期](workspace.md)，通用交互优先复用[组件目录](../ui_components/README.md)。
- [本地文件历史](file_history.md)由 `file_history` 管理操作、文件身份、比较基准与清理。文档提供保存、草稿和批量编辑前的内容。宿主 [file_history 工作区](../../crates/nanobug/src/grid/workspace/file_history/) 调度后台查询与恢复，协调编辑事务和磁盘校验。[历史窗口](../../crates/nanobug/src/grid/windows/file_history/) 管理筛选、勾选、比较、确认和原生面板布局，设置窗口通过工作区请求用量与清理预估。
- 接入新文件消费者时使用[文件监听](file_watch.md)。需要可恢复的磁盘版本时再接入[历史存储](file_history.md)。
- [插件命令](plugin_system.md#命令注册和调用)由会话发布活动实例的声明，工作区接入本项目的命令注册表。SDK 只提供声明、目标和数据，宿主构造调用链及权限。
- [命令事件](../../crates/nanobug/src/plugins/session/command_events.rs)按活动实例捕获订阅，[宿主引擎](../../crates/nanobug/src/plugins/session/engine/commands/subscriptions.rs)在投递前复查权限和注册序号。[保存前检查](../../crates/nanobug/src/grid/workspace/plugins/save_hooks.rs)串行等待检查结论，写入和关闭仍由文件命令负责。
- [前缀解析](../../crates/nanobug/src/grid/workspace/keymap/pending.rs)统一维护按键序列、候选和截止时间。[Leader 分组](../../crates/nanobug/src/grid/workspace/keyboard/leader.rs)只提供组名和旧插件的兼容性检查。[候选行](../../crates/nanobug/src/grid/workspace/leader_hint/candidate.rs)在鼠标按下和松开时核对快捷键或拼写建议的目标。[序列控件](../../crates/nanobug/src/grid/workspace/leader_hint/controls.rs)负责翻页、回退和取消。[前缀录制](../../crates/nanobug/src/grid/workspace/keymap/recording.rs)保留实键及输入边界，鼠标替代父层按键时由[控件录制](../../crates/nanobug/src/grid/workspace/leader_hint/controls/recording.rs)核对哪些组合仍由提示栏占用。
- [窗格命令](../../crates/nanobug/src/grid/workspace/window_keys/commands.rs)接收键表、Ex、文件管理器和标签菜单传入的目标。[页面](../../crates/nanobug/src/grid/workspace/tabs/commands.rs)、[文件标签](../../crates/nanobug/src/grid/workspace/tab_menu/operations.rs)、[项目](../../crates/nanobug/src/grid/workspace/start_page/commands.rs)和[终端](../../crates/nanobug/src/grid/workspace/terminal/commands.rs)分别校验参数及焦点。[缓冲区预览](../../crates/nanobug/src/grid/workspace/ex_windows/preview.rs)在目标视图内执行可选的 Ex 后续操作，并恢复原焦点。[布局历史](../../crates/nanobug/src/grid/workspace/projects/history.rs)负责分隔线调整的合并、延迟释放已关闭窗格以及恢复前校验。
- [插件键表](../../crates/nanobug/src/grid/workspace/plugins/shortcuts/contributions.rs)把用户可见的活动命令发布到统一键表。[活动栏命令](../../crates/nanobug/src/grid/workspace/activity/commands.rs)负责插件按钮的选择与恢复。[旧配置迁移](../../crates/nanobug/src/grid/workspace/keymap/config/migration.rs)沿用全局用户配置的事务写入。
- 新插件能力先核对[插件系统](plugin_system.md)和[公开 SDK](../../plugins/sdk/README.md)。领域规则留在插件，宿主负责通用权限、资源和版本。
- 构建、测试和平台升级见[构建指南](../development/building.md)与[验证入口](../development/testing.md)。
