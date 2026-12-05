# 统一 UI 更新迁移基线（工单 01）

日期：2026-12-05。起点：`main` 的 `e9a6d06845382e7e463391dd9372399025e2d708`，包含本轮开始时已有的未提交改动。原始 diff 和文件副本保存在本机 `.codex/work/unified-ui-updates/`；不是干净 HEAD。

## 环境与测量口径

- Windows，AMD Ryzen 9 9950X3D、RTX 5080；主显示器 3840×2160、120 Hz，另有虚拟显示设备。测试没有测量实际 present/vsync 间隔。
- Rust/Cargo 1.98.1；dev 未优化构建。窗口 920×580 逻辑像素，DPI scale 1.5，网格 9.3333×21.3333。
- 内嵌 RecMonoCasual 1.085、AlibabaPuHuiTi 3、NanobugGrid 字体；独立临时项目、配置、插件禁用。
- 每场景 4 次预热、40 次观测，动作后 2 ms 轮询 `render_to_image`，排除前后光标区域与上下 chrome，每次间隔 110 ms。
- 下表是**输入/发布到像素读回的上界**，包括读回、扫描、线程调度成本；不能与 2 帧真实呈现目标直接等同。dispatch 单独计时，不能代替画面延迟。原始数据在 `test-output/unified-ui/native-timing.json`。

| 场景 | dispatch P95 ms | 像素读回 P95 / P99 ms | 结果 |
| --- | ---: | ---: | --- |
| Explorer j/k | — | — | 选择与光标已移动，选中背景 2000 ms 内不变；迁移前真实失败 |
| 设置 j/k | 1.464 | 78.908 / 90.489 | 40 次捕获内容变化 |
| 比较 Alt+z | 2.705 | 83.661 / 92.210 | 40 次捕获内容变化 |
| 插件勾选发布 | 0.264 | 88.689 / 92.940 | 40 次捕获内容变化 |

命令：`cargo test --locked --bin nanobug ui_update_native_baseline -- --ignored --nocapture`。采集成功不表示所有场景通过；`stalled` 必须作为失败读取。夹具 `src/grid/workspace/plugins/ui_update_baseline.rs` 不强制绘制，不用额外输入推动更新。

## 回归与基线缺口

- `cargo test --locked --bin nanobug grid::windows::native_panel::`：80 通过、1 失败、1 ignored。失败的 Explorer 对照测试仍跳过根行，而当前 Manager 已取消根节点固定；应更新测试事实，保留已有产品改动。
- `checkbox_publication_paints_without_followup_input -- --ignored --nocapture`：1 通过，六次静止勾选/取消，验证祖先区域像素恢复。
- `grid::workspace::plugins::native_panel::tests -- --ignored --test-threads=1`：2 通过，折叠立即绘制与窗口材质回归。
- Explorer 失败证据：`test-output/unified-ui/explorer-before.png` / `explorer-after.png`，光标已移动而背景未移动。工单 03 必须消除，不归因于本轮新代码。
- 帧中到达、原子拒绝、Accepted/Presented 尚无现成入口；工单 02 在已批准的 submit / 原生绘制接缝增加测试，不拿纯模型测试替代原生测试。
- 01 仅新增测试和文档，不修改便携版产品路径；后续产品变更执行 Build.ps1。

## 窗口覆盖清单

| UI | 状态、入口 | 绘制/缓存与生命周期 | 迁移单 |
| --- | --- | --- | --- |
| Git / 原生插件 Panel | 插件业务、NativePanel 导航/草稿；Session View、本地输入 | pane Frame、列表基线、文档、surface cache；会话保存草稿 | 02、04、06、08–10 |
| Explorer | ManagerWindow；manager_key / 指针、目录刷新 | GridTree、Frame、浮动名称、ScrollViewport、项目会话 | 03 |
| 旧插件文本 / Canvas | PluginSurface、Session；发布/动作、资源准备 | 草稿、不可变场景/命中、图像延迟释放 | 05、18 |
| 设置/按钮/复选框 | SettingsWindow / 所属窗口；输入、插件设置目录 | GridList / GridButtonRow / GridCheckbox、测量；关闭恢复输入 | 11、13 |
| 文件选择/插件管理/帮助/命令列表/语言结果 | 各窗口、Workspace；输入、安装/搜索/补全异步 | Tree / List / Popup、滚动、焦点；关闭取消请求 | 12 |
| 对话框/确认/输入框/Toast | 所属窗口、Workspace；输入/结果/自动消失 | Dialog / Confirm / TextField / Toast；当前事件同步 IME | 13 |
| 项目 tab/footer/leader/分栏/焦点边框 | Workspace / Tabs；输入/切换/尺寸 | TabBar / KeyHints、shell Frame、layout_motion | 14 |
| 编辑器/行号/语法/诊断/搜索 | EditorWindow、Document/Vim；编辑、带版本异步结果 | 分层 Frame、行布局、文档/撤销权威、未保存确认 | 15 |
| 比较/文件历史/合并 | native pane / FileHistoryWindow；选择、折叠、历史加载 | 同步投影/语法、行号、hatch、草稿、独立请求 | 16 |
| Markdown | editor::markdown；文档修订、预览布局、图片 | 解析/版面缓存、可见 Frame、链接命中、旧资源取消 | 17 |
| 图片/自绘 | editor::image / PluginSurface；解码、缩放、Canvas | 同版本场景/命中/viewport、纹理/atlas 延迟释放 | 18 |
| 终端/光标/滚动/窗口动效 | TerminalWindow / animation / Workspace；PTY、输入、帧回调 | terminal damage、caret、ScrollViewport；切换/退出 | 19 |

接入位置：`workspace/viewport.rs::repaint`、`frames.rs::refresh_panels`、`plugins/session_link.rs`、`view.rs::render`。`Panel::set` 通知子实体，但父保留层也必须失效；调用 notify 本身不是验收。

## v1 实施边界冻结

精确语义遵循[方案 §5–8](../统一UI更新机制设计方案.md)。节点包括布局、标签、按钮、复选框、列表、树、编辑器、比较、终端、Canvas、图片；专用内容通过不可变资源引用。文案/尺寸、启用、选中、勾选、动作、主题使用类型化属性；显式 Reset，缺省保留。所有者从可信通道注入。旧 ListSnapshot 完整覆盖，新 PatchRowStates 才是增量。

沿用现有限制：传输 32 MiB、普通消息 1 MiB、原生内容 16 MiB；Panel 64 panes、列表 100,000 rows、树深度 128、16 列、比较映射 1,000,000 行、布局深度 16。新通用视图初始预算：64 surfaces/事务、4096 控件节点/Surface、64 节点深度、256 字节节点 ID、8192 字节标签、100,000 列表行、16 MiB 资源/事务。列表行不展开成控件节点。

队列与保留初始预算：64 待处理事务、64 MiB 排队资源、256 去重记录、128 活动 surfaces/owner，控制回执单独保留容量。它们是工程上界，不是性能成绩；工单 10 用超限/恢复测试核实。每个 Surface 首 Snapshot=1，Patch 精确 accepted base；过期实例/opening 返回 Stale；全部验证后提交；呈现观测与接受回执分离，被替代的更新为 Superseded。后续使用同一夹具和读回口径，并另测 UI 线程预算。
