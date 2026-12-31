# 插件开发入门

1. 从 [SDK 文档](../../plugins/sdk/README.md)和[示例](../../plugins/sdk/examples/)选择最小接口。先定义模块 ID、权限、激活条件和需要的宿主能力。
2. 在清单中声明模块。用 JavaScript 规则识别项目、选择模块，在 Rust 模块中处理业务和生成视图。外部命令需要清单声明、已授予的权限和项目信任。
3. 根据场景选择[原生面板](../ui_components/native_panel.md)、[原生文本投影](../ui_components/native_text_presentation.md)或 Canvas。列表增量发布参考[更新协议](../ui_components/ui_update.md)。
4. 按插件自己的构建说明生成 ZIP，使用隔离配置[安装](../guide/plugins.md#命令行批量安装插件)。确认激活、切换项目、卸载和重启后的行为。

## 配套契约

- [本地化](i18n.md)维护翻译、回退和包内说明。
- [模块命令](../../plugins/sdk/README.md#模块命令)介绍清单声明、运行时注册和调用权限。
- [插件按键](keymaps.md)为本插件的命令提供默认绑定。要为宿主或其他插件的公开命令配键，请提供由用户主动选择的[按键方案](keymaps.md#用户主动选择的按键方案)。
- [语言配置](language_profiles.md)负责文件识别、语言服务与格式化。
- [宿主边界](../architecture/plugin_system.md)说明授权和实例生命周期。

插件专属业务和测试归各插件仓库。[Git](https://github.com/Nanobug-Editor/Git) 和 [SQL](https://github.com/Nanobug-Editor/SQL) 分别展示原生面板和多方言语言插件。
