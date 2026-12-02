# 原生插件组合面板

原生插件组合面板复用 `EditorWindow`、`GridList`、网格窗口边框、`GridButtonRow` 和宿主滚动动画。插件提供 SDK `panel::Panel`，宿主负责布局、焦点、Vim 文档、输入法、命中测试和光标。Git 业务状态与操作仍在独立插件中。

插件在 manifest 的 `[experiments]` 声明 `native_panel = "native-panel-2026-12-01-4"`，通过 `GridSurface.panel` 发布内容。版本 4 增加文本窗格内部按钮栏；版本 3 增加资源管理器风格的文件行；版本 2 提供内嵌容器、无边框内容和固定列表表头。新宿主仍接受版本 1、2、3 的原有面板，旧宿主会在安装时拒绝较新的契约，避免不能解析新字段和布局。SDK 的 `accepts_contract(host, requested)` 统一检查已知版本的向后兼容关系。这个能力与旧文本、Canvas、输入字段互斥，原有插件不需要迁移。

布局使用 `Layout::Split` 与 `Layout::Pane`。`Size::Fixed(1)` 的普通 pane 形成单行折叠标题；`Size::Flex` 分配剩余空间。`Layout::Frame { title, child }` 用现有网格边框包围子布局，并在每侧留出边框一格和内距一格；小窗口以饱和裁剪确保子区域不会越界。`Layout::Inline { id }` 在分配区域直接绘制列表、标签或按钮，适合容器内的表头、摘要和列表正文；它不绘制另一个 pane 边框，也不将一行内容替换成标题。真实 Vim 编辑器仍使用普通 `Layout::Pane`。宿主覆盖 `Layout::pane_area()`，保留项目 Tab，底部用 `LabelStyle::Dimmed` 绘制 `Panel.hints`。关闭覆盖不会改动原来的项目布局或焦点。

列表和文本 pane 若要折叠后仍保留窗口外观，使用 `Size::Fixed(2)`：上下边框各占一行，标题留在上边框，正文高度为 0。Git 左侧折叠区域采用此布局；数据仍保留在对应 pane，重新展开后继续显示。

文本窗格可用 `Layout::PaneWithFooter { id, footer, rows }` 将按钮放在同一边框的内部右下角。`id` 必须引用 `Content::Text`，`footer` 必须引用独立的 `Content::Buttons`，两个 id 不能重复出现在布局中。调用方通过 `rows` 预留 1–8 行供按钮右对齐和向上折行；正文的绘制、光标、滚动及鼠标选择都会扣除这部分高度，按钮仍有独立的 Tab 焦点和助记键。窗口不足预留高度时裁剪按钮区域，折叠到两行后按钮与正文均隐藏。`pane_area()` 返回完整外框，`editor_area()` 返回扣除按钮栏的原生编辑几何。Git 提交框使用总高最多 12 行、按钮预留两行，长消息在剩余正文中滚动，不截断文档。

同级窗口沿用编辑器分屏间距：横向 Split 在各子区域之间预留一列，先扣除间隔再分配弹性宽度；纵向 Split 不额外占用网格行。实际绘制复用 `grid/render/pane_geometry.rs` 的边框偏移，使上下和左右边框净空随字体尺寸保持一致。只有实际带边框的 pane 和 Frame 参与相邻边界计算，Inline、按钮及紧凑状态文本不制造窗口接缝；Frame 的嵌套内距保持两格。鼠标命中、正文裁剪和光标仍使用分配后的同一矩形。

各 pane 通过稳定 `id` 保留选择、滚动与编辑状态。插件主动改变焦点时，更新 `focus` 并递增 `focus_revision`；目标 pane 尚未发布时，宿主等待内容到达后才消费该请求。普通数据刷新保留用户的本地导航。`on_focus` 可通知插件展开侧边栏区域，右侧没有该动作时不会改变侧栏展开状态。列表光标与 `Row.checked` 是不同的状态；单击只选择，需单击激活的列表显式声明 `Click` 按键绑定。

表格式列表可在 `Row.columns` 提供最多 16 个 `ListColumn { text, weight }`，权重限定为 1–1000。各列先分配固定裁剪区再绘制；长文本只在本列裁剪，不能挤掉后续列。空 `columns` 继续按整行绘制 `text`。列宽随窗格调整，空间足够时各列至少保留两格并留一格间隔；列文本计入 SDK 内容限额和宿主资源估计。

文件树可在 `Row.file` 提供 `FileRow { path, decoration }`，宿主据此复用资源管理器的 `GridTree` 和 `GridFileRow` 绘制文件名、图标、目录连接线与选中样式。显示文件名取自 `path`，无需在 `Row.text` 重复填写。`path` 只用于显示和图标匹配，不读取文件或授予文件系统权限；必须非空、不含 NUL，最多 8192 字节。`decoration` 是尾部通用标记，例如 Git 状态或勾选行数，最多 256 字节且不含控制字符。目录通过 `Row.expanded = Some(true/false)` 表示；文件使用 `None`。插件继续负责可见行、展开与勾选状态。

存在 `Row.file` 的整个列表按可见树的前序排列：首行深度为 0，后续行不可跨级增加深度，子行的父行必须为展开目录；分组标题可保留 `file = None`，但同样遵守层级规则。文件树不能同时使用 `columns` 或固定 `header`。文件元数据计入 16 MiB 面板文本限额及宿主堆内存估计；省略 `file` 时保留原有普通列表行为，序列化也不会增加空字段。

`Content::List.header` 可提供同样的列定义；非空时在正文上方保留一行固定表头，滚动与点击仅作用于其下的正文。调用方为表头和数据行提供一致权重即可对齐；表头与容器标题均计入内容预算。展开提交时可在外层“提交历史” Frame 中放置两行 Inline 摘要（表头与当前提交），下方再嵌套“提交详情” Frame；文件树、完整消息与两侧普通 Vim pane 放入内框。摘要使用独立 pane id，收起后重新发布原 history pane，宿主保留其选择与滚动状态。

`Content::Text` 持有真实的宿主 Vim 文档。普通差异设置 `read_only = true`，保持导航、搜索、可视选择和复制。`draft = true` 绑定既有按项目持久化的模块草稿；插件成功清空草稿时必须通过 Session 的条件更新并递增文档 `revision`。其他可编辑文档的替换需要递增 `revision` 并提供匹配当前原生文档的 `expected_revision`，避免迟到结果覆盖手动编辑。`reveal_line` 与 `reveal_revision` 单独控制定位，不随普通内容刷新移动光标。

`TextPresentation.rows` 是显示行到真实物理行的映射，`None` 表示视图占位，绝不写入文档。`gutter` 可将左侧编辑器的行号槽放在右侧；`marks` 提供删除、新增、修改的低透明底色。相同 `scroll_group` 按显示行同步纵向滚动，各自保留横向位置。插件应发布两侧一致的显示行数和有效的物理行索引。

插入模式的 `Ctrl+Shift+V` 与搜索/命令模式的 `Ctrl+V` 复用系统剪贴板及 Vim 粘贴语义；普通插入模式的 `Ctrl+V` 仍可输入字面按键。搜索与 Ex 输入临时使用底部提示栏显示命令和预编辑，光标及输入法候选锚点同步移到底栏，退出后恢复快捷键提示。

`Content::Buttons` 与 `Panel.menu` 都使用 `MenuItem`，文案的 `&` 标记助记字母。宿主按同一布局完成绘制和点击匹配，只给字母加下划线，禁用项不发送动作。菜单的 Escape 先关闭菜单；Vim 插入、搜索、命令或可视模式的 Escape 先交给原生编辑器；剩余 Escape 发送 `Panel.on_escape`。

每个动作都携带拥有者、宿主 surface revision、panel id/revision 和 pane id，Session 只接受当前声明的动作。参数包含 `focus`、列表 `id`/`selected`、文本 `document_id`/`document_revision`；存在可视选区时，`lines` 为物理行的零基半开区间。插件负责将临时选区转换成业务中的持久勾选，不应把光标或视觉高亮当作提交授权。

异步保存使用 `action_locks` 声明动作对应的编辑 pane：宿主发送动作的同一原生事件内冻结文字输入。插件用 `locked_panes` 在保存期间延续冻结，完成或拒绝后发布空列表恢复原文档及撤销历史。完整文本的 `on_change` 回执还携带 worker generation，Session 可接收同一代、同一文档的较早绘制版本，插件按实际文档修订拒绝乱序文本。

`Panel.open_file` 是显式用户动作后的单次请求，按 `id` 去重。宿主检查项目读取权限、真实路径的项目归属以及文件存在，再走普通编辑器打开流程。此请求可以与 `closed = true` 一起发布，宿主先处理打开请求再结束覆盖。

光标复用宿主的动画与绘制系统。列表、文件树和菜单在选中行前显示半格导航光标；文本窗格按 Vim 模式显示普通或插入光标，保留文字覆盖着色。`cursor.rs` 提供当前光标位置、所属绘制层及独立视口，工作区负责动画、主题和裁剪。纵横滚动时光标跟随同一变换，移出正文后隐藏；固定表头、行号槽和相邻窗格不接收正文光标。折叠窗口仅在标题显示导航光标，菜单打开后独占光标，关闭后恢复原窗格。插件失去焦点时隐藏光标，搜索和命令输入仍使用底栏。插件无需新增协议字段。

实现入口为 `src/grid/windows/plugin_surface/native/mod.rs`，输入、布局、绘制、光标视口和滚动分别在同目录模块中；协调、Session 回调和原生事件接入位于 `src/grid/workspace/plugins/native_panel.rs`。关闭覆盖保留活跃 owner 的状态，项目关闭、模块失效或卸载后按发布的 `View.surfaces` 释放缓存。隐藏 pane 和关闭菜单不再请求动画帧。窗口不依赖整个 Workspace。
