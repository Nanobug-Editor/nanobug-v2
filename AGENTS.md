# Nanobug V2 开发约定

## 项目语言与外部文件

- 项目功能以 Rust 实现为主。
- JavaScript 仅用于插件规则的条件判断和模块选择，例如识别项目、决定是否启用插件模块。
- 写入其他语言的项目代码前，须获得用户明确允许。
- 从本项目及其依赖仓库以外的来源引入文件时，向用户明确说明来源、写入位置和用途。

## Windows 自动打包与重启

- 在 Windows 上，改动影响便携版的代码、内嵌资源或打包流程时，本轮自动从当前 checkout 根目录运行 `./Build.ps1`。用户要求重建或打包 Windows 便携版时也使用[发布脚本](Build.ps1)。
- 确认脚本成功退出，并检查 `dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe` 和 `dist/Nanobug-Windows-Preview.zip` 已生成。若脚本检测到当前 Windows 会话中有本 checkout 的发布版在运行，它会请求正常关闭，退出后替换并清理旧 EXE，再打开新版。此时确认新版窗口已打开。遇到未保存文件的关闭确认时，由用户选择如何处理。

## 代码组织与模块边界

- 新增功能、迁移代码或调整模块接口前，先阅读[源码组织说明](docs/architecture/overview.md)，核对当前实现的归属和调用方。
- 仓库根目录是 Cargo 虚拟工作区。按功能归属建立目录，再在功能内部按职责拆分。主程序的 `crates/nanobug/src/` 顶层保留应用、库和功能模块入口，具体实现放入所属目录。拆分同时明确状态所有者与对外操作。
- 网格窗口放在 `crates/nanobug/src/grid/windows/<功能>/`，编辑区域、文件管理器、插件管理窗口和插件画布各自聚合状态、局部输入、布局、绘制及专属辅助代码。`crates/nanobug/src/grid/workspace/` 负责布局、焦点、原生事件桥接和跨窗口协调。
- 保持依赖方向 `app → grid::workspace → grid::windows + grid::render`。窗口通过数据和操作接口参与协调，不反向依赖 `Workspace`。Vim 编辑模型归入 `crates/vim/`，独立于 GPUI 和网格窗口。`crates/document/` 独立于 Vim。
- 窗口内部状态默认私有，外部使用只读查询和表达意图的操作接口。缓冲区集合、活动索引、目录树选择、滚动和操作历史由所属窗口维护；跨文档编辑与整组撤销通过统一事务接口校验所有参与文档的版本后执行。
- 插件窗口实现归入 `grid/windows/plugin_manager/` 和 `grid/windows/plugin_surface/`，会话与编辑器的适配归入 `grid/workspace/plugins/`。宿主引擎在 `crates/nanobug/src/plugins/session/engine/` 按安装、热重载、运行实例、调用和请求等职责组织状态与处理逻辑，对外通过 `Session` 和发布的 `View` 交互。保持宿主、`plugins/sdk` 和 `plugins/runtime` 的职责边界。
- 编辑器只提供通用的插件接口和基础能力。各插件的专属业务逻辑、渲染策略和交互行为由插件自身实现。现有接口不足时，将缺少的通用接口补充到 SDK（`plugins/sdk`）中，并按需在宿主和运行时提供支持，禁止在编辑器中硬编码特定插件的功能。
- 实际跨功能复用的能力提升到相应公共模块：目录读取、复制、移动和操作撤销归入 `crates/filesystem/`，持久化文件历史归入 `crates/file_history/`。通用绘制辅助、图标匹配等归入 `crates/nanobug/src/ui/` 或 `crates/nanobug/src/grid/render/`。公共能力独立于具体窗口及工作区，窗口保留自身导航、选择和提示逻辑。
- 模块入口只导出调用方需要的类型与操作，使用最小必要可见性；网格内部协作最多开放到 `pub(in crate::grid)`。局部测试随功能放置，跨模块协作测试放在相应集成层。
- 结构调整完成时，同步模块声明、调用路径、相关测试和源码组织说明，检查反向依赖与旧实现残留，并运行与受影响接口和行为对应的验证。

## 文档维护

- [文档导航](docs/README.md)按读者组织。用户操作放入 `docs/guide/`，宿主设计与模块边界放入 `docs/architecture/`，构建、测试与性能方法放入 `docs/development/`，通用插件开发说明放入 `docs/plugins/`。插件业务由各插件仓库维护，接口细节链接 [SDK](plugins/sdk/README.md)。
- Markdown 文件名使用英文 snake_case，目录入口使用 README.md，中文正文。修改已有功能时同步更新权威说明，避免另建重复的设计稿、工单和验收流水。需求与待办用 Issues 跟踪，临时计划放在忽略的 `.scratch/`，日志与性能样本放在 `target/`。发布到外部平台仍需用户授权。
- 可重复验收写入对应测试。迁移文档时先检查引用和测试数据，保留尚未验证的条件，更新 README、导航及锚点并验证链接。

## 通用 UI 组件

- 通用组件放在 `crates/nanobug/src/ui/components/<组件名>/`，目录使用 Rust 的 `snake_case` 命名。例如消息弹窗使用 `message/mod.rs`。
- 每个组件以 `mod.rs` 为入口，保持入口精简。按职责把布局、绘制或交互实现拆到组件目录内。
- 新增或修改通用组件时，在仓库根目录的 `docs/ui_components/<组件名>.md` 编写或更新用法，同步[组件索引](docs/ui_components/README.md)。说明用途、源码、调用参数、示例、键鼠交互及调用方责任。

## 网格布局的输入法

- 所有现有和新增的网格布局都按当前焦点和模式启停输入法。普通模式、可视模式、列表浏览和确认弹窗等只接收命令时，禁用输入法组合，直接处理英文字母、数字和符号按键。
- 插入模式、命令行、搜索框、路径和文件名等文本输入区恢复用户当前的系统输入法。离开文本输入区时取消未确认的预编辑，并在处理下一个按键前完成切换。
- 新增或修改网格输入时，沿用[工作区原生输入路由](crates/nanobug/src/grid/workspace/ime.rs)。启用中文输入法验证离开文本输入区后的第一个单键命令，以及重新进入文本输入区后的选词上屏。

## 平滑滚动

- 所有现有和新增的可滚动区域都使用平滑滚动，包括编辑区、文件管理器、列表、预览和定义详情等弹层。支持横向滚动的区域也遵循此规则。
- 新增或修改滚动时，先读[滚动与网格布局](docs/architecture/animation.md#滚动与网格布局)，复用[滚动模型](crates/animation/src/scroll.rs)和[工作区的逐帧更新路径](crates/nanobug/src/grid/workspace/viewport.rs)。滚轮、按键和跟随光标或选中项的操作更新目标偏移，由动画推进可视位置。内容在所属视口内裁剪，网格在动画结束时对齐整行或整列。
- 保持原有步长、内容边界和滚动归属。接管滚动键的弹层在首尾继续消费该按键，编辑区保持原位。改动后验证连续滚动、换向、边界停靠和滚动区域的归属。

## 窗口提示信息

- 操作结果、警告、错误及引导提示统一使用现有 `GridToast` 警告弹窗，显示在所属窗口内容区右上角，不占用布局空间、不夺取焦点；禁止写入内容面板正文或用额外内容行承载提示。
- 新增或修改提示时，先读 [GridToast 用法](docs/ui_components/grid_toast.md)，复用工作区通知入口；验证提示位置、自动消失，以及内容布局和键盘焦点保持不变。

## 网格窗口的按键提示

- 网格窗口底部的按键提示使用 `操作名: 按键 | 操作名: 按键`，例如 `返回: Esc | 移动: j/k`。
- 按键提示文本以 50% 不透明度绘制，使用 `LabelStyle::Dimmed`。

## 字符按钮的助记键

- 标题、字符按钮、选择栏和菜单的助记键统一使用 [GridShortcut](docs/ui_components/grid_shortcut.md)。在 `assets/i18n/` 译文中用一个 `&` 标记助记字母。词内有合适的字母时用 `&Yes`、`本地 &ZIP 安装`，按 `LabelStyle::Key` 绘制金色下划线。中文可用 `是(&Y)`、`否(&N)`，绘制时去掉圆括号，将字母显示为金色上标。数字助记键同样使用上标。
- 字符按钮保留外层方括号。按实际字宽衔接各段，整项测量完再向上取整到网格列。渲染、按键匹配和点击布局使用同一份助记键信息。同一作用域内的助记键保持唯一，字母忽略大小写。Enter、Esc 这类物理键保留完整键名下划线。
- 参照[编辑区保存确认弹窗](crates/nanobug/src/grid/workspace/editor_close.rs)实现。变更后用每种支持的语言验证上标和下划线位置，确认按键和点击触发同一动作，禁用项不能触发。

## Agent skills

### Issue tracker

本项目使用 [GitHub Issues](docs/agents/issue-tracker.md) 跟踪规格、工单和依赖。

### Triage labels

按[分诊标签表](docs/agents/triage-labels.md)区分待评估、待补充、可交给智能体、需人工处理和不处理的议题。

### Domain docs

采用[单一领域上下文](docs/agents/domain.md)，使用根目录术语表和项目的架构决策记录。
