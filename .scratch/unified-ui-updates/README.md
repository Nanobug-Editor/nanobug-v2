# 统一 UI 更新工单

用户于 2026-12-05 确认垂直切片方案及下表依赖，授权写入本地并依次执行。正式跟踪位置为本目录，每个文件只含一个工单。

规格：[统一 UI 更新机制设计方案](../../docs/统一UI更新机制设计方案.md)。当前分支 main；实施前 HEAD 为 e9a6d06845382e7e463391dd9372399025e2d708。原工作区存在未提交改动，需保留并与本轮变更区分。

| 工单 | 阻塞项 | 状态 |
| --- | --- | --- |
| [01 建立全界面的更新基线](issues/01-baseline.md) | 无 | resolved |
| [02 Git 勾选通过统一事务立即显示](issues/02-git-atomic-publication.md) | 1 | resolved |
| [03 文件管理器更新时保留交互状态](issues/03-explorer-identity.md) | 2 | resolved |
| [04 原始旧 Panel/Text 插件继续正常运行](issues/04-legacy-native.md) | 3 | resolved |
| [05 原始旧 Canvas 和文字 Surface 继续可用](issues/05-legacy-surfaces.md) | 3 | resolved |
| [06 Git 导航和缓存恢复统一更新](issues/06-git-navigation-restore.md) | 4 | resolved |
| [07 新 SDK 打通视图发布与回执](issues/07-sdk-publication.md) | 5, 6 | resolved |
| [08 Git 勾选只传输变化的行状态](issues/08-git-state-patches.md) | 7 | resolved |
| [09 Git 历史分页与正文资源增量复用](issues/09-git-resources-pagination.md) | 7 | resolved |
| [10 繁忙、重同步和关闭时仍能正常恢复](issues/10-recovery-backpressure.md) | 8, 9 | resolved |
| [11 设置和管理控件采用受控响应式更新](issues/11-reactive-controls.md) | 10 | resolved |
| [12 检索和选择列表增量更新](issues/12-navigation-lists.md) | 10 | resolved |
| [13 菜单、确认框、输入和提示统一更新](issues/13-dialogs-input-toast.md) | 10 | resolved |
| [14 工作区框架和多窗口协同更新](issues/14-workspace-shell.md) | 10 | resolved |
| [15 编辑区使用文档与高亮资源更新](issues/15-editor-documents.md) | 11, 13 | resolved |
| [16 差异、合并和历史预览统一更新](issues/16-comparison-history.md) | 15 | resolved |
| [17 Markdown 预览按版本更新](issues/17-markdown-preview.md) | 15 | resolved |
| [18 Canvas、图片和拓扑图按场景版本更新](issues/18-canvas-scenes.md) | 11, 13 | resolved |
| [19 终端和动画共享现有帧调度](issues/19-terminal-animation.md) | 14 | resolved |
| [20 全覆盖收尾与 Windows 集成交付](issues/20-integrated-delivery.md) | 12, 16, 17, 18, 19 | resolved |

## 执行约定

- 顺序执行并核对真实依赖；不能以仅有公共接口或逻辑测试代替已迁移 UI 与真实产物的验收。
- 测试接缝沿已确认方案第 12.1 节：submit 入口、宿主内存适配、真实 runtime/WASM、原生像素/命中与实际 IME。
- 每单记录红/绿验证、检查结果及剩余项，通过全部验收才标记 resolved；最终审查、完整测试与提交遵循 implement。
- 保留既有主题、透明度、间距、按键、输入法、草稿、滚动及本地缓存策略。业务、文档与 UI 发布分别拥有状态。
- 验收证据记录于本目录执行日志及仓库专项验收文档；不得把未执行、环境不支持或失败写成通过。
