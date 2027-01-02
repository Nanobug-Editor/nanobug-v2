# 测试与验收

## 常规验证

在根目录执行。运行前按[构建指南](building.md)准备依赖，离线环境另加 `--offline`。记录实际执行和显式忽略的用例，普通测试通过不代表已验证所有平台。

~~~powershell
cargo test --workspace --locked --no-fail-fast
cargo test --locked -p nanobug-vim --lib all_97_ex_entries_are_offered_and_dispatched
cargo clippy --locked -p nanobug-filesystem --all-targets --no-deps -- -D warnings
git diff --check
~~~

## 内置命令参考

[注册表检查](../../crates/nanobug/src/grid/workspace/command_bus/coverage.rs)核对默认绑定、别名的参数和宿主直接调用的命令 ID。[参考页生成器](../../crates/nanobug/src/grid/workspace/command_bus/reference.rs)从同一份内置注册表和默认按键生成[内置命令参考](../reference/commands.md)。这些测试无需启动原生窗口。

改动命令声明、调用权限、标题或默认键后，在 Windows 仓库根目录执行以下命令。更新开关只供生成步骤使用。普通测试只比较文件，不会写入。其他平台核对命令 ID 和别名，保留平台按键差异。

~~~powershell
$env:NANOBUG_UPDATE_COMMAND_REFERENCE = '1'
try {
    cargo test --locked -p nanobug --bin nanobug command_reference_matches_registry
} finally {
    Remove-Item Env:NANOBUG_UPDATE_COMMAND_REFERENCE
}
cargo test --locked -p nanobug --bin nanobug -- command_bus::coverage command_bus::reference
~~~

运行 `cargo test --locked -p nanobug --bin nanobug -- --ignored --test-threads=1 native_command_coverage_`，检查预览改键和选区、拖动取消、滚动、文本上屏、Ex 权限与后台批次来源。动态 ID 和插件贡献还需运行[插件命令往返](#插件命令往返)。

## 原生窗口的剪贴板

原生宿主测试通过 [NativeAtlases::wrap](../../crates/nanobug/src/ui/native_atlas.rs) 包装 GPUI 平台。测试中每个应用有初始为空的独立剪贴板，同一应用中的窗口共享完整的 `ClipboardItem`。同步和异步读取都保留内容，下一次复制会替换它。Linux 的主选择和 macOS 的查找剪贴板各自独立。正式构建将调用转交系统。

测试用 `cx.write_to_clipboard` 设置输入，经实际按键或菜单粘贴，通过文档、控件或 `cx.read_from_clipboard` 验证结果。无需备份或还原系统剪贴板。新增原生应用请沿用 [工作区测试入口](../../crates/nanobug/src/grid/workspace/native_test.rs) 或在创建应用前包装平台。

验证原生菜单复制时，在触发操作前准备好预期值。以 [Git 历史导航测试](../../crates/nanobug/src/grid/workspace/plugins/git_navigation_test.rs) 为例，启动窗口前从临时仓库读取提交号，窗口运行期间的 Git 查询交给后台执行，避免阻塞界面处理插件发布。按下 Enter 后立即核对剪贴板，再等菜单关闭、焦点恢复后复查。

## 网格文本框

Windows 下用[字段用例](../../crates/nanobug/src/grid/workspace/keymap/tests/fields.rs)核对[输入框绑定](../guide/shortcuts.md#自定义输入框按键)。先清空键表，再显式解绑，最后换键。比较输入值、完整字素选区和筛选结果。切回编辑器后检查下层文档与撤销记录。补参用合成内容，检查遮罩、命令 ID、宏寄存器和临时文件。

[受保护弹窗用例](../../crates/nanobug/src/grid/workspace/keymap/tests/protected.rs)通过隐藏工作区及其独立剪贴板核对多键、长按、预编辑、按钮、宏中止和风险翻页。分别用 `NANOBUG_LANG=zh-CN` 和 `NANOBUG_LANG=en` 串行运行 `native_protected_`。检查解绑后按钮仍可点击，切换焦点、项目或弹窗后旧序列失效，延迟到达的按键无法批准尚未看到的页面。

同一筛选还覆盖[凭据键鼠用例](../../crates/nanobug/src/grid/workspace/plugins/credential_tests/controls.rs)。测试禁用插件会话，仅用合成标记和独立剪贴板。检查非空输入仍进入审阅，按键和点击操作同一选项，切换选项会撤销旧前缀，委托调用不能冒充用户菜单。无会话时“应用”必须保留草稿，测试不会访问系统凭据。

~~~powershell
cargo test --locked -p nanobug --bin nanobug -- --include-ignored --test-threads=1 keymap::tests::fields:: native_center_validates_conditions native_command_macro_waits_for_masked native_transfer_sensitive_input_is_relinked native_history_menu_and_text_commands
~~~

按[插件与原生窗口](#插件与原生窗口)准备匹配的运行时和 `command-bridge` 示例，另跑 `native_legacy_field_rebinds_grapheme`、`native_manager_commands_rebind_filter` 和 `native_manager_credential_review_cannot_cross`。前两项检查草稿发布和剪贴板授权，最后一项在审核期间替换测试包，确认旧审核失效，不提交凭据。

## 焦点历史与跨文档操作

Windows 原生用例在临时项目中检查文件管理器、文档、Ex 批次、插件提议与历史恢复。SDK 示例需要 `wasm32-unknown-unknown` 目标，插件测试从当前 Cargo 构建目录读取示例，并使用同一目录下的调试运行时。

~~~powershell
cargo build --locked --release -p nanobug-plugin-sdk --example edit-group --target wasm32-unknown-unknown
cargo build --locked -p nanobug-plugin-runtime
cargo test --locked -p nanobug --bin nanobug -- --include-ignored --test-threads=1 workspace::edit_history:: native_sdk_edit_group native_file_history_batch_conflicts native_ex_argument_batch editor::transactions::
~~~

## 文件同步

- `cargo test --locked -p nanobug-filesystem` 覆盖同时间戳、队列溢出、移动与重开订阅。单独复测[空闲 I/O](../architecture/file_watch.md#空闲读取验收)。
- 在 Windows 运行 `native_file_sync_` 组。先打开文件再外部修改，停止输入并观察原位重载。脏文档应保留草稿，确认时再改写磁盘应拒绝旧选择。检查项目根移动、历史归档、文件选择器与 Markdown 引用。
- 在临时仓库批量切换文件并持续输入，验证焦点和选择不漂移。关闭原生通知后再测保存回执和补查。Git 的真实包用例需要已构建的插件 ZIP。

## 本地文件历史

先运行[历史存储](../architecture/file_history.md)和文档测试，再在 Windows 上串行执行[历史窗口](../ui_components/file_history.md)与设置测试。临时项目和历史库由用例创建，计时临界点通过可控时钟验证。 `file_history` 过滤器还会选中真实的保存否决用例，先按[插件命令往返](#插件命令往返)准备同版运行时和 `NANOBUG_COMMAND_BRIDGE_WASM`。

~~~powershell
cargo test --locked -p nanobug-file-history -p nanobug-document -p nanobug-filesystem -p nanobug-app-data
cargo test --locked -p nanobug --bin nanobug file_history -- --include-ignored --test-threads=1
cargo test --locked -p nanobug --bin nanobug -- --include-ignored --test-threads=1 workspace::settings:: workspace::ime:: workspace::notifications:: workspace::activity::
cargo clippy --workspace --locked --all-targets -- -D warnings
~~~

- [升级用例](../../crates/nanobug/src/grid/workspace/file_history/tests/upgrade.rs)生成旧版索引和后续操作日志，覆盖重开、连续编辑、外部写入、快照切换、策略预估、筛选和恢复。核对旧版本标识、BOM、换行、备份以及旁边未操作的文件。
- [浏览用例](../../crates/nanobug/src/grid/workspace/file_history/tests/browser.rs)覆盖中英文、目录双击、组合筛选、选区恢复、冲突重查和整组撤销。若需检查像素，把 `NANOBUG_HISTORY_CAPTURE` 指向已建好的绝对输出目录，再运行 `native_file_history_tracks_explorer_and_groups_changes`。检查两侧标题、差异色、相对路径和恢复按钮。
- [加载用例](../../crates/nanobug/src/grid/workspace/file_history/tests/loading.rs)在独占存储锁时实际发送按键与点击，检查关闭、迟到结果、换向、首尾停靠与选择一致性。另验双击和键盘打开文件后无需下一次输入便能归档原始字节，以及浏览时刷新记录、查看差异时保持原选择。[恢复用例](../../crates/nanobug/src/grid/workspace/file_history/tests/restore.rs)验证已占用路径、只读文件、删除后重建、保存失败、旧搬移记录无法删除恢复后保存的文件，以及发布备份时恰好清除来源版本的保护。另做[性能复测](performance.md#本地文件历史)。
- 文件同步组包含真实 Git 插件。按下节准备相邻的 Release 运行时并设置 `NANOBUG_GIT_PLUGIN_ZIP`，从 `crates/nanobug` 运行隔离的 `host-tests.exe --include-ignored --test-threads=1 file_sync`。插件使用独立配置与临时仓库。
- 内置大文件对比用例需要已有的 Git 压力样本。`NANOBUG_GIT_STRESS_ROOT` 指向含 `codex/stress/20261207` 分支和父提交的样本仓库。在隔离测试目录运行 `host-tests.exe --ignored --test-threads=1 builtin_comparisons_read_complete_existing_large_files`，检查 20 万行 Rust、6 万行 Markdown 和超长行文本的两侧全文、折叠及滚动同步。用例只读 Git 对象并核对测试前后的 HEAD 和工作树状态。
- 在 Windows 便携版打开测试项目，按 `Alt+H` 进入列表，双击目录和历史记录，检查左右对比与返回位置。在筛选和检查点输入框用中文输入法选词，取消未确认的组合后立即按单键命令，再次进入输入区。自动化的预编辑和文本提交只验证应用路由。打包后比较 ZIP 内外两个程序的哈希，检查包内没有用户历史，原窗口已运行时确认正常重启。

## 插件与原生窗口

先构建与宿主匹配的运行时。需要相邻运行时的用例将测试 EXE 和 `nanobug-plugin-runtime.exe` 复制到隔离目录，从 `crates/nanobug` 启动。按测试属性提供真实包、语言服务器和图形设备。只执行选定的忽略测试，避免启动夹具子进程。

~~~powershell
cargo build --locked --release -p nanobug-plugin-runtime
cargo test --locked -p nanobug --bin nanobug --no-run
cargo test --locked -p nanobug-plugin-runtime --test session --no-run
~~~

`NANOBUG_GIT_PLUGIN_ZIP` 和 `NANOBUG_RUST_PLUGIN_ZIP` 指向真实插件 ZIP，`NANOBUG_LANGUAGE_ARCHIVES` 指向语言包目录。SQL 真实包验证需设置 `NANOBUG_SQL_PREVIEW_PACKAGE`。原生测试串行运行，例如 `host-tests.exe --ignored --test-threads=1 native_file_sync_`。涉及写操作时使用独立配置和临时仓库；推送验证只使用隔离的本地远程。

### 原生输入与呈现

在 Windows 的隔离目录准备宿主测试程序，从 `crates/nanobug` 串行运行。涉及插件的用例还需同版插件运行时。分别设置 `NANOBUG_LANG=zh-CN` 和 `NANOBUG_LANG=en`。宿主测试构建禁用 Alt+Esc 的全局键盘钩子，合成的激活消息也不会安装钩子。

~~~powershell
host-tests.exe --ignored --test-threads=1 workspace::keymap::tests::win32:: native_project_layout_ native_plain_win32_ native_text_prefix_win32_
host-tests.exe --ignored --test-threads=1 native_macro_long_repeat_yields_to_real_win32_ctrl_break native_sequence_deadline_ native_sequence_nested_control_ native_project_and_file_filters_restore_chinese_input_after_list_commands native_text_prefix_deactivation_
host-tests.exe --ignored --test-threads=1 native_terminal_updates_share_frames_and_stop_when_idle checkbox_publication_paints_without_followup_input native_svg_atlas_frame_retirement_soak
~~~

第一组在临时项目的隐藏窗口中运行，禁用插件，要求 Windows 提供默认输入上下文，滚轮测试需开启垂直滚动。[Win32 输入测试](../../crates/nanobug/src/grid/workspace/keymap/tests/win32.rs) 用 `PostMessageW` 向测试窗口投递按键和字符，核对调整尺寸后窗口未获焦点、各模式下的输入上下文关联、退出文本框后的首个命令、改键菜单提示与实际保存内容。预编辑由 GPUI 输入接口设置，`WM_CHAR` 传递已经提交的 UTF-16 文字。

滚轮消息使用同一屏幕坐标，检查帮助列表换向、停靠和关闭后编辑区接管滚动。隐藏窗口通过定向 `WM_PAINT` 推进待执行的动画帧。更新快捷键时，当前帮助页的筛选结果不变就保留选中项和滚动进度。运行 `cargo test --locked -p nanobug --bin nanobug refreshing_bindings_preserves` 可单独检查刷新、改键和条目消失时的行为。

第二组覆盖 Win32 Ctrl+Break、按键前缀超时、筛选和预编辑取消，包含可见的测试窗口。第三组依赖可呈现的 DirectX 窗口及 ConPTY，检查终端和复选框更新后的实际呈现、空闲停帧和图集回收。实体键盘、触控板和系统文件拖放须单独验证。

真实中文输入法须另行在 Windows 及 [Linux 后端](building.md#平台适配)逐项验证。在插入、搜索和路径输入框内选词上屏，保持一次未确认的预编辑切换到列表或普通模式，检查首个单键命令和再次进入文本框后的选词。分别记录平台、输入法、窗口缩放比例和结果。

### 外壳、窗格和终端

在 Windows 的隔离目录准备好宿主测试程序和匹配的运行时后，从 `crates/nanobug` 启动测试。分别以 `NANOBUG_LANG=zh-CN` 和 `NANOBUG_LANG=en` 运行下面的命令，验证菜单改键后的实际文字、旧前缀取消、窗格导航与撤销、预览目标、终端回看和启动授权。终端用例需要 ConPTY。

~~~powershell
host-tests.exe --ignored --test-threads=1 workspace::keymap::tests::shell:: workspace::keymap::tests::layout:: workspace::ex_windows:: workspace::terminal::
~~~

指定 `NANOBUG_GIT_PLUGIN_ZIP` 后，单独运行 `native_git_activity_opens_installed_panel` 和 `native_git_panel_opens_from_leader_without_changing_head`，核对真实活动栏与 Leader 提示点击。两项测试各自创建临时仓库和插件配置。运行 `cargo test --locked -p nanobug --test plugin_install_cli` 检查无窗口安装、部分失败、报告冲突、打包输出保护与诊断语言。

### 插件命令往返

在同版 Release 运行时旁运行宿主库测试程序，设置 `NANOBUG_TEST_PROVIDER_ZIPS` 为一组插件 ZIP 所在目录，再执行 `--ignored --nocapture plugin_archive_command_maps_round_trip_in_isolation`。每个包在独立临时目录校验并回读命令声明、Leader 映射和默认键顺序。该检查不执行全部插件业务。

设置 `NANOBUG_IMAGE_PLUGIN_ZIP` 后，在同版运行时旁用宿主窗口测试程序执行 `--ignored --test-threads=1 native_preview_keys_are_scoped native_svg_preview_raster native_picker_provider_actions`。分别使用旧版和已声明预览命令的包。再指定 Git 插件包验证历史快照中的内嵌预览。对照新旧键、解绑、恢复、冲突诊断、焦点、权限与事件次数。静态检查和真实输入各自的范围见[反向检查](../architecture/operation_inventory.md#反向检查)。

面板重开测试使用 `cargo test --locked -p nanobug --lib --no-run` 生成的库测试程序。准备同版 Release 运行时和 `NANOBUG_GIT_PLUGIN_ZIP`，再用 `cargo build --locked --release -p nanobug-plugin-sdk --example ui-publication --target wasm32-unknown-unknown` 构建示例。将 `NANOBUG_UI_PUBLICATION_WASM` 指向构建目录内的 `wasm32-unknown-unknown/release/examples/ui_publication.wasm`。在隔离目录的库测试程序上执行 `--ignored --test-threads=1 ui_publication::tests::stale`，验证快速重开、过期回执、容量耗尽后的取消与超时、等待队列上限、文档版本变化、卸载及其他实例的响应。再用宿主窗口测试程序运行 `--ignored --test-threads=1 native_git_file_save_binding_and_checkout_barrier native_git_pointer_navigation_survives_cross_pane_clicks`，确认解绑和恢复快捷键后，原比较文档及保存次数保持一致。

从仓库根目录执行 `cargo build --locked --release -p nanobug-plugin-sdk --example command-bridge --target wasm32-unknown-unknown`。将环境变量 `NANOBUG_COMMAND_BRIDGE_WASM` 指向构建目录内的 `wasm32-unknown-unknown/release/examples/command_bridge.wasm`，按上文的方法把宿主测试 EXE 和同版运行时放到隔离目录。从 `crates/nanobug` 启动测试 EXE，参数为 `--ignored --test-threads=1 grid::workspace::plugins::command_tests::`。测试使用临时插件配置、真实 WASM 和原生窗口，覆盖旧清单、动态注册、热替换、权限、嵌套和项目切换。另用实际安装包运行 Git 活动栏、Leader 与首次授权用例。

在同一环境另跑 `--ignored --test-threads=1 native_checkbox_tests:: native_config_comparison_shows_full_text_and_keeps_apply_explicit`。复选框用例通过 `command-bridge` 核对连续移动后的末行、键盘勾选和图标点击的回调顺序，并检查实际绘制结果。配置比较用例等待管理器收到会话回执，检查旧版本被拒绝后返回原行，重新比较并选择外部版本后仍须明确应用。

运行 `native_sdk_navigation_does_not_grant_the_read_guest_a_user_write` 前，在同一构建目录执行 `cargo build --locked --release -p nanobug-plugin-sdk --example ui-recovery --target wasm32-unknown-unknown`。若设置 `CARGO_TARGET_DIR`，构建与测试进程应使用同一个绝对路径。测试从宿主实际打开的文件和磁盘副本检查授权，要求只读插件能够导航、无法通过 `BufReadPost` 写盘且不能重用这次打开授权。`native_file_history_awaits_the_save_hook_and_keeps_the_rejected_transaction` 使用 `command-bridge` 复核恢复写盘等待检查、否决后保留备份与可撤销草稿。

## 仍需按环境复核的验收项

下面是旧阶段清单中未勾选的条件。复测时注明包版本、平台、操作和结果，历史空缺不代表当前版本必然失败。

- [ ] **全部目标绘图能力。** 下表的每一项绘图能力有原生 GPUI 与 SDK 同场景对照，覆盖裁剪、顺序、字体、图片/帧、路径与状态组合；平台专属逐平台标注。验证：对照图、资源结果及差异解释，不能以几个基础图元通过替代全表。
- [ ] **中文输入法。** 插入/搜索/路径输入可选词上屏；回列表/普通模式取消预编辑，之后第一个单键命令正确。验证：Windows 中文 IME 人工操作及原生路由测试，其他支持平台分别记录。
- [ ] **宿主资源回收。** 反复开关插件界面与项目，宿主字体/图片/布局/绘制引用有界；当前呈现仍在使用的资源不提前释放。验证：资源计数、失效句柄拒绝及持续运行趋势，不只看插件进程退出。
- [ ] **凭据隔离与失败。** 名称＋ID＋配置环境隔离，锁定/缺失/拒绝明确，不降级明文、不阻塞启动。验证：测试存储适配器失败注入和各平台专用测试条目，检查配置、日志、草稿、导出无秘密正文。
- [ ] **启动达标。** 按[启动测量](performance.md#启动测量)区分无插件、50 个已安装且未激活、50 个已安装且 10 个活跃，热缓存 P95 ≤300 ms、真冷启动 P95 ≤1 s；插件就绪分别报告。验证：可复现实验、原始样本与异常记录，不能仅取最好一次。
- [ ] **平台与范围完整。** 每个目标桌面平台的启动、UI、IME、工具、凭据和资源释放有结果；专属绘图按相应平台验证。未测/不支持明确标记；首版必需项未通过不得勾选整体完成。逐项记录平台、样本和失败原因。

Git 写操作、引用刷新和恢复的专项复核由 [Git 插件](https://github.com/Nanobug-Editor/Git)维护。设备覆盖应分别注明真实中文输入法、触控板、不同 DPI 和多显示器。

## 绘图能力对照

[插件探针](../../experiments/plugin-probe/README.md)用于对比运行时启动、规则求值、输入回执、故障恢复和项目关闭。早期探针采用固定测试模块与独立协议，只证明对应场景。下表沿用 GPUI 0.3.10 探针的覆盖分类，在实际锁定版本上复测时按同一视口、字体和缩放比较宿主与 SDK 输出。

Canvas 先用样式申请布局，然后按顺序执行 `prepaint`、`paint`。宿主执行这些阶段并持有原生对象。插件给宿主提交可校验的数据，准备结果以宿主句柄和布局代次引用。[Canvas 固定版源码](https://docs.rs/crate/gpui-pre/0.3.10/source/src/elements/canvas.rs)

| 公开入口 | 对应的 SDK 能力 | 早期探针覆盖与复测要点 |
| --- | --- | --- |
| `paint_quad`，`fill`、`outline`、`quad` | 矩形、圆角、各边宽度、边框样式与颜色 | 验证纯色矩形。待对照圆角、边框、渐变与图案 |
| `Background`、`solid_background`、`linear_gradient`、`pattern_slash`、`checkerboard` | 纯色、原生线性渐变、斜线、棋盘填充和原生颜色空间选项 | 待对照各填充在矩形及路径中的原生行为 |
| `paint_path`、`PathBuilder` | 路径填充与描边，按原生支持的曲线、闭合、笔划和变换传数据 | 待对照路径形状、填充/描边和坐标变换 |
| `paint_drop_shadows` | 外阴影参数、裁剪、圆角 | 待对照阴影、多个阴影及边缘 |
| `paint_inset_shadows` | 内阴影参数及边界 | 待对照内外阴影叠加顺序 |
| `paint_glyph` | 通过宿主文字排版或受管字形引用绘制 | 验证宿主排版的文字。待对照单字形入口、字体回退及各种文字布局 |
| `paint_emoji` | 彩色字形，通过宿主字体/排版引用 | 已在真实 P0 网格接收和绘制 Emoji。待对照平台字体和原生彩色字形效果 |
| `paint_underline` | 直线、波浪等原生下划线样式及偏移 | 待对照宽度、波浪和缩放 |
| `paint_underline_with_exclusions` | 指定避让区间的下划线 | 待对照多个区间、裁剪和文字重排 |
| `paint_strikethrough` | 删除线样式及位置 | 待对照文字布局与顺序 |
| `shape_line`、`shape_line_by_hash`、`shape_text`，排版结果的 `paint` / `paint_background` / `paint_with_underline_handler` | 文字测量、字体范围、单行与换行排版、选择/背景和文字装饰。宿主保留原生排版结果 | P0 复用 `TextSpacing` 与 `Panel`。待对照多行、测量结果句柄、下划线策略和选区 |
| `paint_svg` | 受管 SVG、单色绘制、尺寸及其原生 `Transformation` | 待对照 SVG 资源、旋转、缩放、平移及透明度 |
| `paint_image` | 受管图像、源/目标范围、圆角、帧序号和灰度 | 待对照静态图、动画帧、裁剪和图像释放 |
| `paint_surface` | 平台专属表面资源句柄，宿主负责持有与释放 | macOS/iOS 条件编译，使用原生 `CVPixelBuffer`。需在相应平台验证桥接，Windows 不声明可用 |
| `paint_layer` | 限定区域和顺序的绘制批次 | 待对照重叠、顺序和嵌套；依照原生批次语义 |
| `with_content_mask`、`with_element_offset`、`with_absolute_element_offset`、`with_text_style` | 裁剪、相对/绝对偏移及局部文字样式；透明度由宿主按原生样式与原语传递 | 待对照组合变换和裁剪。`with_element_opacity` 在固定版本中是内部入口 |

| 配套能力 | 对应的 SDK 能力 | 早期探针覆盖与复测要点 |
| --- | --- | --- |
| `request_layout`、`request_measured_layout`、`layout_bounds`、Canvas 两阶段回调 | 受管区域、尺寸和准备结果，同一有效代次的绘制数据 | P0 固定两行网格区域。待对照通用布局、重排与资源尚未就绪 |
| `use_asset`、`with_image_cache`、`drop_image`、字体选择 | 宿主管图像与字体，句柄归属和有效期可验证 | 待对照资源请求、引用、重启失效和关闭时释放 |
| `insert_hitbox`、`on_mouse_event`、`on_key_event`、`set_cursor_style` | 先准备命中，再注册对应交互；区域事件经宿主转交 | P0 点按聚焦和键盘经过工作区。待对照任意区域、命中和旧代次输入 |
| `focus`、`handle_input`、`on_next_frame` | 焦点、文本/IME、光标和下一帧通知 | P0 用全局光标及原生输入完成中文候选验证。待对照多控件、滚动、缩放、选区和各平台 |
