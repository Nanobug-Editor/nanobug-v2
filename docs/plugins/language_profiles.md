# 语言插件的配置选择与语言服务

[SDK 类型](../../plugins/sdk/src/profiles.rs)包含 `Profiles`、`Choice`、`Messages`、`Source` 和 `LanguageServer`。插件通过 `nanobug-plugin.toml` 声明具体选项、模块、提示和服务参数。工作区沿用已有的 Ex、GridToast 和状态栏。宿主负责校验、项目偏好、目录边界、模块生命周期和语言服务的进程通信。

## 文件类型、语法与高亮

`[[languages]]` 对应 [Language](../../plugins/sdk/src/language/registration.rs)。同一包可以贡献多种语言。以下示例展示由插件提供新语法时的清单结构。

```toml
[[languages]]
filetype = "sample"
extensions = ["sample", "smp"]
filenames = ["Samplefile"]
aliases = ["sample-source"]
interpreters = ["sample"]
comment = ["// ", ""]
grammar = "sample"
roles = { "sample.directive" = "keyword" }
parser = { wasm = "tree-sitter-sample.wasm", symbol = "sample", highlights = "(directive) @sample.directive" }
```

第一个扩展名用于生成临时文件名。注释分别声明前缀和后缀。使用离线文法时只需填写 `grammar`。新文法由插件随包提供，`symbol` 对应导出名 `tree_sitter_` 后的部分。宿主在启用并授予 `read_document` 后按需校验文件，由语法进程加载。单个文件上限为 6 MiB，查询上限为 8192 字节，每个语法进程最多接收 32 个动态文法，不能覆盖内置名称。更新、停用和卸载会刷新语法状态。

扩展捕获名采用小写英文、数字和点号，例如 `sample.directive`。使用 `SyntaxKind::extension` 创建对应角色，`roles` 中的值指定默认颜色来源。每个语言声明最多 32 个角色，单个进程最多登记 128 个扩展名。跨进程传递名称，主题使用 `syntax_sample_directive`，Ex 高亮组使用 `SampleDirective`。单纯查看安装清单不会占用角色名额。

## 选择模块

有多种语言配置的插件可以增加一个 `[profiles]` 表。下列示例搭配同一清单中的 `plain`、`compact`、`document` 三个模块使用。三个模块的 `document_extensions` 都应包含 `sample`，且 `compact` 和 `document` 还需支持 `tiny`。完整的安装与切换示例见[集成测试](../../plugins/runtime/tests/session/language_profiles.rs)。

```toml
[profiles]
extension = "sample"
command = "variant"
reset = "clear"
directory_key = "variants"
default = "plain"
shared = ["document"]

[profiles.choices]
compact = { name = "Compact", extensions = ["tiny"] }

[profiles.messages.en]
usage = "Use :variant[!] compact or clear"
file = "Open a .sample file"
buffer_set = "Buffer variant set to {name}"
project_set = "Project variant set to {name}"
save_error = "Could not save the project variant. {error}"
status_default = "Sample"
status_choice = "{name} ({source})"
source_extension = "suffix"
source_buffer = "buffer"
source_project = "project"
source_directory = "directory"
```

- 每个选项的键都是一个模块 ID。共享模块与当前选中的模块共同参与调度。默认模块用于没有匹配选项的共享后缀。工作区根据 `messages` 的语言标签选择文字，缺少对应语言时使用 `en`。
- 专用后缀直接选择对应模块。共享后缀按缓冲区覆盖、最深匹配目录、项目默认值、默认模块的顺序选择。项目规则放在 `.nb/plugin-setting/<插件ID>.toml` 的 `[variants]` 表中，键是项目相对目录，值是选项 ID。
- `:variant compact` 保存项目默认值，`:variant! compact` 仅影响当前共享后缀的缓冲区。用 `clear` 替换 `compact` 清除相应的设置。命令通过当前工作区的输入映射注册并参与补全。内置 Ex 命令优先。
- 获准读取文档的 WASM 实例通过 `Input.document_profile` 读取当前选择。宿主只为兼容目录中尚未声明 `profiles` 的旧版本附加原字段，使用 `Input.legacy_fields` 传递。条件规则可从 `host.context.projectProfile` 获取已保存且匹配本模块的项目选项，据此决定是否预启动服务。临时覆盖不会写入项目偏好。
- 切换、重命名和重新打开文件会更新调度代次。宿主拒绝过期的补全、诊断和服务回调。临时预览按自身路径和项目规则选择配置，保持编辑区及其语言服务不变。

## 为模块声明标准输入输出语言服务

在对应的 `[[modules]]` 后添加服务声明。已有的内置服务名称仍然有效。

```toml
[modules.language_server]
executable = "sample-lsp"
language = "sample"
extensions = ["sample", "tiny"]
args = ["serve", "--config", "{project:.nb/sample.yml}", "--helper={tool:sample-cli}"]
active_only = true
guest_completion = true
```

服务需要 `read_document`、`run_tool` 和项目执行许可。可执行文件从绝对 PATH 项解析。参数逐项传入，不经 shell。`{project:相对路径}` 要求项目内存在该文件，`{tool:名称}` 用于引用另一个可执行文件。两种占位符均放在参数末尾。可用 `environment` 表传入固定环境变量。

| 可选字段 | 作用 |
| --- | --- |
| `active_only` | 只同步当前文档，切换配置时先停止旧服务 |
| `guest_completion` | 让 WASM 提供补全 |
| `snapshot_extension` | 使用带版本的快照 URI 接收无版本诊断，指定转义路径的替代文件后缀，并合并连续修改 |
| `scalar_positions` | 把以 Unicode 标量计数的诊断列转换为 UTF-16 列 |
| `settings_id` | 合并指定旧配置中的目录排除项 |

## 服务启动与协议转换

`[modules.language_server.client]` 中的 `languages` 映射后缀和语言 ID，`overlays` 声明需要同步的关联文件，`aliases` 用于显式文件类型。`initialization`、`configuration` 和 `exclusions` 声明服务初始化选项、设置和排除目录的映射。主程序不可用时，按 `alternatives` 顺序查找备用启动命令。宿主沿用项目执行许可、工作目录、超时和进程回收机制。

使用 `export_language_adapter!(handler)` 在同一 WASM 导出 `nb_adapt`。宿主验证已安装的模块文件，在独立、无导入的运行时中执行 JSON 转换。插件在 `hooks` 里选择所需回调。

| 回调 | 用途 |
| --- | --- |
| `diagnostic` | 根据当前文档快照和请求的语法节点补充诊断 |
| `semantic` | 根据语义标记和源文本细化结果 |
| `status` | 将服务通知转换成 `ServerStatus`，缺省 `ready` 时保留原有状态 |
| `pull`、`result` | 构造诊断请求，合并服务返回的结果 |

[适配器协议](../../plugins/sdk/src/language/adapter.rs)定义 `Hook`、`Request`、`Method` 和 `Relay`。`status_method` 声明服务通知名，简单的布尔状态可直接声明字段。复杂状态由插件的 `status` 回调处理。`methods` 限制可请求的服务方法。`companion` 声明需要协同的第二个端点，协议内容由插件转换。宿主负责消息大小、请求次数、文档版本和会话生命周期。运行示例见同级 Rust、Vue 和 TypeScript 插件的清单及适配器。

### 诊断回调

普通快照的上限是 SDK 的 `MAX_DOCUMENT_BYTES`，按 UTF-8 字节计算并包含边界值。插件接收完整快照。`Request::Diagnostic` 初次带上当前文本和可用的已保存文本，若设置 `declaration_field`，运行时还会提供语法节点。返回 `DiagnosticResponse` 或 JSON `null`。旧版 JSON 对象可以直接反序列化。

- `cache` 和 `item` 各自独立。省略字段保留原值，显式 `null` 只清空该字段。新值分别替换缓存和单条补充诊断，服务端已有的诊断保持不变。诊断使用 LSP 的 UTF-16 位置。
- `method` 省略或为 `null` 时结束。若有方法，宿主核对 `client.methods` 后将 `params` 发送给服务器，把 `state` 连同响应 `result` 交给下一轮回调。两者默认均为 `null`。使用 `DiagnosticResponse::follow_up` 可构造续发请求。
- 每个初始请求最多续发四次，沿用原 URI、版本和截止时间。过期结果直接丢弃。响应为 `null` 或空对象时不更新缓存和诊断。参见 [SDK 回调示例](../../plugins/sdk/README.md#语言适配器的诊断响应)。

## 全文格式化

```toml
[modules.formatter]
executable = "sample-format"
args = ["--stdin-filepath", "{filename}"]
```

提供 `format` 的模块在等待式调用中提交 `Service::FormatLanguage { tool }`，其中工具名与声明相同。工作区把未保存的正文送入标准输入并校验返回版本。需要脚本入口时用 `script` 提供备用启动命令。无需读取项目配置的格式化器只使用原有的参数和工作目录。

有项目配置时，模块应有 `read_project` 权限和 `nb_adapt` 导出。把以下子表放在 `[modules.formatter]` 后。此入口独立于语言服务器的 `hooks`。

```toml
[modules.formatter.resolver]
filename = "style.toml"
choices = { compact = "--style=compact", wide = "--style=wide" }
```

1. 宿主先验证工具、项目执行许可及文件归属，再调用 `Request::Formatter`。`directory` 是相对项目根的现有目录，根目录用空字符串表示。首次 `file` 和 `state` 均为 `null`。
2. 插件返回 `{"action":"read","path":"src/style.toml","state":"local"}`。宿主把同一路径和 UTF-8 正文放在 `file.path`、`file.text`，原样带回 `state`。文件不存在时 `text` 为 `null`。插件决定如何解析和是否继续读取其他目录。
3. `{"action":"ready","choice":"wide"}` 只会追加预先声明的一个参数 `--style=wide`。`choice` 省略或为 `null` 时沿用原参数。`{"action":"error","message":"Invalid style"}` 结束本次格式化。失败时手动格式化保留缓冲区，启用保存时格式化的编辑器保存操作会写入原文。

读取路径使用 `/` 分隔，只能指向项目内声明的同名文件。宿主检查实际路径，拒绝绝对路径、越界、重复请求和未登记的选项。单次请求最多读取 64 个文件、合计 1 MiB，往返状态序列化后最多 4096 字节。查找与工具执行共用原请求的截止时间。项目文件内容不会直接拼入命令行。Cargo 的 edition 和工作区继承逻辑由 Rust 插件的 `src/project/formatter.rs` 实现。

## 语法规则

[语法策略类型](../../plugins/sdk/src/language/policy.rs)使用查询开头的 Tree-sitter 注释传输，查询和注释合计不得超过 8 KiB。高亮请求在最前方保留 `HIGHLIGHT_QUERY_PREFIX`。

```scm
; nanobug:rules {"members":[["function_definition","block","class_definition"]],"constructors":["__init__"]}
(function_definition name: (identifier) @function)
```

`captures` 映射内置查询角色，`nodes` 映射节点类型，`roles` 按顺序匹配父节点、字段和文本前缀。`members` 从声明节点逐级向外匹配，`*` 只匹配一级。明确指定的细分捕获保留优先级。带有 `nanobug.embedded` 属性的查询可用 `regions` 选择子范围，并在开头添加 `; nanobug:injections ` 和单行 JSON，声明可复用的 `fragments`、各文法对应的片段序号 `queries` 以及嵌入区域的 `rules`。嵌入查询按文法和内容共同缓存。

## 已发布插件的兼容性

`crates/nanobug/src/plugins/profiles/archive.rs` 按包 ID、规范名称和版本范围匹配 `compatibility.toml`。匹配的旧包可继续使用已登记的服务名、旧布尔开关和格式化请求。新包在清单中声明所需能力。`plugins/languages/adapters/` 保存从 Rust、Vue 插件编译的适配器快照，Vue 快照也包含 TypeScript 转换。旧式服务别名、登记过的旧格式化请求以及完全匹配旧 `project_value` 声明的 Rust 版本可使用快照。新包按安装记录验证本包 WASM。宿主在内部工作进程打开实例时绑定兼容信息，运行时仅在序列化旧包输入时补齐已登记的方言别名。`archive_*` 指令留在内部，SDK 的 `Input` 不携带兼容字段。`grammars.json` 和 `injections.json` 为缺少策略的旧查询和内置语法操作提供默认数据。

`plugins/languages/compatibility.toml` 是旧包的冻结声明，记录旧服务名、原偏好目录和提供者对应关系。新插件在自身清单中声明配置。旧版方言包仍可单独工作。新包加载失败或停用时，已有旧提供者可继续处理请求。

`plugins/languages/formatters/` 内的 WASM 来自对应插件仓库，文件名为旧格式化服务 ID。运行时仅在旧插件发出等待结果的全文格式化请求时，调用编译时随附的无导入模块，检查返回的全文编辑并将结果交回原插件。常规原生格式化工具仍需执行许可。SQL 兼容模块与新版插件共用同级 `nanobug-sql-plugin/src/format.rs`，构建步骤见该仓库的 `README.md`。

`plugins/languages/queries/<语法名>/` 保存已发布的高亮查询 `original.scm` 和兼容查询 `replacement.scm`。隔离运行时只在语法名相同、带有 `HIGHLIGHT_QUERY_PREFIX` 且正文逐行匹配时使用替代查询，忽略换行风格和末尾空白。此机制保留旧包依赖的高亮分类。新版本和自定义查询继续按各自提交的内容处理。
