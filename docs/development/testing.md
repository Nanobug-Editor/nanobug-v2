# 测试与验收

## 常规验证

在根目录执行。运行前按[构建指南](building.md)准备依赖，离线环境另加 `--offline`。记录实际执行和显式忽略的用例，普通测试通过不代表已验证所有平台。

~~~powershell
cargo test --workspace --locked --no-fail-fast
cargo test --locked -p nanobug-vim --lib all_97_ex_entries_are_offered_and_dispatched
cargo clippy --locked -p nanobug-filesystem --all-targets --no-deps -- -D warnings
git diff --check
~~~

## 文件同步

- `cargo test --locked -p nanobug-filesystem` 覆盖同时间戳、队列溢出、移动与重开订阅。单独复测[空闲 I/O](../architecture/file_watch.md#空闲读取验收)。
- 在 Windows 运行 `native_file_sync_` 组。先打开文件再外部修改，停止输入并观察原位重载。脏文档应保留草稿，确认时再改写磁盘应拒绝旧选择。检查项目根移动、历史归档、文件选择器与 Markdown 引用。
- 在临时仓库批量切换文件并持续输入，验证焦点和选择不漂移。关闭原生通知后再测保存回执和补查。Git 的真实包用例需要已构建的插件 ZIP。

## 本地文件历史

先运行[历史存储](../architecture/file_history.md)和文档测试，再在 Windows 上串行执行[历史窗口](../ui_components/file_history.md)与设置测试。临时项目和历史库由用例创建，计时临界点通过可控时钟验证。

~~~powershell
cargo test --locked -p nanobug-file-history -p nanobug-document -p nanobug-filesystem -p nanobug-app-data
cargo test --locked -p nanobug --bin nanobug file_history -- --include-ignored --test-threads=1
cargo test --locked -p nanobug --bin nanobug -- --include-ignored --test-threads=1 workspace::settings:: workspace::ime:: workspace::notifications:: workspace::activity::
cargo clippy --workspace --locked --all-targets -- -D warnings
~~~

- [升级用例](../../crates/nanobug/src/grid/workspace/file_history/tests/upgrade.rs)生成旧版索引和后续操作日志，覆盖重开、连续编辑、外部写入、快照切换、策略预估、筛选和恢复。核对旧版本标识、BOM、换行、备份以及旁边未操作的文件。
- [浏览用例](../../crates/nanobug/src/grid/workspace/file_history/tests/browser.rs)覆盖中英文、目录双击、组合筛选、选区恢复、冲突重查和整组撤销。若需检查像素，把 `NANOBUG_HISTORY_CAPTURE` 指向已建好的绝对输出目录，再运行 `native_file_history_tracks_explorer_and_groups_changes`。检查两侧标题、差异色、相对路径和恢复按钮。
- [加载用例](../../crates/nanobug/src/grid/workspace/file_history/tests/loading.rs)在独占存储锁时实际发送按键与点击，检查关闭、迟到结果、换向、首尾停靠与选择一致性。另验双击和键盘打开文件后无需下一次输入便能归档原始字节，以及浏览时刷新记录、查看差异时保持原选择。[恢复用例](../../crates/nanobug/src/grid/workspace/file_history/tests/restore.rs)验证已占用路径、删除后重建、保存失败，以及发布备份时恰好清除来源版本的保护。另做[性能复测](performance.md#本地文件历史)。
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
