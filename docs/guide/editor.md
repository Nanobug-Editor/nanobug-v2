# 编辑器与诊断

默认启用 Vim。按 `i` 进入插入模式，按 `Esc` 返回普通模式。用 `/` 向前搜索，`n` 跳到下一处匹配。各窗格独立保存跳转历史，小写标记与缓冲区关联。

关闭 Vim 后，直接输入文字，按 `Ctrl+F` 查找。下文的普通模式按键和 Ex 命令需要启用 Vim。切换方法和常用按键见[常规编辑](shortcuts.md#常规编辑)。

目前支持 UTF-8 文本，打开大小上限为 64 MiB，保留已有 BOM、LF/CRLF 与 Tab。编辑历史由文档保存。输入法预编辑期间，先确认候选字再切换模式。

日常编辑请先看[常用快捷键](shortcuts.md)。[兼容性说明](../development/compatibility.md)列出 Vim 命令的支持边界。

## 输入法与 Ex 命令

普通模式和选择模式直接接收 `i`、`:`、`hjkl` 等命令键。按下 `f/F/t/T` 或 `r/gr` 后，等待目标字符时可用系统输入法选一个字。例如按 `f` 后选中「中」，即可跳到当前行后面的「中」。提交或按 Esc 取消后恢复命令输入。插入、搜索和命令行模式支持原生文本输入法。

下面的 Ex 修饰符放在要执行的命令前，可以组合使用。

| 修饰符 | 作用 |
| --- | --- |
| `:keepalt edit 文件名` | 打开文件并保留当前窗口的备用文件 `#`。 |
| `:keepjumps normal! G` | 移动光标，同时保留上次位置、跳转列表和修改历史的位置记录。 |
| `:keepmarks 2,4!命令` | 用外部命令替换所选行，按原行号保留对应替换行上的标记。 |
| `:keeppatterns %s/旧/新/g` | 替换文本，同时保留搜索历史及之前的搜索和替换模式。 |
| `:lockmarks 1delete` | 删除一行，同时锁定标记、跳转和已编辑区域的坐标。 |
| `:verbose set tabstop?` | 显示当前值以及脚本中的最后设置位置。可指定临时级别，如 `:12verbose` 后接命令。 |

`:redir > 文件名` 捕获命令输出，`:redir END` 结束捕获。`>>` 追加到文件，`:redir! > 文件名` 覆盖已有文件。目标也可以是 `@a` 这样的寄存器，或 `=> g:output` 指定的脚本变量。可与 `:silent` 搭配，在保留输出的同时隐藏界面提示。

`:highlight` 列出高亮组，`:highlight Comment` 查看单个组，`:verbose highlight Comment` 还能查看脚本中的设置位置。`:highlight Comment guifg=#88aabb gui=italic` 调整语言插件标记为注释的文字。`:highlight link 组名 目标组` 共用样式，`default` 仅在未设置时生效，`!` 可以强制建立链接。`:highlight clear 组名` 清除指定组，`:highlight clear` 恢复当前主题的默认值。

例如先输入 `:highlight TodoNote guifg=#202124 guibg=#ffe082 gui=bold`。随后用 `:match TodoNote /TODO/` 在当前分屏标出 `TODO`。`:2match` 和 `:3match` 可保留另外两条匹配，重叠时数字较小的槽位优先。用 `:match none` 或不带参数的 `:match` 清除第一个槽位，其他两个槽位也可分别清除。

用 `:echohl TodoNote | echo '检查完成' | echohl None` 给本次消息着色。`:echohl` 对后续 `:echo`、`:echon` 和 `:echomsg` 生效，直到显式重置。`:redir` 捕获纯文本。

用 `:sign define Break text=!! texthl=WarningMsg` 定义一个标记，用 `:sign place 1 line=10 name=Break` 将它放在当前缓冲区第 10 行。同一缓冲区的分屏共享标记。行号槽为标记文本保留独立位置，同一行仍可显示诊断和折叠箭头。若一行有多个文本标记，显示优先级最高的一个。

`:sign list` 查看定义，`:sign place` 查看当前 Session 默认组的标记，`:sign place group=*` 查看各组。可用 `buffer=编号` 或 `file=文件名` 限定缓冲区。`file=` 放在命令末尾，文件名里的空格直接输入。`:sign unplace 1` 按编号移除，`:sign unplace` 移除光标行默认组的一个标记，`:sign unplace * group=*` 清空当前 Session 的各组。`:sign jump 1` 跳到当前缓冲区的一处标记。

## Markdown 预览

Markdown 文件在 Tabpage 中首次打开时，默认左侧编辑、右侧预览。在普通模式按 `<leader>m` 打开视图选择。默认 Leader 是空格。再按 `a` 切换到双栏，按 `e` 仅编辑，按 `p` 仅预览。编辑区会保留当前 Tabpage 中每个文件的视图选择。聚焦其他窗口或其他类型文件时，Leader 提示不显示 Markdown 分组。

要[调整默认键](shortcuts.md#按键方案和项目偏好)，可在编辑区为 `markdown.view` 设置参数 `args = { view = "split" }`。将 `split` 改为 `edit` 或 `preview` 可切换到仅编辑或仅预览。只在纯预览中改动滚动键时，使用 `when = "host.markdown_preview"` 搭配 `markdown.scroll`，例如 `args = { to = "page_down" }`。在预览内容更新前按下链接，更新后才松开鼠标，编辑器会忽略这次点击。

预览随缓冲区内容更新，包括未保存的编辑。内置解析支持 GitHub 风格的表格、任务列表、删除线、代码块和常用内嵌 HTML。双栏时，任一栏纵向滚动都会带动另一栏按文档内容同步。滚动预览时保留源文中的光标位置。仅预览时用 `j/k`、方向键、`PageUp/PageDown` 或 `gg/G` 浏览。

Markdown 源文内置语法高亮。标题、强调、粗体、删除线、链接文字与网址、行内代码与代码块、引用、列表标记及表头均可单独配色。双栏的源文距分隔线一列，预览在分隔线一列之外再留一个中文字宽。双栏和仅编辑视图都会按窗格宽度自动折行。中文可按字断开，英文优先保留整词，列表标记和正文在同一显示行开始，软折行的续行对齐正文起点。文件内容和行号仍按源文的行计算。

将光标放在标题或多行块的起始行，按 `za` 切换折叠。章节按标题层级嵌套，列表、代码块、引用、表格、脚注和 HTML 块按各自的范围折叠。打开文件时自动识别这些范围，正文默认展开。`zM` 收起全部，`zR` 展开全部。双栏中的预览显示完整文档。

预览的正文和代码使用编辑器当前的中英文字体和字号。标题按级别缩放。单击预览中的链接可以跳到文档标题、在编辑器中打开相对路径指向的文本文件，或用系统默认应用打开网页和邮件链接。

支持用 Markdown 图片语法或 HTML `<img>` 显示本地和 HTTP(S) 的 PNG、JPEG、GIF 和 WebP 图片。HTML 图片可以用 `width` 和 `height` 指定尺寸。宽度也支持百分比。只指定一项时，另一项按原图比例计算。图片宽于预览栏时会等比缩小。远程图片在后台加载，等待时显示占位，加载失败后显示替代文字。

HTML 段落或容器的 `align` 和内联 `text-align` 可以对齐其中的文本和图片。例如，`<p align="center"><img src="logo.png"></p>` 会把图片放在预览栏中央。图片也支持通过水平自动外边距对齐。表格支持为各行和单元格指定横向对齐，`display: none` 可以隐藏元素。

## 诊断与 Quickfix

普通模式下，`Space` 是默认 Leader。表中的多个按键依次按下。

| 操作 | 快捷键 |
| --- | --- |
| 查看光标所在行的诊断 | `Space c d` 或 `Ctrl+w d` |
| 上一个 / 下一个诊断 | `[d` / `]d`，首个 / 末个用 `[D` / `]D` |
| 上一个 / 下一个错误或警告 | 错误用 `[e` / `]e`，警告用 `[w` / `]w` |
| 切换项目 / 当前缓冲区的实时诊断列表 | `Space x x` / `Space x X` |
| 搜索项目诊断 / 当前缓冲区诊断 | `Space s d` / `Space s D` |
| 切换 Quickfix / 当前窗格的 Location List | `Space x q` / `Space x l`，大写 `Q` / `L` 也可打开相应列表 |
| 搜索 Quickfix / 当前窗格的 Location List | `Space s q` / `Space s l` |
| 上一个 / 下一个 Quickfix 条目 | `[q` / `]q`，打开实时诊断列表时沿该列表跳转。Quickfix 首尾用 `[Q` / `]Q` |
| 上一个 / 下一个 Location List 条目 | `[l` / `]l`，首尾用 `[L` / `]L` |
| 切换正文诊断标记 | `Space u d` |

**查看实时诊断**时，项目列表汇总语言插件已报告的结果，缓冲区列表只显示当前文件。用 `Space x x` 或 `Space x X` 切换对应列表。在列表中用 `j/k` 选行，按 `Enter` 定位到源码，按 `q` 关闭列表窗口。不带参数的 `:diagnose` 保持原有行为，向当前语言提供者请求诊断。

搜索快捷键会在对应列表中启动 Vim 的 `/` 搜索，输入文件名或诊断消息后按 `Enter` 确认匹配，`n` / `N` 切换匹配项，再按 `Enter` 跳到源码。

**按固定清单逐项修复**时，用 `:diagnose quickfix` 把已收集的项目诊断复制到 Quickfix。只处理当前缓冲区时，用 `:diagnose location` 填充当前源窗格的 Location List。有结果时，两条命令默认显示对应列表。比如，只收集错误并留在编辑器中，可用 `:diagnose quickfix open=false severity=error`，然后用 `:cfirst`、`:cnext` 逐项处理。

两种导出目标都接受以下可选参数，顺序不限，每个参数最多一次。输入时按 `Tab` 可补全目标和参数。

| 参数 | 含义 |
| --- | --- |
| `open=true` / `open=false` | 是否打开并聚焦结果窗口；默认 `true`，没有结果时不打开 |
| `severity=error` / `warning` / `info` / `hint` | 只导出指定级别；省略时包含全部级别，例如 `severity=warning` |
| `title="标题"` | 自定义列表标题；包含空格时使用单引号或双引号 |

这两条命令导出的是已有诊断快照。实时诊断及其现有快捷键保持不变，`:lsp`、`:checkhealth` 和 `:restart` 也继续可用。原 `:lua vim.diagnostic.*` 和 `:Trouble` 兼容入口已移除。要自定义导出键，在[快捷键设置](shortcuts.md#快捷键设置)中绑定 `diagnostics.export`。默认导出到 Quickfix，设为 `args = { location = true }` 可导出到当前窗格的 Location List。关闭 Vim 后也可以从命令面板运行这条命令。

编号标记的 `:wshada` / `:rshada`（含 `:wsh` / `:rsh`）已移除，可使用 `:wviminfo` / `:rviminfo` 读写 Nanobug 自己的编号标记记录。

| 操作 | Quickfix（项目共享） | Location List（源窗格独立） |
| --- | --- | --- |
| 打开 / 关闭 / 有结果时打开 | `:copen` / `:cclose` / `:cwindow` | `:lopen` / `:lclose` / `:lwindow` |
| 上一项 / 下一项 | `:cprevious` / `:cnext` | `:lprevious` / `:lnext` |
| 第一项 / 最后一项 | `:cfirst` / `:clast` | `:lfirst` / `:llast` |
| 回到选中项 / 跳到第 3 项 | `:cc` / `:cc 3` | `:ll` / `:ll 3` |
| 下一个文件 / 上一个文件 | `:cnfile` / `:cpfile` | `:lnfile` / `:lpfile` |
| 打印条目 | `:clist` | `:llist` |
| 查看列表历史 / 切到较旧或较新的一份 | `:chistory` / `:colder` / `:cnewer` | `:lhistory` / `:lolder` / `:lnewer` |
| 按文件名或消息筛选并生成一份列表 | `:Cfilter /模式/` | `:Lfilter /模式/` |

例如，`:Cfilter /unused/` 仅保留文件名或消息匹配 `unused` 的条目，`:colder` 可以回到完整列表。重新导出同标题的 Quickfix 诊断会更新原列表。需要分别保留两份结果时，可给第二次指定标题，例如 `:diagnose quickfix title="Rust warnings" severity=warning`。

也可在编辑器内用 `:help diagnose` 或 `:help quickfix` 查看命令。现有按键参考 [LazyVim 默认键位](https://www.lazyvim.org/keymaps)，诊断导出采用 Nanobug 自己的 `:diagnose` 命令与参数。
