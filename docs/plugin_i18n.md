# 插件中英文文案

插件系统跟随编辑器的界面语言（`en` / `zh-CN`），无需重启插件。管理列表、详情、状态、权限确认、帮助、输入提示、设置、安装反馈和快捷键冲突说明使用宿主内嵌的 `assets/i18n/` 资源。

## 插件作者的显示文案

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

`commands` 下的键对应插件已声明的命令；以上仅展示翻译片段，实际命令仍须声明所属模块。插件模块页、快捷键设置和按键提示共用命令标题解析；如果包内 `keymaps.toml` 另外提供标题，优先使用其当前语言、英文或默认标题，然后回退到清单命令标题。参见 [Leader 按键映射](plugin_keymaps.md)。

设置窗口在语言切换时只更新路径、标题和宿主选项，保留正在编辑的值、加载规则 JavaScript、默认值和应用/取消的基线。插件自定义业务界面由插件作者根据宿主语言提供文案；用户输入、源码、文件路径和原始工具输出不自动翻译。

新增的命令、设置翻译字段需要支持它们的新版宿主。旧插件没有这些字段时继续使用原声明，无需修改旧包。

## 本地市场目录与命令行

`marketplace.json` 每项可添加与清单相同的 `translations` 对象，列表使用其中的名称和描述，筛选同时接受显示名和规范名称。ZIP 校验继续使用 `identity` 中的规范名称和 ID。

批量安装的参数错误和宿主反馈跟随 `NANOBUG_LANG` 或编辑器已保存的语言偏好。JSON 的键、`installed` / `failed` 状态值、规范名称、ID 和版本保持稳定；仅面向人的错误说明本地化，底层诊断保留原文。

## 验证

- 翻译资源检查要求中英文键及占位符一致。
- ZIP 安装测试验证翻译字段经过实际安装和索引重载后仍能逐字段回退，且身份和 SQL 默认值不变。
- 命令测试验证清单/映射文件的英文回退不会改变命令 ID 和默认快捷键。
- 原生窗口测试切换英文 → 中文 → 英文，检查列表筛选、Ready 模块命令、快捷键、设置草稿、凭据遮罩和权限排版。设置 `NANOBUG_PLUGIN_I18N_EVIDENCE` 可保存两种语言的窗口截图。
- 原有搜索 Enter/Esc、中文输入法切换、首次数字键切换页签和列表点击测试继续覆盖共享交互。

### 2026-12-10 验证记录

- `cargo test --locked --offline --lib`：404 通过，25 项按原有条件忽略；包含中英文资源键/占位符与命令标题回退检查。
- `cargo test --locked --offline --bin nanobug plugin -- --test-threads=1`：49 通过；原生测试另行执行。补充的设置同名翻译隔离测试及现有设置基线测试共 2 项通过。
- `cargo test --locked --offline --test plugin_install --test plugin_install_cli -- --test-threads=1`：7 项安装测试、5 项真实 CLI 测试通过。
- 5 项 Windows 原生测试通过：中英文切换与草稿保持、搜索按钮下划线与鼠标动作、列表绘制/光标/点击一致、首次数字键切换页签、快捷键提示与执行一致。
- 回归中发现窗口初始化的极大坐标导致光标拖尾权重的 `f32` 累加溢出。独立复现先在第 2 帧失败，改为 `f64` 累加后，4 种动效的轮廓与残影保持有限值，全部 7 项光标生命周期测试通过；原先失败的原生搜索按钮测试也通过。

日志与中英文截图位于 `test-output/plugin-i18n/`；诊断时的临时插桩已移除。原始插件日志、工具输出和文件路径保留原文，不作为缺译文处理。

`./Build.ps1` 已成功生成并检查 `dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe` 和 `dist/Nanobug-Windows-Preview.zip`，发布文件与本次构建一致。脚本正常关闭旧编辑器并打开新版窗口，保留原有配置和插件安装。
