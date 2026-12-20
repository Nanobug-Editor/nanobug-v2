# UI 更新与展示提交

`nanobug-ui-model` 定义宿主/插件共享的实验契约 `ui-update-1`，不依赖 GPUI、Workspace、文件系统或 Git。`OwnerContext` 由可信通道注入，`SurfaceHandle` 由宿主授予；不要从插件 JSON 接受 owner。

`UiRuntime` 和 `UiPublisher` 位于 `crates/ui_model/`，宿主的 `crates/nanobug/src/ui/update/` 负责窗口适配。内存调用顺序是 `open → submit → accept_pending → begin_frame → finish_frame`。submit 返回关联 ticket；Accepted 仅表示逻辑基线接受。只有实际 paint 完成才调用 finish_frame，产生 Presented；尚未绘制且被整笔替代的事务产生 Superseded。当前帧结束不会清掉中途到达的下一批工作。

视图事务可以包含多个 Surface，完整验证后一起接受；任意无效节点、资源或过期 guard 都保留旧视图。Snapshot 从序号 1 开始，Patch 使用精确 accepted sequence。属性补丁未提及字段保留；`Property::Reset` 恢复默认，区别于 `Set(None)`。

旧 native Panel 通过 `NativePublication` 内存适配，引用 Session 已验证和保留的不可变内容，不在 UI 线程编码 JSON，不重新扫描 Git 文件。窗口保持现有 NativePanel / Document / Vim 的选择、草稿和导航所有权；新发布不替换这些对象。`Workspace::publish_plugin_ui` 负责统一刷新依赖，以及在当前输入回合协调焦点/IME；绘制仍用现有 GPUI 循环。

资源按 owner、ID、version、kind 绑定；普通 UI 声明不能读取文件或获得任意文档。已展示或待展示快照通过 Arc 保留使用中的资源，发布方 Release 不会提前破坏旧画面。事务去重只保留结构化 SHA-256 指纹和回执，不保存数百份大正文。

可信适配器通过 `submit_prepared` 随事务附带受管资源授权；失败不会留下孤立版本。插件 JSON 不能构造 `PreparedResource`。每次传输至多 16 MiB，owner 保留资源至多 64 MiB/4096 项；释放的版本不能改内容后重新使用。接收前先限制树深度、节点/操作数量与属性长度，再执行指纹和候选协调。

帧开始仅复制一次完整已接受引用表，队列只保存变化的引用。后续事务覆盖旧批次的全部 Surface 时，未绘制的旧批次可整笔记为 Superseded；只覆盖其中一部分时返回 Busy，待旧批次完成或释放后才发送 Ready。只有实际完整绘制的事务才在 paint 回调中记为 Presented。

宿主窗口可使用 `HostView<T>` 提交同一套事务并关联自己的 `Arc<T>` 内容快照。文件管理器的 TreeSnapshot 保留路径和类型对应的稳定 ID、不可变行数据及 GridTree 几何；只改变选择时复用行资源，发布属性差异。插入/重排保留身份，删除、类型替换和显式 Replace 退休旧身份。后台目录观察和同步刷新都清理已替换实体的标记。

文件管理器的实际 paint 回调同时保存该帧行资源、滚动位置和动画窗口坐标。后续鼠标点击按这份快照解析实体，再查找它当前是否存在，防止插入新文件后点击到同一行号的新占用者。`retained_epoch` 在缓存祖先决策之前切换内容版本作用域，使保留层绘制与光标更新一致；不替换窗口的逻辑状态或字体缓存。

20 张迁移工单及逐项证据见 [统一 UI 更新工单](../tickets/unified-ui-updates/README.md)；全窗口覆盖、原始旧包兼容与实际帧测量见 [集成交付报告](../research/2026-12-05-unified-ui-delivery.md)。公共模型测试与真实窗口验收分别记录。

旧 Canvas 和文字 Surface 经 `plugin_surface/legacy.rs` 的 `LegacyPublication` 接入同一个 HostView 队列。Session 在有界后台线程准备资源并验证绘图命令；UI 适配层只接收已准备的不可变场景，拒绝资源缺失和过期 generation/revision。受管 Frame 引用复用 Session 的资源预算和 Arc，不在 UI 线程重新解码图片或复制正文。非法跨类型替换也保留先前的原生文档和草稿。

渲染从已接受快照派生，真正 paint 完成后才记录 `PaintedSurface`，同时保存面板位置和输入区坐标。鼠标、旧 hits 及命令键从该快照解析动作，Session 再验证场景版本；新命中区域不能先于它的像素生效。Viewport 改变时沿用已有的旧画面展示及过期动作拒绝规则。隐藏保留活跃 owner 的最后状态，owner 移除后释放；仍在画面中的 Arc 由实际持有帧保留到替换完成。普通输入和 IME 仍由宿主字段维护，不等待 guest 发布。

验证入口：`cargo test -p nanobug-ui-model`、`cargo test --bin nanobug ui::update::`、Windows 原生 `checkbox_publication_paints_without_followup_input -- --ignored --nocapture`。原生像素读取验证实际显示；模型测试不能代替它。

本地焦点、滚动、折叠和尺寸变化通过 `invalidate_local` 合并进同一帧队列，不伪造 guest 发布序号。`Workspace::publish_plugin_ui` 在缓存祖先决定复用之前准备原生保留层；帧内后来到达的本地变化仍保留下一帧请求。折叠无需等待位移键触发重画。

原生动作使用最后已接受的 Surface 元数据，非法候选不能改变回调版本。宿主的本地浏览焦点优先于迟到的焦点确认；显式进入、返回等动作解除这次本地覆盖，让其结果进入新窗口。选择回调与 Enter/双击仅在相同 owner、运行代次、面板身份、不可变行版本及仍有效的行/动作上跨越无关绘制回复。菜单、其他绑定及写入仍使用原有精确版本与业务前置检查。内置历史/冲突窗口使用相同焦点规则。

缓存恢复由现有业务与导航存储负责：新 worker 从 Snapshot 建立自己的发布基线；本地草稿及导航与不可变内容分开保存。缓存命中先恢复，后台检查变化；关闭 owner 后旧 generation 或旧文件请求不得重新打开窗口或覆盖当前选择。

## 新 SDK 发布通道

插件 manifest 声明 `[experiments] ui_update = "ui-update-1"`。公开 SDK API 仍为 1.0；不支持该必需能力的宿主在安装/启用前拒绝，不静默降级到旧 Surface。旧包没有该声明，仍走兼容入口，不收到新增事件或字段。

`Input.ui: Option<ui::Grant>` 提供当前模块运行实例的 session、16 个宿主授予的 Surface opening，以及文档、配置、布局和独立请求流条件。OwnerContext 不进入 guest JSON。每个 pane/命令的请求流分别推进，不用全插件一个 token 取消独立结果；调用方只附带与本次工作相关的 ViewGuard。

Open 时创建 `UiPublisher::new(grant.surfaces)`，用 `batch` 声明 `snapshot / patch / hide / dispose / resource / guard`，通过 `Output.ui = Some(Publication { transaction, observe_presented })` 返回。一个 Surface 只允许一笔未确认事务；声明失败不消费序号，Busy 保留精确事务供 `retry(id)` 重试。把 `PluginEvent::UiPublication` 中的 `Notice::Receipt` 交给 `acknowledge`，匹配完整批次后才推进基线。NeedSnapshot 要求新完整快照；省略字段保留，Reset 恢复默认。

同一次调用禁止混发新事务与旧 surface/canvas_delta；新通道的模块也不能改发旧帧。协商成功的 UI 事务使用独立的 16 MiB 传输预算；移除 UI 事务与单独校验的 UI 持久化状态后，其余业务字段仍受 512 KiB 普通消息预算约束。未协商模块不能利用这个入口。

Session 在 supervisor 线程调用共享 UiRuntime，并在原子接受前准备现有原生组件。当前直接支持 Layout、Label、Button、Checkbox 和只读 Editor/Text 资源；其他节点必须接入专用适配器，不支持或准备失败则整批拒绝。原生 pane 身份包含模型保留实例，重排保留状态，显式 Replace 退休旧实例。

## 原生组件资源与局部行状态

`nanobug_ui_model::panel::PanelPublisher` 把已有原生组件声明转换为同一套 UiTransaction；SDK 的 `panel` 模块保留兼容重导出，纯声明、列表协议与资源适配器归入 `crates/ui_model/src/panel/`。宿主不向 SDK 反向传入 Workspace 或 GPUI 对象。

首次 `update(panel, guards)` 提交 Snapshot 和版本化 NativePanel/Rows 资源。后续 `patch_row_states(pane, legacy_revision, changes, buttons)` 在完整树的行基线上发布 `PatchRowStates`，同时修改按钮 enabled 属性。调用方继续维护业务选择与目录聚合；补丁不执行 Git、语法解析或构造完整面板。一次只有一个未确认事务，在途期间的目标状态合并，收到回执后从接受基线生成下一批，包含必要 Reset。

行覆盖使用不可变的 256 行分块。补丁省略行保留，Reset 移除覆盖回到资源基线；整行状态的 `Set` 替换该覆盖。Rows 资源版本必须精确匹配，越界、无复选框行或非法装饰拒绝整批。旧 `ListSnapshot.row_states` 仍保持完整覆盖语义，不能把它当作新补丁解释。

`NativeResourceAdapter` 在后台按资源版本缓存完整校验与树投影；画面只对可见行读取覆盖，不重新构建树几何。展开历史的布局资源允许边界行来自独立资源，但必须组装后检查行数、列宽和拓扑连续性，成功后才接受事务。窗口仍使用已有 GridTree、EditorWindow、焦点、IME 和保留层失效入口。

新 Surface 携带 PublishedFrame，UI 不再创建第二次兼容事务。实际 paint 只完成一个 OnceLock 观测单元，不获取后台发布锁、不等待资源准备。未绘制帧最后引用释放时记录 Superseded；资源保留到最后帧引用释放。观察回执只对 observe_presented 请求发送，不逐帧调用 guest；Accepted、Presented 与保存结果彼此独立。

## 分页和正文资源

`PatchRows` 对精确 Rows 资源版本执行一组有序 splice，再原子绑定到新版本。`RowEdit.at/delete/rows` 使用应用前序编辑后的行位置；重复 ID、越界、错误基线和超预算均整批拒绝。现有行状态按稳定 ID 保留，新行采用自己的基线。一次追加不再携带已加载前缀。

`PanelPublisher` 接受原有 `append_from/retain_rows` 声明，生成所需资源差异；正文独立放入 Document 资源，布局模板只携带小占位声明，组装和完整校验在后台接受前执行。`Content::List.rows` 使用不可变分页 `Rows`，`Content::Text.document` 使用 `Shared<T>`，Rust 构造时用 `.into()`，旧 JSON/WASM 形状不变。行读取使用 `get/iter`，跨页切片用 `slice(range)`；文档读取方式不变。任意写入会物化行数组，不能放入选中、滚动等只读热路径；写时复制不改变旧画面。

宿主仅对可信的纯追加资源扩展原生历史 ID 索引；文件树结构变更仍重建所需树几何。正文和行引用在帧间共享，未变化文档不会重新建立 Vim 模型。传输预算仍为 16 MiB，增量累积后的所有受管资源共用 64 MiB/owner 预算；这两个预算不同。十万行分页不允许以一个超限 Snapshot 绕过传输预算。

Guest 的分页基线使用不可变页块，追加和确认只处理尾页及页块引用；冷启动的连续行资源直接共享，避免确认回执释放一份完整历史副本。协商 `ui-update-1` 的 WASM 实例线性内存上限为 256 MiB，覆盖业务数据、64 MiB 场景资源、输入解析和一次待确认发布的峰值；按需增长，未协商插件仍为 64 MiB。该容量不放宽普通按键的 600 万 fuel、每笔传输、宿主资源和持久化预算。可见 UI 的性能仍需单独从实际帧测量。

大量旧行的析构也是工作。`PanelPublisher.maintenance_pending()` 为真时，SDK 调用方设置 `Output.ui_maintenance`；宿主在当前调用和回执结束后发送一次 `Notice::Maintenance`。调用 `maintain()` 每次至多回收 128 行，再按返回状态申请下一次。没有积压时不发事件，不创建帧时钟；关闭不等待这些可丢弃回收任务。分支差分直接比较不可变页，仅复制实际变化区间，避免先复制整份旧历史。

真实示例：`plugins/sdk/examples/ui-publication.rs`。验证命令按顺序执行，避免 Windows 测试进程占用正在重编译的 runtime EXE：

```powershell
cargo build -p nanobug-plugin-sdk --example ui-publication --target wasm32-unknown-unknown --release
cargo build -p nanobug-plugin-runtime
cargo test -p nanobug-plugin-runtime --test session sdk_publications_cross_wasm -- --ignored --nocapture --test-threads=1
cargo test -p nanobug --bin nanobug sdk_scene_receipts_follow_actual_native_paint_and_button_activation -- --ignored --nocapture --test-threads=1
```

背压与恢复：`PanelPublisher` 收到 `Busy` 后保持原在途事务，等待 `Notice::Ready { id }`，调用 `ready(id)` 仅重试一次；不要在 Busy 回执里立即重发。`NeedSnapshot` 只自动补发一次，重复请求或 Rejected/Stale 暂停该目标，直到新的业务状态到达。旧确认资源身份独立保存，重同步仍会释放旧绑定。隐藏面板缓存限 64 个最近使用的 pane。

宿主控制队列独立保留 64 条确认、64 条可选呈现观察与最多 16 个 Busy 标识；只有成功投递到 worker 后才消费。控制回执优先于自动刷新，使用一个预留调用槽，用户业务调用仍保持原队列及权限。维护回调每轮业务更新最多 2048 次，关闭期间暂停且不阻塞关闭；显示回执不能发起服务、改写草稿、确认保存或写入持久化状态。

原生资源适配器在候选副本上准备全部组件，通过后才提交缓存，失败不改变旧行投影或显示实例。故障示例 `plugins/sdk/examples/ui-recovery.rs` 以真实 worker 验证队列饱和、精确重试、断链重同步、拒绝、关闭与重启；逻辑回执仍不等于像素呈现。

## 可选的受控响应式状态

`nanobug_ui_model::reactive`（SDK 从 `ui::reactive` 重导出）提供 `State<T>`、`Computed<T>`、`batch`。业务窗口持有 State；`set` 或 `edit` 只在值变化时增加版本。`Computed::get` 的纯闭包通过 `Read::state` / `Read::computed` 显式记录实际读取的依赖；条件分支重算时替换依赖。普通 Deref 不跟踪依赖。闭包不能发起 I/O、发布 UI 或修改状态；写入和批量修改必须完成后才能读取派生值。

派生依赖使用弱引用，闭包不保存在 Computed 内，不建立全局订阅或另一套帧时钟。无变化时复用 Arc；计算环、计算期间写入及批处理期间读取返回明确错误。嵌套计算追踪叶输入，关闭窗口直接释放所有状态。

宿主小控件使用 `ui::update::ControlPublication` 把一组关联控件与派生数据原子提交给相同 UiRuntime；实际 GPUI paint 才完成 HostPaint。设置窗口复用待应用计数和脏字段，插件管理的清理复选框与按钮启用状态一起发布。文本编辑器、IME、光标及滚动仍由原窗口维护，不因派生节点重算而重建。

## 宿主结果列表

`ListPublication<T>` 接收稳定行 ID 与业务结果；`replace` 在结果版本变化时按 ID 复用相等的 Arc 行，重排保留当前项，删除后回退到就近有效行。`frame(selected)` 只发布选择属性并共享结果资源，普通滚动不重复查询或格式化整个列表。宿主内存行资源通过 PreparedResource 绑定，由窗口持有实际类型；WASM 仍使用公开的 Rows/PatchRows 验证协议。

文件选择器的预览、绘制与激活读取相同结果快照。目录异步回复同时检查面板 opening 和独立请求代次；取消任务不能代替这项校验。插件管理列表缓存安装记录、目录、保留记录与查询/语言输入，选择及滚动不是缓存失效条件；后台数据变化先按稳定 ID 校正选择，再解析动作。Quickfix/诊断列表按来源与消息身份保留行，生成文本只替换变化的 UTF-8 范围；导航只改选择，不重建正文。文档与列表的 opening 不因结果更新重建。

HostPaint 通过同一 PublishedFrame 租约固定 scene 和类型化数据。新的发布在旧帧 paint 前到达时会生成独立帧；旧帧完成不能清掉新发布，也不能覆盖较新显示快照。无绘制的租约释放按 Superseded 处理。
## 原生网格与短生命周期弹层

`Panel::set` 将可见网格作为 `ResourceKind::Frame` 交给同一 `HostView` 发布入口；字符不建立虚拟节点。`Panel` 的资源包含网格、字体/主题、裁剪平移和动画采样，同一资源版本在 prepaint 与 paint 期间固定。只有实际 paint 才完成呈现回执，标题点击使用已呈现的资源，迟到的旧帧不能替换新命中目标。

预排版仅重新计算变化行，未变化行通过 `Arc<PreparedRow>` 复用。绘制缓存写回前再次比较几何/内容版本，避免旧排版污染新画面。这个适配是菜单、帮助、确认框、输入框与 Toast 的公共绘制出口；业务窗口继续拥有输入草稿、IME、动作及计时器，不创建第二个更新时钟。

## 工作区展示批次

`Workspace::publish_shell_scene` 把启动页、普通窗格、底栏、项目/页面栏版本与输入归属合成一个 Frame 资源。绘制读取该次接受的窗口位置与裁剪，最终 paint 检查所有参与网格版本后才确认整个展示。宽度与布局偏好继续归项目会话所有，普通数据刷新只引用它们。

`ShellStamp` 随标题点击、leader 提示和拼写建议的绘制捕获，执行前核对项目、页面、pane、文档 opening/revision、光标、焦点、文本输入状态和网格几何。项目切换代次阻止返回同一项目的 ABA 旧动作；旧点击不能作用到新窗口。普通按键始终本地处理，不等待呈现回执。


## 编辑正文与高亮绑定

编辑区、原生插件文字窗和文件选择预览的可见网格通过 Editor 节点发布：Content 是宿主授权的 Document opening/revision 绑定，Syntax 是独立前景版本，Presentation 是实际可见 Frame 资源。内存适配器持有类型化数据；插件不能提供宿主指针或凭整数读取文档。不可见正文不复制进 UI 树，也不固定整个 DocumentContent 导致下一键额外 COW。

`EditorWindow::frames` 自动附加绑定；直接调用 `content_frames` 的宿主使用 `bind_document_frame` 附加来源。屏幕外编辑即使可见字形相同也推进正文身份，字体/主题/滚动只改变投影；变化的来源身份不会丢弃相同可见行的字形缓存。迟到高亮必须先通过原 opening/revision/配置/请求校验，之后再提交新前景版本；本地编辑、撤销、保存和 IME 不等待任何 UI 回执。

差异内容使用 Comparison 节点，额外携带独立投影代次。`set_native_presentation` 和折叠入口负责在行映射、标记、折叠或行号布局实际改变时推进代次；相同重发不会失效。该路径由 Git、本地历史及三栏合并共用，正文/语法版本与纯展示版本彼此独立。

Markdown 预览保留专用解析与排版，不按字符生成节点。64 KiB 以上正文由每视图单一后台任务准备，版本键包含正文 opening/revision、样式、字体、宽度、缩放和图片代次。完成只唤醒既有 GPUI 窗口，当前目标一致时接受；实际 paint 后链接才可按同版几何命中。小文档保持原本地路径，长文档等待期间可保留同 opening 的已显示版本。正文业务版本与资源注册版本分离，重新绑定曾释放的同一文档必须分配新的注册版本。

Canvas 的新通道用 SDK `ui::canvas_content(&Canvas)` 提供 `ResourceContent::Canvas`，由 Canvas 节点绑定 Content。当前完整场景独占一个原生区域；可以有界整场景换版，同一资源引用的属性更新直接复用已准备的图片和几何。宿主通过原 I/O 池准备已验证包的资产，每个实例至多一个在途任务，回到主管线程后再检查文档/请求/布局守卫和原子事务。声明上限 8 MiB，单次已准备资源上限 48 MiB，仍被场景持有的解码资源总量上限 64 MiB。接受之前不得确认呈现。新契约 Canvas 直接使用自身 PublishedFrame，旧 Canvas/Text 通过兼容适配进入同一队列，避免双重发布。

原生图片的 NodeKind::Image 绑定共享像素句柄和独立几何 Frame。解码器继续拥有像素限额及异步世代，视图只保留引用；分屏各自管理缩放和拖动。实际 paint 后才接受该几何的点击，调整布局或重新解码先失效旧命中。边界比较仅容许不足 1/1024 逻辑像素的浮点重构误差，不能借此接纳旧窗口位置。Git 拓扑沿用已发布 Grid Frame 的路径批次、裁剪和显示行映射，不生成逐线通用节点。

终端以 `NodeKind::Terminal` 绑定其文档 opening 和共享 PTY 屏幕版本，字符仍由专用终端模型投影到可见 Frame。一次输出通知只登记帧需求，后续批次合并到同一个 `FrameRequest`；该请求复用 GPUI `on_next_frame`，与滚动、布局动画共用现有推进过程。输出不会强制 Reveal，因而不会拉回用户的滚动浏览位置。未变化的可见行继续复用字形缓存。键盘输入直接进入 ConPTY，本地处理不等待插件或 UI 回执。

`FrameRequest` 只防止同一所有者重复排队，不提供另一个时钟；动画结束且没有 PTY 损坏时不重新申请帧。光标仍按既有闪烁截止时间唤醒，平滑滚动、布局以及 Canvas 主动动画仍由原本的 GPUI 帧时钟驱动。

Windows 原生性能验证通过 `gpui_platform_windows` 的 `test-support` 启用 `gpui_renderer_d3d11` 的采样队列。队列只记录成功的 DXGI Present，最多保留 4,096 条。测量从内容被接受到提交交换链为止，排除 `render_to_image` 的同步读回时间。DWM 合成与物理显示器扫描在测量范围之外。时序测试等待实际内容 paint 和相应 Present，再单独读取像素验证内容。

## 最终交付边界

部分重叠的多 Surface 事务在前一整笔事务仍排队或绘制时返回 Busy；只有前一整笔完成或其未绘制租约退役后，该 ID 才收到 Ready。覆盖前一整笔全部 Surface 的更新可以合并；互不相交的所有者继续独立推进。旧原生窗口按 owner 分别持有 PublishedFrame，不会用一个窗口的 paint 确认另一个隐藏窗口。

资源 Release 只移除发布者绑定，不等于释放预算。SceneStore 对仍被隐藏场景、绘制租约及已编译原生模板持有的 Resource 统一计量；原生适配缓存也持有相同的计量租约。成功 Dispose 或切换内容类型时淘汰不再属于当前场景的 adapter；失败候选不修改旧缓存。Canvas 的预检拒绝同样受回执队列容量约束。

设置页保留完整业务字段，只为当前可见行构建控件节点，避免大型插件设置表单超过 4096 节点上限。原生插件鼠标动作同时核验实际绘制的来源、子层版本、pane 分配和精确分数滚动位置；新声明或纯平移尚未绘制时消费旧画面点击，不把它改标为新动作。

新协议的文件导航使用 `Output.open_file`，作为独立的用户操作返回，不塞入 PanelPublisher 的可合并视图。Git 在构建 UI 事务前提取该字段。宿主仅接受 User 调用、有效来源项目和 ReadProject 权限，经过路径限制后进入有界队列；宿主调用 token、worker generation 和来源项目共同标识操作。Workspace 处理后确认，切换项目不错误打开到另一项目，UI Busy/Ready 不重放或丢弃导航。旧 Panel.open_file 仅保留兼容入口，新发布器调用方应使用 Output 字段。


### 分页行的共享与预算

`Content::List.rows` 和 `ResourceContent::Rows` 使用 `Rows`；JSON 仍是原有行数组，旧插件包无需重编译。Rust 调用方从 `Vec<Row>` 使用 `.into()` 创建，读取用 `len/get/iter`，跨分页切片使用 `slice(range)` 返回 `RowSlice`。可见切片的跳转直接定位目标索引，不遍历已滚过的前缀。追加使用 `append_page` 或统一 `PatchRows`，只复制页目录，共享旧页；旧帧保持不可变。普通 `to_vec/into_inner`、任意索引写入、删行和折叠投影会物化连续数组，只适用于声明构造及结构变更，不能放入滚动/选中等热路径。

同一 payload 按底层数据分配身份计费一次；每个 Page 包装和每个版本独立的页目录容量也分别计费，Release 后仍由旧场景、适配缓存和绘制 lease 保留的资源继续占用 owner 的 64 MiB 预算。页的编码长度只计算一次，后台仍验证完整行身份与组件上下文；这不是取消完整校验。`row_states` 为空时不做无意义的全表状态重映射。
