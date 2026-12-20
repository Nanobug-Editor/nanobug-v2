# Nanobug V2 插件 SDK 公共 API 整改清单

2026-12-12 建立 · 2026-12-13 验收 · **7/7 完成**

宿主提供通用服务并验证权限、资源和版本。SDK 提供插件可用的公共契约。插件负责业务规则、渲染和交互。各仓库均为本地提交，编号以所在仓库为准。本文记录本次验收，依据见 [AGENTS.md](../AGENTS.md)。

## 基线

| 仓库 | 清单建立时的版本 |
| --- | --- |
| 编辑器、SDK、运行时 | [b140225](https://github.com/Nanobug-Editor/nanobug-v2/commit/b1402251100082c2883ffa4816465f0e33b6e7de) |
| Git | [ba9cc15](https://github.com/Nanobug-Editor/Git/commit/ba9cc15046611b29ac8558d6dc9a71b67a84711a) |
| Rust | [c7bd4a8](https://github.com/Nanobug-Editor/Rust/commit/c7bd4a8c917816ac0427285bc02b43aa8a09d3d3) |
| SQL | [6a731b1](https://github.com/Nanobug-Editor/SQL/commit/6a731b1f84af2d8c5feb46a1d11bd77abfcd6755) |

实施时编辑器已合入 GPUI 0.3.0，以 `21a6919` 为起点。Git、Rust、SQL 三个仓库以表中版本为起点。第 01 和 04 项一起迁移。

## P0 · 隔离内部实现

- [x] **01　迁出文档增量传输协议**

  编辑器 `ad27127`。增量计算与应用移至[内部通信库](../plugins/wire/src/document.rs)。插件继续收到完整 `DocumentSnapshot`。SDK 已移除 `document_wire` 和 `DocumentDelta`。

  验证 A、D。两项增量测试覆盖 UTF-8 边界、旧版本、重开和超限。实际会话验证缓存淘汰后的完整快照重发。

- [x] **02　隔离旧包兼容字段**

  编辑器 `f53725d`。移除 `Input::legacy_fields`。[宿主](../crates/nanobug/src/plugins/profiles.rs)校验名称、ID 和版本后在内部 `Open` 请求绑定策略。[运行时](../plugins/runtime/src/wasm.rs)仅在序列化时注入匹配旧包的当前方言别名。内部 `archive_*` 指令不再进入插件输入。

  验证 B、C、D。未登记的包不启用别名。旧方言包及 SQL 0.1.0、0.1.1 到 0.2.1 的升级、查询高亮、离线格式化及加载失败回退通过。公共 API 标识保留 `1.0`，内部 `WIRE` 升至 5。编辑器和运行时需配套更新。

- [x] **03　收窄 UI 类型的间接导出**

  编辑器 `1b2471c`，Git `41bfbe1`、`831257c`。[ui](../plugins/sdk/src/ui.rs) 和 [panel](../plugins/sdk/src/panel.rs) 显式导出声明、发布、回执与组件。宿主从共享 UI 模型取得场景、帧和原生资源适配器。Git 的宿主模拟仅在测试依赖中引入该模型。旧版面板批量勾选时一次汇总父级状态，避免额外生成无消费者的行增量。

  验证 A、C、E、F。覆盖发布、繁忙重试、实际绘制回执、按钮、未保存文件比较和 10,000 个文件的折叠树。真实 Git ZIP 在原执行额度下勾选和取消 200 个文件、退出及打开大提交中的删除文件均通过。

## P1 · 补齐公共契约

- [x] **04　为 SQL 等插件提供公共资源限制**

  编辑器 `ad27127`、`01f7a1e`，SQL `b712aa9`。普通快照和格式化替换共用 [MAX_DOCUMENT_BYTES](../plugins/sdk/src/lib.rs)，120 KiB（122,880 个 UTF-8 字节），含上限。[SQL 格式化器](../../nanobug-sql-plugin/src/format.rs)只依赖公共路径。大型原生面板和专用语法服务保留各自的限制。

  验证 A、C、D、F。覆盖上限以内、恰好达到上限、多字节文本、输入超限及格式化输出膨胀。超限或格式化失败时保留原文，编辑器保存回退路径通过。

- [x] **05　定义完整的语言适配器响应**

  编辑器 `8ffee79`、`6e803c9`，Rust `f62a437`。[DiagnosticResponse](../plugins/sdk/src/language/adapter.rs) 与旧 JSON 互通。`cache` 和 `item` 省略保留、显式 `null` 清空。`method`、`params`、`state` 用于续发。[宿主](../crates/nanobug/src/plugins/tools/lsp/protocol.rs)限制许可方法、四次续发、原版本和截止时间。

  验证 A、C、F。独立测试覆盖保留和清空诊断、非法对象、过期及超出次数的请求。真实 rust-analyzer 验证缺失入口、拼写错误和未保存文件中的补全、诊断、跳转。

- [x] **06　把项目配置继承策略交还插件**

  编辑器 `e607fe9`，Rust `24ee28a`。删除宿主 `ProjectValue` 查找逻辑。`FormatterResolver` 声明可读文件名和固定参数映射。[宿主](../crates/nanobug/src/plugins/tools/language/resolver.rs)检查项目授权、路径、文件预算和选项。[Rust 0.3.8](../../nanobug-rust-plugin/src/project/formatter.rs) 自行解析 Cargo edition 及 workspace 继承。登记的旧包由[冻结配置](../plugins/languages/compatibility.toml)和随附的 Rust 适配器处理。

  验证 C、F。普通包、同文件与父工作区、显式路径、缺省 edition、非法配置及越界路径通过。Rust 0.3.7 和 0.3.8 均通过手动格式化、保存、另存、错误回退和项目隔离。测试使用 `Ctrl+S` 和插件保存入口，保留 Vim `:w` 的直接写入及 `:w 文件名` 的副本语义。9 个真实格式化工具均通过标准输入参数及源文件保护测试。

## P2 · 防止回归

- [x] **07　扩大架构边界测试范围**

  编辑器 `ff5078e`。[边界测试](../crates/nanobug/tests/plugin_boundaries/api.rs)检查隐藏公开项、通配及别名转发、输入字段展开、相邻插件的生产源码、本地传递依赖和目标平台依赖。反例覆盖 01–04，正例保留预览、比较、语言适配、发布与导出宏所需的 WASM 辅助模块。

  验证 A、E、G。7 项边界测试、7 个 WASM 示例和本机 20 个插件包均通过。[SDK 文档](../plugins/sdk/README.md)、[语言协议说明](plugin_language_profiles.md)及[源码组织](使用指南.md#源码组织)已更新。

## 验证命令与结果

Windows x86-64，项目工具链构建。本机 stable 工具链提供 rust-analyzer 和 rustfmt。验证使用临时项目和单独安装目录，未替换日常插件。以下命令从编辑器仓库执行，Cargo 命令使用 `--offline --locked`。各组存在交叉，不累计测试数。

| 组 | 运行方式 | 结果 |
| --- | --- | --- |
| A | `cargo test -p nanobug-plugin-sdk -p nanobug-plugin-wire -p nanobug-ui-model` | SDK 24、内部通信 2、UI 模型 77，通过 103 项 |
| B | `cargo test -p nanobug-plugin-runtime --bin nanobug-plugin-runtime --test wasm -- --test-threads=1` | 运行时 13、WASM 7，通过 20 项 |
| C | `cargo test --lib --no-run` 后运行 `lib.exe --test-threads=1`。三个插件仓库分别运行 `cargo test --lib` | 编辑器 422 通过、25 默认忽略，Git 155 通过、1 手动计时忽略，Rust 10、SQL 11 通过 |
| D | `session.exe --include-ignored sql_dialect:: file_preview:: document_refresh_rebuilds_unicode --test-threads=1` 及发布版 `language_packages` 的 `--ignored release_` | 22 项会话、2 项语言包通过，含真实 SQLFluff、旧包升级和 Image 安装 |
| E | `cargo test --test plugin_boundaries`、`cargo build --release -p nanobug-plugin-sdk --examples --target wasm32-unknown-unknown`、`cargo run --example package_plugins` | 边界测试及 WASM 编译通过，20 个 ZIP 均已验证中英文 README |
| F | `lib.exe --ignored real_rust_missing_main_diagnostic real_rust_analyzer_reports_misspelled_module_and_call native_formatter_adapters_keep_disk_files_unchanged --test-threads=1`，下列原生用例分别单独启动 | 真实诊断、格式化、Git 比较、Image 预览、语法选择及绘制回执均通过 |
| G | `./Build.ps1`，再用 SHA-256 核对 ZIP 内外两份 EXE | 退出码 0，`dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe` 和 `dist/Nanobug-Windows-Preview.zip` 均已生成，文件一致 |

### 复现真实包和原生测试

`cargo test -p nanobug-plugin-runtime --test session --no-run`、`cargo test --bin nanobug --no-run` 和 C 组编译出的测试程序依次复制为 `session.exe`、`native.exe`、`lib.exe`。将 `dist/nanobug-plugin-runtime.exe` 放在同一测试目录。测试程序使用匹配的发布版工作进程，维持产品的 JS、WASM 和保存时限。发布版集成测试使用 `cargo test --release --target x86_64-pc-windows-msvc -p nanobug-plugin-runtime --test <测试名> -- --ignored <用例> --test-threads=1`。

- `NANOBUG_LANGUAGE_ARCHIVES`、`NANOBUG_TEST_PROVIDER_ZIPS` 指向 `dist/plugin-zips`。`NANOBUG_GIT_PLUGIN_ZIP`、`NANOBUG_IMAGE_PLUGIN_ZIP`、`NANOBUG_RUST_PLUGIN_ZIP` 选用其中对应 ZIP。Rust 另用原 0.3.7 包重复保存流程。
- `NANOBUG_SQL_PREVIOUS_ARCHIVE`、`NANOBUG_SQL_PRE_PROFILE_ARCHIVE` 分别指向原 SQL 0.1.0、0.1.1 包。`NANOBUG_LEGACY_SQL_ARCHIVES` 指向旧方言包目录。将 SQLFluff、语言服务器和格式化工具加入测试进程的 PATH。
- `git_file_tree` 的 `real_git_file_tree_and_escape_fit_the_interactive_fuel_budget` 和 `real_git_deleted_file_in_large_commit_keeps_ui_responsive` 两项发布版测试通过。修复后用 `cargo run --example package_plugins -- git` 重打 Git ZIP 并重跑原生比较。
- `native.exe --ignored <用例> --test-threads=1` 分别运行 `sdk_scene_receipts_follow_actual_native_paint_and_button_activation`、`native_rust_plugin_formats_unsaved_buffer_and_project_saves`、`native_rust_analyzer_completes_diagnoses_and_navigates_unsaved_rust`、`native_image_input_routes_keys_wheel_drag_and_ime`、`native_git_history_compares_unsaved_file_without_saving`、`native_syntax_selection_uses_bundled_worker`、`native_builtin_syntax_colors_each_rust_split_without_plugin`。

本机日志保存在 `test-output/sdk-api-20261213/`。最终结果以 `*-final.log`、`release-languages-cargo.log`、原生用例同名日志、`rust-legacy.log`、`build.log` 和 `verify-bundles.log` 为准。早期调试运行时出现过 SQL 冷启动及规则执行超时，发布版运行时复测通过。测试时该目录的便携版未在运行，未触发自动重启。
