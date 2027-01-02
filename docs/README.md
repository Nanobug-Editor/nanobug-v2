# Nanobug 文档

[开始使用](guide/getting_started.md) · [快捷键](guide/shortcuts.md) · [源码组织](architecture/overview.md) · [UI 组件](ui_components/README.md) · [测试入口](development/testing.md)

## 使用指南

第一次启动从安装与打开项目开始，日常操作可直接查快捷键。

- [开始使用 Nanobug](guide/getting_started.md)
- [工作区与文件管理](guide/workspace.md)
- [查看文件历史和恢复版本](ui_components/file_history.md)
- [快捷键与命令提示](guide/shortcuts.md)
- [内置命令参考](reference/commands.md)列出命令 ID、别名、默认键、参数、返回类型、作用目标、调用来源和权限。
- [编辑器与诊断](guide/editor.md)
- [设置与个性化](guide/settings.md)
- [安装与使用插件](guide/plugins.md)

## 宿主架构

修改代码前从源码组织进入，再按模块核对所有者、输入和失效条件。

- [源码组织](architecture/overview.md)
- [工作区与窗口生命周期](architecture/workspace.md)
- [操作入口与默认行为对照](architecture/operation_inventory.md)
- [光标与滚动动效](architecture/animation.md)
- [文件监听与同步](architecture/file_watch.md)
- [文件历史存储](architecture/file_history.md)
- [统一语法高亮](architecture/syntax.md)
- [差异比较与合并](architecture/comparison.md)
- [界面更新与帧提交](architecture/ui_update.md)
- [插件宿主与隔离运行时](architecture/plugin_system.md)

## 开发与验证

构建、自动测试、人工复核和基准测量各自说明适用环境。

- [构建、打包与回退](development/building.md)
- [测试与验收](development/testing.md)
- [兼容性与版本边界](development/compatibility.md)
- [性能预算与复测方法](development/performance.md)

## 插件开发

先看开发入口。具体函数与示例以 [SDK](../plugins/sdk/README.md) 为准。

- [插件开发入门](plugins/overview.md)
- [插件中英文文案](plugins/i18n.md)
- [插件默认按键与可选方案](plugins/keymaps.md)
- [语言插件的配置选择与语言服务](plugins/language_profiles.md)

## UI 组件

[组件索引](ui_components/README.md)按布局、输入、反馈和原生面板列出调用示例与源码入口。窗口状态由功能模块维护，发布和绘制共用宿主组件。

## 插件业务

[Git](https://github.com/Nanobug-Editor/Git) 维护分支、提交、历史与合并说明。[SQL](https://github.com/Nanobug-Editor/SQL) 维护方言选择、补全与迁移规则。仓库内只维护宿主契约和通用操作。
