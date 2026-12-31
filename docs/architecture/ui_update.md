# 界面更新与帧提交

输入先修改窗口自己的业务状态。宿主适配器把展示变化提交到 [ui_model](../../crates/ui_model/)，[工作区](../../crates/nanobug/src/grid/workspace/ui_updates/)协调需要一起变化的窗口。插件通过 SDK 在同一协议上发布。

## 从提交到显示

1. 宿主授予展示区域和所有者身份。首次发送快照，后续增量引用已接受的序号。
2. 同一事务内的所有区域一起校验。旧代次、错误引用或无效资源会让整笔提交失败，继续显示上一份有效视图。
3. `Accepted` 表示逻辑状态已更新。绘制以帧开始时的快照为准，绘制期间提交的下一批更新仍然保留。
4. 实际绘制后才返回 `Presented`。未绘制就被整笔替代的更新返回 `Superseded`。鼠标命中应使用已展示的几何。

## 局部更新

勾选与选中仅更新行状态。连续追加列表时共享旧页，避免复制完整前缀。旧帧、适配缓存和绘制租约仍持有的资源继续计入预算。关闭项目时释放实例和句柄。快速切换时根据当前版本丢弃迟到的异步结果。

[组件发布指南](../ui_components/ui_update.md)给出调用顺序、资源预算和恢复方式。[动效](animation.md)只改变已提交画面的展示，不延迟业务事件。

公共级联菜单由 `crates/ui_model/src/menu.rs` 定义有界声明，`crates/nanobug/src/ui/components/grid_menu/` 管理本地导航、几何、平滑滚动与保留绘制。`grid/windows/vim_menu.rs` 只适配 Vim 定义和原始动作路径，工作区负责来源焦点、输入法、可取消悬停定时及执行动作；公共组件不依赖具体窗口或 Workspace。参见 [GridMenu](../ui_components/grid_menu.md)。

纯原生面板声明、列表引用校验和 `PanelPublisher` / `NativeResourceAdapter` 位于 `crates/ui_model/src/panel/`；`plugins/sdk/src/panel.rs` 和 `plugins/sdk/src/ui.rs` 显式列出插件可用的声明、发布和回执类型。场景存储、帧快照和原生资源适配器由宿主直接从共享模型引入。它们不依赖 GPUI。宿主在 Session 后台把版本化资源解析为已校验的原生组件，`grid/windows/native_panel/` 保留交互与绘制。局部行状态只通过共享 `PatchRowStates` 更新；文件树业务聚合仍由各调用方负责。

原生面板的 `Ctrl+←/→` 宽度调整归入 `grid/windows/native_panel/resize.rs`：按焦点查找最近横向分隔并在宿主内分配字符列，`layout.rs` 共用分配后的绘制与命中几何，`session.rs` 保存小型宽度偏好。插件发布的数据与布局声明保持独立，普通按键不调用 Git 或 WASM。

公共 Canvas 三态复选框归入 `crates/nanobug/src/ui/components/grid_checkbox/`，只负责正文字号三分之二高的细边路径、两列预留宽度、主题色和禁用透明度；`grid/render` 负责面板绘制与背景捕获，`grid/windows/native_panel/checkbox.rs` 负责插件状态适配和完整控制区域的命中。目录聚合与提交选择由 Git 插件完整树维护，不进入公共组件。详见 [GridCheckbox](../ui_components/grid_checkbox.md)。

原生文本窗格的普通模式策略由 SDK `TextDocument.normal_mode` 声明，`grid/windows/native_panel/` 同步到所属编辑窗口；编辑窗口负责原生按键和视口转换，`vim::Vim::navigation_key` 负责基础导航白名单及忽略映射、数字次数。普通文件和差异窗格默认保留完整 Vim 输入，插件不复制一套编辑模型。

插件 UI 缓存由 `crates/nanobug/src/plugins/session/engine/ui_state.rs` 管理，存放在插件状态根目录的 `ui-state/`，按插件、项目与模块隔离。SDK `ui_state` 模块声明补丁及预算，runtime 仅为冷启动恢复提供有界数据预算。原生窗口的导航快照位于 `crates/nanobug/src/grid/windows/native_panel/session.rs`，由 `workspace/plugins/project_session.rs` 接入已有项目会话；业务数据和通用窗口导航各自保存，插件无需访问本机存储路径。
