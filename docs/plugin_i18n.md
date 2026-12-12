# 插件中英文文案

插件系统跟随编辑器的界面语言（`en` / `zh-CN`），无需重启插件。管理列表、详情、状态、权限确认、帮助、输入提示、设置、安装反馈和快捷键冲突说明使用宿主内嵌的 `assets/i18n/` 资源。

## 插件作者的显示文案

### 多语言 README

把面向用户的说明放在 `nanobug-plugin.toml` 同级，使用 UTF-8 Markdown，不带扩展名。右栏顶部窗口以插件名和版本号为标题，显示状态、操作按钮和清单中的短描述。下方「概览」页显示 README 正文。

| 文件 | 用途 |
| --- | --- |
| `README` | 默认英文，提供说明时必需 |
| `README_zh` | 中文，可匹配 `zh-CN` |
| `README_jp` | 日文，对应 `ja`、`ja-JP`，也可使用 `README_ja`，两者选其一 |
| `README_fr` | 法语示例，其他语言使用相同规则 |

语言后缀使用两至三个小写字母，可带地区等子标签，如 `README_zh-TW`。概览自动跟随编辑器界面语言，依次匹配完整语言、基础语言和英文。例如简体中文界面依次查找 `README_zh-CN`、`README_zh` 和 `README`。旧包只含译文时可显示首份有效译文。没有可用文档时，概览会标明插件未提供 README，运行统计可在「信息」页查看。

空白、无效 UTF-8、含 NUL 或摘要校验失败的文件不会作为正文展示。概览使用编辑器内置的 Markdown 渲染器显示标题、段落、列表、引用、表格、行内代码和代码块。图片仅显示替代文本，阅读说明不会访问外部资源。

在代码块的起始围栏后写上语言标记，如 `rust` 或 `sql`。概览与编辑器的 Markdown 预览一样，为每个代码块匹配已启用的语言插件并使用编辑器的配色。插件无法提供高亮时会尝试内置语法。未标注语言或没有可用语法的代码块保留普通代码样式。阅读示例不会启动语言服务器或执行示例代码。

每份文档最多 256 KiB，合计最多 2 MiB、64 份。概览只读取包根目录中符合命名规则的说明文件。仓库的 `README.md` 可继续用于开发文档。

### 批量打包本机插件

在 Windows 上，将编辑器、`nanobug-language-plugins` 和各个 `nanobug-<id>-plugin` 源码目录放在同一级。安装 Rust 的 `wasm32-unknown-unknown` 目标，构建 Git 辅助程序还需要 Windows x64 MSVC 工具链。在编辑器根目录按需选择一条命令。

```powershell
# 打包 packages.txt 中的语言插件以及 Rust、Git、Image
cargo run --locked --example package_plugins
# 只打包指定插件
cargo run --locked --example package_plugins -- rust git image sql
```

该命令编译插件并在 ZIP 根目录放入 `README` 和 `README_zh`。Git 和 Image 使用各自的专用打包器，保留辅助程序、图标和许可声明等资源。每个包都通过编辑器的概览预览接口核对英文和简体中文正文。全部校验通过后，所选安装包汇总到 `dist/plugin-zips/`，插件各自的 `dist/` 也保留一份。打包不会改变已安装列表。

### 单独打包自定义插件

通用打包器收集清单、声明的 WASM、规则、键位文件、内置工具和根目录的多语言说明。包含其他自定义资源的插件应使用自己的打包器。

在 Windows PowerShell 中从编辑器仓库运行下面的命令。先编译 WASM，输出 ZIP 使用尚不存在的文件名。省略 `--wasm-dir` 时按清单相对于插件目录的路径查找 WASM。

```powershell
cargo build --release --locked --offline --manifest-path ../nanobug-sql-plugin/Cargo.toml --target-dir target --target wasm32-unknown-unknown
./dist/Nanobug.exe --pack-plugin ../nanobug-sql-plugin ./dist/sql-multilingual.zip --wasm-dir ./target/wasm32-unknown-unknown/release | Out-Host
```

退出码 0 表示成功，1 表示打包失败，2 表示参数错误。打包不会安装插件。开发环境自动重建会同步源目录中的说明。已安装列表、市场预览及本地 ZIP 的安装确认页使用相同的语言匹配和 Markdown 预览规则。

### 清单翻译

清单中的规范名称、ID、命令 ID 和设置键保持稳定。翻译只影响显示，不改变安装目录、更新身份、用户快捷键或配置值。为每个字段依次查找当前语言、英文翻译、原声明；缺少、空字符串或纯空白都继续回退。

在 `nanobug-plugin.toml` 中声明：

```toml
name = "SQL"
id = "sql"
version = "1.0.0"
description = "SQL language support"

[engines]
nanobug = "^0.1.1"

[settings.query]
title = "Query"
description = "The initial SQL query."
default = "SELECT * FROM users"

[translations.en]
name = "SQL"
description = "SQL language support"

[translations.zh-CN]
name = "SQL"
description = "SQL 语言支持"

[translations.zh-CN.settings.query]
title = "查询"
description = "初始 SQL 查询。"

[translations.zh-CN.commands]
dialect = "切换方言"
```

`commands` 下的键对应插件已声明的命令。以上仅展示翻译片段，实际命令仍须声明所属模块。插件管理中的「命令」列表、快捷键设置和按键提示共用命令标题解析。如果包内 `keymaps.toml` 另外提供标题，优先使用其当前语言、英文或默认标题，然后回退到清单命令标题。参见 [Leader 按键映射](plugin_keymaps.md)。

设置窗口在语言切换时只更新路径、标题和宿主选项，保留正在编辑的值、加载规则 JavaScript、默认值和应用/取消的基线。插件自定义业务界面由插件作者根据宿主语言提供文案；用户输入、源码、文件路径和原始工具输出不自动翻译。

新增的命令、设置翻译字段需要支持它们的新版宿主。旧插件没有这些字段时继续使用原声明，无需修改旧包。

## 本地市场目录与命令行

`marketplace.json` 每项可添加与清单相同的 `translations` 对象，列表使用其中的名称和描述，筛选同时接受显示名和规范名称。ZIP 校验继续使用 `identity` 中的规范名称和 ID。

批量安装的参数错误和宿主反馈跟随 `NANOBUG_LANG` 或编辑器已保存的语言偏好。JSON 的键、`installed` / `failed` 状态值、规范名称、ID 和版本保持稳定；仅面向人的错误说明本地化，底层诊断保留原文。

## 验证

- 翻译资源检查要求中英文键及占位符一致。
- ZIP 安装测试验证翻译字段经过实际安装和索引重载后仍能逐字段回退，且身份和 SQL 默认值不变。
- 命令测试验证清单/映射文件的英文回退不会改变命令 ID 和默认快捷键。
- 原生窗口测试切换英文 → 中文 → 英文，检查列表筛选、「信息」页的模块状态、已就绪模块的命令标题、快捷键、设置草稿、凭据遮罩和权限排版。设置 `NANOBUG_PLUGIN_I18N_EVIDENCE` 可保存两种语言的窗口截图。
- 原有搜索 Enter/Esc、中文输入法切换、首次数字键切换页签和列表点击测试继续覆盖共享交互。

### 2026-12-10 验证记录

- `cargo test --locked --offline --lib`：404 通过，25 项按原有条件忽略；包含中英文资源键/占位符与命令标题回退检查。
- `cargo test --locked --offline --bin nanobug plugin -- --test-threads=1`：49 通过；原生测试另行执行。补充的设置同名翻译隔离测试及现有设置基线测试共 2 项通过。
- `cargo test --locked --offline --test plugin_install --test plugin_install_cli -- --test-threads=1`：7 项安装测试、5 项真实 CLI 测试通过。
- 5 项 Windows 原生测试通过：中英文切换与草稿保持、搜索按钮下划线与鼠标动作、列表绘制/光标/点击一致、首次数字键切换页签、快捷键提示与执行一致。
- 回归中发现窗口初始化的极大坐标导致光标拖尾权重的 `f32` 累加溢出。独立复现先在第 2 帧失败，改为 `f64` 累加后，4 种动效的轮廓与残影保持有限值，全部 7 项光标生命周期测试通过；原先失败的原生搜索按钮测试也通过。

日志与中英文截图位于 `test-output/plugin-i18n/`；诊断时的临时插桩已移除。原始插件日志、工具输出和文件路径保留原文，不作为缺译文处理。

`./Build.ps1` 已成功生成并检查 `dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe` 和 `dist/Nanobug-Windows-Preview.zip`，发布文件与本次构建一致。脚本正常关闭旧编辑器并打开新版窗口，保留原有配置和插件安装。
