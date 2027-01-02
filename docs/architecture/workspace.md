# 工作区与窗口生命周期

[`workspace.undo_layout` 与 `workspace.redo_layout`](../../crates/nanobug/src/grid/workspace/projects/history.rs) 维护窗口内的布局历史。分栏、页签和页面结构按项目区分，项目排序及活动栏顺序由整个窗口共享。每次[拖动分隔线](../../crates/nanobug/src/grid/workspace/window_keys/dividers.rs)在移动时预览，松开后恢复基准并通过 `workspace.set_divider` 提交最终位置。键盘连续调整相同窗格、相同轴的尺寸，间隔小于 850 毫秒时合并。

普通导航和单纯移动焦点不入栈，也保留已有的重做记录。`explorer.focus`、`workspace.focus` 和 `preview.focus` 在当前页面有隐藏窗格或处于放大状态时保留操作前的布局。重新显示窗格或退出放大时，`record_layout` 按实际变化记录一次。活动栏的文件夹和 `Alt+E` 共用 `explorer.focus`，由该命令记录变化。

恢复时先核对项目身份、页面、分栏和标签。对仍存在的编辑器保留其当前文档，对要移除的窗格检查修改内容是否仍有其他视图。恢复退场窗格时检查文件是否已重开或被外部改写。[跨窗格移动标签](../../crates/nanobug/src/grid/workspace/projects/history/tabs.rs)保留活动的缓冲区对象。两个窗格已打开同一文档时，保留各自的光标与选区。项目关闭后释放对应记录。保存确认、插件关闭和取消都由[关闭回执](../../crates/nanobug/src/grid/workspace/editor_close/receipt.rs)协调。

打开项目会创建独立的工作区状态。窗口在自身模块内维护选择、导航和滚动位置。跨窗格切换、保存确认、文档事务和平台输入由工作区协调。以下相对源码路径以 `crates/nanobug/src/` 为起点。

## 启动和输入

启动页由 `grid/windows/start.rs` 按可见网格和字格尺寸布置标题、吉祥物与菜单。标题区最大为 75 列、8 行，空间不足时等比缩小。菜单独立居中，绘制、光标和点击共用同一组坐标。

顶部栏由 `crates/nanobug/src/grid/workspace/tabs.rs` 分配项目和编号页签的位置，`tabs/caption.rs` 负责应用图标、SVG 按钮和原生窗口控制区域。应用图标复用 `assets/nanobug.ico`。项目菜单和最近项目列表复用 `GridMenu` 的鼠标、键盘及滚动处理。`workspace/vim_menu.rs` 按项目名的文字起点定位最近项目列表，绘制、点击和 `workspace/viewport.rs` 中的共享光标使用同一套菜单坐标。关闭请求统一经过 `editor_close.rs` 和 `projects.rs` 的保存确认与会话写入流程。

`crates/nanobug/src/grid/workspace/activity/` 负责活动栏的绘制、滚动、点击、拖动和排序。`activity/shortcuts.rs` 根据命令和模块标识分配字母，绘制与键盘匹配共用 `GridShortcut`。插件在 `nanobug-plugin.toml` 的对应 `[[commands]]` 中添加 `activity_icon = "branch"` 即可注册上组按钮。可选图标由 SDK 的 `ActivityIcon` 定义，包括 `branch`、`commit`、`file_check`、`search`、`database`、`terminal`、`code` 和 `puzzle`。同一模块提供多个活动栏入口时，插件发布的 `Panel.activity_command` 指定当前入口的命令 ID。悬停提示使用命令的本地化标题。`workspace/plugins/command_context.rs` 按项目和模块筛选命令，`activity.activate` 先按调用方权限复核插件命令。点击和键盘激活均传递原请求的目标和取消信号，等待插件返回，保留失败原因。

项目信任的公开选择和只读状态位于 `crates/nanobug/src/plugins/session/trust.rs`。`session/engine/trust.rs` 统一维护规范化目录、旧记录迁移、目录继承、持久化和撤权后的进程取消。`grid/workspace/projects.rs` 按项目或文件的打开方式初始化标签的询问时机。`grid/windows/project_trust/` 维护首次确认、管理和范围确认的布局、绘制、助记键和鼠标命中。`grid/workspace/plugins/trust.rs` 协调项目标签、状态栏、命令与宿主授权，保存前重新核对路径与规则。插件管理器仅展示实际插件。

命令要求本机工具权限时，风险确认与项目信任是两次独立决定。宏只等待本次调用打开的提示，批准后还要等待插件回执。取消请求会撤下尚未答复的提示。若用户已经提交信任选择，宿主继续保存该选择，同时丢弃已取消的命令。`reset_tab_view` 在下一个按键前撤下原项目的菜单、补参和信任框，旧请求不能在新项目或返回原项目时继续执行。未作决定的项目重新激活时仍可显示自己的首次信任问题。

## 工作区命令

[命令库](../../crates/commands/src/lib.rs)通过 `nanobug::commands` 导出。[工作区入口](../../crates/nanobug/src/grid/workspace/command_bus/mod.rs)在应用内共享内置定义。各功能只为自己的操作注册处理器。既有 `workspace/commands.rs` 继续适配 Vim 返回的动作。

1. 使用 [`declare_commands!`](../../crates/commands/src/declaration.rs) 在功能域内声明一个或多个 `Command<参数, 结果>`，同时生成类型化常量和本域的 `register_commands`。参考[标签固定](../../crates/nanobug/src/grid/workspace/tab_menu/commands.rs)和[切换全屏](../../crates/nanobug/src/grid/workspace/fullscreen.rs)的真实声明。名称指向两份 `assets/i18n/` 译文。用 `Definition` 声明参数、默认值、结果、权限、来源、重复、历史栈和风险。别名与正式 ID 使用同一命名空间，预设参数不能被覆盖。键位由输入层维护。
2. 宏中每条命令的 `definition`、`available` 与 `handler` 分别提供定义、只读可用性与执行函数。`builtins` 每个功能只调用一次 `register_commands`。动态定义可通过 `Arc::make_mut(&mut ws.command_registry)` 更新当前工作区，使用 `register_named` 和 `unregister`，同时管理别名。插件身份与授权由宿主提供。参数对象不接受来源或权限。
3. `ws.command_registry().available(id, &args, &call, ws)` 只查询内存快照。可用性函数不得读盘或调用插件。菜单需要保留目标时用 `capture`，保存返回的 `Call` 或其目标。调用时仍校验权限、上下文、目标和参数。`Call::child` 保留原始来源，子调用只可缩小授权。
4. 类型化调用走 `ws.invoke_command`，序列化调用走 `ws.execute_command`。例如下列调用只改变指定标签的固定状态。目标缺省时从当前项目与窗格解析一次，找不到显式目标时返回不可用。

```rust
let call = Call::user(Source::Menu).with_target(Target {
    project: Some(scope),
    pane: Some(pane),
    buffer: Some(buffer),
    ..Target::default()
});
let result = ws.execute_command("buffer.pin", serde_json::json!({}), call, window, cx);
```

[目标解析](../../crates/nanobug/src/grid/workspace/command_bus/target.rs)记录项目、窗格、标签、文档打开实例、共享缓冲区编号、选区、文本版本和保存次数。字符、整行和矩形选区分别保存。处理器用捕获值寻址，后台写回不切换焦点。全屏这样依赖焦点的操作在失焦后返回不可用。

[执行结果](../../crates/commands/src/execution.rs)可以立即返回，也可以通过 `invocation.pending()` 分出调用者的 `Execution` 和处理器的 `Completion`。耗时计算交给后台，期间用 `report` 报告进度并检查 `is_cancelled`。纯计算用 `finish` 结束。需要写回时回到宿主线程，用 `commit` 在一次可变借用内检查取消、原始目标及版本，再执行更改。等待者用 `wait().await`，已知同步的入口可用 `into_ready()`。取消请求沿调用链传递，任务结束才报告最终状态。关闭、过期、拒绝、取消和处理失败各有稳定原因，交互入口负责本地化提示。

[公共接口用例](../../crates/commands/tests/commands.rs)展示静态及动态定义、授权与进度。[原生窗口用例](../../crates/nanobug/src/grid/workspace/command_bus/tests.rs)演示任务运行时切换项目、保留原选区并拒绝迟到写入。

### 风险、补参与敏感值

[风险预览](../../crates/commands/src/review.rs)通过 `Registry::review(id, &args, &call, ws)` 解析正式 ID、别名、默认值与目标，返回风险、触发选项、缺少的字段和授权要求，不执行操作。宿主从可信定义指定 `Definition::risk`，反序列化后风险恢复为 `Unknown`，待宿主核实。用 `Parameter::risk_when(true, Risk::High)` 等条件提升实际风险，组合按 `Risk::combine` 逐项合并。未知风险阻止执行，高风险要求真人确认。确认前后都要验证来源、权限、目标版本和接收者。

[工作区确认](../../crates/nanobug/src/grid/workspace/command_bus/prompt.rs)只在当前工作区的内存中复用。正式 ID、接收者、权限、项目、文档、选区范围与实际参数构成确认依据。标题、键位、别名和单独的光标移动不影响确认。参数默认影响确认，只有宿主声明为 `display_only()` 的普通标题字符串可以省略。弹窗期间替换命令会中止旧请求。后台、插件和 `Source::Direct` 不能补参或绕过确认。

键盘、菜单和面板用各自的用户来源调用命令。发起方先结束自己占用输入的弹层。缺参按对象键和列表下标逐项填写，`Enter` 提交，`Esc` 放弃。高风险操作显示目标、选项和所需权限，长内容用 `PgDn` 与 `PgUp` 翻页，在末页按 `Y` 或点击确认，`N` 或 `Esc` 取消。宏从原调用经 `Call::macro_playback` 附加回放来源，并等待返回的 `Execution`，录制和回放都不能向弹窗提交答案。取消沿原调用链唤醒等待方。

[敏感参数与结果](../../crates/commands/src/guarded.rs)在字段上声明 `Parameter::sensitive(permission)`。配置、别名和调用 JSON 不能包含敏感明文。宿主把掩码输入或凭据服务取回的值包装为会话内的 `GuardedValue::credential`，经 `GuardedValue::object` 和 `Registry::execute_guarded` 传递。普通处理器参数、弹窗摘要和确认记录中的敏感字段都是 `null`。需要访问时通过 `Invocation::guarded_inputs` 取得受保护值。

组合、备用值与显式输出使用 `wait_guarded` 或 `into_guarded`，通过 `field`、`item`、`object` 选取及重组字段。直接返回用 `Execution::guarded`，延迟返回用 `Completion::finish_guarded`。交给接收者前调用 `expose(&recipient, host)` 复查当前权限。普通 `wait` 和 `into_ready` 拒绝带标记的结果，显示摘要使用 `redacted()`。插件只能收到本插件已授权的 `credentials/<namespace>/<slot>`，宿主还会核对启用状态、`Credentials` 权限和槽声明。

[凭据输入与审阅](../../crates/nanobug/src/grid/workspace/plugins/manager_commands/credentials.rs)共用 `credential` 作用域，按 `text` 区分掩码输入框和决策列表。退格、粘贴、确认、取消、移动及鼠标选行仅接受当前窗口签发的单次本地答复。离开非空字段时先展示草稿选项。只有选择“应用”才通过原宿主菜单入口调用[凭据保存](../../crates/nanobug/src/grid/workspace/plugins/prompts.rs)的 `plugins.update_credential`。该入口只接受单层用户菜单调用，复核草稿绑定的包版本、授权与槽，不接受外部传入的凭据、插件身份或槽。宿主会话再次核验后写入系统凭据库。检查案例见[保护测试](../../crates/commands/tests/protection.rs)、[无插件会话的键鼠测试](../../crates/nanobug/src/grid/workspace/plugins/credential_tests/controls.rs)和[隔离的系统凭据测试](../../crates/nanobug/src/grid/workspace/plugins/credential_tests.rs)。

### 组合命令

[组合模型](../../crates/commands/src/composites/mod.rs)和按键库只共享[条件表达式](../../crates/conditions/src/lib.rs)。`Catalog::compile` 先检查完整依赖图，再从叶命令推导参数风险、目标、可撤销性和输出类型。[工作区适配器](../../crates/nanobug/src/grid/workspace/command_bus/composites.rs)用 [Registry::with_composites](../../crates/commands/src/composites/publish.rs) 按依赖顺序生成一份新注册表，供按键和命令面板共同使用。只有组合定义和所有直接依赖的注册代次都未变化时才沿用原注册。这样，插件升级会使相关的嵌套组合失效，其他组合可以继续等待用户输入。插件替换导致类型检查失败时，宿主撤下所有引用失效注册的组合，保留本地配置。配置示例见[自定义组合命令](../guide/shortcuts.md#自定义组合命令)。

[组合配置](../../crates/nanobug/src/grid/workspace/keymap/config/sequences.rs)在本机 `commands` 目录独立保存全局和项目定义。先独立检查全局配置，再按项目标识合并同名覆盖，检查整个生效图。项目切换按本机文件名取回上次有效定义。用户明确保留的缺失依赖记入 `Catalog.missing`。按依赖顺序暂缓注册受影响的整条调用链。尚未发布的插件命令只在本次编译的副本中标记，插件注册后重新检查。普通未知命令和循环仍会得到错误定位。

[组合编辑页](../../crates/nanobug/src/grid/windows/palette/center/sequences/)在窗口里保留私有草稿。保存时检查来源、键表版本与命令注册代次。[删除预览](../../crates/nanobug/src/grid/workspace/keymap/config/sequences/dependencies.rs)区分引用的存储位置和在当前项目里的解析结果。删除项目定义时，预览单列未被项目覆盖的全局调用者和从当前键表继承的绑定。只有当前项目持有的引用参与替换和解绑。会话绑定随项目切换重新解析，在项目预览中也标为只读。预览只显示安全位置和标识，未知项目使用文件名短标识。

[配置快照](../../crates/nanobug/src/grid/workspace/keymap/config/sequences/profile.rs)在候选注册表上校验所有参与的绑定，再生成同一份变更集。[分组写入](../../crates/nanobug/src/grid/workspace/keymap/config/batch.rs)按路径排序并检查原始字节，在目标目录内准备新旧两版，依次替换。失败时逆序恢复已替换的文件，遇到第三方修改会拒绝覆盖并报告恢复冲突。进程中断和断电不属于这项回滚保证。用[原生组合管理测试](../../crates/nanobug/src/grid/workspace/keymap/tests/center/sequences.rs)复核预览、外部编辑、监听、重新打开与中途写入失败。

`Run` 保留原始调用链、参数和命名结果。每一步使用最新的上下文和实际受权的宿主调用。委托不会新增权限。用户只在具体高风险操作上确认目标和选项。接收步骤结果前，组合会核对产生结果的命令仍是原注册且仍可用。结果投影保留字段的敏感标记。接收者每次取值时均要验证权限，撤销上层组合或替换接收命令也会使原接收资格失效。

每次补参、确认和异步提交前，宿主会复核上层组合的注册代次和启用状态。异步写入通过 `Host::active_registry` 取得当前注册表，由 `Invocation::revalidate` 一并检查取消和原目标版本。过期答复不能触发新写入，先前成功的磁盘写入仍然有效。

`Call::with_initial_target` 记录命令面板等入口捕获的初始目标。只有标记 `Definition::navigates` 的宿主命令同步成功后，用户或宏的后续步骤才可跟随同项目内的新文档。`Call::with_target` 显式指定的目标始终保持约束，插件和后台调用也不会跟随焦点切换。

[选区替换](../../crates/nanobug/src/grid/workspace/selection_edit.rs)通过文档编辑接口提交字面文本。组合和宏传递历史标识，实际文档写入进入[事务组](../../crates/nanobug/src/grid/workspace/edit_history/groups.rs)。显式回滚只接受宿主保证可逆的连续文档编辑，保留独立的归属，防止撤回外层调用的先前编辑。回滚前核对关联组和每个文档的版本，任何冲突都会阻止整组更改。

### 语法与视图命令

普通编辑、Vim 主键和子命令先查询有效键表。未命中的键只在计数、寄存器、字面参数、确认、语言映射等语法位置交给模型。可打印文字仍走原生文本通道，录制宏时再将物理键与真实上屏内容配对。主编辑器中的 Ex 排序、重排制表符、移动或复制行、范围替换与命令面板共用[行操作](../../crates/nanobug/src/grid/workspace/vim_commands/lines.rs)。命令历史的撤销与重做只作用于当前草稿。

插件界面把视图动作声明给宿主。原生面板和自绘画布在发布控件后生成局部命令，清单中的[预览动作](../plugins/keymaps.md#视图快捷键)按当前文件或嵌入视图激活。宿主校验目标后向预览发送本地动作 ID，键表或上下文变化时另发有效键名。滚轮增量、拖动坐标、动画和 IME 仍由相应输入层接收。文件选择器的二进制预览用提供者限定的动作名，退出后移除其默认绑定。详见[输入边界和验证](operation_inventory.md#反向检查)。

## 焦点与撤销

[`edit.undo` 与 `edit.redo`](../../crates/nanobug/src/grid/workspace/edit_history/) 使用 `TargetKind::Focused`。捕获命令时锁定当前项目和 `FocusTarget`，编辑区还锁定窗格、缓冲区与版本。切换焦点后，旧菜单或排队操作失效。输入弹窗和原生面板占用焦点时，不能撤销下方窗格的内容。编辑器读取文档撤销树，文件管理器读取本项目的文件搬移历史。任一栈为空时返回 `empty_history`。

编辑区普通模式的默认绑定使用 `!vim.pending || vim.has_count`。撤销、重做和宏回放按命令语义接收独立次数，单键和多键相同。键入或点击提示完成撤销、重做时，当前文档的历史命令取走这次计数。提示点击只在本次绑定的同步派发期间匹配请求标识，普通指针操作、菜单、命令面板和组合里的子命令不能借用这次计数。操作符与文字参数仍由 Vim 处理。宏中的历史命令通过当前回放帧的调用链和请求身份核对来源，再用 `Vim::take_window_count` 取走次数，保留启动宏的原有权限。文件管理器使用同一历史命令，拒绝长按连发。工作区通过 `EditorWindow::record_macro_input` 记录实际按键。由 Vim 直接处理的输入仍由它自行录制。

命令声明里的 `History::None` 表示不产生历史，`Undoable` 标明可撤销的操作及其历史栈，`Conditional` 需要检查文档或磁盘等前提，`Irreversible` 表示外部副作用无法自动还原。焦点撤销和整组撤销都标为条件操作。可用性查询只读取内存，实际执行文件操作时再复核磁盘内容和未保存文件。

[`workspace.undo_group` 与 `workspace.redo_group`](../../crates/nanobug/src/grid/workspace/edit_history/groups.rs) 按项目保存文档组，`kind` 默认取 `latest`。每组的 [EditReceipt](../../crates/nanobug/src/grid/windows/editor/transactions.rs) 只记录实际变化的缓冲区。相同文档的多个视图共享一次操作。执行前逐一检查缓冲区身份、修订、保存代次、撤销树位置、可用方向和只读状态。历史恢复还检查原文件。通过后统一切换文档分支，保存反向操作所需的新版本，再刷新各窗口。

在宏和组合中，根调用通过 `Call::child` 保留调用者和历史身份。文本命令声明 `History::Undoable("document".into())` 或 `History::Conditional("document".into())`。同步处理器和异步 `Completion::commit` 会在实际写入时进入同一[文档编辑组](../../crates/document/src/edit_group.rs)。等待期间用户的键盘输入独立入栈。指定独立步骤时使用 `call.clone().independent_step()`，权限和取消信号仍然共享。显式撤销和重做后重新分组。调用中途停止时保留已完成的编辑，外部进程与写盘等副作用不能随文档撤销而还原。

## 按上下文解析快捷键

[按键库](../../crates/shortcuts/src/bindings/mod.rs)负责规范化、条件、匹配、等待和诊断。[工作区入口](../../crates/nanobug/src/grid/workspace/keymap/mod.rs)拥有当前窗口的 `Resolver` 和定时任务。一次匹配只执行一个候选。处理新键前，旧前缀可能要先结算。只有 `Decision::Unmatched` 才交给其他输入处理。命令可用性与按键匹配分开判断。缺失命令的显式绑定仍占用按键，避免意外执行其他操作。

匹配快捷键和检查长按、序列前缀时，`shortcut_context` 采集当前窗口和插件的条件变量。已选命令在检查 Vim 语法位置、定位异步反馈时只用 `shortcut_owner` 获取当前输入目标和模式。每次执行都重新确认目标，跨窗口、文档或弹窗的旧反馈不会跟随焦点转移。

### 分域接入

注册表同时驱动[内置命令参考](../reference/commands.md)、键位校验和运行时分发。新增入口时同步[操作对照](operation_inventory.md)，按[测试说明](../development/testing.md#内置命令参考)更新参考页。

鼠标负责命中测试和累计设备增量。选区命令接收 UTF-8 字节位置，滚动命令接收行列数或标题步数。滚动非活动窗格时显式传递窗格目标，键盘焦点保留在原处。滚轮只有在滚动将迫使光标离开原位时才提交暂存文字。拖动分隔条期间只预览，释放时先还原初值再执行一次设置命令。取消拖动走 `divider` 作用域。

文件监视器只在有变更时调用内部命令 `files.observe_changes`。宿主保留一次性快照，命令不接收外部路径或文件字节。核对序号、项目、打开代次和版本后，再交给对应的目录和重载操作。插件订阅通知、逐帧滚动和输入法预编辑沿用各自的事件通道。

先注册命令，再在所属功能提供 `default_bindings(&mut Vec<Binding>)`，由工作区 `keymap::defaults` 收集。下例把当前标签取消固定的命令绑到普通模式的 F8，实际默认键见[全屏](../../crates/nanobug/src/grid/workspace/fullscreen.rs)。同一命令的其他键各用一条绑定。所有新键通过此入口解析后要删除旧键的硬编码触发分支。

```rust
use nanobug::shortcuts::bindings::{Binding, Layer};

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    bindings.push(
        Binding::new(Layer::Profile, "F8", "buffer.pin")
            .expect("valid key")
            .focus("editor")
            .mode("normal")
            .when("!vim.pending")
            .expect("valid condition")
            .args(serde_json::json!({"pinned": false})),
    );
}
```

- 在每个项目内按 `Session`、已启用且指向该项目的 `Project`、`User`、`Profile`、`Plugin`、`Host` 的顺序选择。内置方案使用 `Profile`，宿主最后的备用键才用 `Host`。同级指定当前方案者优先。并列时保留先前的候选。设置 `origin` 记录配置来源，设置 `primary` 指定展示键，`enabled = false` 跳过单项。使用 `Binding::unbind` 屏蔽按键的低优先级回退。没有任何按键时仍可直接调用命令。
- [输入上下文](../../crates/nanobug/src/grid/workspace/keymap/context.rs)区分项目、页、窗格、文档、焦点、模态层、模式与文本输入状态。普通绑定不会穿透弹窗。专属绑定须声明 `.modal("help")` 等当前层。注入插件变量时，宿主从实例取得项目和命名空间，调用 `Variables::set_plugin`，插件只能提供本地变量名。停用时调用 `remove_plugin`。按键时只查内存快照。
- [条件](../../crates/conditions/src/lib.rs)在替换配置前解析。支持 `!`、`&&`、`||`、括号、`==`、`!=`、布尔值和双引号字符串，例如 `focus == "editor" && !text && !plugin.acme.tools.busy`。未知或类型不符返回 `None`，取反也不生效。解析错误提供表达式内 UTF-8 字节偏移。组合命令通过 `When::evaluate_with` 注入已完成结果。
- 键名和修饰键统一规范化。裸大写字母表示 Shift，带修饰键的字母需显式标出 Shift。多键用空格分隔，例如 `Ctrl+w v`、`<Leader> w F8`。空格键写作 `Space`。默认 Leader 是空格，`Keymap::with_leader` 可指定主键。加载成功后一次调用 `ws.replace_keymap(map, cx)`。键位变化不会更改命令定义。
- [解析器](../../crates/shortcuts/src/bindings/resolver.rs)支持前缀重合。短序列有完整匹配且仍有后续候选时才等待短命令，`immediate` 直接执行。绑定的 `timeout_ms` 指定等待毫秒数，默认一秒。宿主用[单调时钟](../../crates/nanobug/src/grid/workspace/deadline.rs)复核前缀、序列提示控件和诊断的截止时间。计时器早醒就继续等到截止时间。受保护的原生组字优先，其余新键先检查已到期的匹配。如果到期动作切换了输入目标，此键随原目标一起失效，不能代答刚出现的确认窗。若仍在同一文档和窗格，即使由普通模式转为插入模式，新键也按当前模式处理。等待中默认按 Esc 取消，也可改绑 `sequence.cancel`。命令序列失败不重放最后一键。文本前缀失配时先写回文字，再独立处理当前按键。按住单键时，宿主以 `Call::held()` 再查命令的 `Repeat`，连续组合不会因长按推进。
- [序列控件](../../crates/nanobug/src/grid/workspace/leader_hint/controls.rs)的多键绑定只在外层前缀有效时生效。窗口恢复后按截止时间顺序处理积压的操作，截止时间相同则外层优先。控件先到期时，翻页保留外层原有期限，回退从控件到期时刻起计算父层的等待时间。处理下一键前，再检查当前前缀是否也已到期。见[控件与外层前缀的超时测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/paging/clock.rs)。
- 查询时使用 `ws.shortcut_context()` 获取输入快照，使用 `ws.keymap.resolver.map()` 取得当前键表。`map.primary(id, &context)`、`map.effective(&context)` 提供生效键和参数。`map.explain(&keys, &context)` 说明完整按键的选择，`map.explain_prefix(&keys, &context)` 同时列出后续候选、来源与淘汰原因。两者不包含参数或变量值，也不会执行命令。动态名称用 `i18n::lookup(&definition.name)` 查找译文。
- 需要次数的 Vim 命令可用 `!vim.pending || vim.has_count`。后者只匹配独立次数，排除等待移动、寄存器或其他参数的情况。条件读取不消费输入。接受动作的命令通过 `take_window_count()` 取走次数。
- 键盘入口对运行中的命令异步等待结果，失败时只在原输入目标仍有效的情况下显示提示。取消和禁止长按不额外提示。不直接显示参数或错误附带的数据。

[公共解析用例](../../crates/shortcuts/tests/bindings.rs)覆盖优先级、条件和可控时钟。[原生用例](../../crates/nanobug/src/grid/workspace/keymap/tests.rs)经工作区按键观察标签、全屏、弹窗与延迟执行。

### 外壳和模态输入

启动页的 `start.activate` 把当前操作交给 `project.recent`、`picker.open`、`settings.open` 或 `project.close_tab`，保留原始调用来源和执行结果。Windows 的标题按钮由平台处理，其他平台的窗口按钮使用 `window.minimize`、`window.zoom` 和 `app.quit`。平台负责拖动、调整窗口大小和系统窗口消息。应用退出、重启和更新交接都要经过文档关闭流程。

[命令行安装与打包](../../crates/nanobug/src/app/headless.rs)先解析当前进程的参数，分别以 `plugins.install_zips`、`plugins.pack` 检查直接来源及对应权限。路径按原生类型保留，校验通过后才预留报告或创建包。单项安装失败仍处理同批剩余 ZIP。窗口内的安装请求仍等待用户审核。

最近项目面板使用 `recent` 模态层。鼠标按下时，工作区在根节点捕获阶段记录命中行及项目路径，把暂存文字交给筛选框，再复核同一位置的行和路径。筛选替换了该行时，本次单击或双击不能选择或打开替代项目。`project.recent_filter` 可带光标字节位置 `byte` 和扩选标记 `extend`。刷新列表、改变筛选或移动选择后，旧的第一次单击不能再触发双击打开。滚轮按所在栏交给 `project.recent_move` 或 `project.recent_scroll_preview`，动画仍由视口逐帧推进。`project.recent_close_pane` 校验指定栏仍然可见，关闭临时面板的最后一栏时等待启动页关闭结果。

启动页和项目菜单共用[最近项目记录](../../crates/nanobug/src/grid/workspace/recent_projects.rs)。加载、合并、置顶和移除记录时用 `normalized_path` 比较路径。Windows 上，盘符和网络共享路径带不带 `\\?\` 前缀都只算一个项目。列表按最近打开顺序保留第一条的原始路径，离线项目仍会保留。查看列表不会改写历史文件，下次打开或移除项目时再保存去重后的列表。

最近项目列表通过点击或滚轮切换所选项目时，取消原项目未完成的快捷键及其超时动作。点击同一项目、滚动预览或在列表边界继续滚动时保留原组合键和导航次数。

最近项目和文件树各自保留本次导航的次数。按键或点击候选完成移动时使用该次数，取消未完成的组合键后清零。进入最近项目移除确认时也清零，取消确认后再按 `j` 只移动一项。

项目标签右键和 `menu.open` 的 `kind = "project"` 使用同一入口。`project` 参数指向存活项目的宿主编号，省略时取当前项目。原生标题栏在按下时捕获项目和布局版本，松开时重新命中。切换前检查 `project.select` 和 `trust.manage` 的权限。菜单使用选中项目的有效键表，点击菜单项时再核对项目身份和授权。

工作区先确定顶层窗口和输入模式。菜单、帮助、序列提示、设置及插件管理器按该上下文解析绑定，控件从同一键表取得可见提示。点击命中的行或助记键仍要检查目标是否存在、是否启用、是否属于当前层。键盘前缀与输入法预编辑由工作区在焦点变化时清理。插件凭据和专用授权答复由所属窗口接收，通用键表不能捕获凭据。菜单的悬停回调复查当前行和等待期限，移开或关闭后过期回调失效。

快捷键帮助用 `shortcuts.select` 选择筛选结果中的条目。键盘选择按 `Reveal` 跟随选中项。鼠标按当前分数行位置命中，`top` 只用于核对点击时的首行，不能指定滚动位置。点击部分露出的条目后，视口从当前位置平滑停靠到整行。

插件大纲、定义和诊断列表在 `results` 模式显示跳转键，补全列表在 `completion` 模式显示接受键。两者都从 `plugins.activate` 读取当前按键。结果窗按 `plugins.move` 的 `to` 参数分别查询上下移动键，返回键来自 `plugins.back` 和 `plugins.escape`。底栏用 `GridKeyHints` 只显示放得下的完整操作。补全列表宽度足够时一并显示备选按键，空间不足时优先显示各命令的主键。

插件配置的范围选择和版本比较说明复用当前页面的 `plugins.activate` 主键。没有绑定时保留操作说明，省略按键。比较预览按原文显示配置值。

[Vim 菜单](../../crates/nanobug/src/grid/workspace/vim_menu.rs)的行快捷键取自打开前的上下文。底部移动、选择和关闭键取自当前菜单层，助记字母占用的按键会让位。更换配置时原位更新显示和命中范围。隐藏文件管理器或编辑区后先切换焦点，再查询可用的恢复键。若所有恢复键已解绑，通知只显示关闭结果。

设置页从一个字段直接切到另一个字段时，两个字段可能都处于 `input` 模式。[设置命令](../../crates/nanobug/src/grid/workspace/settings/commands.rs)在有待决快捷键时核对操作前后选中的树节点、表单字段和下拉选项。焦点切换会取消原序列与短键计时器。在同一字段定位光标或只滚动视口时可以继续输入后续键。

设置窗口持有未提交字段。选择可执行文件期间由文件选择器接管输入，返回后恢复原表单。应用和撤销设置时等待写入结果。插件本地安装从选择 ZIP、检查内容、展示审核到安装完成共用一次调用。审核期间查看 README 只改变最上层视图。卸载确认绑定到选中的包，安装索引加锁后再次校验摘要，避免卸载已替换的版本。会话发布新的视图后才通知调用方。更新检查、下载和重启逐步验证当前版本与可用操作，取消保存后再次发起重启仍需授权。

### 命令面板与提示

[工作区命令面板](../../crates/nanobug/src/grid/workspace/palette/)在弹窗取得焦点前用 `Registry::review` 检查每个命令和预设，记录目标、缺参及当前可用性。插件标题使用插件已发布的本地化结果，宿主标题从翻译表读取。内部命令和已停用的 Vim 专用命令不进入列表。可执行预设由所属模块通过 `Definition::preset_name` 指定名称，避免展示参数值。选中项保留 `Registration` 令牌，期间同名命令发生替换就刷新列表并等待用户重新选择。只有面板上的键盘和指针动作才标为 `Source::Palette`。`palette.execute` 拒绝空行和禁用项，关闭面板后按调用者原有的来源链、授权、取消令牌和所选目标重新校验。缺参、敏感值和确认沿用命令交互流程。控制命令等待子命令，转交完成、失败或取消状态，不复制子命令的返回数据。迟到的失败提示只交回派发前捕获的输入目标。

打开面板前，工作区先提交原输入区的暂存文字，清理预编辑、未完成的前缀和次数。活动项目中的插件命令注册或注销后，面板会按原搜索词重新筛选。键表重载后，如果同一命令及预设仍匹配，已展开的按键详情会原地刷新。

[窗口](../../crates/nanobug/src/grid/windows/palette/)用 `GridTextField`、`GridView` 和 `GridShortcut` 测量筛选框、滚动列表与按钮。面板本身的绑定使用 `modal = "palette"`，快捷键设置使用 `modal = "keymap"`，诊断结果的浏览绑定使用 `modal = "key_inspector"`。输入法候选、提交文字及粘贴正文不进入按键匹配。

[通用字段操作](../../crates/nanobug/src/grid/workspace/input_fields.rs)提供编辑参数、默认键和来源检查。[各域命令](../guide/shortcuts.md#自定义输入框按键)核对当前输入框后调用 `GridTextField::apply`。宿主只在内容改变时重筛或发布草稿。悬浮搜索期间，下层编辑器不再是 `Focused` 目标，搜索和返回命令按原文档与当前详情复核。

命令补参和插件凭据优先于面板、普通快捷键和宏录制。预编辑和正文由[输入法桥接](../../crates/nanobug/src/grid/workspace/ime.rs)送入所属草稿。敏感输入使用遮罩和可擦除存储。

[受保护输入](../../crates/nanobug/src/grid/workspace/input_fields/protected.rs)从生效键表选出当前弹窗支持的操作和显式解绑，复用同一按键解析器处理条件、冲突、长按和序列超时。文本区只允许完全由非打印键组成的序列。键鼠答复必须匹配宿主本次同步调用的请求标识和直接来源。宏、组合和插件不能代答。答复命令不携带输入值，原调用的目标、权限和取消信号保持不变。[命令确认](../../crates/nanobug/src/grid/workspace/command_bus/prompt/controls.rs)只允许执行当前页面上的操作。换页、换字段、切换窗口及重新发布键表会清除前缀，超时切换页面后不转交迟到的按键。

当独立后台作业成为中止目标、结束或收到停止请求时，工作区也检查弹窗自己的前缀。只有当前有效候选包含 `execution.cancel` 时，才撤下整条组合、计时器和提示。这样延时短键既不会中止别的作业，也不会自动确认仍在等待的弹窗。见[弹窗与后台中止测试](../../crates/nanobug/src/grid/workspace/keymap/tests/protected/interrupt.rs)。

[弹窗候选](../../crates/nanobug/src/grid/workspace/input_fields/protected/hints.rs)从此解析器读取仍在等待的序列。按钮和候选都跳过由紧急中止或当前停止按钮占用的按键。候选只包含剩余键、宿主操作名和延时。输入值、绑定参数及答复权限都留在原处理路径。[序列提示](../../crates/nanobug/src/grid/workspace/leader_hint.rs)等待 150 毫秒后，在问题框外或凭据列表的空白处单独绘制候选，不覆盖原按钮。候选区域消费点击与滚轮，原弹窗继续处理键盘输入。开始组字或前缀失效时撤下提示。

[提示查询](../../crates/nanobug/src/grid/workspace/keymap/hints.rs)只处理一个输入上下文。菜单打开前取 `let hints = ws.command_hints();`，已有原窗口的上下文时用 `ws.command_hints_for(&context)`。将查询结果交给具体窗口绘制，避免在每个候选或每个动画帧重建索引。

```rust
let hints = ws.command_hints();
let open = hints.primary("palette.open");
let release = hints.primary_for("buffer.pin", &serde_json::json!({"pinned": false}));
let alternatives = hints.keys("buffer.unpin", &serde_json::json!({}));
```

查询只返回当前竞争胜出的真实按键，主键优先，别名、参数和默认值由命令定义比较。无键时返回 `None` 或空列表。不能用旧默认键补空值。命令标识和可用性独立于绑定，鼠标入口在解绑后仍可用。项目菜单、文件标签、命令面板按钮和底部说明读同一份查询。活动栏按图标动作匹配主键，Alt 字母和悬停提示共用结果。帮助保留打开前的焦点和搜索条件，绑定变化时刷新结果。[Leader 候选](../../crates/nanobug/src/grid/workspace/keymap/pending.rs)来自当前有效序列，只有仍有后续操作的分组才出现。按键续输和提示点击共用同一前缀。显式绑定的后缀优先于翻页和返回控件。点击时复核当前窗口、等待期限及命令注册身份，执行叶命令前清除前缀。

序列提示的页脚、翻页说明和按键分发共用首键判断。外层前缀加上控件首键后，若在原输入区有完整匹配、显式解绑或更长的候选，就从本次提示中排除以该键开头的控件绑定。其余绑定沿用原排序和中止键限制，鼠标操作独立保留。见[提示栏与实际按键测试](../../crates/nanobug/src/grid/workspace/keymap/tests/control_display.rs)。

[按键提示](../../crates/nanobug/src/grid/workspace/leader_hint.rs)把当前页可点击的续键行和回退按钮的实际范围交给工作区。只有在有效期内用左键按下同一输入目标的这些区域，鼠标捕获才会保留暂存文字。前缀或页码改变时更新元素标识，候选使用全局行号。松开鼠标时，候选行和页脚共用[上下文和截止时间检查](../../crates/nanobug/src/grid/workspace/keymap/pending.rs)。即使焦点未移动，自动补全等绑定条件发生变化也会使旧前缀失效。受保护输入和宏等待的只读提示沿用各自的输入规则。

[序列控件](../../crates/nanobug/src/grid/workspace/leader_hint/controls.rs)只在直接键鼠操作仍归当前文本前缀时推迟命令入口的写回。翻页保留前缀和原截止时间。返回父层时，[暂存文字](../../crates/nanobug/src/grid/workspace/keymap/text.rs)按物理按键对应的层级和字节位置截断，宏录制退到同一层。首层回退或取消时将剩余文字交给原输入区。见[回退与回放](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/navigation.rs)和[翻页与跨页释放](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/paging.rs)。

[命令面板](../../crates/nanobug/src/grid/workspace/palette/mod.rs)先处理录键、诊断与原生组字。搜索框已有文本前缀时才检查序列控件。多键控件失配时，先将暂存文字写回原输入区，再关闭提示，避免文件名等输入框丢字。见[文本输入区测试](../../crates/nanobug/src/grid/workspace/keymap/tests/fields.rs)。

多键控件先解析自己的完整绑定、后续键和显式解绑。若 `Esc` 没有匹配这些规则，宿主取消未完成的控件并清除它的计时器。文本输入区沿用单独按 `Esc` 的规则，保留提示上的改键与解绑，默认由原输入区写回文字并处理取消。非文本模式保留外层前缀。见[嵌套控件取消测试](../../crates/nanobug/src/grid/workspace/keymap/tests/nested_cancel.rs)。

[候选行](../../crates/nanobug/src/grid/workspace/leader_hint/candidate.rs)在按下时记录窗口、提示代次、全局行号和原选项。松开时重新查询该行，确认键序列、分组或 Vim 动作仍匹配，再用原注册身份和截止时间执行。Vim 收到新输入后清除按压记录，避免把同一个动作误用到新的操作符或次数上。拼写建议另查输入来源、文档、版本和光标位置，包括命令历史草稿。普通重绘保留有效的按压。

[快捷键设置](../../crates/nanobug/src/grid/workspace/palette/center/)从注册表、当前键表和本机配置构造列表。写入时只认可当前工作区持有的范围、来源和条目快照。修改继承键时会在所选层补一条显式解绑，修改已有条目时先复核原行。确认冲突或还原前再次比对整个预览范围。`keymap.control` 的浏览与查看按各页面的可用性判断。提交、删除、提升作用域和导入审查等写操作另查交互来源与 `keymap.write`。从设置页运行组合命令时，要求使用原调用者的权限并等待实际结果。绑定和方案变更通过 `keymap.edit`、`keymap.select_profile`、`keymap.reset_profile` 和 `keymap.set_vim` 执行。外部文本修改沿窗口的上一级页面刷新列表，保留当前草稿，后续写入仍会检查磁盘上的版本。

[窗口](../../crates/nanobug/src/grid/windows/palette/center/)持有输入焦点、字段和滚动状态。工作区在切换页面、配置作用域或进入录键前先把暂存文字交给原输入框。目标改变后，取消原快捷键前缀、计时器和候选提示。列表改选和草稿换字段沿用 `palette.move` 的目标检查，同一字段内移动光标保留组合键。录制仅捕获显式开始后的物理按键，重复事件不追加，停止或空闲超时写入草稿，失焦取消录制。设置页离开前仍执行已有的草稿检查。

快捷键设置的多个页面共用 `modal = "keymap"`。窗口通过 `center_target` 区分「更多」、方案和 Vim 选项、组合列表、编辑分区、删除审查、导入预览、冲突选项和待审项。审查目标包含配置快照和条目标识。即使行号相同，删除步骤后移到该行的下一步也不会接收原前缀。通过 `keymap.control`、`palette.execute` 或 `palette.close` 进入和返回时，工作区共用这项检查。

清除筛选时按原列表中的条目判断目标。无匹配项时没有选中目标，重新显示的首项不能沿用之前的快捷键。同一组合在结果列表中的位置改变时仍可继续输入原快捷键。

若下一次按键触发到期的短命令，工作区比较命令执行前后的目标，避免该键直接回答刚出现的问题。仅把暂存文字写回搜索框时，筛选结果可能回到首行，下一键仍交给原输入框。

[单次诊断](../../crates/nanobug/src/grid/workspace/palette/diagnosis.rs)由 `keymap.diagnose` 显式启动。诊断器保留启动时的焦点和一组物理键，用 `Keymap::continuation_delay` 和 `longest_match` 检查手工序列。需要跟进 Vim 后继键时，`next_slot` 推算下一段的语法位置。每个位置分别查询有效绑定与淘汰原因，不调用实时分发、Vim 动作或宏录制。候选只传递标识、按键、层级、来源和匹配理由。定位设置调用 `keymap.open`，可选字段为 `command`、`keys`、`origin`。来源是定位标签，不能当成可以任意打开的文件路径。

### Vim 编辑命令

[命令目录](../../crates/vim/src/editor_command/catalog.rs)为每个动作指定稳定 ID、翻译键和语法角色。[工作区](../../crates/nanobug/src/grid/workspace/vim_commands.rs)校验当前编辑区，按命令语义调用编辑模型。按键和直接调用共享视口测量、选区、修改通知、寄存器与撤销。宏记录原始输入，点重复记录已经解析的动作。允许后台执行的单步文档操作使用同一文档的私有视图和寄存器，随后刷新活动视图。

[默认绑定](../../crates/nanobug/src/grid/workspace/vim_commands/bindings.rs)分开声明普通动作、操作符后缀、前缀组和文本对象。条件 `vim.position` 表示当前位置，如 `command`、`operator`、`inner`、`around`、`g`、`z`、`input` 和 `argument`。插入模式的 `Ctrl+G`、`Ctrl+X` 后续动作分别使用 `insert_control`、`completion`，选择模式使用 `select`。拼写候选使用 `spelling`，`vim.spell.choose` 和 `command_history.spell` 的 `index` 从 1 起算。提示查询当前键表，点击直接提交序号，替换前检查文档版本。`vim.operator` 是待决操作符的命令 ID，空字符串表示无操作符。寄存器名、查找字符、替换参数和字面编码由语法层接收。次数与操作符后次数相乘后交给范围算法。

[已提交文字](../../crates/nanobug/src/grid/workspace/keyboard/committed.rs)按焦点交给 `text.commit` 或 `command_history.commit`，方向键、候选键和快捷键解析只接收物理键与宏录制的按键。两条命令都要求 `edit.input`，`paste` 只控制已提供文字是否跳过语言映射、缩写和自动补全。读取剪贴板另由 `text.paste`、`edit.paste` 或 `command_history.paste` 检查权限。输入法预编辑、受保护的参数输入和各窗口文本框保留各自的原生输入通道。

[指针命令](../../crates/nanobug/src/grid/workspace/pointer/commands.rs)接收布局测得的文档位置。`edit.select_range` 保留锚点与活动端的方向，`edit.open_fold` 打开对应行的折叠。`[` 或 `]` 后在正文按中键时使用对应的寄存器粘贴命令，正文其他位置的中键不产生这类操作。

Ex 命令行与[历史窗口](../../crates/nanobug/src/grid/workspace/command_window/commands.rs)分别通过 `vim.prompt.submit` 和 `command_history.run` 提交已有内容。两者都不接收脚本文本参数。提交用户当前的 Ex 草稿时，宿主检查整个调用链，拒绝宏、组合、插件和后台任务代为提交。只有用户本人直接回放的录制帧，才能提交同一请求、同一层从 `vim.open_ex` 开始的命令行。复制进寄存器的文本和受限来源无此权限。`q` 后的 `:`、`/` 和 `?` 在 `vim.position == "record"` 时绑定到 `command_history.open`，字母、数字及 `"` 仍是寄存器名。编辑历史行的 `command_history.edit` 使用对应 `EditorCommand` 的稳定 ID，只影响临时文档。

[宿主分发](../../crates/nanobug/src/grid/workspace/vim_commands/dispatch.rs)保留实际来源、目标、权限及取消令牌。`vim_destination` 与 `invoke_vim_line` 把解析后的动作交给相应命令。只有同一条 Ex 请求的目标命令可消费一次命令行标记，决定如何解读带转义的文件名或省略的实参。确认后恢复原请求，新的子调用不能继承该标记。配置、菜单和插件直接提供的路径按字面处理。菜单右侧的原生 Vim 语法由 `vim.menu.execute` 在原调用中解释，产生的宿主动作逐一检查权限。

[脚本续行](../../crates/nanobug/src/grid/workspace/ex_commands/continuation.rs)在待决请求期间保存脚本栈及管道剩余语句。同步修改和已经完成的导航可以更新隐式文档目标，显式指定的目标保持不变。等待、保存、插件与[外部进程](../../crates/nanobug/src/grid/workspace/vim_commands/shell.rs)返回实际完成结果后再继续。过滤成功且目标和版本仍匹配时才替换原范围并更新点重复。文档撤销覆盖该次替换，已发生的进程和文件副作用仍保留。剪贴板脚本 `vim.execute_clipboard` 每次确认后再读取，重定向追加另查读取权限，结束时再次核对写入权限。

[Ex 命令行](../../crates/vim/src/commands.rs)在写入历史和详细诊断之前识别受保护的程序参数和预览缓冲区的 `+命令`。含这些参数的整行不保留，包括缩写、命令修饰符、管道和 `:execute` 中的命令字面量。对用户命令，检查时复用当前缓冲区的名称解析和参数展开，不执行命令。提交后即使取消确认，`@:` 和 `:` 寄存器也不会取出更早的操作。下一条普通命令可以正常进入历史并重复。

`:execute`、`:exe` 和 `@=` 的草稿共用[表达式解析器](../../crates/vim/src/expression/parser.rs)。[静态检查](../../crates/vim/src/expression/parser/inspection.rs)复用字符串转义、数字、括号、算术、条件选择、列表和字典取值、下标、切片与 `.`、`..` 拼接规则。检查期间不读取变量、选项或寄存器，不调用脚本、编辑器函数或正则引擎。对 `trim`、大小写转换、`join`、`get`、`printf` 等可由参数确定的文本操作，复用求值器的纯转换规则，将结果放回原来的拼接位置。遇到未知条件或下标时，分别检查可能的分支、元素和默认值。保留动态部分前后的字面量和外层引号，再按[脚本分行规则](../../crates/vim/src/script.rs)分辨管道、续行和正文。引号、括号或下标尚未闭合时，已识别出的参数仍受保护。

`split` 可静态拆分固定文本、`\V` 纯文本、常用转义符、`\s`、`[0-9]`、ASCII 文本中的 `\d` 和不超过 32 字节的简单字符集合。上述单字符分隔符可带 `\+`。分隔符来自变量或模式超出这个范围时，检查原文和空白分词两种结果。命令名来自变量、寄存器或函数时，除空串和普通占位文本外，还用 `te` 和 `pb` 检查可见参数。只引用变量或把结果放在 `echo` 的引号里，不会仅因命令名未知而隐藏草稿。

Ex 行内的 `Ctrl+R =` 把候选文本的首行放到原光标处，预判和实际插入[共用字素替换与退格规则](../../crates/vim/src/command_prompt.rs)。`Ctrl+\ e` 把换行换成空格后按整行检查。两种输入在预编辑、提交、求值失败和取消时都保护 `=` 草稿与录制，成功后再检查实际结果。受保护表达式的错误详情用掩码代替，以免诊断带出变量名。普通表达式仍显示具体错误。

每个表达式的检查上限为 64 KiB 源码、32 层嵌套、32 次解析和 32 个候选文本。各次解析的源码、词法单元和中间值共享 2 MiB 的估算预算，包括集合元素的存储、候选拼接和未完成草稿的字面量片段。检查器在展开重复项、追加分隔符或格式化文本前核对剩余预算。遇到语法错误可以缩短草稿重试，任何分支超限时则立即隐藏草稿并停止记录。嵌套命令和用户命令合计最多展开 16 次。

静态检查只能识别源码中可见的命令和参数，任意函数输出和运行时数据仍需在执行时按实际操作校验权限及确认。回归见 [Vim 历史和回放](../../crates/vim/tests/protected_ex.rs)与[宿主录制和取消](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/protected_ex.rs)。

[宏调度](../../crates/nanobug/src/grid/workspace/macros/)复用按键解析器与命令注册表。原始输入和上屏文字分别交给键表和文本入口，等待时仅真实输入可以确认、补参和中止。根调用保留来源、权限、目标和取消令牌，子调用附加 `Origin::Macro`。异步步骤通过 `Execution::wait_guarded_before` 等待回执。命令库在发布结果时记录单调时钟，只有在截止时间前发布的结果才能继续回放。界面稍晚处理不会误丢及时送达的结果。每段实际修改进入同一文档历史组，等待期间释放编辑上下文。继续前校验当前焦点和文档版本，只跟随本链已确认的宿主导航。每次调用读取一次[本机配置](../guide/shortcuts.md#录制回放与停止宏)，按事件逐步消耗预算，长循环分段让界面处理消息。测试见[回放与中止](../../crates/nanobug/src/grid/workspace/keymap/tests/macros.rs)。

[中止输入](../../crates/nanobug/src/grid/workspace/macros/controls.rs)按当前任务分流。独立外部作业不占用前台解析器，`execution.cancel` 与同前缀的普通绑定一起交给当前页面处理。列表、草稿和审查页共用同一套目标检查，改选、换页或离开后返回都会清除旧前缀。诊断及录键保留完整按键。补参与风险确认优先接收紧急中止键，问题属于回放请求时才连同宏一起停止。

独立外部作业变更时，[前缀管理](../../crates/nanobug/src/grid/workspace/keymap/pending.rs)只撤下仍包含中止操作的前台组合及其计时器。普通文字前缀可以继续。紧急键、鼠标捕获、滚动带动光标或切换焦点等操作强制提交暂存文字时，[文字写回](../../crates/nanobug/src/grid/workspace/keymap/text.rs)把分界和文字一起交给原编辑器。回放时分界两侧的按键分别解析。失配后继续处理的普通按键仍可改绑，超时才按短键规则处理。

[录制中的前缀](../../crates/nanobug/src/grid/workspace/keymap/recording.rs)随主解析器暂存实际按键。窗口次数的数字和 Delete 归入当前层，鼠标进入分组不增加按键，退回时只丢弃退出层的输入。命令命中后，录制与执行按相同的 Vim 语法位置检查后缀。操作符接手时先录入已接受的按键，尚未匹配完的动作别名继续等待。中止绑定、失配和主动取消的非文字组合不会录入宏。

[窗格次数](../../crates/nanobug/src/grid/workspace/window_keys.rs)在每个子组首次接受数字或 `Delete` 时保存进入该组前的次数。键盘和鼠标返回父层时，主解析器按前缀深度恢复原值，无需开启宏录制。显式续键优先，命中窗格命令后再将保留的次数与前置次数相乘。绑定已指定 `count` 时沿用该值。见[窗格宽度与回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/window_count.rs)。

前缀按输入顺序记录每次点击分组的深度。仍在所选分组内时，按键或超时命中的操作按命令 ID 和可公开的预设录制。没有短命令时，丢弃残缺的组合。若有文字写回，只记录交付的文字。退回到点击前的层级后恢复实键录制。页脚关闭和回退不单独录入宏。见[离屏点击和回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer.rs)。

操作符受长绑定影响而延迟生效时，录制器以 Vim 接手的时刻区分两种情况。

- 接手前已在前缀内点过分组，即使只点了后面的动作分组，已接受的语法步骤也按命令录入。后续动作中选过的分组继续随未完成的别名等待。`MacroInput::MotionCount` 仅在回放到相同的待决操作符且尚无动作次数时恢复计数。见[插件多层分组测试](../../crates/nanobug/src/grid/workspace/plugins/command_tests/keymaps/groups.rs)。
- 实键已经让 Vim 接手，之后才点击动作时，操作符仍按当前键表解释。`MacroInput::VimSuffix` 保留所选动作 ID 和接受动作的语法位置。若实键仍在等待较长绑定，[回放入口](../../crates/nanobug/src/grid/workspace/macros/input.rs)先按当前键表解析完整的语法步骤，再交给注册表校验并执行所选动作。无法到达该位置时停止回放，避免后继按键意外补全操作符。见[操作符与换绑测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/boundary.rs)。

[原生粘贴](../../crates/nanobug/src/grid/workspace/keyboard.rs)先提交原编辑器的暂存文字及分界，再记录 `MacroInput::Paste`。回放到此处才由 `text.paste` 检查权限并读取当前剪贴板。[菜单、面板和鼠标选中的命令](../../crates/nanobug/src/grid/workspace/command_bus/mod.rs)在 `prepare_command_input` 交付暂存文字之后、注册表执行之前录制，沿用原始参数与目标的录制规则。见[录制顺序与权限测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/recording.rs)。

如果没有录入的操作清空了已交给 Vim 的次数、寄存器选择或操作符，宿主会记录 `MacroInput::CancelPending`。按命令录入的选择绕过按键解析器，若绑定已经清掉独立次数，或窗格命令已将其纳入参数，宿主也会在该命令前记录这处分界。只关闭候选且仍保留次数时，录制也保留这次计数。回放只清理本次回放尚未完成的按键前缀和编辑器语法，保留先前的操作及独立实键流。见[录制和回放的对照测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/aborted.rs)和[点击后的次数测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/pointer/consumption.rs)。

回放或睡眠暂停期间，真实按键先于睡眠队列检查 `execution.cancel`。中止序列通过 `Resolver::independent` 共享当前键表，单独维护前缀和截止时间，回放帧无法推进该序列。中止键与其他绑定共享前缀时遵循最长匹配、立即执行和超时设置。正常完成睡眠后按原序分发缓存的按键，中止时丢弃本次等待的缓存和计时器。

另一个寄存器正在录制时，异步等待期间的实键随前缀暂存。普通组合成功或前缀还原成文字时才交给原录制。失配末键继续走正常输入并自行录制一次。超时保留等待分界，回执完成等强制写回保留文字分界。真正的中止组合和人工答复均不进入录制。

键盘自动重复产生的文字保留按键、实际字符和重复状态。回放时优先检查当前键表的重复策略。一次按键若先写回文字再处理后续动作，工作区须在 `text.commit` 成功后按回放链的回执重新校验目标、焦点和版本。写入失败或目标过期时，后续动作不会执行。

宏等待异步回执时，[只读候选](../../crates/nanobug/src/grid/workspace/leader_hint/passive.rs)从真实输入的解析器取后继键、短命令和超时时长，沿用 150 ms 开启延迟。已有补参或凭据框时，只显示该框的本地答复。两类提示都过滤保留键，不提供点击操作。睡眠队列不发布这组候选。

中止序列与 Vim 操作符共享前缀时，独立解析器先查完整的手动绑定和解绑。没有显式分支时，[Vim 组合查询](../../crates/nanobug/src/grid/workspace/vim_commands/combinations.rs)按操作符后的语法位置检查动作别名、文本对象和次数。合法输入先结束回放，再把已按前缀和当前实键交给前台解析，原始按键各录制一次。无效后缀只触发提示，不推进回放或代答确认。

手动长序列覆盖自动组合的后续按键时，外层解析器用当前上下文的显式绑定决定立即执行和等待时间。到期时先复核输入目标。仅在当前序列没有完整指派或解绑时，才按各语法位置依次查找最长匹配，核实最后一步可作为后继动作，再交给命令系统。可点击的短动作和只读提示都从这条路径取名。录制保留收到的实键及一次超时，Vim 按实际生效的动作和次数处理点重复。

暂停宏的寄存器选择和次数仍归回放持有。在普通模式的命令位置，[实键上下文](../../crates/nanobug/src/grid/workspace/keymap/context.rs)按接管后的状态计算候选和窗口条件。真人接管后重新核对上下文，再提交操作。其他待决语法和确认不接受这一自动补全。见[操作符超时、点击与回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/deadline.rs)。

普通序列、Vim 组合及只读提示按当前输入归属检查尚未按下的键。紧急中止键和停止助记键会在分组和选择主要别名前被排除。点击候选时重新检查作业状态。前台解析器仍在等待时，即使所有候选都被过滤，`sequence.cancel` 仍可取消该前缀。受保护输入和等待回放的独立解析器继续自行处理取消。见[等待期间的按键与候选测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes.rs)。

菜单、命令面板、帮助与序列控件按同一次查询的中止键状态选择可用绑定。Vim 组合对前缀和后继分别检查。命令面板保留完整的有效预设，只从显示和搜索的快捷键中排除已占用的按键。诊断和录键仍接收完整实键。见[快捷键展示与诊断测试](../../crates/nanobug/src/grid/workspace/keymap/tests/palette/interrupt.rs)。

其他异步等待没有睡眠队列。真实输入在中止分支和普通分支分开后仍保留完整前缀。普通绑定命中或短键到期时，由键盘入口接手并执行一次。若正在录制，只有匹配的普通操作会留下原键和必要的超时分界。非文字组合失配时只提示，不把末键交给 Vim 或等待中的确认。显式文字前缀沿用[原目标写回](../../crates/nanobug/src/grid/workspace/keymap/text.rs)。用户接手暂停的插入或替换时保留插入点，清除宏的次数与块操作，并开启独立的撤销单元。见[等待中的按键测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt.rs)。

[插件命令入口](../../crates/nanobug/src/grid/workspace/plugins/commands/ingress.rs)按可见注册解析 `:plugin`。短名或别名匹配多个命令时拒绝调用。普通绑定、Ex 命令和混合管道都保留宏来源。纯脚本由 Vim 解释。脚本语句后跟宿主命令时，工作区接收完整管道，按条件和异常分支逐句执行，等待异步操作后再决定是否继续。见[管道、菜单与面板测试](../../crates/nanobug/src/grid/workspace/plugins/command_tests/keymaps/ingress.rs)。

[组合查询](../../crates/nanobug/src/grid/workspace/vim_commands/combinations.rs)按当前方案和语法位置查有效绑定。完整的手动绑定或解绑仅覆盖对应分支。共享前缀失配时先核对已接收的各段能否组成有效语法，再交付相应前缀命令，未完成的别名保留已接收的部分。每个物理按键只记一次，解析失败会连同次数和操作符一起清除。原生测试见[按键与命令](../../crates/nanobug/src/grid/workspace/vim_commands/tests.rs)和[延迟提示](../../crates/nanobug/src/grid/workspace/leader_hint/native_tests/mappings.rs)。

进入操作符或分组后，[按键上下文](../../crates/nanobug/src/grid/workspace/keymap/context.rs)会撤下窗口导航和终端面板的条件。自动组合、到期动作、候选点击、命令面板和帮助都按后继所在的语法位置重新筛选绑定。缺失的条件在取反时仍不匹配。见[操作符条件与优先级测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/context.rs)。

操作符后的次数由 [Vim 的 `OperatorCount`](../../crates/vim/src/input.rs) 解析。等待更长的手动绑定时，已解析的次数随操作符保留。实键接管、候选及点击都检查别名的首键是否会编辑这次计数。数字与 `Delete` 在次数删空后恢复原有绑定，已进入的多键别名仍按其后续键解析。见[次数与候选测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/interrupt/routes/counts.rs)。

[提示栏续键回放](../../crates/nanobug/src/grid/workspace/leader_hint/controls/recording.rs)先查完整绑定与解绑。没有待决前缀时，Vim 判断续键能否编辑命令或动作的次数。若分派时才恢复延迟的操作符和次数，宿主会复核输入目标。只有目标不变且 `Vim::consumes_count_key` 确认当前按键仍用于编辑次数，才交给编辑器处理。无效续键不会单独重试。见[实键、回放和点重复对照](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/counts.rs)。

`Hints::vim_keys` 在首次查询 Vim 命令时生成当前上下文中的两段式快捷键。`vim_groups` 分别检查前缀与后继键，进入语法等待时暂停文本输入。主键排序同时考虑两段的主键标记、层级与方案。帮助用内置分组识别应被替换的旧示例，展示当前生效的组合或未绑定状态。

[面板按键详情](../../crates/nanobug/src/grid/workspace/palette/details.rs)和帮助示例共用 `vim_combinations`，每个后继动作先显示首选组合，展开后显示其余有效别名。鼠标选择语法候选时，`VimChoice::resolve` 按当前目标、操作符和语法位置重新检查绑定。共享前缀需要的命令和终结动作均以鼠标来源调用，不合成键盘事件。

### 编辑方式切换

[本机按键配置](#本机按键配置)发布时，先把原输入目标未命中的文本前缀写回，取消未上屏的预编辑和未完成的命令。对当前项目各视图调用 `set_vim_enabled`，在新建视图首次显示时同步当前偏好。关闭时移除有效键表中的 Vim 命令绑定，保留用户文件与显式解绑。命令面板、插件和程序调用共用停用检查，保存过程跳过 Vim 脚本回调。插件显式调用普通文档操作仍须满足来源、授权和目标校验，输入法组字期间不能接管文档。

常规编辑的 `mode` 为 `plain`，字面查找时为 `search` 且 `!vim.enabled`。常规选区使用有方向的两个插入位置，结束位置不取字符。原 Vim 可视选区在第一次修改前保留形状、方向与显示列，矩形编辑按行逆序应用，一步撤销。连续上屏合并到同一段，移动、粘贴和历史跳转结束当前输入段。结果列表发布 `results.active`，仅在浏览时优先处理打开和关闭操作，查找输入仍先处理确认。

工作区用 `FocusTarget::FilePreview` 和 `FocusTarget::NativeEditor` 区分只读文件预览与原生面板编辑器。操作前复查当前焦点、打开实例和修订。面板写入通过所属视图报告变更，写盘仍单独验证 `NativeDocument` 授权。[终端输入](../../crates/nanobug/src/grid/workspace/terminal/commands.rs)把上屏文字和控制字节交给原 PTY。回看中的 `terminal.open_ex` 和 `terminal.search` 依赖 Vim。点击 `terminal.place_cursor` 复核原文档、窗格和滚动后的视口。裸 `:terminal` 使用 `terminal.open`，带程序参数时改由 `terminal.run` 同时校验 `terminal.open` 和 `shell.run`。程序参数以受保护值传递，每次单独确认。原生宿主测试通过每个 GPUI 测试应用独立的内存剪贴板传递完整条目，正式程序使用平台剪贴板。

终端纵向滚轮由 `terminal.scroll` 按整行处理。仅直接指针事件可指定当前项目中未聚焦的可见终端，按窗格、缓冲区和打开实例复核目标。退出输入还需 `terminal.review` 权限。回看光标与选区由终端维护，只有焦点所在的终端同步输入法和清理按键前缀。横向滚动与逐帧插值留在[终端视口](../../crates/nanobug/src/grid/windows/terminal/view.rs)。

### 本机按键配置

窗口初始化时，`Options::editor_data_directory` 选择本机数据目录。显式 `--plugin-profile` 和 `--plugin-dev-profile` 使用指定目录下的 `data`，探针不会读取日常按键配置。按键表由 [workspace/keymap](../../crates/nanobug/src/grid/workspace/keymap/) 持有。项目根目录已经通过启动或打开入口规范化，再由 `normalized_path` 统一普通路径、Windows 盘符及 UNC 长路径前缀。以该路径的平台编码字节计算 SHA-256 十六进制文件名，文件只保存在本机。活动项目切换后，`reset_tab_view` 通过 `sync_keymap_project` 再关联当前项目实例，独立文件与启动页只使用全局选择。

首次加载在交付第一个按键前完成。`DirectoryHints` 保留一份原生目录订阅，[目录监听](../../crates/nanobug/src/grid/workspace/keymap/watch.rs)忽略访问事件并合并短时连续写入。组合、用户绑定、当前项目绑定和本机方案是同一组，任一组内事件都会在后台取得组锁后重新读取关联文件。直接修改与项目切换会使进行中的旧读取失效。相同结果不会重置输入。错误只显示相对文件名及行列，保留上次成功解析的内容。语法修复后按新的通知恢复，不对空闲窗口做定时检查。[用户配置格式](../guide/shortcuts.md#按键方案和项目偏好)

启动后首次完整读取本机方案目录时，[方案失效处理](../../crates/nanobug/src/grid/workspace/keymap/config/retirement.rs)会核对 `keymaps/projects/` 里的项目偏好，包括尚未打开的项目。目录读取不完整时，等下一次完整读取再核对。单个方案解析失败时保留原选择，后续确认该方案停用或移除才回退。

确认本机方案停用、移除或插件撤回方案声明时，宿主核对未打开项目里涉及这些方案的选择。项目偏好目录未能完整列出时，保留本次核对范围，等重新加载配置时再列目录。只有个别文件读取失败时，后续完整刷新只补查这些文件。若又有方案被移除，同一轮读取会一并处理旧的补查。普通项目切换、按键查询和临时缺少插件命令均不触发目录扫描。

补查记录只在当前配置实例内有效。切换到待查项目时，宿主用本次读取的偏好核对该文件和未完成的目录扫描所涉及的方案。读取失败时保留补查记录，即使缓存里还有该项目上一次的偏好，切到其他项目后也会在下一次完整刷新时重试。

宿主按最新的完整方案列表判断本机方案是否仍然失效。插件只有明确撤回声明才会触发回退，声明恢复时即取消对应的未读检查，即使当前项目的命令还没就绪。首次读到偏好时若用户已另选有效方案，保留新选择。

宿主按文件路径记录待处理的方案选择。自动写回前检查本机数据目录、项目偏好目录、目标文件及锁文件，跳过符号链接和 Windows 重解析点。加锁后复核原选择，只改写仍指向该方案的字段，保留 Vim、绑定和注释。未打开的项目如果绑定了组合命令，宿主用该项目自己的组合定义校验参数。写入失败时只暂停对应文件里的旧选择。

管理入口与绑定通过 `ws.execute_command` 调用同一组命令。下面均为参数对象，`scope` 缺省为 `global`。项目指当前目录项目，项目偏好和用户偏好在不同文件里独立保存。

| 命令 | 参数示例 | 作用 |
| --- | --- | --- |
| `keymap.select_profile` | `{"scope":"project","profile":"builtin"}` | 显式选择内置或已启用的方案 |
| `keymap.reset_profile` | `{"scope":"project"}` | 清除这一层的方案选择，恢复继承，不删除绑定 |
| `keymap.set_vim` | `{"enabled":false}` | 仅改 Vim 偏好，省略 `enabled` 可恢复继承 |
| `keymap.edit` | `{"scope":"session","binding":{"keys":"F8","command":"buffer.pin"}}` | 追加一条绑定。`scope` 还可选 `global` 或 `project`。提供从零起的 `index` 时替换该项，仅给索引则删除该项 |
| `keymap.edit` | `{"scope":"project","bindings":[{"keys":"F8","unbind":true}]}` | 整体替换该层，传空数组清空。不能与 `index`、`binding` 混用 |

管理界面用 `ws.keymap_bindings(scope)` 读取有序绑定，保持索引与文本一致。新参数经 `Registry::validate_preset` 校验类型、别名预设和敏感标记，不依赖当前焦点下能否执行。缺失的命令保留原有占位及参数，新增常量要等注册后再验证。不要把凭据写进参数，留空由命令交互补齐。

诊断中的 `origin` 使用相对文件名及从一开始的绑定序号，例如 `keymaps/user.toml#1`，会话项写成 `session#1`。修改命令用从零开始的数组索引。参照[原生配置用例](../../crates/nanobug/src/grid/workspace/keymap/tests/config.rs)复核文件定位、损坏恢复、项目切换及重新注册。

批量编辑调用 `ws.prepare_keymap_bindings(scope, entries)` 校验候选，再用 `ws.commit_keymap(plan, window, cx)` 提交一层。项目切换、命令注册变化、文件内容过期或原子替换失败都会阻止提交。会话项没有磁盘路径。

[配置导入](../../crates/nanobug/src/grid/workspace/keymap/config/transfer/import.rs)使用 `ws.command_profile(true)` 校验所有引用到全局定义的项目和方案，只改写全局及当前项目中已选中的条目。预览保存原文件摘要及命令注册代次，每次调整决定后依据候选组合图重新审查。提交前调用 `Profile::prepare` 校验并生成变更集，将[本机备份](../../crates/nanobug/src/grid/workspace/keymap/config/transfer/backup.rs)和配置交给同一次分组写入，全部成功后刷新工作区。恢复只使用宿主推导的目标路径，核对项目标识、备份和现有文件的摘要。单独审查或修复导入项时，同步更新仍匹配的恢复记录。

[交换文件](../../crates/nanobug/src/grid/workspace/keymap/config/transfer.rs)沿用版本 1。各范围的可选字段 `missing` 只记录本范围导出的组合步骤直接引用、源配置明确保留的缺失 `user.*` 标识。空集合省略，旧文件缺少该字段时按空集合处理。项目调用已删除的全局命令时，按项目记录该引用，避免只为项目步骤修改全局配置。预览拒绝未引用、格式错误或在包内已有可用定义的缺失标识。导入按实际选中的调用者写入，目标机已有可用定义时使用原定义及其风险。

[风险审查](../../crates/nanobug/src/grid/workspace/keymap/config/transfer/review.rs)用 `Registry::review_preset` 解析别名、默认值、敏感字段及实际选项，不调用处理器。组合的动态参数保留来源，风险由编译器保守判定。本机 `import_review` 记录该条目的审查摘要，导出时移除，交换文件携带该字段的有效值会被拒绝。项目覆盖或插件注册变化时重新检查整条依赖链，暂未通过的绑定占住原键。组合在执行前由 `Host::check_enabled` 检查，避免在缺失或未审查的步骤之前执行其他操作。可用[原生迁移测试](../../crates/nanobug/src/grid/workspace/keymap/tests/center/transfer.rs)和[导入安全测试](../../crates/nanobug/src/grid/workspace/keymap/tests/center/transfer/safety.rs)验证。操作入口见[导出与导入快捷键](../guide/shortcuts.md#导出与导入快捷键)。

[插件按键收集](../../crates/nanobug/src/grid/workspace/plugins/shortcuts/contributions.rs)依据当前项目、已启用的包和注册表构造 [Contribution](../../crates/nanobug/src/plugins/keymaps.rs)。普通默认键仅指向当前插件的用户命令。命名方案可引用其他公开命令。包内方案必须有绑定，任一目标缺失、不可见或预设无效时，宿主保留方案名，用空列表标记整套方案暂不可用。此时不提供选择或执行入口，已保存的选择留待重新校验。`Contributions::publish` 按包声明的方案名识别更新中移除的方案，禁用或卸载包时由 `Contributions::remove` 清理其全部方案。`ws.publish_keymap(window, cx)` 处理已失效的选择并更新解析器。新方案要由用户选择 `plugin.<namespace>.<name>` 才会生效。

## 文档与窗口

编辑区页签由 `crates/nanobug/src/grid/windows/editor/header.rs` 布局并处理命中和固定顺序。`crates/nanobug/src/grid/windows/vim_menu/tabs.rs` 组装页签菜单，复用 `GridMenu` 和 `GridShortcut`。`crates/nanobug/src/grid/workspace/tab_menu.rs` 捕获项目、分屏和缓冲区标识，`tab_menu/actions.rs` 执行操作，`tab_menu/history.rs` 管理项目内关闭记录和视图移动。批量关闭通过 `buffer_management.rs` 选取范围，和 `editor_close.rs` 共用未保存确认。

`grid/windows/manager/menu.rs` 管理文件菜单的选中路径、可用操作与助记键，`manager/dialog.rs` 负责文件名输入和回收站确认。`grid/workspace/explorer/` 把键盘、鼠标及文件动作接入工作区。文件管理器和文件选择器共用 `grid/workspace/file_operations.rs` 中的后台操作、未保存缓冲区检查和历史记录。文件菜单复用 `GridMenu` 及插件命令分发。

`EditorWindow` 和 `ManagerWindow` 共用 [GridWindow](../ui_components/grid_window.md) 划分标题、固定行和正文视口。编辑区的缓冲区集合、活动索引、寄存器和输入状态保持私有，调用方通过只读查询、编辑操作和版本校验后的批量事务完成工作。文件管理器同样封装目录树、选择、滚动、文件操作历史和延迟按键状态。跨窗口协调通过操作接口进行，例如编辑文档后使文件历史失效、移动文件后同步缓冲区路径。原生输入法仍由 `workspace/ime.rs` 统一按焦点和模式切换，各窗口保留自身的预编辑或文本状态。

编辑窗口在 `editor/header.rs` 保存 buffer 标题的完整可见范围与独立浏览锚点，`editor/header/edges.rs` 暴露相邻标题的局部内容，`editor/header/motion.rs` 复用 `GridScroll` 插值标题的原始位置与可见范围。公共 `render/clipping.rs` 保留完整字形和图标几何并裁剪，原生绘制与弹窗背景采样沿用相同遮裁。`workspace/pointer/header.rs` 归一化 Shift＋滚轮并路由到鼠标悬停的窗格，`workspace/viewport.rs` 和 `frames.rs` 推进活动与非活动窗格的标题动画。

插件管理窗口拥有浏览状态、行构造、配置比较和绘制几何；插件窗口拥有草稿、选择、原生文本布局和 Canvas 绘制。它们接收只读会话快照及必要的展示数据，不依赖 `Workspace`。`workspace/plugins` 负责会话消息、编辑器操作、原生事件和窗口之间的连接。插件引擎保留顺序执行的监管循环，安装、开发构建、运行实例和请求各有独立状态，外部继续通过 `Session` 和发布的 `View` 交互。

[插件管理按钮](../../crates/nanobug/src/grid/windows/plugin_manager/inspector/mod.rs)为每个 `BrowserAction` 声明命令 ID 和标题翻译键，供注册、默认助记键和绘制共用。[工作区](../../crates/nanobug/src/grid/workspace/plugins/manager_commands/legends.rs)按当前上下文查询主键，并把动作和键名一起交给窗口。普通按钮、窄布局缩写和点击区域共用同一动作的绑定。

[插件列表](../../crates/nanobug/src/grid/windows/plugin_manager/list.rs)按包身份保留刷新前的选中项。`plugins.select` 先校验当前模式、窗格和行号，再由[管理窗口](../../crates/nanobug/src/grid/windows/plugin_manager/input.rs)处理待更新的选中位置，最后应用用户在新列表中选择的行。

[单栏列表的滚轮](../../crates/nanobug/src/grid/workspace/plugins/presentation.rs)累积到整行后，由窗口按当前行和列表边界计算目标。浏览、文档结果和补全列表与单击共用一次 `plugins.select`，来源为鼠标指针。选行本身不触发激活，也不额外录制宏命令。凭据审阅只通过受保护的 `credential.select` 选行。插件浏览器的分栏滚轮只移动指针所在栏的视口。

[配置比较](../../crates/nanobug/src/grid/windows/plugin_manager/comparison.rs)在打开时记住来源页、行和滚动偏移。退出文本预览先回到对应版本，退出比较再回到来源页。配置回执先由工作区核对项目、窗口和插件，再由管理窗口核对比较目标，只有两层都匹配才恢复浏览位置。操作历史首次打开时定位到首行，刷新时保留当前位置。

`grid/windows/native_panel/` 管理内置功能与插件共用的声明式原生组合面板，按输入、布局、绘制和视口滚动拆分；`cursor.rs` 提供光标位置、绘制层和视口，由工作区统一驱动动画；`graph.rs` 将声明的拓扑轨道转换为列表前置槽位中的图形；`expanded.rs` 分配记录之间的详情与拓扑续线，边界行仍由普通列表绘制。`grid/render/graph.rs` 保留通用半格坐标的线段和圆节点，并为正常绘制与背景采样提供同一矢量路径。`grid/render/pane_geometry.rs` 统一编辑器与原生窗格的列间距、上下边框接缝和底部留白。`workspace/plugins/native_panel.rs` 负责完整工作区覆盖、输入法与原生事件桥接，将内置历史动作交给 `workspace/file_history/`、插件动作交给 Session。差异展示使用 `grid/windows/editor/native_presentation.rs` 的视图行映射与低透明标记。

Ex `:resize` 以 `workspace.resize` 调整指定视图。带编号时从 1 开始计数，目标不必取得焦点。`:syncbind` 使用 `workspace.sync_scroll` 更新绑定滚动目标。`:helpclose` 通过 `workspace.close_window` 选择当前页面的帮助窗格，关闭顶层快捷键帮助则用 `shortcuts.close`。普通 `:pbuffer` 由 [`preview.open_buffer`](../../crates/nanobug/src/grid/workspace/ex_windows/preview.rs) 校验原文档和 `preview.open` 权限。后续 `+命令` 仅来自原 Ex 调用，在预览窗格按新文档版本重新解析目标，仍受原授权限制。打开失败会返回本次结果，已有预览不会掩盖错误。

## 文档保存与关闭

[文件命令](../../crates/nanobug/src/grid/workspace/file_commands/mod.rs)为编辑器和可编辑原生面板登记默认保存键。菜单、Ex、关闭确认、插件和仓库工具请求使用同一 `file.save`。参数 `mode` 区分写入、另存和副本，`scope` 区分文档、项目、全部项目和仓库。`TargetKind::File` 支持已加载但未显示的文档。面板绑定隶属宿主签发的编辑授权，插件只能保存获得写权限的原文档。仓库工具还要在每次提交前核对存活的工具请求、所属项目和仓库根。

命令面板按打开前的文档检查只读、未命名及正在保存的状态。`file.save_and_close` 是 `file.save(close=true)` 的别名。`file.save_as` 和别名 `file.write_copy` 使用必填路径参数，补参后用捕获的调用链和文档版本进入 `file.save`。只有 Vim 解析器直接发出的文件操作可以传递原始 Ex 参数。组合或宏传入的文件名按字面处理。

[单文档保存](../../crates/nanobug/src/grid/workspace/file_commands/save.rs)先检查目标、文件名、只读和覆盖条件。`:confirm w` 和强制覆盖共用[覆盖目标检查](../../crates/nanobug/src/grid/workspace/file_commands/overwrite.rs)，答复时及最终提交前复核路径、文件身份、写权限与内容。当前 Vim 视图按条件执行 `BufWritePre`，随后捕获该事件产生的文本版本。[保存前检查](../../crates/nanobug/src/grid/workspace/plugins/save_hooks.rs)依次等待授权插件，始终保留原调用、取消令牌和文档占用。否决时以 `save_vetoed` 结束，跳过格式化、写入和关闭。全部放行后由[格式化适配器](../../crates/nanobug/src/grid/workspace/plugins/formatting.rs)返回候选文本。检查和格式化均在计时器唤醒后复核[绝对截止时间](../../crates/nanobug/src/grid/workspace/deadline.rs)。保存前检查按监督进程实际收到答复的时间判断是否超时。

常规编辑时，插件请求 `file.save` 可能晚于用户输入的首个前缀键。宿主先核对调用权限、保存参数和发起时的文档版本，确认当前输入仍属于原编辑器，才把暂存字符写回。保存前检查和格式化使用写回后的版本，插件只能沿同一调用取得宿主确认的版本。拒绝、过期、切换文档或正在组字时，插件请求不会消费用户的按键或预编辑。

保存与格式化按发起时的项目和缓冲区定位[右上角提示](../ui_components/grid_toast.md)。格式化结束即移除进度提示，保留独立的诊断信息。原文档隐藏时暂存警告，成功消息不补发。保存检查已有警告时保留具体原因，命令入口也不重复报告同一次失败。切换文档后，迟到的结果不会覆盖当前编辑器底栏的 Vim 或 Ex 输出。

提交重新检查授权、打开实例、路径、修订和保存次数，在一次工作区更新中应用有效编辑并写盘。新文件使用独占创建。写入成功后才执行适用的 `BufWritePost`，最后交付执行结果并异步通知订阅者。格式化失败时仍写入原文并报告 `written_without_format`，让关闭、重启和脚本停止。取消或过期的保存不会写入后续草稿。

[批量保存](../../crates/nanobug/src/grid/workspace/file_commands/batch.rs)按共享缓冲区去重并逐个等待结果。已完成的磁盘写入保留。保存并关闭先检查原调用对 `workspace.close_window` 或 `app.quit` 的权限，写入后沿同一调用等待关闭结果。[关闭确认](../../crates/nanobug/src/grid/workspace/editor_close/response.rs)通过 `close.respond` 接收选择，对照原始快照核实写入对象和其余草稿。项目会话写入失败时，继续关闭的答复还须匹配原关闭请求、项目顺序和草稿快照。`:wnext` 等命令先检查 `arguments.navigate`，等保存成功再以同一调用和已核实的新版本跳转。

[文件导航](../../crates/nanobug/src/grid/workspace/file_commands/navigation.rs)负责文件读入、改名、目录和检查操作。[参数与缓冲区命令](../../crates/nanobug/src/grid/workspace/file_commands/buffers.rs)复用原有 Session 列表和窗格选择。[草稿命令](../../crates/nanobug/src/grid/workspace/recovery/commands.rs)提供 `recovery.checkpoint`、`recovery.list` 和 `recovery.restore`。共享文档重新绑定时只消费本项目匹配的恢复副本，恢复的文本需另行保存。[会话命令](../../crates/nanobug/src/grid/workspace/session_export/commands.rs)中 `session.save` 与 `:mksession` 共用导出逻辑，`session.restore` 只接受带布局标记的快照，保留现有终端并保护未写入的编辑。普通脚本仍由 Vim 的 `:source` 处理。

[自动命令](../../crates/nanobug/src/grid/workspace/ex_autocmd.rs)将读后事件绑定到触发文档切换的最内层调用，以项目、缓冲区编号和打开代次匹配首次观察。写前后事件沿用原保存调用。脚本切走文档后停止原目标的剩余回调，`++once` 在实际执行前才移除。[插件打开请求](../../crates/nanobug/src/grid/workspace/plugins/navigation.rs)按原运行代次及项目读取授权生成一次 `file.open` 调用，限于已核实的完整路径。插件的普通命令调用无法重用本次授权。

## 文件树与文件选择器

文本预览的底栏按当前选择器模式读取绑定。常规模式按方向查询 `edit.move` 和 `edit.select`，查找框使用 `search.next`、`search.previous` 和 `search.close`。Vim 预览只显示未被选择器绑定或解绑拦截的语法键。底栏保留测量出的输入列范围，光标复用同一范围，键表变化后立即重算。

文件树中的 [`explorer.filter`](../../crates/nanobug/src/grid/workspace/explorer/filter.rs) 使用独立的 `explorer_filter` 输入上下文。打开时，[管理器筛选](../../crates/nanobug/src/grid/windows/manager/filter.rs)共享已发布的 `TreeSnapshot`，从根节点以下的条目生成相对路径索引。输入时只更新匹配行和筛选窗口，未展开目录不会触发读取。`GridView` 单独维护结果的滚动。定位时按路径、类型复核当前树和目标元数据，再改变树的选择。过期结果通过文件管理器的 `GridToast` 提醒。取消或更换项目、根目录、焦点时丢弃筛选状态。选择器的 `picker.filter` 仍由选择器会话处理。

筛选期间，无匹配时确认、粘贴无文本内容以及按键序列失配或超时的警告归本次筛选弹窗。工作区只绘制它自己的[临时消息](../ui_components/grid_toast.md)，其他通知继续独立计时。定位、取消或筛选失效时立即清除筛选警告，保留仍有效的其他通知。

[文件树](../../crates/nanobug/src/grid/workspace/explorer/)和[选择器](../../crates/nanobug/src/grid/workspace/file_picker/)拥有各自的导航、标记和搬移历史。[文件操作命令](../../crates/nanobug/src/grid/workspace/file_operations/)通过 `FileSelection` 核对文件树焦点或选择器实例。右键菜单另行保存打开时的项目、目录、路径集合和文件身份。文件名及删除答复必须与原请求匹配，输入或确认期间换项目、换目标或取消请求都不会对新目标生效。目录工作线程只提交结果，工作区负责让已打开文档和文件树同步。

删除前先检查所有选中路径的父目录、打开的项目根目录和未保存文档。Windows 还会检查只读属性并请求删除权限，提前发现拒绝删除的共享锁。永久删除目录会检查子项，遇到文件系统重解析点时不向下遍历。完成历史备份后再次校验文件身份，逐项删除前检查取消请求。预检通过后系统仍可能拒绝操作，工作区会报告错误，只同步和记录已经发生的路径变更。

目录监视通过 [files.observe_directory](../../crates/nanobug/src/grid/workspace/file_changes/commands.rs) 交付。监视器保管本次读取结果，命令仅在宿主后台有效，不能从参数注入目录项。接收方检查项目或选择器的身份和扫描代次，过期时重新请求。历史恢复的窗口与事务边界见[浏览和恢复命令](file_history.md#浏览和恢复命令)。

## 布局、命中与提示

公共滚动视图 [GridView](../ui_components/grid_view.md) 位于 `crates/nanobug/src/ui/components/grid_view/`，通过 `crates/animation/src/scroll.rs` 复用 `plugins/sdk/src/scroll/viewport.rs` 的 `ScrollViewport`。编辑区、列表、树、预览和弹层各自持有视图，统一配置 `scroll_x` / `scroll_y` 的 `none`、`auto`、`scroll` 策略；内容模型保留选择和坐标映射，工作区负责逐帧调度。插件管理的[分栏滚动](../../crates/nanobug/src/grid/windows/plugin_manager/inspector/scroll.rs)按鼠标位置选择视图，分别累计滚动量，使用键盘导航时恢复跟随选中行。

文件管理器、文件选择器和启动页项目预览共用 [GridFileRow](../ui_components/grid_file_row.md) 绘制图标、名称和行状态。文件管理器、设置页左侧树和插件文件树共用 [GridTree](../ui_components/grid_tree.md) 计算可见节点的顺序、缩进、连接线和鼠标命中：一级节点不连线，子级及后辈层级按兄弟关系绘制。`GridTree` 的树项内容通过闭包插槽提供，图标、文字和业务动作由各调用方组合，文件树在插槽内使用 `GridFileRow`。组件内的 `viewport.rs` 统一处理任意层级节点的吸顶位置、滚动可见范围与点击坐标；调用方保有滚动状态并按需配置吸顶节点，文件管理器不启用吸顶，项目根节点随子项一起滚动。

单行输入通过 [GridTextField](../ui_components/grid_text_field.md) 共享选区、输入法预编辑和光标测量。需要边框的单行输入使用同一组件的 `BorderedField`，由 `grid::render` 绘制边框、图标和文字。底部快捷提示和可点击按钮分别使用 [GridKeyHints](../ui_components/grid_key_hints.md) 和 [GridButtonRow](../ui_components/grid_button_row.md)。最近项目、插件、设置选项和补全候选通过 [GridList](../ui_components/grid_list.md) 计算可见条目及点击位置。编辑区文件标签、工作区项目标签和编号 Tabpage 使用 [GridTabBar](../ui_components/grid_tab_bar.md) 分配空间并定位溢出箭头。

网格窗口按交互用途选取公共组件。快捷键帮助和设置使用 [GridDialog](../ui_components/grid_dialog.md)，按键序列提示和菜单使用 [GridPopup](../ui_components/grid_popup.md)，光标旁的定义详情、补全及表单下拉列表使用 [GridPopover](../ui_components/grid_popover.md)。需要用户作出选择的提示使用 [GridConfirm](../ui_components/grid_confirm.md)，文件选择器的限时反馈使用 [GridToast](../ui_components/grid_toast.md)。

标题、选择栏、菜单和字符按钮的助记键由 [GridShortcut](../ui_components/grid_shortcut.md) 解析、测量和绘制。确认框和设置页通过 [GridButtonRow](../ui_components/grid_button_row.md) 计算点击区域，文件历史、文件冲突和插件原生面板复用同一套按钮与菜单。窗口负责处理焦点、禁用状态和业务动作。

[工作区通知](../../crates/nanobug/src/grid/workspace/notifications.rs)统一管理右上角消息的来源、去重、独立计时和堆叠位置。[通知动效](../../crates/nanobug/src/grid/workspace/motion/toasts.rs)按消息面板身份跟踪原位淡入和淡出。命令补参和风险审阅的警告在淡出期间保留自己的遮挡轮廓，其他通知仅保留弹窗外可见的部分。关闭问题时，工作区只重画上一帧可见的弹窗内容。焦点立即返回，移动中的光标继续避开正在淡出的警告。调用方式见 [GridToast](../ui_components/grid_toast.md)，绘制验证见[窄窗通知测试](../../crates/nanobug/src/grid/workspace/keymap/tests/protected/notice.rs)和[同时退场测试](../../crates/nanobug/src/grid/workspace/keymap/tests/protected/notice/exit.rs)。

原生插件鼠标命中额外使用 `hit_geometry` 的 pane 分配和分数滚动快照。插件显式文件导航的主管授权与有界操作队列在 `plugins/session/engine/navigation.rs`，原生确认和项目路由在 `grid/workspace/plugins/navigation.rs`；业务操作不加入可合并的 UI 事务。

## 焦点与输入法

[原生输入路由](../../crates/nanobug/src/grid/workspace/ime.rs)根据焦点和模式启停输入法。插入、搜索、命令行和文件名允许组合输入。退出时先撤销未提交的预编辑，再处理普通模式的首个单键。退场动画不再拥有命中区域。

[文本前缀](../../crates/nanobug/src/grid/workspace/keymap/text.rs)只保存显式可打印前缀对应的字符和输入目标。键表匹配使用规范键名，写回使用键盘布局给出的实际字符。按键命中时清除暂存，失配或等待超时且没有短命令时直接走文字输入。重复按住第一个可打印键会释放暂存并交还原生输入。输入法上屏、粘贴和补全不经过按键解析。原生预编辑和布局要求优先接收字符的按键留给系统处理。

序列提示的按键与页脚沿用输入区的 `text` 状态。`Context::require_explicit_text` 让提示栏自身的模式只限定控件状态。可打印的控件起键须显式指定 `text = true`，解绑后保留正常输入。内层解析器共享原键表，按住可打印键时把重复状态交还原输入区。见[离屏按键、文件名和搜索框测试](../../crates/nanobug/src/grid/workspace/keymap/tests/win32/text_toolbar.rs)。

尚未命中的控件字符和录键暂存在当前组的下一层。开始新的多键控件前，先把上一组放弃的字符和录键归还当前前缀。即使两次操作位于同一层，命中时也只移除本次控件的输入。暂存项还标明字符来源，进入或退出子组时不会把这些文字当成组名。

提示栏按命令注册时的同一条件检查翻页、回退和取消。可打印的控件序列失配或对应操作不可用时，先交付暂存文字，再由原输入区处理当前键。其他业务命令仍在写回文字后校验目标和权限。若外层短命令先到期，先把未消费的控件字符写回原目标。无论哪层先到期，已按文字交付的末键都能在原输入区继续连发。切换输入目标或模式会终止连发。

[录制器](../../crates/nanobug/src/grid/workspace/keymap/recording.rs)按顺序保留提示层借用的全部实键。未完成的文字控件中，`MacroInput::ControlKey` 保留可打印键和实际字符，`MacroInput::ControlContinuation` 保留功能键等无文字的续键。[回放](../../crates/nanobug/src/grid/workspace/macros/input.rs)先查当前键表的外层续键。无文字的续键只推进有效候选，失配或解绑时不能作为独立命令重试。内层超时、失配、取消和外层超时分别记录。输入法上屏的文字按字面写入。见[期限、选择与回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/controls.rs)。

提示栏命中业务命令时记录完整按键。若需要先写回文字，回放必须取得成功回执，再沿当前调用链校验命令。普通模式下若命令执行后外层仍在等待，后续回退和关闭只记录保留的层数，避免重复执行命令或丢失 Vim 次数。

回放时，工作区分别判断当前控件组合是否还有按键留在主解析器或 Vim 中，以及最后一键是否延长了主解析器的前缀。遇到 `CancelControl`，若整段都由提示栏处理，原父层仍可继续。若主解析器已接手其中的按键，即使后续键又回到提示栏，也要在取消或失配时结束这个前缀。写回边界 `FlushText` 同样结束当前回放前缀。有暂存文字时按原调用的权限写回。取消不会执行等待超时的短命令或清除真人的独立中止序列。见[分段与改绑测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/boundaries.rs)。

改绑后的按键交给 Vim 后，[回放帧](../../crates/vim/src/replay.rs)按编辑器的待决动作和参数判断本段是否仍在等待输入。等待字符、标记或寄存器名时，下一键仍由 Vim 读取。[回放分界](../../crates/nanobug/src/grid/workspace/keymap/pending.rs)会结束未完成的操作，保留独立次数、已选寄存器和需要真人答复的确认。回退时若原父层仍在，按录制的层数返回。无文字的功能键只有在当前绑定或 [Vim 语法](../../crates/nanobug/src/grid/workspace/vim_commands/combinations.rs)允许时才能继续同一段，手动绑定和显式解绑优先。见[操作符、寄存器与回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/grammar.rs)。

宿主按实际解析的快捷键或一次交付的暂存文字调用 `Vim::record_macro_sequence`。[寄存器](../../crates/vim/src/register.rs)在每段的第一个事件上保留起点。点击替代父键后，剩下的第一键仍标记起点，同段续键共用这个起点。取消、失配、超时和写回分界属于前一段。起点标记不占回放事件预算，也不写入寄存器文字。

Vim 在打开搜索和表达式提示时按[进程内的打开顺序](../../crates/vim/src/command_prompt.rs)分配序号。序号随提示关闭而失效，嵌套表达式保留外层搜索的序号。回放帧在每段开始时读取最新序号。即使宏切换文件、进入同一文件的另一个视图或重置 Vim，也能区分本段新开的提示和原有草稿。序号不写入宏或寄存器。见[多视图和模式切换测试](../../crates/vim/tests/prompt_identity.rs)。

取消时先退出本段打开的表达式，再按需退出本段打开的操作符搜索并恢复预览前的光标。搜索框内有暂存文字时，先按原调用写回，核验回执后再记录恢复的光标位置。原本已在编辑且一直保留的提示仍可接收后续文字。见[键盘与鼠标回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/grammar/prompts.rs)。

插入模式下取消参数时，点重复记录只丢弃未完成的输入，保留已经写入的文字。见[待决参数及搜索回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/grammar/arguments.rs)。

同一个实键可能先写回暂存文字，再启动新的 Vim 参数。[点重复记录](../../crates/vim/src/replay.rs)按 Vim 实际收到的操作区分这两步。参数取消时保留此前写入的文字和已经完成的参数。表达式内的参数单独记起点，取消它可以继续编辑原表达式。

按 `Ctrl+o` 时，[插入会话](../../crates/vim/src/insert.rs)暂存点重复记录和原始文档版本。取消这次临时普通命令时，即使尚未输入命令名，也要在下一键前恢复插入或替换模式。已完成的查找可以随插入一起重复，Ex 和历史操作仍遵守原有的点重复限制。若普通命令另行启动插入，新插入自行记录。见[插入回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/grammar/insert_replay.rs)。

临时命令返回切页、打开文件等宿主动作时，工作区只处理当次请求，按原调用校验目标和权限。点重复保留返回插入的步骤以及同一次编辑中前后输入的文字。取消临时命令也保留这个步骤，确保替换模式的退格不会越过它。若本地移动在重复时才解析出跨文件目标，Vim 会在交给宿主前拦下这次跳转。见[单页、跨页和权限测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls/once_actions.rs)。

睡眠和[语法选择](../../crates/vim/src/syntax_selection.rs)可以等待宿主答复。回放中的 `Ctrl+o` 由所在帧保存，答复有效时先恢复插入，再执行帧内后续输入。用户用 `Ctrl+o` 启动宏时，宏结束后才返回用户的插入会话。中断睡眠或语法结果过期会丢弃剩余帧，迟到的结果不会重启回放。见[Vim 命令测试](../../crates/vim/tests/commands.rs)。

回放遇到 `MacroInput::ControlTimeout` 时，优先处理仍在等待的提示栏组合。只有主解析器接收了前一键并开始或延长了外层前缀，才把这次超时转交给外层。若改绑后提示栏立即执行了操作，未接管本段实键的原父层继续等待自己的超时、续键或取消。等待结束后只清理原目标上本段尚未完成的组合，包括到期短键刚启动的 Vim 操作符。见[普通模式回放测试](../../crates/nanobug/src/grid/workspace/keymap/tests/macros/sequence.rs)。

鼠标选中的命令按 ID 和公开预设回放。放弃鼠标选择时，组路径上的文字按字面交付。没有实键路径的父层可能使原本由提示栏遮住的快捷键意外生效。录制器为借用的实键保留提示模式、按键前缀和当时遮住的组合长度，回放时按当前键表重新核对。可打印键失配时还会核对输入区重试的单键。新增组合或解除提示绑定后仍可按新键位执行。见[控件录制与改键测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/control_replay.rs)。

切组或回退会结束旧控件，保留尚未交付的字符。退回实键父层时，录制器记录父层路径、子组中实际按下的控件键和当时能匹配的组合长度，防止已有父层操作抢走子组按键。点击替代父层时，`FlushText` 分隔已取消的控件和下一段输入，并在所选命令前结束最后一段。只有可打印实键占用文字片段，分界和功能键都不推进字符位置。见[混合按键与分组回退测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text/mixed_controls.rs)。

可能移动光标、改动文档或替换键表的入口先调用 `Workspace::flush_pending_text(window, cx)`。切换输入目标前调用 `Workspace::finish_text_input(window, cx)`，同时取消旧目标的未上屏预编辑。受保护的凭据输入和命令参数弹窗独占各自的输入事件。[字面输入命令](../../crates/nanobug/src/grid/workspace/literal_input.rs)沿用 [Vim 字符参数解析](../../crates/vim/src/insert_argument.rs)，等待特殊键或数字编码时跳过快捷键解析。Windows 的[原生测试](../../crates/nanobug/src/grid/workspace/keymap/tests/text.rs)覆盖跨输入区切换、失焦、按键重复和写回次序。

正文和[命令历史草稿](../../crates/nanobug/src/grid/workspace/command_window.rs)有暂存文字时，[编辑器视口](../../crates/nanobug/src/grid/windows/editor/viewport.rs)用当前帧的时刻和显示行在滚动轴副本上计算光标是否会随动。只有光标即将移动且输入目标仍匹配时，[工作区](../../crates/nanobug/src/grid/workspace/viewport.rs)才先提交文字。当前滚动帧负责重绘，按编辑后的选区、显示列和软换行布局继续滚动，保留原有目标。工作区也不会为即将离开的插入点请求补全。

录制正文宏时，这次写回占用一个 `MacroInput::FlushText` 事件，不附带坐标或文字，也不改变寄存器的可见文本。[回放](../../crates/nanobug/src/grid/workspace/macros/input.rs)沿用当前键表，只提交此时仍暂存的文字。只有实际超时的 `MacroInput::Timeout` 才会按超时规则选择短命令。测试见[滚动中的文字输入](../../crates/nanobug/src/grid/workspace/keymap/tests/text/wheel.rs)。

验证时覆盖中文输入法选词、切换到列表后的首个命令、项目切换及关闭脏文档。视觉过渡规则见[光标与滚动](animation.md)。
