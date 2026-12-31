# 差异比较与合并

- 宿主持有完整、不可变、带身份的源文档；插件只保留当前比较的授权引用和业务元数据。
- 公共比较服务使用 gix-imara-diff 对完整两份文本计算全局行差异，不按任意块独立比较。未更改区间用连续范围存储，查询视口时再映射到原文行。
- 普通比较、文件历史、Git 预览共用后台计算入口。布局先显示，结果按文档身份和版本校验后发布。切换文件取消或丢弃旧任务，滚动不重新计算差异。
- 原文与编辑器的文档模型共享；本地可编辑文档保留撤销、保存和版本校验。Git 快照只读，过期差异不得用于箭头应用或部分提交。
- 大文件运输在原生工具与宿主之间进行，不把整份文本或逐行对齐数组绕经 WASM。工具执行仍需现有安装权限和项目执行权限。
- 长行保持横向滚动，可见内容按视口布局；语法处理在后台，限制请求与缓存预算，保持跨行语法上下文。
- 预算错误使用窗口右上角 GridToast，不往正文插入提示，不把截断文本当作完整文件。

## 源码与调用

`crates/comparison/` 是不依赖 GPUI、Git 和工作区的公共差异及三方合并算法，库入口同时以 `nanobug::comparison` 导出。`plugins/sdk/src/comparison.rs` 组合两栏及三栏原生窗口，宿主经 `ui/components/comparison/` 使用同一接口。`grid/windows/native_panel/folding.rs` 管理只读比较的未更改段落、组内同步和折叠状态；`editor/native_presentation.rs` 保留完整行映射与源行索引，通过视图投影收起正文，原始文档与差异算法不参与按键切换。工作区按比较视图版本，在折叠输入结束前发布可见绘制层，避免缓存延后刷新；`grid/render/hatch.rs` 为对齐占位提供视口范围内的半透明斜线，正常绘制与背景采样复用同一几何。Git 插件负责仓库业务并调用公共算法和窗口；本地历史负责版本读取和恢复。`crates/file_history/` 独立持久化内容与操作；`crates/document/src/local_history.rs` 接入保存及重新加载；`crates/file_history/src/operations.rs` 接入批量文件操作；工作区协调检查点、通知和版本校验。用法见 [Comparison](../ui_components/comparison.md) 与 [文件历史](../ui_components/file_history.md)。

完整大文件比较入口为 `crates/nanobug/src/comparison_service/`，依赖文档快照和 `crates/comparison/` 的紧凑对齐算法，不依赖 UI 或 Git。其中 `cache.rs` 提供按版本和字节预算管理的最近最少使用缓存、后台预读及取消。文件历史的相邻版本策略位于 `grid/windows/file_history/previews.rs`，工具预览的授权、校验和句柄重发位于 `plugins/session/engine/comparison_capture/previews.rs`。插件自行决定来源身份和相邻项。`native_panel/projection_worker.rs` 管理后台任务、版本校验和结果发布；`plugins/session/engine/comparison_capture.rs` 管理原生工具捕获与插件授权。`editor/line_metrics.rs` 维护有界的横向测量检查点。大型语法来源由 `preview_syntax/large.rs` 交给独立 runtime 的 `syntax/viewport.rs` 完整解析，再按视口查询。公共用法见 [Comparison](../ui_components/comparison.md)。

## 缓存与滚动

[共享缓存](../../crates/nanobug/src/comparison_service/cache.rs)按版本识别内容，按字节预算回收。提供方可以指定相邻资源。预读命中时仍须为当前实例发放有效句柄，切换项目后不得继续使用前一个实例的授权。选中另一个文件时取消旧请求，迟到结果不得覆盖当前视图。

折叠不变区间后，可见行和源文件行的编号不再一一对应。快速滚动中切换方向时，验证两侧锚点、折叠边界和编辑光标都按同一个投影定位。横向滚动应保留每侧可见列，版本变化后再生成有效的差异操作。

组件参数和可编辑边界见[双栏比较与三栏合并](../ui_components/comparison.md)。[性能指南](../development/performance.md)区分首次打开、相邻预读和重复访问。
