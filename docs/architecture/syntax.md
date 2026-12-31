# 统一语法高亮

宿主代码、原生插件文本窗格和任意已运行插件共用一个语法高亮入口。源码是调用方拥有的内存快照，路径仅用于识别语言，不会读取、打开或修改对应文件，也不会启动语言服务器。

## 宿主调用

`Session::highlight_syntax(project: Option<u64>, request: SyntaxRequest, reply: Sender<SyntaxResponse>)` 异步返回结果。`None` 使用全局设置，允许没有打开项目；项目 ID 仅用于选择该项目的语言配置。窗口应先绘制布局与正文，再应用异步颜色。

```rust
let (reply, response) = async_channel::bounded(1);
session.highlight_syntax(None, SyntaxRequest {
    document: DocumentSnapshot {
        path: Some("src/previous.rs".into()),
        opening: 42, revision: 3,
        text: "fn main() {}".into(),
    },
    filetype: None,
}, reply)?;
// 在后台/异步任务里 await response.recv()，不要阻塞 UI 线程。
```

接收方必须复核窗口拥有者、路径、opening/revision 和提供者配置，丢弃迟到结果。丢弃接收端会取消尚未开始的请求；正在执行的任务在阶段间检查取消。宿主内部解析使用独立生成的身份，不信任调用方 ID 来复用语法树。

旧 `highlight_preview` 保留仅查找已安装提供者的兼容行为；新的通用调用使用 `highlight_syntax`，可同时取得内置解析结果。

## 插件调用

SDK 的 `Service::HighlightSyntax { request }` 接受相同 `SyntaxRequest`，通过 `PluginEvent::ServiceResult` 返回序列化的 `SyntaxResponse`。可用于普通请求，或用 `Output.await_service = true` 等待一次继续调用。完整可运行示例见 `plugins/sdk/examples/syntax-client.rs`。

其他服务的返回事件中也可以请求高亮，例如先读取文件再解析收到的源码。高亮结果回调本身不再派生服务请求，防止循环调用；后续用户事件和新的数据请求不受影响。

提交调用方自己的源码不需要项目执行权限，也不需要读取编辑器文档的权限；若源码来自其他文档或项目文件，仍须通过原有受授权读取入口取得。

原生窗格无需手动发服务请求：`TextDocument` 提供 `path`，或提供 `filetype` 标明无扩展名/虚拟文档的语言即可。Git 两侧文件、冲突三栏以及宿主本地历史窗口均由工作区自动调度。原始文本参与解析，差异填充行仅存在于显示映射中。

## 提供者与 Markdown

语言插件模块声明 `provides = ["syntax"]`、`document_extensions`、可选 `document_filetypes` 及 `read_document` 授权。已有 `provides = ["document"]` 兼容使用，无需重装既有 WASM 包。

只从已安装、启用、兼容且获准接收文档的模块中匹配；不依赖项目激活规则。显式语法模块优先于兼容模块，同级按稳定安装命名空间及模块顺序选择。显式 filetype 使用模块的 filetype 声明，旧模块沿用扩展名匹配。第一个返回有效结果的提供者生效，空高亮也是合法成功。

插件没有匹配或失败时可使用宿主已有的内置解析器。Markdown 的 GFM 解析集中在 `crates/syntax/src/markdown/`，普通编辑窗口的源文颜色、列表缩进和折叠复用同一解析实现；统一入口也通过该模块返回 Markdown 高亮。其他既有内置语法继续作为后备。

独立工作进程只允许语法解析/查询，屏蔽运行工具、诊断、文件修改与其他服务。高亮类别由宿主主题映射为颜色，保留差异底色。

### Markdown 围栏代码

Markdown 源文和文件渲染预览共用统一入口返回的代码块高亮。围栏的首个语言标记用于匹配已安装的语言插件，例如 `rust` / `rs`、`python` / `py`、`javascript` / `js`。插件未启用、缺失或解析失败时沿用宿主已有的对应语法；没有对应语法或未标注语言的代码块保持普通代码文本。

源文的围栏、列表与引用标记仍使用 Markdown 样式，代码内的关键字、字符串等使用语言样式。`crates/syntax/src/markdown/code_blocks.rs` 保存代码与源文之间的 UTF-8 位置映射，处理引用和列表缩进、CRLF 换行；预览在映射后展开制表符，沿用编辑器的语法配色和字体样式。编辑内容、插件启停以及配色变化会使相关结果失效，异步完成后自动刷新两侧。

嵌入代码由同一后台队列处理，复用提供者配置和缓存，不创建编辑缓冲区或启动语言服务器，也不要求信任项目。单次 Markdown 请求沿用 2 MiB 源码上限和整个请求的时间预算，最多处理 128 个带语言标记的代码块；超过预算的部分保留 Markdown 基础着色。嵌入的 Markdown 代码不再递归派生更深层的语言请求。

## 性能、缓存与状态

- 每份源码上限为 2 MiB，返回最多 98,304 个高亮区间；独立于普通文档通道的 120 KiB 上限。解析工作进程仍有 500 ms 解析预算，队列最多 8 个等待任务，满时返回 `Busy`。这些是资源边界，并非所有语言都能在上限内完成的保证。
- 后台完整解析保留多行语法上下文；视图只绘制可见范围，滚动和主题变化不会重新解析。原生窗口按稳定身份避免逐帧复制正文，并提前拒绝超限快照。
- 成功结果按源码、路径/filetype、插件包摘要、设置及内置规则摘要缓存。内存及安装配置目录 `syntax-cache/` 中的可重建缓存各有 32 条、32 MiB 预算；磁盘只存 token 区间，不保存源码。更换插件、设置或内置规则后自动使用不同缓存键。
- `Ready`：成功，允许无区间；`Unavailable`：无提供者；`TooLarge`：请求超限；`Busy`：队列拥挤，可重试；`Failed`：处理失败。`truncated` 表明只取得部分结果。
- 无提供者和失败不写入永久结果缓存。原生窗口对临时失败退避重试，对相同原因去重使用右上角 GridToast；提示不占正文或改变焦点。

## 验证

语法高亮的基本角色、捕获映射与可组合的语义修饰定义在 `plugins/sdk/src/language/highlight.rs`。`extension.rs` 使用稳定名称传输插件扩展角色，数字索引仅在进程内有效。运行时在 `plugins/runtime/src/syntax/highlight.rs` 中识别细分语法，编辑器在 `crates/nanobug/src/ui/theme/` 解析主题颜色，在 `crates/nanobug/src/grid/windows/editor/` 按文档版本合并词法和语义高亮。

`crates/nanobug/tests/syntax_service.rs` 验证无项目宿主入口、显式 Markdown 类型、超过旧限制的文本及未知语言；`plugins/runtime/tests/session/syntax_service.rs` 验证真实安装提供者、启停失效、较大 C 文件末尾着色和真实 SDK 插件调用。

运行跨进程测试前构建运行时与示例：

```powershell
cargo build --locked -p nanobug-plugin-runtime
cargo build --locked -p nanobug-plugin-sdk --example syntax-client --target wasm32-unknown-unknown --release
cargo test --locked -p nanobug-plugin-runtime --test session syntax_service
cargo test --locked -p nanobug-plugin-runtime --test session syntax_sdk_client -- --ignored
```
