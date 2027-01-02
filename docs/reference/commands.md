# 内置命令参考

<!-- 由 command_reference_matches_registry 生成，修改注册表后按文末说明更新。 -->

共 **1350** 条宿主命令，其中 **5** 条仅供内部调用。另有 **90** 个别名。

在命令面板中按名称或 ID 搜索命令。要换绑按键，请打开 [快捷键设置](../guide/shortcuts.md)。插件运行时注册的命令、个人组合命令和项目覆盖请在当前项目中查看。

- **默认键**汇总 Windows 内置方案的按键和参数预设。空格分隔连续按键，斜线分隔不同按法。破折号表示此 ID 没有直接的默认绑定。焦点、模式、前缀和条件决定当前能否使用。
- **参数**标出必填项和默认值。别名沿用主命令的其余参数，箭头后列出固定参数。受保护的值由宿主提供。
- **目标与行为**列出作用范围、基础风险、长按重复和撤销规则。有返回值的命令会标出类型。内部命令不能直接绑定。
- **来源与权限**列出注册时声明的调用来源和所需权限。调用链中每一层都须符合来源、可见性和权限要求。特定参数、目标或后续操作可能需要额外授权。别名沿用主命令的规则。详见[操作入口与默认行为](../architecture/operation_inventory.md)。

## 按前缀查找

[activity](#activity)（3） · [app](#app)（2） · [arguments](#arguments)（3） · [buffer](#buffer)（17） · [close](#close)（1） · [command_history](#command_history)（14） · [completion](#completion)（7） · [credential](#credential)（6） · [cursor](#cursor)（2） · [diagnostics](#diagnostics)（4） · [edit](#edit)（18） · [editor](#editor)（1） · [execution](#execution)（1） · [explorer](#explorer)（24） · [file](#file)（12） · [files](#files)（15） · [history](#history)（46） · [hover](#hover)（13） · [keymap](#keymap)（7） · [language](#language)（9） · [markdown](#markdown)（5） · [menu](#menu)（7） · [notification](#notification)（2） · [palette](#palette)（7） · [panel](#panel)（13） · [panel.vim](#panelvim)（403） · [picker](#picker)（29） · [plugins](#plugins)（64） · [preview](#preview)（5） · [project](#project)（18） · [prompt](#prompt)（6） · [recovery](#recovery)（3） · [results](#results)（6） · [search](#search)（4） · [sequence](#sequence)（4） · [session](#session)（2） · [settings](#settings)（29） · [shell](#shell)（2） · [shortcuts](#shortcuts)（13） · [start](#start)（2） · [surface](#surface)（7） · [system](#system)（1） · [tabpage](#tabpage)（8） · [terminal](#terminal)（17） · [text](#text)（3） · [trust](#trust)（2） · [ui](#ui)（5） · [update](#update)（3） · [vim](#vim)（448） · [window](#window)（2） · [workspace](#workspace)（25） · [Vim 操作参数](#vim-操作参数)

## activity

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `activity.activate` | 打开插件活动 | `Alt+H` `{"id":"file_history"}`，`Alt+E` `{"id":"files"}`，`Alt+P` `{"id":"plugins"}`，`Alt+S` `{"id":"settings"}` | `id` 必填 文本 | 项目 · 低风险 · 条件撤销 `layout` · 返回JSON | 用户 · `activity.activate` |
| `activity.move` | 移动活动栏按钮 | — | `id` 必填 文本，`before` 文本 | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `activity.move` |
| `activity.scroll` | 滚动活动栏 | — | `rows` 必填 整数 | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `activity.scroll` |

## app

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `app.quit` | 退出 Nanobug | `<Leader> q q` / `\ q q` | `force` 布尔 = `false`（`true` 时高风险），`code` 整数 | 全局 · 工作区 · 中风险 · 不可撤销 | 用户、后台 · `app.quit` |
| `app.restart` | 重启 Nanobug | — | `force` 布尔 = `false`（`true` 时高风险），`command` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `app.restart` |

## arguments

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `arguments.navigate` | 切换参数列表中的文件 | `[ A` `{"direction":"first"}`，`] A` `{"direction":"last"}`，`] a` `{"direction":"next"}`，`[ a` `{"direction":"previous"}` | `count` 非负整数，`operands` 文本，`direction` `current` / `next` / `previous` / `first` / `last` = `"current"`，`split` 布尔 = `false`，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 低风险 | 用户、宏、组合命令 · `arguments.navigate` |
| `arguments.open_all` | 打开参数列表中的所有文件 | — | `count` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `arguments.open_all` |
| `arguments.set` | 管理文件参数列表 | — | `count` 非负整数，`operands` 文本，`force` 布尔 = `false`（`true` 时高风险），`paths` 列表〈文本〉 = `[]`，`mode` `set` / `add` / `edit` / `delete` / `deduplicate` / `local` / `global` = `"set"` | 文档 · 低风险 | 用户、宏、组合命令 · `arguments.set` |

## buffer

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `buffer.add` | 将文件加入缓冲区列表 | — | `path` 必填 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.add` |
| `buffer.alternate` | 设置备用缓冲区 | — | `path` 必填 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.alternate` |
| `buffer.close` | 关闭当前缓冲区 | `<Leader> b d` / `\ b d`，`<Leader> b D` / `\ b D` `{"target":"window"}` | `target` `buffer` / `title` / `window` = `"buffer"` | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `buffer.close` |
| `buffer.close_range` | 批量关闭页签 | `<Leader> b l` / `\ b l` `{"range":"left"}`，`<Leader> b o` / `\ b o` `{"range":"others"}`，`<Leader> b r` / `\ b r` `{"range":"right"}` | `range` 必填 `others` / `left` / `right` / `saved` / `all` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `buffer.close_range` |
| `buffer.hide` | 隐藏缓冲区窗口 | — | `count` 非负整数，`operands` 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.hide` |
| `buffer.list` | 列出会话缓冲区 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.list` |
| `buffer.move` | 移动文件页签到窗格 | — | `pane` 必填 非负整数 | 文档 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `buffer.move` |
| `buffer.navigate` | 切换缓冲区 | `[ B` `{"direction":"first"}`，`] B` `{"direction":"last"}`，`] b` `{"direction":"next"}`，`[ b` `{"direction":"previous"}` | `count` 非负整数，`operands` 文本，`list` `session` / `pane` = `"session"`，`direction` `current` / `next` / `previous` / `first` / `last` / `modified` = `"current"`，`split` 布尔 = `false`，`selector` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.navigate` |
| `buffer.new` | 新建空白缓冲区 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.new` |
| `buffer.pin` | 固定或取消固定文件标签 | — | `pinned` 布尔 = `true` | 文档 · 公开 · 低风险 · 可撤销 `layout` · 返回布尔 | 用户、宏、组合命令、插件 · `buffer.pin` |
| `buffer.unpin` | 取消固定文件标签 | — | → `buffer.pin` `{"pinned":false}` | 别名 | 同主命令 |
| `buffer.reopen` | 重新打开关闭的页签 | — | — | 文档 · 中风险 | 用户、宏、组合命令 · `buffer.reopen` |
| `buffer.scroll_tabs` | 滚动编辑窗口标题栏 | — | `steps` 必填 整数 | 窗格 · 低风险 · 连按 | 用户、宏、组合命令 · `buffer.scroll_tabs` |
| `buffer.select` | 选择文件页签 | — | `index` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.select` |
| `buffer.show` | 分窗口显示缓冲区 | — | `count` 非负整数，`mode` `listed` / `loaded` = `"listed"` | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.show` |
| `buffer.switch_alternate` | 切换到上次使用的缓冲区 | `` <Leader> ` `` / `<Leader> b b` / `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` / `` \ ` `` / `\ b b` | `buffer` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `buffer.switch_alternate` |
| `buffer.unload` | 卸载缓冲区 | — | `selector` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险），`address` 文本 = `""` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `buffer.unload` |
| `buffer.wipe` | 移除缓冲区和引用 | — | `selector` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险），`address` 文本 = `""` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `buffer.wipe` |

## close

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `close.respond` | 选择保存、放弃或取消关闭 | `Alt+C` / `Alt+Shift+C` / `C` / `Escape` / `c` `{"choice":"cancel"}`，`Alt+N` / `Alt+Shift+N` / `N` / `n` `{"choice":"discard"}`，`Alt+D` / `Alt+Shift+D` / `D` / `d` `{"choice":"discard_all"}`，`Alt+Shift+Y` / `Alt+Y` / `Y` / `y` `{"choice":"save"}`，`A` / `Alt+A` / `Alt+Shift+A` / `a` `{"choice":"save_all"}` | `choice` 必填 `save` / `save_all` / `discard` / `discard_all` / `cancel` | 全局 · 中风险 · 不可撤销 | 用户 · `close.respond` |

## command_history

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `command_history.close` | 关闭对应窗格 | `Ctrl+W c` / `Ctrl+W q` | — | 项目 · 低风险 | 用户、宏、组合命令 · `edit.vim` |
| `command_history.commit` | 在命令历史草稿中输入文字 | — | `text` 必填 文本，`paste` 布尔 = `false` | 项目 · 中风险 | 用户 · `edit.input` |
| `command_history.edit` | 编辑命令历史 | [按操作查找](#vim-操作参数) | `operation` 必填 [Vim 操作](#vim-操作参数) | 项目 · 中风险 · 连按 | 用户 · `edit.vim` |
| `command_history.left` | 左移 | — | → `command_history.edit` `{"operation":"vim.motion.left"}` | 别名 | 同主命令 |
| `command_history.right` | 右移 | — | → `command_history.edit` `{"operation":"vim.motion.right"}` | 别名 | 同主命令 |
| `command_history.previous` | 上移 | — | → `command_history.edit` `{"operation":"vim.motion.up"}` | 别名 | 同主命令 |
| `command_history.next` | 下移 | — | → `command_history.edit` `{"operation":"vim.motion.down"}` | 别名 | 同主命令 |
| `command_history.open` | 打开命令或搜索历史 | `/` `{"prompt":"/"}`，`:` `{"prompt":":"}`，`?` `{"prompt":"?"}` | `prompt` 必填 `:` / `/` / `?` | 焦点 · 低风险 | 用户 · `edit.vim` |
| `command_history.open_fold` | 展开命令历史中的折叠 | — | `line` 必填 非负整数 | 项目 · 低风险 | 用户 · `edit.navigate` |
| `command_history.paste` | 粘贴剪贴板文本 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+V` | — | 项目 · 中风险 | 用户 · `clipboard.read` · `edit.input` |
| `command_history.redo` | 重做当前窗格的操作 | `Ctrl+R` | — | 项目 · 中风险 · 连按 | 用户 · `edit.vim` |
| `command_history.return` | 带回命令行 | `Ctrl+C` | — | 项目 · 低风险 | 用户、宏、组合命令 · `edit.vim` |
| `command_history.run` | 执行历史记录 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 项目 · 中风险 | 用户、宏、组合命令 · `edit.vim` |
| `command_history.scroll` | 滚动命令历史窗口 | — | `rows` 整数 = `0`，`columns` 整数 = `0` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `command_history.scroll` |
| `command_history.select_range` | 选择命令历史中的文本 | — | `cursor` 必填 非负整数，`anchor` 非负整数 | 项目 · 低风险 | 用户 · `edit.navigate` |
| `command_history.spell` | 选择拼写候选词 | `0` `{"index":10}`，`a` `{"index":11}`，`b` `{"index":12}`，`c` `{"index":13}`，`d` `{"index":14}`，`e` `{"index":15}`，`f` `{"index":16}`，`g` `{"index":17}`，`h` `{"index":18}`，`i` `{"index":19}`，`1` `{"index":1}`，`j` `{"index":20}`，`2` `{"index":2}`，`3` `{"index":3}`，`4` `{"index":4}`，`5` `{"index":5}`，`6` `{"index":6}`，`7` `{"index":7}`，`8` `{"index":8}`，`9` `{"index":9}` | `index` 必填 非负整数 | 项目 · 中风险 | 用户 · `edit.vim` |
| `command_history.undo` | 撤销当前窗格的操作 | `u` | — | 项目 · 中风险 · 连按 | 用户 · `edit.vim` |
| `command_history.wait` | 暂停命令历史中的 Vim 输入 | — | `millis` 必填 非负整数，`hide_caret` 布尔 = `false` | 项目 · 低风险 | 用户 · `edit.vim` |

## completion

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `completion.accept` | 接受补全 | `Ctrl+Y` / `Enter` / `Tab` | `index` 非负整数 | 焦点 · 低风险 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `completion.automatic` | 刷新自动补全 | — | — | 焦点 · 内部 · 低风险 | 后台 · `completion.automatic` |
| `completion.cancel` | 取消补全 | `Ctrl+E` / `Ctrl+Z` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `completion.cancel` |
| `completion.move` | 按行移动补全选择 | — | `rows` 必填 整数 | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `completion.move` |
| `completion.next` | 选择下一项补全 | `Ctrl+N` / `Down` | — | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `completion.next` |
| `completion.previous` | 选择上一项补全 | `Ctrl+P` / `Up` | — | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `completion.previous` |
| `completion.request` | 请求补全 | — | — | 焦点 · 低风险 | 用户、宏、组合命令 · `completion.request` |

## credential

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `credential.backspace` | 删除凭据末尾字符 | `Backspace` / `Shift+Backspace` | — | 全局 · 低风险 · 连按 | 用户 · `credential.backspace` |
| `credential.cancel` | 退出凭据输入或返回编辑 | `Escape` / `q` | — | 全局 · 低风险 | 用户 · `credential.cancel` |
| `credential.confirm` | 确认凭据输入或审阅选项 | `Enter` | — | 全局 · 低风险 | 用户 · `credential.confirm` |
| `credential.move` | 移动凭据审阅选项 | `Home` `{"to":"first"}`，`End` `{"to":"last"}`，`Down` / `j` `{"to":"next"}`，`Up` / `k` `{"to":"previous"}` | `to` `next` / `previous` / `first` / `last` = `"next"` | 全局 · 低风险 · 连按 | 用户 · `credential.move` |
| `credential.paste` | 粘贴到凭据 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+Shift+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `credential.paste` · `clipboard.read` |
| `credential.select` | 选择凭据审阅选项 | — | `index` 必填 非负整数，`activate` 布尔 = `false` | 全局 · 低风险 | 用户 · `credential.select` |

## cursor

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `cursor.cycle` | 切换到下一种或上一种光标动效 | `F6` `{"direction":"next"}`，`Shift+F6` `{"direction":"previous"}` | `direction` `next` / `previous` = `"next"` | 全局 · 低风险 | 用户、宏、组合命令 · `cursor.cycle` |
| `cursor.reload` | 重新读取当前项目的光标配置 | `F7` | — | 全局 · 低风险 | 用户、宏、组合命令 · `cursor.reload` |

## diagnostics

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `diagnostics.export` | 将诊断导出到结果列表 | — | `location` 布尔 = `false`，`open` 布尔 = `true`，`severity` `error` / `warning` / `information` / `hint`，`title` 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `diagnostics.export` |
| `diagnostics.navigate` | 跳转到诊断位置 | — | `direction` 必填 `next` / `previous` / `first` / `last`，`count` 非负整数 = `1`，`severity` `error` / `warning` / `information` / `hint` | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `diagnostics.navigate` |
| `diagnostics.request` | 查询诊断 | — | — | 焦点 · 低风险 | 用户、宏、组合命令 · `diagnostics.request` |
| `diagnostics.toggle_display` | 切换诊断标记 | `<Leader> u d` / `\ u d` | — | 文档 · 低风险 | 用户、宏、组合命令 · `diagnostics.toggle_display` |

## edit

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `edit.backspace` | 删除前一个字符 | `Backspace` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.clear_selection` | 取消选择 | `Escape` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.copy` | 复制选中文本 | `Ctrl+C` / `Ctrl+Insert` | — | 焦点 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `clipboard.write` |
| `edit.cut` | 剪切选中文本 | `Ctrl+X` / `Shift+Delete` | — | 焦点 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `clipboard.write` · `edit.input` |
| `edit.delete` | 删除后一个字符 | `Delete` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.delete_next_word` | 删除后一个词 | `Ctrl+Delete` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.delete_previous_word` | 删除前一个词 | `Ctrl+Backspace` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.indent` | 插入制表符 | `Tab` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.move` | 移动光标 | `Ctrl+End` `{"to":"document_end"}`，`Ctrl+Home` `{"to":"document_start"}`，`Down` / `j` `{"to":"down"}`，`End` `{"to":"end"}`，`Home` `{"to":"home"}`，`Left` `{"to":"left"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Right` `{"to":"right"}`，`Up` / `k` `{"to":"up"}`，`Ctrl+Left` `{"to":"word_left"}`，`Ctrl+Right` `{"to":"word_right"}` | `to` 必填 `left` / `right` / `home` / `end` / `up` / `down` / `page_up` / `page_down` / `word_left` / `word_right` / `document_start` / `document_end` | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.newline` | 插入换行符 | `Enter` | — | 焦点 · 中风险 · 连按 · 可撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `edit.open_fold` | 展开指定行的一层折叠 | — | `line` 必填 非负整数 | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.paste` | 粘贴剪贴板文本 | `Ctrl+Shift+V` / `Ctrl+V` / `Shift+Insert` | — | 焦点 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `clipboard.read` · `edit.input` |
| `edit.redo` | 重做当前窗格的操作 | `Ctrl+R` / `Ctrl+Shift+Z` / `Ctrl+Y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `focus` | 用户、宏、组合命令 · `edit.history` |
| `edit.replace_selection` | 替换选中文字或在光标处插入 | — | `text` 必填 文本 | 文档 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `edit.replace_selection` |
| `edit.select` | 扩展选区 | `Ctrl+Shift+End` `{"to":"document_end"}`，`Ctrl+Shift+Home` `{"to":"document_start"}`，`Shift+Down` `{"to":"down"}`，`Shift+End` `{"to":"end"}`，`Shift+Home` `{"to":"home"}`，`Shift+Left` `{"to":"left"}`，`Shift+PageDown` `{"to":"page_down"}`，`Shift+PageUp` `{"to":"page_up"}`，`Shift+Right` `{"to":"right"}`，`Shift+Up` `{"to":"up"}`，`Ctrl+Shift+Left` `{"to":"word_left"}`，`Ctrl+Shift+Right` `{"to":"word_right"}` | `to` 必填 `left` / `right` / `home` / `end` / `up` / `down` / `page_up` / `page_down` / `word_left` / `word_right` / `document_start` / `document_end` | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.select_all` | 全选 | `Ctrl+A` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.select_range` | 定位光标或指定选区 | — | `cursor` 必填 非负整数，`anchor` 非负整数 | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `edit.undo` | 撤销当前窗格的操作 | `Ctrl+Z` / `u` | — | 焦点 · 中风险 · 连按 · 条件撤销 `focus` | 用户、宏、组合命令 · `edit.history` |

## editor

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `editor.scroll` | 滚动编辑窗口 | — | `rows` 整数 = `0`，`columns` 整数 = `0` | 窗格 · 低风险 · 连按 | 用户、宏、组合命令 · `editor.scroll` |

## execution

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `execution.cancel` | 中止当前执行 | `Escape` | — | 全局 · 低风险 | 用户 |

## explorer

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `explorer.activate` | 打开文件或切换目录展开状态 | `Enter` / `l` | — | 焦点 · 中风险 | 用户、宏、组合命令 · `explorer.activate` · `file.open` |
| `explorer.align` | 定位文件树选中行 | — | `to` `center` / `top` / `bottom` = `"center"` | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.align` |
| `explorer.center` | 将文件树选中行置于中央 | `z z` | → `explorer.align` `{"to":"center"}` | 别名 | 同主命令 |
| `explorer.top` | 将文件树选中行置顶 | `z t` | → `explorer.align` `{"to":"top"}` | 别名 | 同主命令 |
| `explorer.bottom` | 将文件树选中行置底 | `z b` | → `explorer.align` `{"to":"bottom"}` | 别名 | 同主命令 |
| `explorer.clear_marks` | 清除文件树全部标记 | `Escape` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.clear_marks` |
| `explorer.collapse` | 折叠目录 | `Left` / `h` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.collapse` |
| `explorer.edge` | 跳转到文件树首尾 | — | `to` `first` / `last` = `"first"` | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.edge` |
| `explorer.first` | 跳到文件树首行 | `Home` / `g g` | → `explorer.edge` `{"to":"first"}` | 别名 | 同主命令 |
| `explorer.last` | 跳到文件树末行 | `End` / `G` | → `explorer.edge` `{"to":"last"}` | 别名 | 同主命令 |
| `explorer.expand` | 展开目录 | `Right` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.expand` |
| `explorer.filter` | 筛选文件树中已加载的路径 | `/` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.filter` |
| `explorer.filter_accept` | 在文件树中定位所选路径 | `Enter` | — | 全局 · 低风险 | 用户 · `explorer.filter_accept` |
| `explorer.filter_cancel` | 取消文件树筛选 | `Escape` | — | 全局 · 低风险 | 用户 · `explorer.filter_cancel` |
| `explorer.filter_down` | 选择文件树下一条匹配路径 | `Down` | — | 全局 · 低风险 · 连按 | 用户 · `explorer.filter_down` |
| `explorer.filter_paste` | 粘贴到文件树筛选框 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+Shift+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `explorer.filter_paste` · `clipboard.read` |
| `explorer.filter_scroll` | 滚动文件树筛选结果 | — | `rows` 整数 = `1` | 全局 · 低风险 · 连按 | 用户 · `explorer.filter_scroll` |
| `explorer.filter_select` | 选择文件树筛选结果 | — | `row` 必填 非负整数 | 全局 · 低风险 | 用户 · `explorer.filter_select` |
| `explorer.filter_text` | 编辑文件树筛选条件 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `explorer.filter_text` |
| `explorer.filter_up` | 选择文件树上一条匹配路径 | `Up` | — | 全局 · 低风险 · 连按 | 用户 · `explorer.filter_up` |
| `explorer.focus` | 显示并聚焦文件管理器 | — | — | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `explorer.focus` |
| `explorer.mark` | 切换文件树标记 | `s` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.mark` |
| `explorer.menu` | 打开文件操作菜单 | `m` | `row` 非负整数，`blank` 布尔 = `false`，`column` 非负整数，`line` 非负整数 | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.menu` |
| `explorer.move` | 在文件树中移动 | — | `to` `down` / `up` = `"down"`，`count` 非负整数 | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `explorer.move` |
| `explorer.down` | 选择文件树下一行 | `Down` / `j` | → `explorer.move` `{"to":"down"}` | 别名 | 同主命令 |
| `explorer.up` | 选择文件树上一行 | `Up` / `k` | → `explorer.move` `{"to":"up"}` | 别名 | 同主命令 |
| `explorer.refresh` | 刷新文件树 | `F5` | — | 项目 · 低风险 | 用户、宏、组合命令 · `explorer.refresh` |
| `explorer.reveal` | 在文件树中定位文件 | — | — | 项目 · 低风险 | 用户、宏、组合命令 · `explorer.reveal` |
| `explorer.scroll` | 滚动文件树 | — | `rows` 整数 = `1` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `explorer.scroll` |
| `explorer.select` | 选中文件树中的可见路径 | — | `row` 非负整数，`path` 文本 | 焦点 · 低风险 | 用户、宏、组合命令 · `explorer.select` |
| `explorer.toggle` | 显示或隐藏文件管理器 | `<Leader> e` / `\ e` | — | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `explorer.toggle` |

## file

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `file.check` | 检查磁盘变化 | — | `selector` 文本 = `""` | 文档 · 低风险 · 条件撤销 `document` | 用户、宏、组合命令 · `file.check` |
| `file.copy_path` | 复制绝对路径 | — | `format` `absolute` / `relative` / `name` / `directory` = `"absolute"` | 项目 · 低风险 | 用户、宏、组合命令 · `file.copy_path` · `clipboard.write` |
| `file.copy_relative_path` | 复制项目相对路径 | — | → `file.copy_path` `{"format":"relative"}` | 别名 | 同主命令 |
| `file.find` | 查找文件 | — | `path` 必填 文本，`force` 布尔 = `false`（`true` 时高风险），`mode` `edit` / `split` / `tab` = `"edit"`，`count` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `file.find` |
| `file.keep` | 保留编辑器里的修改 | — | — | 文件 · 低风险 | 用户、宏、组合命令 · `file.keep` |
| `file.merge` | 应用磁盘冲突合并结果 | — | — | 文件 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `file.merge` |
| `file.open` | 打开文件 | — | `path` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险），`mode` `edit` / `view` / `split_view` / `drop` / `jump` / `workspace` / `name` = `"edit"`，`line` 非负整数，`column` 非负整数，`count` 非负整数 | 文档 · 工作区 · 中风险 | 用户、宏、组合命令、后台 · `file.open` |
| `file.read` | 插入文件内容 | — | `path` 必填 文本，`after` 非负整数 | 文档 · 低风险 · 可撤销 `document` | 用户、宏、组合命令 · `file.read` |
| `file.reload` | 从磁盘重新加载 | — | `force` 布尔 = `false`（`true` 时高风险） | 文件 · 工作区 · 中风险 · 条件撤销 `document` · 返回布尔 | 后台、用户、宏、组合命令 · `file.reload` |
| `file.rename_buffer` | 设置缓冲区名称 | — | `path` 文本 = `""`，`count` 非负整数 | 文档 · 中风险 | 用户、宏、组合命令 · `file.rename_buffer` |
| `file.reveal_system` | 在系统文件管理器中显示 | — | — | 项目 · 中风险 | 用户、宏、组合命令 · `file.reveal_system` |
| `file.save` | 保存文件 | `Ctrl+S` / `Meta+S` | `scope` `document` / `project` / `all` / `repository` = `"document"`，`mode` `write` / `as` / `copy` = `"write"`，`path` 文本，`force` 布尔 = `false`（`true` 时高风险），`close` 布尔 = `false` | 文件 · 公开 · 中风险 · 不可撤销 | 用户、宏、组合命令、插件、后台 · `file.save` |
| `file.save_and_close` | 保存并关闭当前窗口 | — | → `file.save` `{"close":true}` | 别名 | 同主命令 |
| `file.save_as` | 另存为 | — | `path` 必填 文本，`copy` 布尔 = `false` | 文件 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `file.save` |
| `file.write_copy` | 写入副本 | — | → `file.save_as` `{"copy":true}` | 别名 | 同主命令 |

## files

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `files.cancel` | 取消文件操作 | `Escape` / `n` | — | 全局 · 低风险 | 用户 · `files.cancel` |
| `files.confirm` | 确认文件操作 | `Enter` / `y` | — | 全局 · 低风险 | 用户 · `files.confirm` |
| `files.copy` | 复制已标记文件 | `c` / `y` | `current` 布尔 = `false` | 文件选择 · 低风险 | 用户、宏、组合命令 · `files.copy` |
| `files.create` | 新建文件 | `a` | `folder` 布尔 = `false`，`root` 布尔 = `false`，`name` 文本 | 文件选择 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `files.create` |
| `files.create_folder` | 新建目录 | — | → `files.create` `{"folder":true}` | 别名 | 同主命令 |
| `files.cut` | 剪切已标记文件 | `x` | `current` 布尔 = `false` | 文件选择 · 低风险 | 用户、宏、组合命令 · `files.cut` |
| `files.delete` | 永久删除文件 | `D` | — | 文件选择 · 高风险 · 不可撤销 | 用户、宏、组合命令 · `files.delete` |
| `files.observe_changes` | 应用文件系统变更批次 | — | — | 全局 · 内部 · 低风险 | 后台 · `files.observe_changes` |
| `files.observe_directory` | 应用目录监视更新 | — | — | 全局 · 内部 · 低风险 · 返回布尔 | 后台 · `files.observe_directory` |
| `files.paste` | 粘贴文件 | `p` / `v` | `root` 布尔 = `false` | 文件选择 · 中风险 · 条件撤销 `files` | 用户、宏、组合命令 · `files.paste` |
| `files.paste_text` | 粘贴到文件输入框 | `Ctrl+V` | — | 全局 · 低风险 | 用户 · `files.paste_text` · `clipboard.read` |
| `files.redo_transfer` | 重做文件搬移 | — | — | 文件选择 · 中风险 · 条件撤销 `files` | 用户、宏、组合命令 · `files.redo_transfer` · `edit.history` |
| `files.rename` | 重命名文件或目录 | `r` | `name` 文本 | 文件选择 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `files.rename` |
| `files.text` | 编辑文件管理器中的名称 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `files.text` |
| `files.trash` | 将文件移至回收站 | `Delete` / `d` | — | 文件选择 · 高风险 · 不可撤销 | 用户、宏、组合命令 · `files.trash` |
| `files.undo_transfer` | 撤销文件搬移 | — | — | 文件选择 · 中风险 · 条件撤销 `files` | 用户、宏、组合命令 · `files.undo_transfer` · `edit.history` |

## history

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `history.activate` | 打开当前历史项 | `Enter` / `l` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.back` | 返回上一级历史视图 | `Escape` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.browse` | 选择历史树路径 | — | `id` 文本，`wheel` 布尔 = `false` | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.browse_open` | 打开历史树路径 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.cancel` | 取消历史操作 | `C` / `Escape` / `c` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.change_scope` | 切换全部变更和当前范围 | `A` / `a` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.checkpoint` | 创建命名检查点 | `K` / `k` | `label` 文本 | 项目 · 中风险 | 用户、宏、组合命令 · `history.read` · `history.checkpoint` |
| `history.click_change` | 选择变更文件或展开目录 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.close` | 关闭本地历史 | — | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.compare` | 比较版本 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.confirm` | 确认恢复为草稿 | `Y` / `y` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.confirm_save` | 确认恢复并保存 | `W` / `w` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.difference` | 跳到变更处 | — | `to` `next` / `previous` = `"next"` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `history.read` |
| `history.next_difference` | 下一处变更 | `] c` | → `history.difference` `{"to":"next"}` | 别名 | 同主命令 |
| `history.previous_difference` | 上一处变更 | `[ c` | → `history.difference` `{"to":"previous"}` | 别名 | 同主命令 |
| `history.filter` | 筛选本地历史 | `/` | `text` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_apply` | 应用历史筛选 | `Enter` / `Y` / `y` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_cancel` | 取消历史筛选 | `B` / `Escape` / `b` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_clear` | 清除历史筛选 | `C` / `c` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_kind` | 切换历史变更类型 | `T` / `t` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_notes` | 切换仅显示带备注的版本 | `N` / `n` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.filter_source` | 切换历史来源 | `S` / `s` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.focus` | 切换历史窗格 | — | `to` `next` / `previous` / `left` / `right` / `up` / `down` = `"next"` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `history.read` |
| `history.focus_next` | 下一个历史窗格 | `Tab` | → `history.focus` `{"to":"next"}` | 别名 | 同主命令 |
| `history.focus_previous` | 上一个历史窗格 | `Shift+Tab` | → `history.focus` `{"to":"previous"}` | 别名 | 同主命令 |
| `history.focus_left` | 聚焦左侧历史窗格 | `Ctrl+H` | → `history.focus` `{"to":"left"}` | 别名 | 同主命令 |
| `history.focus_right` | 聚焦右侧历史窗格 | `Ctrl+L` | → `history.focus` `{"to":"right"}` | 别名 | 同主命令 |
| `history.focus_up` | 聚焦上方历史窗格 | `Ctrl+K` | → `history.focus` `{"to":"up"}` | 别名 | 同主命令 |
| `history.focus_down` | 聚焦下方历史窗格 | `Ctrl+J` | → `history.focus` `{"to":"down"}` | 别名 | 同主命令 |
| `history.label_confirm` | 保存命名检查点 | `Enter` / `S` / `s` | — | 项目 · 中风险 | 用户、宏、组合命令 · `history.read` · `history.checkpoint` |
| `history.mark_change` | 勾选变更文件 | `Space` | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.menu` | 显示历史操作 | `m` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.move` | 在历史记录中移动 | — | `to` `down` / `up` / `first` / `last` / `page_down` / `page_up` / `expand` / `collapse` = `"down"`，`count` 非负整数 = `1`，`wheel_rows` 整数 | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `history.read` |
| `history.down` | 下一条历史 | `Down` / `j` | → `history.move` `{"to":"down"}` | 别名 | 同主命令 |
| `history.up` | 上一条历史 | `Up` / `k` | → `history.move` `{"to":"up"}` | 别名 | 同主命令 |
| `history.first` | 首条历史 | `Home` / `g` | → `history.move` `{"to":"first"}` | 别名 | 同主命令 |
| `history.last` | 末条历史 | `End` / `G` | → `history.move` `{"to":"last"}` | 别名 | 同主命令 |
| `history.page_down` | 历史下一页 | `Ctrl+D` / `PageDown` | → `history.move` `{"to":"page_down"}` | 别名 | 同主命令 |
| `history.page_up` | 历史上一页 | `Ctrl+U` / `PageUp` | → `history.move` `{"to":"page_up"}` | 别名 | 同主命令 |
| `history.expand` | 展开历史目录 | `Right` | → `history.move` `{"to":"expand"}` | 别名 | 同主命令 |
| `history.collapse` | 收起历史目录 | `Left` / `h` | → `history.move` `{"to":"collapse"}` | 别名 | 同主命令 |
| `history.open` | 打开本地历史 | `<Leader> f h` | `source` `focus` / `explorer` / `editor` = `"focus"` | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.open_change` | 打开变更文件 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.open_snapshot` | 只读打开快照 | `O` / `o` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.paste_text` | 粘贴到本地历史输入框 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+V` | — | 项目 · 低风险 | 用户 · `history.read` · `clipboard.read` |
| `history.preview_change` | 预览变更文件 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.refresh` | 刷新本地历史 | `R` / `r` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.resize` | 调整历史列宽 | — | `to` `wider` / `narrower` = `"wider"` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `history.read` |
| `history.wider` | 加宽历史窗格 | `Ctrl+Right` | → `history.resize` `{"to":"wider"}` | 别名 | 同主命令 |
| `history.narrower` | 缩窄历史窗格 | `Ctrl+Left` | → `history.resize` `{"to":"narrower"}` | 别名 | 同主命令 |
| `history.restore` | 恢复所选快照 | `R` / `r` | `before` 布尔 = `false`，`all` 布尔 = `false` | 项目 · 高风险 · 条件撤销 `documents` | 用户、宏、组合命令 · `history.read` · `history.restore` |
| `history.restore_before` | 恢复变更前内容 | `B` / `b` | → `history.restore` `{"before":true,"all":false}` | 别名 | 同主命令 |
| `history.restore_all` | 恢复范围内所有内容 | `X` / `x` | → `history.restore` `{"before":false,"all":true}` | 别名 | 同主命令 |
| `history.restore_before_all` | 还原范围内所有变更 | `E` / `e` | → `history.restore` `{"before":true,"all":true}` | 别名 | 同主命令 |
| `history.restore_paths` | 切换恢复原路径 | `P` / `p` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.restore_remove` | 切换删除新增文件 | `D` / `d` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.scope_directory` | 显示目录历史 | `D` / `d` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.scope_file` | 显示文件历史 | `F` / `f` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.scope_project` | 显示项目历史 | `P` / `p` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.scroll_panel` | 滚动文件历史面板 | — | `pane` 文本，`rows` 整数 = `0`，`columns` 整数 = `0` | 项目 · 低风险 · 连按 | 用户 · `history.scroll_panel` |
| `history.select` | 选择版本 | — | `id` 文本 | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.select_range` | 定位文件历史光标或指定选区 | — | `cursor` 必填 非负整数，`anchor` 非负整数 | 项目 · 低风险 | 用户 · `history.select_range` |
| `history.skip` | 恢复无冲突文件 | `S` / `s` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.skip_save` | 恢复并保存无冲突文件 | `V` / `v` | — | 项目 · 低风险 | 用户 · `history.read` · `history.restore` |
| `history.toggle_compare` | 切换本次变更与当前内容 | `T` / `t` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.toggle_snapshots` | 显示或隐藏保护快照 | `A` / `a` | — | 项目 · 低风险 | 用户、宏、组合命令 · `history.read` |
| `history.update` | 有新版本时更新历史 | — | `generation` 必填 非负整数 | 项目 · 内部 · 低风险 | 后台 · `history.read` |

## hover

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `hover.back` | 返回上一级详情 | `Escape` | — | 文档 · 低风险 | 用户、宏、组合命令 · `hover.back` |
| `hover.close` | 关闭详情 | `q` | — | 文档 · 低风险 | 用户、宏、组合命令 · `hover.close` |
| `hover.focus` | 进入定义详情 | `K` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `hover.focus` |
| `hover.move` | 在定义详情中移动 | `Down` / `j` `{"to":"down"}`，`Home` / `g g` `{"to":"first"}`，`End` / `G` `{"to":"last"}`，`Left` / `h` `{"to":"left"}`，`Right` / `l` `{"to":"right"}`，`Up` / `k` `{"to":"up"}` | `to` 必填 `up` / `down` / `left` / `right` / `first` / `last` | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `hover.move` |
| `hover.next` | 下一处详情匹配 | `n` | — | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `hover.next` |
| `hover.open_link` | 打开详情链接 | `g x` | — | 焦点 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `hover.open_link` |
| `hover.paste` | 粘贴到详情搜索框 | `Ctrl+V` | — | 文档 · 中风险 | 用户 · `hover.paste` · `clipboard.read` |
| `hover.previous` | 上一处详情匹配 | `N` | — | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `hover.previous` |
| `hover.scroll` | 滚动定义详情 | `Down` / `j` `{"to":"down"}`，`Home` / `g g` `{"to":"first"}`，`Ctrl+D` `{"to":"half_down"}`，`Ctrl+U` `{"to":"half_up"}`，`End` / `G` `{"to":"last"}`，`Ctrl+F` / `PageDown` `{"to":"page_down"}`，`Ctrl+B` / `PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"up"}` | `to` 必填 `up` / `down` / `page_up` / `page_down` / `half_up` / `half_down` / `first` / `last` | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `hover.scroll` |
| `hover.scroll_rows` | 按行滚动详情 | — | `rows` 必填 整数 | 焦点 · 低风险 · 连按 | 用户、宏、组合命令 · `hover.scroll` |
| `hover.search` | 搜索定义详情 | `/` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `hover.search` |
| `hover.submit_search` | 确认详情搜索 | `Enter` | — | 文档 · 低风险 | 用户、宏、组合命令 · `hover.submit_search` |
| `hover.text` | 编辑详情搜索词 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 文档 · 低风险 · 连按 | 用户 · `hover.text` |

## keymap

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `keymap.control` | 管理快捷键 | `a` `{"action":"add"}`，`b` `{"action":"bind"}`，`x` `{"action":"clear"}`，`c` `{"action":"composites"}`，`y` `{"action":"confirm"}`，`q` `{"action":"copy"}`，`d` `{"action":"delete"}`，`e` `{"action":"execute"}`，`1` `{"action":"export"}`，`g` `{"action":"global"}`，`2` `{"action":"import"}`，`i` `{"action":"input"}`，`z` `{"action":"local"}`，`m` `{"action":"more"}`，`l` `{"action":"move_down"}`，`k` `{"action":"move_up"}`，`n` `{"action":"new"}`，`o` `{"action":"output"}`，`p` `{"action":"primary"}`，`f` `{"action":"profiles"}`，`j` `{"action":"project"}`，`h` `{"action":"promote"}`，`r` `{"action":"record"}`，`w` `{"action":"replace"}`，`s` `{"action":"reset"}`，`4` `{"action":"restore"}`，`3` `{"action":"review_imports"}`，`Ctrl+S` `{"action":"save"}`，`Tab` `{"action":"search"}`，`t` `{"action":"toggle"}`，`u` `{"action":"unbind"}`，`v` `{"action":"vim"}` | `action` 必填 `record` / `stop` / `save` / `edit` / `close` / `add` / `primary` / `toggle` / `unbind` / `delete` / `search` / `clear` / `global` / `project` / `profiles` / `vim` / `reset` / `confirm` / `replace` / `more` / `inspect` / `provider` / `composites` / `new` / `bind` / `input` / `output` / `move_up` / `move_down` / `copy` / `execute` / `local` / `promote` / `export` / `import` / `restore` / `review_imports` | 全局 · 低风险 | 用户 |
| `keymap.diagnose` | 诊断下一组按键 | `Ctrl+D` | — | 全局 · 低风险 | 用户 |
| `keymap.edit` | 编辑快捷键 | — | `scope` `global` / `project` / `session` = `"global"`，`index` 非负整数，`binding` JSON，`bindings` 列表〈JSON〉 | 全局 · 中风险 | 用户 · `keymap.write` |
| `keymap.open` | 快捷键设置 | — | `command` 文本，`keys` 文本，`origin` 文本 | 全局 · 低风险 | 用户 |
| `keymap.reset_profile` | 恢复默认按键方案 | — | `scope` `global` / `project` = `"global"` | 全局 · 中风险 | 用户 · `keymap.write` |
| `keymap.select_profile` | 选择按键方案 | — | `scope` `global` / `project` = `"global"`，`profile` 必填 文本 | 全局 · 中风险 | 用户 · `keymap.write` |
| `keymap.set_vim` | 设置 Vim 编辑模式 | — | `scope` `global` / `project` = `"global"`，`enabled` 布尔 | 全局 · 中风险 | 用户 · `keymap.write` |
| `keymap.enable_vim` | 全局启用 Vim | — | → `keymap.set_vim` `{"enabled":true}` | 别名 | 同主命令 |
| `keymap.disable_vim` | 全局关闭 Vim | — | → `keymap.set_vim` `{"enabled":false}` | 别名 | 同主命令 |
| `keymap.enable_project_vim` | 当前项目启用 Vim | — | → `keymap.set_vim` `{"scope":"project","enabled":true}` | 别名 | 同主命令 |
| `keymap.disable_project_vim` | 当前项目关闭 Vim | — | → `keymap.set_vim` `{"scope":"project","enabled":false}` | 别名 | 同主命令 |
| `keymap.inherit_project_vim` | 当前项目跟随全局 Vim 设置 | — | → `keymap.set_vim` `{"scope":"project"}` | 别名 | 同主命令 |

## language

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `language.cancel_format` | 取消格式化 | — | — | 焦点 · 低风险 | 用户、宏、组合命令 · `language.cancel_format` |
| `language.definition` | 转到定义 | `Ctrl+]` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `language.definition` |
| `language.filetype` | 文件类型检测 | — | `operation` `status` / `detect` / `on` / `off` = `"status"` | 焦点 · 低风险 | 用户、宏、组合命令 · `language.filetype` |
| `language.fold` | 切换当前折叠 | — | — | 焦点 · 低风险 | 用户、宏、组合命令 · `language.fold` |
| `language.format` | 格式化文档或选区 | — | `start` 非负整数，`end` 非负整数 | 焦点 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `language.format` · `edit.input` |
| `language.hover` | 显示定义详情 | `K` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `language.hover` |
| `language.outline` | 显示文档大纲 | — | — | 焦点 · 低风险 | 用户、宏、组合命令 · `language.outline` |
| `language.profile` | 管理语言配置 | — | `command` 必填 文本，`buffer_only` 布尔 = `false`，`name` 必填 文本 | 焦点 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `language.profile` |
| `language.server` | 管理语言服务器 | — | `operation` 必填 `enable` / `disable` / `stop` / `restart`，`name` 文本 | 焦点 · 中风险 · 不可撤销 · 返回非负整数 | 用户、宏、组合命令 · `language.server` |

## markdown

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `markdown.open_link` | 打开 Markdown 链接 | — | — | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `markdown.open_link` |
| `markdown.preview_top` | 首行或指定行 | `g g` | — | 文档 · 低风险 | 用户、宏、组合命令 · `markdown.preview_top` |
| `markdown.scroll` | 滚动 Markdown 预览 | `Down` / `j` `{"to":"down"}`，`Home` `{"to":"first"}`，`Ctrl+D` `{"to":"half_down"}`，`Ctrl+U` `{"to":"half_up"}`，`End` / `G` `{"to":"last"}`，`Ctrl+F` / `PageDown` `{"to":"page_down"}`，`Ctrl+B` / `PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"up"}` | `to` 必填 `up` / `down` / `page_up` / `page_down` / `half_up` / `half_down` / `first` / `last` | 文档 · 低风险 · 连按 | 用户、宏、组合命令 · `markdown.scroll` |
| `markdown.scroll_pixels` | 按像素滚动 Markdown 预览 | — | `delta` 必填 整数 | 文档 · 低风险 · 连按 | 用户、宏、组合命令 · `markdown.scroll` |
| `markdown.view` | 切换 Markdown 视图 | `<Leader> m e` / `\ m e` `{"view":"edit"}`，`<Leader> m p` / `\ m p` `{"view":"preview"}`，`<Leader> m a` / `\ m a` `{"view":"split"}` | `view` 必填 `edit` / `preview` / `split` | 文档 · 低风险 | 用户、宏、组合命令 · `markdown.view` |

## menu

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `menu.activate` | 执行菜单项 | `Enter`，`0` / `Alt+0` `{"mnemonic":"0"}`，`1` / `Alt+1` `{"mnemonic":"1"}`，`2` / `Alt+2` `{"mnemonic":"2"}`，`3` / `Alt+3` `{"mnemonic":"3"}`，`4` / `Alt+4` `{"mnemonic":"4"}`，`5` / `Alt+5` `{"mnemonic":"5"}`，`6` / `Alt+6` `{"mnemonic":"6"}`，`7` / `Alt+7` `{"mnemonic":"7"}`，`8` / `Alt+8` `{"mnemonic":"8"}`，`9` / `Alt+9` `{"mnemonic":"9"}`，`A` / `Alt+A` / `Alt+Shift+A` / `a` `{"mnemonic":"a"}`，`Alt+B` / `Alt+Shift+B` / `B` / `b` `{"mnemonic":"b"}`，`Alt+C` / `Alt+Shift+C` / `C` / `c` `{"mnemonic":"c"}`，`Alt+D` / `Alt+Shift+D` / `D` / `d` `{"mnemonic":"d"}`，`Alt+E` / `Alt+Shift+E` / `E` / `e` `{"mnemonic":"e"}`，`Alt+F` / `Alt+Shift+F` / `F` / `f` `{"mnemonic":"f"}`，`Alt+G` / `Alt+Shift+G` / `G` / `g` `{"mnemonic":"g"}`，`Alt+H` / `Alt+Shift+H` / `H` / `h` `{"mnemonic":"h"}`，`Alt+I` / `Alt+Shift+I` / `I` / `i` `{"mnemonic":"i"}`，`Alt+J` / `Alt+Shift+J` / `J` / `j` `{"mnemonic":"j"}`，`Alt+K` / `Alt+Shift+K` / `K` / `k` `{"mnemonic":"k"}`，`Alt+L` / `Alt+Shift+L` / `L` / `l` `{"mnemonic":"l"}`，`Alt+M` / `Alt+Shift+M` / `M` / `m` `{"mnemonic":"m"}`，`Alt+N` / `Alt+Shift+N` / `N` / `n` `{"mnemonic":"n"}`，`Alt+O` / `Alt+Shift+O` / `O` / `o` `{"mnemonic":"o"}`，`Alt+P` / `Alt+Shift+P` / `P` / `p` `{"mnemonic":"p"}`，`Alt+Q` / `Alt+Shift+Q` / `Q` / `q` `{"mnemonic":"q"}`，`Alt+R` / `Alt+Shift+R` / `R` / `r` `{"mnemonic":"r"}`，`Alt+S` / `Alt+Shift+S` / `S` / `s` `{"mnemonic":"s"}`，`Alt+Shift+T` / `Alt+T` / `T` / `t` `{"mnemonic":"t"}`，`Alt+Shift+U` / `Alt+U` / `U` / `u` `{"mnemonic":"u"}`，`Alt+Shift+V` / `Alt+V` / `V` / `v` `{"mnemonic":"v"}`，`Alt+Shift+W` / `Alt+W` / `W` / `w` `{"mnemonic":"w"}`，`Alt+Shift+X` / `Alt+X` / `X` / `x` `{"mnemonic":"x"}`，`Alt+Shift+Y` / `Alt+Y` / `Y` / `y` `{"mnemonic":"y"}`，`Alt+Shift+Z` / `Alt+Z` / `Z` / `z` `{"mnemonic":"z"}` | `mnemonic` 文本 | 全局 · 低风险 | 用户 · `menu.control` |
| `menu.back` | 返回上级菜单 | `Backspace` / `Left` / `h` | — | 全局 · 低风险 | 用户 · `menu.control` |
| `menu.dismiss` | 关闭全部菜单 | `Ctrl+C` | — | 全局 · 低风险 | 用户 · `menu.control` |
| `menu.escape` | 返回上级或关闭菜单 | `Escape` | — | 全局 · 低风险 | 用户 · `menu.control` |
| `menu.move` | 移动菜单选择 | `Home` `{"to":"first"}`，`End` `{"to":"last"}`，`Down` / `j` `{"to":"next"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"previous"}` | `to` `next` / `previous` / `page_up` / `page_down` / `first` / `last` = `"next"`，`wheel_rows` 整数 | 全局 · 低风险 · 连按 | 用户 · `menu.control` |
| `menu.open` | 打开菜单 | `<Leader> b m` / `Menu` / `Shift+F10` / `\ b m` | `kind` `tab` / `popup` / `caption` / `recent` / `project` = `"tab"`，`project` 非负整数，`path` 列表〈文本〉，`column` 非负整数，`row` 非负整数，`pane` 非负整数，`buffer` 非负整数 | 全局 · 低风险 | 用户 · `menu.control` |
| `menu.open_child` | 展开子菜单 | `Right` / `l` | — | 全局 · 低风险 | 用户 · `menu.control` |

## notification

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `notification.dismiss` | 关闭最新通知 | — | — | 全局 · 低风险 | 用户、宏、组合命令 · `notification.dismiss` |
| `notification.show` | 显示通知 | — | `message` 必填 文本，`level` `info` / `warning` / `error` = `"info"` | 全局 · 工作区 · 低风险 | 用户、后台、组合命令、宏 · `notification.show` |

## palette

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `palette.close` | 关闭 | `Escape` | — | 全局 · 低风险 | 用户 |
| `palette.details` | 查看按键 | `Tab` | — | 全局 · 低风险 | 用户 |
| `palette.execute` | 执行 | `Enter` | — | 全局 · 低风险 | 用户 |
| `palette.move` | 移动 | `Up` `{"rows":-1,"page":false}`，`PageUp` `{"rows":-1,"page":true}`，`Down` `{"rows":1,"page":false}`，`PageDown` `{"rows":1,"page":true}` | `rows` 必填 整数，`page` 布尔 = `false`，`pointer` `wheel` / `select` | 全局 · 低风险 · 连按 | 用户 |
| `palette.open` | 命令面板 | `Ctrl+Shift+P` | — | 全局 · 低风险 | 用户 |
| `palette.paste` | 粘贴到命令面板或快捷键设置 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+Shift+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `palette.paste` · `clipboard.read` |
| `palette.text` | 编辑命令面板或快捷键设置中的文本 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `palette.text` |

## panel

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `panel.activate` | 激活面板选中行 | `Enter` / `l` | — | 项目 · 中风险 | 用户 · `panel.activate` |
| `panel.apply_hunk` | 用来源差异块替换当前块 | — | `append` 布尔 = `false` | 项目 · 中风险 · 条件撤销 `document` | 用户 · `panel.apply_hunk` |
| `panel.append_hunk` | 在当前块之后追加来源差异块 | — | → `panel.apply_hunk` `{"append":true}` | 别名 | 同主命令 |
| `panel.close` | 返回或关闭原生面板 | `Escape` | — | 项目 · 低风险 | 用户 · `panel.close` |
| `panel.focus` | 切换面板窗格 | `Ctrl+J` `{"to":"down"}`，`Ctrl+H` `{"to":"left"}`，`Tab` `{"to":"next"}`，`Shift+Tab` `{"to":"previous"}`，`Ctrl+L` `{"to":"right"}`，`Ctrl+K` `{"to":"up"}` | `to` `next` / `previous` / `left` / `right` / `up` / `down` = `"next"` | 项目 · 低风险 · 连按 | 用户 · `panel.focus` |
| `panel.focus_next` | 下一个面板窗格 | — | → `panel.focus` `{"to":"next"}` | 别名 | 同主命令 |
| `panel.focus_previous` | 上一个面板窗格 | — | → `panel.focus` `{"to":"previous"}` | 别名 | 同主命令 |
| `panel.focus_left` | 切换至左侧面板窗格 | — | → `panel.focus` `{"to":"left"}` | 别名 | 同主命令 |
| `panel.focus_right` | 切换至右侧面板窗格 | — | → `panel.focus` `{"to":"right"}` | 别名 | 同主命令 |
| `panel.focus_up` | 切换至上方面板窗格 | — | → `panel.focus` `{"to":"up"}` | 别名 | 同主命令 |
| `panel.focus_down` | 切换至下方面板窗格 | — | → `panel.focus` `{"to":"down"}` | 别名 | 同主命令 |
| `panel.fold` | 折叠或展开比较视图中的未更改区域 | — | — | 项目 · 低风险 | 用户 · `panel.fold` |
| `panel.mark` | 开始多选面板行 | `V` | — | 项目 · 低风险 | 用户 · `panel.mark` |
| `panel.menu` | 操作面板菜单 | `Enter` `{"to":"accept"}`，`Escape` `{"to":"cancel"}`，`Left` / `h` `{"to":"collapse"}`，`Down` / `j` `{"to":"down"}`，`Right` / `l` `{"to":"expand"}`，`Home` `{"to":"first"}`，`End` `{"to":"last"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"up"}` | `to` `down` / `up` / `first` / `last` / `page_down` / `page_up` / `expand` / `collapse` / `cancel` / `accept` = `"down"`，`wheel_rows` 整数 | 项目 · 低风险 · 连按 | 用户 · `panel.menu` |
| `panel.menu_down` | 下个菜单项 | — | → `panel.menu` `{"to":"down"}` | 别名 | 同主命令 |
| `panel.menu_up` | 上个菜单项 | — | → `panel.menu` `{"to":"up"}` | 别名 | 同主命令 |
| `panel.menu_first` | 首个菜单项 | — | → `panel.menu` `{"to":"first"}` | 别名 | 同主命令 |
| `panel.menu_last` | 末个菜单项 | — | → `panel.menu` `{"to":"last"}` | 别名 | 同主命令 |
| `panel.menu_page_down` | 菜单下一页 | — | → `panel.menu` `{"to":"page_down"}` | 别名 | 同主命令 |
| `panel.menu_page_up` | 菜单上一页 | — | → `panel.menu` `{"to":"page_up"}` | 别名 | 同主命令 |
| `panel.menu_expand` | 展开子菜单 | — | → `panel.menu` `{"to":"expand"}` | 别名 | 同主命令 |
| `panel.menu_collapse` | 返回上级菜单 | — | → `panel.menu` `{"to":"collapse"}` | 别名 | 同主命令 |
| `panel.menu_cancel` | 返回或关闭面板菜单 | — | → `panel.menu` `{"to":"cancel"}` | 别名 | 同主命令 |
| `panel.menu_accept` | 执行菜单项 | — | → `panel.menu` `{"to":"accept"}` | 别名 | 同主命令 |
| `panel.navigate` | 跳转面板差异 | `] c` `{"to":"next"}`，`[ c` `{"to":"previous"}` | `to` `next` / `previous` = `"next"` | 项目 · 低风险 · 连按 | 用户 · `panel.navigate` |
| `panel.next_difference` | 下一处面板差异 | — | → `panel.navigate` `{"to":"next"}` | 别名 | 同主命令 |
| `panel.previous_difference` | 上一处面板差异 | — | → `panel.navigate` `{"to":"previous"}` | 别名 | 同主命令 |
| `panel.resize` | 调整面板列宽 | `Ctrl+Left` `{"to":"narrower"}`，`Ctrl+Right` `{"to":"wider"}` | `to` `wider` / `narrower` = `"wider"` | 项目 · 低风险 · 连按 | 用户 · `panel.resize` |
| `panel.wider` | 加宽面板窗格 | — | → `panel.resize` `{"to":"wider"}` | 别名 | 同主命令 |
| `panel.narrower` | 缩窄面板窗格 | — | → `panel.resize` `{"to":"narrower"}` | 别名 | 同主命令 |
| `panel.scroll` | 滚动原生面板 | — | `pane` 文本，`rows` 整数 = `0`，`columns` 整数 = `0` | 项目 · 低风险 · 连按 | 用户 · `panel.scroll` |
| `panel.select` | 移动面板列表选择 | `Left` / `h` `{"to":"collapse"}`，`Down` / `j` `{"to":"down"}`，`Right` `{"to":"expand"}`，`Home` / `g` `{"to":"first"}`，`End` / `G` `{"to":"last"}`，`Ctrl+D` / `PageDown` `{"to":"page_down"}`，`Ctrl+U` / `PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"up"}` | `to` `down` / `up` / `first` / `last` / `page_down` / `page_up` / `collapse` / `expand` = `"down"`，`id` 文本 | 项目 · 低风险 · 连按 | 用户 · `panel.select` |
| `panel.down` | 面板下一行 | — | → `panel.select` `{"to":"down"}` | 别名 | 同主命令 |
| `panel.up` | 面板上一行 | — | → `panel.select` `{"to":"up"}` | 别名 | 同主命令 |
| `panel.first` | 面板首行 | — | → `panel.select` `{"to":"first"}` | 别名 | 同主命令 |
| `panel.last` | 面板末行 | — | → `panel.select` `{"to":"last"}` | 别名 | 同主命令 |
| `panel.page_down` | 面板下一页 | — | → `panel.select` `{"to":"page_down"}` | 别名 | 同主命令 |
| `panel.page_up` | 面板上一页 | — | → `panel.select` `{"to":"page_up"}` | 别名 | 同主命令 |
| `panel.collapse` | 折叠面板树分支 | — | → `panel.select` `{"to":"collapse"}` | 别名 | 同主命令 |
| `panel.expand` | 展开面板树分支 | — | → `panel.select` `{"to":"expand"}` | 别名 | 同主命令 |
| `panel.select_range` | 定位原生面板光标或指定选区 | — | `cursor` 必填 非负整数，`anchor` 非负整数 | 项目 · 低风险 | 用户 · `panel.select_range` |
| `panel.unmark` | 取消面板多选 | `Escape` | — | 项目 · 低风险 | 用户 · `panel.unmark` |

## panel.vim

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `panel.vim.append` | 在光标后追加 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.append_end` | 在行尾追加 | `A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.first_argument` | 首个文件参数 | `A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.first_buffer` | 首个或指定缓冲区 | `B` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.first_diagnostic` | 首条诊断 | `D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.first_location` | 位置列表首项 | `L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.first_quickfix` | 首条 Quickfix 条目 | `Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.last_argument` | 末尾文件参数 | `A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.last_buffer` | 末尾或指定缓冲区 | `B` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.last_diagnostic` | 末条诊断 | `D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.last_location` | 位置列表末项 | `L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.last_quickfix` | 末条 Quickfix 条目 | `Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_argument` | 下一个文件参数 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_buffer` | 下一个缓冲区 | `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_definition` | 跳转到宏定义 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_diagnostic` | 下一条诊断 | `d` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_error` | 下一条错误 | `e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_file` | 打开光标下的文件 | `f` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_identifier` | 显示标识符匹配项 | `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_identifiers` | 显示标识符匹配项 | `I` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_line` | 在下方插入空行 | `Space` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_location` | 位置列表下一项 | `l` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_location_file` | 位置列表下一个文件 | `Ctrl+L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_put` | 向后粘贴并对齐缩进 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_put_before` | 向前粘贴并对齐缩进 | `P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_quickfix` | 下一条 Quickfix 条目 | `q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_quickfix_file` | Quickfix 下一个文件 | `Ctrl+Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.next_warning` | 下一条警告 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_argument` | 上一个文件参数 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_buffer` | 上一个缓冲区 | `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_definition` | 跳转到宏定义 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_diagnostic` | 上一条诊断 | `d` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_error` | 上一条错误 | `e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_file` | 打开光标下的文件 | `f` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_identifier` | 显示标识符匹配项 | `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_identifiers` | 显示标识符匹配项 | `I` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_line` | 在上方插入空行 | `Space` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_location` | 位置列表上一项 | `l` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_location_file` | 位置列表上一个文件 | `Ctrl+L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_put` | 向前粘贴并对齐缩进 | `P` / `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_quickfix` | 上一条 Quickfix 条目 | `q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_quickfix_file` | Quickfix 上一个文件 | `Ctrl+Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.bracket.previous_warning` | 上一条警告 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.change.next` | 较新的修改位置 | `,` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.change.previous` | 较旧的修改位置 | `;` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.change_line` | 替换整行 | `S` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.change_tail` | 替换至行尾 | `C` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.character_info` | 显示字符码点 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.cancel` | 停止补全 | `Ctrl+Z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.definition` | 从本地包含文件补全宏定义 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.dictionary` | 从词典补全单词 | `Ctrl+K` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.ex` | 补全 Ex 命令和参数 | `Ctrl+Q` / `Ctrl+V` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.files` | 补全文件路径 | `Ctrl+F` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.identifier` | 从本地包含文件补全标识符 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.lines` | 从当前文件补全整行 | `Ctrl+L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.next_word` | 下一补全项 | `Ctrl+N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.plugin` | 补全光标处内容 | `Ctrl+O` / `Ctrl+U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.previous_word` | 上一补全项 | `Ctrl+P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.register` | 从寄存器补全单词 | `Ctrl+R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.scroll_down` | 视口向下滚动一行 | `Ctrl+E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.scroll_up` | 视口向上滚动一行 | `Ctrl+Y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.spelling` | 提供拼写更正候选 | `Ctrl+S` / `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.complete.thesaurus` | 从同义词词库补全 | `Ctrl+T` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.decrement` | 减少数字 | `Ctrl+X` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.delete_char` | 删除当前字符或选区 | `Delete` / `x` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.delete_line` | 删除整行 | — | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.delete_previous` | 删除前一字符 | `X` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.delete_tail` | 删除至行尾 | `D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.digraph` | 输入双字符组合 | `Ctrl+K` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.discard_and_close` | 放弃更改并退出 | `Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.enter_insert` | 进入插入模式 | `Insert` / `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.ex_mode` | 进入连续 Ex 命令模式 | `Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.file_statistics` | 显示缓冲区或选区统计 | `Ctrl+G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.close` | 展开或收起折叠 | `c` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.close_all` | 调整折叠层级 | `M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.close_level` | 调整折叠层级 | `m` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.close_recursive` | 展开或收起折叠 | `C` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.create_lines` | 折叠指定行数 | `F` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.delete` | 删除折叠 | `d` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.delete_all` | 删除折叠 | `E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.delete_recursive` | 删除折叠 | `D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.disable` | 控制折叠开关 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.enable` | 控制折叠开关 | `N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.open` | 展开或收起折叠 | `o` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.open_all` | 调整折叠层级 | `R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.open_level` | 调整折叠层级 | `r` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.open_recursive` | 展开或收起折叠 | `O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.reset` | 显示光标行或刷新折叠 | `X` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.reset_reveal` | 显示光标行或刷新折叠 | `x` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.reveal` | 显示光标行或刷新折叠 | `v` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.toggle` | 切换折叠 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.toggle_enabled` | 控制折叠开关 | `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.fold.toggle_recursive` | 切换折叠 | `A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.help_code` | 帮助示例 | `=` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.history.newer` | 较新的撤销状态 | `+` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.history.older` | 较旧的撤销状态 | `-` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.increment` | 增加数字 | `Ctrl+A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.backspace` | 删除前一个字素 | `Backspace` / `Ctrl+H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.completion` | 选择补全方式 | `Ctrl+X` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.control` | 选择插入模式控制操作 | `Ctrl+G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.copy_above` | 复制上方字符 | `Ctrl+Y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.copy_below` | 复制下方字符 | `Ctrl+E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.delete` | 删除后一个字素 | `Delete` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.delete_start` | 删除至插入起点 | `Ctrl+U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.delete_word` | 删除前一个词 | `Ctrl+W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.down` | 插入模式下移 | `Down` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.end` | 插入模式行尾 | `End` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.expand` | 展开缩写 | `Ctrl+]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.indent` | 增加缩进 | `Ctrl+T` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.language` | 切换输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.left` | 插入模式左移 | `Left` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.newline` | 插入换行 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.next` | 下一补全项 | `Ctrl+N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.next_row_start` | 移到下一行的初始插入列 | `Ctrl+J` / `Down` / `j` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.once` | 执行一次普通模式命令 | `Ctrl+O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.outdent` | 减少缩进 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.previous` | 上一补全项 | `Ctrl+P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.previous_row_start` | 移到上一行的初始插入列 | `Ctrl+K` / `Up` / `k` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.register` | 插入寄存器内容 | `Ctrl+R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.repeat` | 重复上次插入 | `Ctrl+A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.repeat_exit` | 重复上次插入并退出 | `Ctrl+@` / `Ctrl+Shift+2` / `Ctrl+Space` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.right` | 插入模式右移 | `Right` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.start` | 插入模式行首 | `Home` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.tab` | 插入制表或缩进 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.toggle_replace` | 切换插入或替换 | `Insert` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.undo_break` | 开始新的撤销单元 | `u` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.undo_keep` | 下次移动保留撤销单元 | `U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert.up` | 插入模式上移 | `Up` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert_last` | 回到上次插入处 | `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert_line_start` | 从行首插入 | `I` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.insert_start` | 在行首插入 | `I` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.join` | 合并行 | `J` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.join_without_space` | 合并行并保留空格 | `J` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.jump_newer` | 跳至较新位置 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.jump_older` | 跳至较早位置 | `Ctrl+O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.keep_visual_exit` | 阻止映射或菜单结束后恢复选择模式 | `V` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.leave_and_save` | 保存并退出 | `Z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.leave_mode` | 取消操作或退出当前模式 | `Ctrl+C` / `Ctrl+[` / `Ctrl+\ Ctrl+G` / `Ctrl+\ Ctrl+N` / `Escape` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.macro.record` | 开始或结束宏录制 | `q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.macro.select` | 选择要回放的宏寄存器 | `@` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.big_word_backward` | 上一个空白分隔词首 | `B` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.big_word_end` | 下一个空白分隔词尾 | `E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.big_word_forward` | 下一个空白分隔词首 | `W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.byte` | 跳转到字节位置 | `o` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.close_brace` | 向后找未配对的右括号 | `}` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.close_parenthesis` | 向后找未配对的右括号 | `)` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.column` | 跳至指定列 | `\|` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.comment_end` | 下一个块注释的结尾 | `*` / `/` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.comment_start` | 上一个块注释的开头 | `*` / `/` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.count_line` | 指定相对行首个非空白字符 | `_` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.directive_end` | 下一条条件预处理指令 | `#` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.directive_start` | 上一条条件预处理指令 | `#` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.down` | 下移 | `Ctrl+J` / `Ctrl+N` / `Down` / `j` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.enter` | 打开折叠或移动至下一行 | `Enter` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.find` | 向后查找字符 | `f` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.find_back` | 向前查找字符 | `F` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.first_line` | 首行或指定行 | `Ctrl+Home` / `g` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.first_nonblank` | 行首非空白字符 | `^` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.fold_end` | 折叠终点 | `z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.fold_next` | 下一折叠 | `j` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.fold_previous` | 上一折叠 | `k` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.fold_start` | 折叠起点 | `z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.global_declaration` | 文件中首次出现的位置 | `D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.last_line` | 跳至末行或指定行 | `Ctrl+End` / `G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.last_nonblank` | 行尾非空白字符 | `_` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.left` | 左移 | `Backspace` / `Ctrl+H` / `Left` / `h` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.line_end` | 行尾 | `$` / `End` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.line_middle` | 行中点或百分比位置 | `M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.line_start` | 行首 | `0` / `Home` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.local_declaration` | 当前作用域的声明 | `d` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.local_mark` | 跳转到标记并保留跳转历史 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.local_mark_line` | 跳转到标记并保留跳转历史 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.mark` | 跳至标记位置 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.mark_line` | 跳至标记行 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.match_next` | 选择下一个匹配 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.match_pair` | 匹配括号或跳至百分比 | `%` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.match_previous` | 选择上一个匹配 | `N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_line` | 下一行首个非空白字符 | `+` / `Ctrl+M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_mark` | 下一个标记的位置 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_mark_line` | 下一个标记所在行 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_method` | 下一个方法开头 | `m` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_method_end` | 下一个方法结尾 | `M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_section` | 下一个节的开头 | `]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_section_end` | 下一个节的结尾 | `[` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.next_spelling` | 下一个拼写错误 | `S` / `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.open_brace` | 向前找未配对的左括号 | `{` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.open_parenthesis` | 向前找未配对的左括号 | `(` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.paragraph_next` | 下一段 | `}` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.paragraph_previous` | 上一段 | `{` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_big_word_end` | 上一个长词尾 | `E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_line` | 上一行首个非空白字符 | `-` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_mark` | 上一个标记的位置 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_mark_line` | 上一个标记所在行 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_method` | 上一个方法开头 | `m` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_method_end` | 上一个方法结尾 | `M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_section` | 上一个节的开头 | `[` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_section_end` | 上一个节的结尾 | `]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_spelling` | 上一个拼写错误 | `S` / `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.previous_word_end` | 上一个词尾 | `e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.repeat_find` | 重复字符查找 | `;` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.reverse_find` | 反向重复字符查找 | `,` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.right` | 右移 | `Right` / `Space` / `l` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_bottom` | 屏幕底部 | `L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_down` | 向下移动一显示行 | `Down` / `j` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_end` | 屏幕行右缘 | `$` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_last_nonblank` | 屏幕行末非空白字符 | `End` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_middle` | 屏幕中部 | `M` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_midpoint` | 屏幕行中点 | `m` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_nonblank` | 首个可见非空白字符 | `^` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_start` | 屏幕行左缘 | `0` / `Home` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_top` | 屏幕顶部 | `H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.screen_up` | 向上移动一显示行 | `Up` / `k` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.search` | 正向搜索 | `/` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.search_back` | 反向搜索 | `?` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.search_next` | 下一处匹配 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.search_previous` | 上一处匹配 | `N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.sentence_next` | 下一句 | `)` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.sentence_previous` | 上一句 | `(` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.till` | 向后查找至字符前 | `t` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.till_back` | 向前查找至字符后 | `T` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.up` | 上移 | `Ctrl+P` / `Up` / `k` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.word_backward` | 上一个词首 | `Ctrl+Left` / `Shift+Left` / `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.word_end` | 下一个词尾 | `e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.word_forward` | 下一个词首 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.motion.word_next_start` | 按词移动 | `Ctrl+Right` / `Shift+Right` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around` | 外围对象 | `a` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_angles` | 包含边界的尖括号 | `<` / `>` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_backticks` | 包含边界的反引号 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_big_word` | 包含边界的空白分隔词 | `W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_braces` | 包含边界的大括号 | `B` / `{` / `}` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_brackets` | 包含边界的方括号 | `[` / `]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_double_quotes` | 包含边界的双引号 | `"` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_node` | 父语法节点 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_paragraph` | 包含边界的段落 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_parentheses` | 包含边界的圆括号 | `(` / `)` / `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_sentence` | 包含边界的句子 | `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_single_quotes` | 包含边界的单引号 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_tag` | 包含边界的标签 | `t` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.around_word` | 包含边界的单词 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.comment` | 连续注释行 | `c` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner` | 内部对象 | `i` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_angles` | 内部尖括号 | `<` / `>` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_backticks` | 内部反引号 | `` ` `` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_big_word` | 内部空白分隔词 | `W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_braces` | 内部大括号 | `B` / `{` / `}` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_brackets` | 内部方括号 | `[` / `]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_double_quotes` | 内部双引号 | `"` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_node` | 子语法节点 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_paragraph` | 内部段落 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_parentheses` | 内部圆括号 | `(` / `)` / `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_sentence` | 内部句子 | `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_single_quotes` | 内部单引号 | `'` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_tag` | 内部标签 | `t` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.object.inner_word` | 内部单词 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_above` | 上方新建一行 | `O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_below` | 下方新建一行 | `o` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_ex` | 打开 Ex 命令行 | `:` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_external` | 用系统程序打开路径或链接 | `x` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_path` | 打开光标处的文件 | `f` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.open_path_line` | 打开文件并跳到指定行 | `F` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.change` | 修改 | `c` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.comment` | 切换注释 | `c` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.delete` | 删除 | `d` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.filter` | 过滤 | `!` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.fold` | 折叠 | `F` / `f` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.format` | 排版 | `q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.format_keep` | 排版并保留光标 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.indent` | 缩进 | `>` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.lowercase` | 小写 | `u` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.outdent` | 反向缩进 | `<` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.reindent` | 重排缩进 | `=` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.rot13` | ROT13 | `?` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.swap_case` | 切换大小写 | `~` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.trim_yank` | 复制 | `y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.uppercase` | 大写 | `U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.user` | 调用配置的操作符函数 | `@` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.operator.yank` | 复制 | `y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.outline` | 打开文档大纲 | `O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.paste` | 粘贴剪贴板文本 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+V` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` · `clipboard.read` · `edit.input` |
| `panel.vim.prefix.back` | 向前查找 | `[` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prefix.forward` | 向后查找 | `]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prefix.go` | 跳转 | `g` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prefix.quit` | 退出 | `Z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prefix.view` | 滚动 | `z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.previous_message` | 显示上次反馈 | `<` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.all` | 插入所有候选 | `Ctrl+A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.backspace` | 命令行删除前一个字素 | `Backspace` / `Ctrl+H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.common` | 插入公共前缀 | `Ctrl+L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.complete` | 补全下一项 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.complete_back` | 补全上一项 | `Shift+Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.delete` | 命令行删除字素 | `Delete` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.delete_start` | 清除命令行前半部分 | `Ctrl+U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.delete_word` | 删除命令行前一个词 | `Ctrl+W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.digraph` | 向命令行输入双字符组合 | `Ctrl+K` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.end` | 命令行末尾 | `End` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.expand` | 展开命令行缩写 | `Ctrl+]` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.finish` | 取消补全或跳至末尾 | `Ctrl+E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.history` | 打开历史窗口 | `Ctrl+F` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.language` | 切换命令行输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.left` | 命令行左移 | `Left` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.list` | 列出所有候选 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.literal` | 向命令行输入字面字符 | `Ctrl+Q` / `Ctrl+Shift+Q` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.newer` | 更新的历史或补全项 | `Ctrl+N` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.next` | 下一条匹配历史 | `Down` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.older` | 更早的历史或补全项 | `Ctrl+P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.page_down` | 下一条历史 | `PageDown` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.page_up` | 上一条历史 | `PageUp` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.previous` | 上一条匹配历史 | `Up` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.register` | 向命令行插入寄存器 | `Ctrl+R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.replace_expression` | 用表达式结果替换命令行 | `Ctrl+\ e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.right` | 命令行右移 | `Right` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.search_extend` | 用匹配字符扩展搜索 | `Ctrl+L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.search_next` | 预览下一个匹配 | `Ctrl+G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.search_previous` | 预览上一个匹配 | `Ctrl+T` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.start` | 命令行开头 | `Ctrl+B` / `Home` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.submit` | 执行命令或搜索 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.toggle_replace` | 命令行切换覆盖输入 | `Insert` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.word_left` | 命令行前一个词 | `Ctrl+Left` / `Shift+Left` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.prompt.word_right` | 命令行下一个词 | `Ctrl+Right` / `Shift+Right` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_after` | 在光标后粘贴寄存器内容 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_and_advance` | 向后粘贴并移到末尾 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_before` | 在光标前粘贴寄存器内容 | `P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_before_and_advance` | 向前粘贴并移到末尾 | `P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_block` | 粘贴时省略块末尾补空格 | `p` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.put_block_before` | 粘贴时省略块末尾补空格 | `P` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.redo` | 重做当前窗格的操作 | `Ctrl+R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.repeat` | 重复上次编辑 | `.` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.repeat_substitution` | 重复上次替换 | `&` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.replace` | 进入替换模式 | `R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.replace_char` | 替换字符 | `r` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.reselect` | 恢复上次选区 | `v` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.back` | 定位相邻屏幕 | `^` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.bottom` | 将光标行滚到底部 | `b` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.bottom_nonblank` | 定位到首个非空白字符 | `-` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.center` | 将光标行滚到中间 | `z` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.center_nonblank` | 定位到首个非空白字符 | `.` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.column_end` | 对齐光标列 | `e` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.column_start` | 对齐光标列 | `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.down` | 视口向下滚动一行 | `Ctrl+E` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.forward` | 定位相邻屏幕 | `+` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.half_down` | 下移半页 | `Ctrl+D` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.half_up` | 上移半页 | `Ctrl+U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.left` | 水平滚动 | `Left` / `h` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.left_half` | 水平滚动 | `H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.page_down` | 下移一页 | `Ctrl+F` / `PageDown` / `Shift+Down` / `Shift+Enter` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.page_up` | 上移一页 | `Ctrl+B` / `PageUp` / `Shift+Up` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.right` | 水平滚动 | `Right` / `l` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.right_half` | 水平滚动 | `L` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.top` | 将光标行滚到顶部 | `t` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.top_nonblank` | 定位到首个非空白字符 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.scroll.up` | 视口向上滚动一行 | `Ctrl+Y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.search_partial` | 向后搜索词片段 | `*` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.search_partial_back` | 向前搜索词片段 | `#` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.search_word` | 搜索当前单词 | `*` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.search_word_back` | 反向搜索当前单词 | `#` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.block` | 进入矩形选择模式 | `Backspace` / `Ctrl+H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.character` | 进入字符选择模式 | `h` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.delete` | 删除选中的文字 | `Backspace` / `Delete` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.down` | 下移 | `Down` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.end` | 行尾 | `End` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.left` | 左移 | `Left` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.line` | 进入整行选择模式 | `H` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.once` | 执行一次可视模式命令 | `Ctrl+O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.right` | 右移 | `Right` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.start` | 行首 | `Home` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.up` | 上移 | `Up` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select.visual` | 从 Select 切换到可视模式 | `Ctrl+G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.select_register` | 选择寄存器 | `"` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.block` | 按块选择或限定操作范围 | `Ctrl+V` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.character` | 按字符选择或限定操作范围 | `v` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.decrement_sequence` | 逐行递减选中的数字 | `Ctrl+X` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.increment_sequence` | 逐行递增选中的数字 | `Ctrl+A` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.line` | 按行选择或限定操作范围 | `V` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.lowercase` | 选区转小写 | `u` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.select` | 切换至选择模式 | `Ctrl+G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.switch_corner` | 交换块选区角点 | `O` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.switch_end` | 交换选区首尾 | `o` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.syntax_next` | 选中下一个同级语法节点 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.syntax_previous` | 选中上一个同级语法节点 | `n` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.selection.uppercase` | 选区转大写 | `U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.set_mark` | 设置标记 | `m` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.sleep` | 暂停指定秒数（Ctrl+C 取消） | `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.bad` | 标记正确或错误拼写 | `w` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.bad_session` | 标记正确或错误拼写 | `W` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.good` | 标记正确或错误拼写 | `g` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.good_session` | 标记正确或错误拼写 | `G` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.suggestions` | 拼写建议 | `=` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.spell.undo` | 移除拼写标记 | `u` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.substitute` | 删除字符并插入 | `s` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.substitute_all` | 在全文重复替换 | `&` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.tab.next` | 下一个或指定标签 | `t` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.tab.previous` | 上一个标签 | `T` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.tab.recent` | 上次访问的标签 | `Ctrl+I` / `Tab` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.toggle_case` | 切换大小写 | `~` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.undo` | 撤销当前窗格的操作 | `u` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.undo_line` | 撤销当前行修改 | `U` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.utf8_info` | 显示字符的 UTF-8 字节 | `8` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.virtual_replace` | 进入虚拟替换 | `R` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.virtual_replace_char` | 替换显示单元 | `r` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.yank_line` | 复制整行 | — | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |
| `panel.vim.yank_tail` | 复制至行尾 | `Y` | — | 项目 · 中风险 · 连按 · 条件撤销 `document` | 用户 · `edit.vim` |

## picker

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `picker.accept` | 打开或选定路径 | `Enter` | `path` 文本 | 文件选择 · 中风险 | 用户、宏、组合命令 · `picker.accept` · `file.open` |
| `picker.back` | 退出文件预览 | `Escape` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.back` |
| `picker.cancel` | 取消选择器输入 | `Escape` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.cancel` |
| `picker.clear_marks` | 清除选择器标记 | — | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.clear_marks` |
| `picker.close` | 清除查询或关闭文件选择器 | `Escape` | `all` 布尔 = `false` | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.close` |
| `picker.commit` | 向文件选择器提交文本 | — | `text` 必填 文本，`paste` 布尔 = `false` | 文件选择 · 中风险 | 用户 · `edit.input` |
| `picker.confirm` | 确认选择器输入 | `Enter` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.confirm` |
| `picker.edge` | 移到文件列表首尾 | — | `to` `first` / `last` = `"first"` | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.edge` |
| `picker.first` | 选中首项 | `Home` / `g g` | → `picker.edge` `{"to":"first"}` | 别名 | 同主命令 |
| `picker.last` | 选中末项 | `End` / `G` | → `picker.edge` `{"to":"last"}` | 别名 | 同主命令 |
| `picker.enter` | 进入目录或预览文件 | `Right` / `l` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.enter` |
| `picker.external` | 使用系统应用打开文件 | `O` | — | 文件选择 · 高风险 | 用户、宏、组合命令 · `picker.external` |
| `picker.filter` | 按名称筛选文件 | `f` | `text` 文本 | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.filter` |
| `picker.jump` | 跳到指定路径 | `g Space` | `path` 文本 | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.jump` |
| `picker.location` | 跳到常用目录 | — | `to` `home` / `downloads` = `"home"` | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.location` |
| `picker.home` | 跳到主目录 | `g h` | → `picker.location` `{"to":"home"}` | 别名 | 同主命令 |
| `picker.downloads` | 跳到下载目录 | `g d` | → `picker.location` `{"to":"downloads"}` | 别名 | 同主命令 |
| `picker.mark` | 切换文件标记 | `s` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.mark` |
| `picker.move` | 移动文件列表选择 | — | `to` `down` / `up` = `"down"`，`count` 非负整数 = `1` | 文件选择 · 低风险 · 连按 | 用户、宏、组合命令 · `picker.move` |
| `picker.down` | 选择下一个文件 | `Down` / `j` | → `picker.move` `{"to":"down"}` | 别名 | 同主命令 |
| `picker.up` | 选择上一个文件 | `Up` / `k` | → `picker.move` `{"to":"up"}` | 别名 | 同主命令 |
| `picker.open` | 打开文件选择器 | `<Leader> E` | `path` 文本 | 全局 · 低风险 | 用户、宏、组合命令 · `picker.open` |
| `picker.open_fold` | 展开文件预览中的折叠 | — | `line` 必填 非负整数 | 文件选择 · 低风险 | 用户 · `edit.navigate` |
| `picker.parent` | 进入上级目录 | `Left` / `h` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.parent` |
| `picker.paste_text` | 粘贴到选择器输入框 | `Ctrl+V` | — | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.paste_text` · `clipboard.read` |
| `picker.preview_action` | 执行文件选择器预览操作 | — | `action` 必填 文本 | 文件选择 · 低风险 | 用户、组合命令、宏 · `picker.preview_action` |
| `picker.repeat_search` | 重复文件名搜索 | — | `to` `next` / `previous` = `"next"` | 文件选择 · 低风险 · 连按 | 用户、宏、组合命令 · `picker.repeat_search` |
| `picker.next` | 下一个匹配文件 | `n` | → `picker.repeat_search` `{"to":"next"}` | 别名 | 同主命令 |
| `picker.previous` | 上一个匹配文件 | `N` | → `picker.repeat_search` `{"to":"previous"}` | 别名 | 同主命令 |
| `picker.scroll` | 滚动列表或预览 | — | `to` `preview` / `list` = `"preview"`，`rows` 整数 = `5` | 文件选择 · 低风险 · 连按 | 用户、宏、组合命令 · `picker.scroll` |
| `picker.scroll_preview` | 向下滚动预览 | `J` | → `picker.scroll` `{"to":"preview"}` | 别名 | 同主命令 |
| `picker.scroll_list` | 滚动文件列表 | — | → `picker.scroll` `{"to":"list"}` | 别名 | 同主命令 |
| `picker.scroll_up` | 向上滚动预览 | `K` | → `picker.scroll` `{"rows":-5}` | 别名 | 同主命令 |
| `picker.scroll_editor` | 滚动只读文件预览 | — | `rows` 整数 = `0`，`columns` 整数 = `0` | 文件选择 · 低风险 · 连按 | 用户、宏、组合命令 · `picker.scroll_editor` |
| `picker.search` | 搜索文件名 | `/` | `text` 文本 | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.search` |
| `picker.select` | 选择文件列表行 | — | `row` 必填 非负整数，`parent` 布尔 = `false` | 文件选择 · 低风险 | 用户、宏、组合命令 · `picker.select` |
| `picker.select_range` | 选择文件预览中的文本 | — | `cursor` 必填 非负整数，`anchor` 非负整数 | 文件选择 · 低风险 | 用户 · `edit.navigate` |
| `picker.text` | 编辑文件选择器中的文本 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 文件选择 · 低风险 · 连按 | 用户 · `picker.text` |
| `picker.vim` | 在只读文件预览中执行 Vim 操作 | [按操作查找](#vim-操作参数) | `operation` 必填 [Vim 操作](#vim-操作参数) | 文件选择 · 中风险 · 连按 | 用户 · `edit.vim` |
| `picker.wait` | 暂停文件预览中的 Vim 输入 | — | `millis` 必填 非负整数，`hide_caret` 布尔 = `false` | 文件选择 · 低风险 | 用户 · `edit.vim` |

## plugins

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `plugins.accept_review` | 继续插件操作确认 | `Enter` | — | 全局 · 中风险 | 用户 · `plugins.accept_review` |
| `plugins.activate` | 执行选中的插件项 | `Ctrl+Y` / `Enter` / `Tab` | — | 全局 · 中风险 | 用户 · `plugins.activate` |
| `plugins.apply` | 应用 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.apply` |
| `plugins.apply_edits` | 应用全部文本修改 | — | — | 全局 · 中风险 · 可撤销 `document` | 用户 · `plugins.apply_edits` |
| `plugins.apply_files` | 确认文件操作 | — | — | 全局 · 高风险 · 不可撤销 | 用户 · `plugins.apply_files` |
| `plugins.back` | 返回上一级插件页 | `q` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.back` |
| `plugins.build_development` | 立即构建并重新加载 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.build_development` |
| `plugins.cancel_input` | 取消插件输入 | `Escape` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.cancel_input` |
| `plugins.cancel_install` | 取消插件操作 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.cancel_install` |
| `plugins.cancel_review` | 取消插件操作 | `Escape` / `q` | — | 全局 · 中风险 | 用户 · `plugins.cancel_review` |
| `plugins.choose_directory` | 为插件选择目录 | — | — | 项目 · 内部 · 中风险 · 返回JSON | 后台 · `plugins.choose_directory` |
| `plugins.choose_formatter` | 为当前扩展名设置格式化工具 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.choose_formatter` |
| `plugins.choose_zip` | 本地 &amp;ZIP 安装 | `Z` / `z` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.choose_zip` |
| `plugins.clean_local_data` | 清除选中的本机数据 | — | — | 全局 · 高风险 · 不可撤销 | 用户 · `plugins.clean_local_data` |
| `plugins.close_document` | 返回插件包审阅 | `3` / `Enter` / `Escape` / `q` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.close_document` |
| `plugins.close_tab` | 关闭插件列表页 | — | `index` 必填 非负整数 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.close_tab` |
| `plugins.commands` | 命令(&amp;C) | `C` / `c` | `namespace` 文本 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.commands` |
| `plugins.convert_setting` | 将所选设置迁移至草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.convert_setting` |
| `plugins.delete_credential` | 删除已保存的凭据 | — | — | 全局 · 高风险 · 不可撤销 | 用户 · `plugins.delete_credential` |
| `plugins.detail` | 选择插件详情页 | `1` / `3` `{"index":0}`，`2` / `4` `{"index":1}`，`3` / `5` `{"index":2}`，`4` / `6` `{"index":3}` | `index` 必填 非负整数 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.detail` |
| `plugins.development` | 输入插件开发目录 | `b` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.development` |
| `plugins.disable` | 禁用(&amp;D) | `D` / `d` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.disable` |
| `plugins.discard` | 放弃未保存的插件输入并关闭 | — | — | 全局 · 高风险 · 不可撤销 | 用户 · `plugins.discard` |
| `plugins.edit_rule` | 保存插件启用规则到草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.edit_rule` |
| `plugins.edit_setting` | 保存插件设置到草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.edit_setting` |
| `plugins.edit_source` | 设置插件源码目录 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.edit_source` |
| `plugins.enable` | 启用(&amp;E) | `E` / `e` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.enable` |
| `plugins.escape` | 清除插件筛选或返回 | `Ctrl+E` / `Escape` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.escape` |
| `plugins.export_draft` | 导出输入并关闭 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.export_draft` |
| `plugins.filter` | 筛选插件 | `/` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.filter` |
| `plugins.finish_input` | 确认插件输入 | `Enter` | — | 全局 · 中风险 | 用户 · `plugins.finish_input` |
| `plugins.help` | 开关插件管理帮助 | `?` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.help` |
| `plugins.inspect_development` | 审查本地开发构建 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.inspect_development` |
| `plugins.install` | 安装(&amp;I) | `I` / `i` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.install` |
| `plugins.keep_local_config` | 保留我的草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.keep_local_config` |
| `plugins.move` | 移动插件条目选择 | `Home` `{"to":"first"}`，`End` `{"to":"last"}`，`Ctrl+N` / `Down` / `j` `{"to":"next"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Ctrl+P` / `Up` / `k` `{"to":"previous"}` | `to` `next` / `previous` / `first` / `last` / `page_up` / `page_down` = `"next"` | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `plugins.move` |
| `plugins.open_manager` | 打开插件管理器 | `<Leader> P` / `\ P` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.open_manager` |
| `plugins.paste` | 粘贴到插件输入框 | `Ctrl+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `plugins.paste` · `clipboard.read` |
| `plugins.place_caret` | 定位插件输入光标 | — | `byte` 必填 非负整数，`extend` 布尔 = `false` | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.place_caret` |
| `plugins.reinstall` | 安装 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.reinstall` |
| `plugins.reload_development` | 重新加载本机构建 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.reload_development` |
| `plugins.restore_values` | 将之前的值恢复为草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.restore_values` |
| `plugins.resume` | 恢复插件 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.resume` |
| `plugins.retry` | 重试(&amp;R) | `R` / `r` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.retry` |
| `plugins.retry_draft` | 重试保存 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.retry_draft` |
| `plugins.retry_settings` | 重试设置 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.retry_settings` |
| `plugins.retry_tool` | 重试 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.retry_tool` |
| `plugins.review_document` | 查看插件包说明 | `3` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.review_document` |
| `plugins.review_next` | 下一页审阅 | `Right` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.review_next` |
| `plugins.review_operations` | 读取操作结果 | — | — | 全局 · 低风险 | 用户 · `plugins.review_operations` |
| `plugins.review_previous` | 上一页审阅 | `Left` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.review_previous` |
| `plugins.sample_runtime` | 切换运行时详细采样 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.sample_runtime` |
| `plugins.select` | 选择插件管理器中的项目 | — | `pane` 必填 `source` / `detail` / `list`，`index` 必填 非负整数 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.select` |
| `plugins.settings` | 设置(&amp;S) | `S` / `s` | `namespace` 文本 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.settings` |
| `plugins.source` | 选择插件来源 | `1` `{"index":0}`，`2` `{"index":1}` | `index` 必填 非负整数 | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.source` |
| `plugins.text` | 编辑插件输入框 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `plugins.text` |
| `plugins.toggle_build` | 切换插件自动构建 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.toggle_build` |
| `plugins.toggle_format_on_save` | 切换保存时格式化 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.toggle_format_on_save` |
| `plugins.toggle_pane` | 切换插件列表和详情 | `Tab` | — | 全局 · 低风险 | 用户、宏、组合命令 · `plugins.toggle_pane` |
| `plugins.toggle_save_check` | 切换此保存检查 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.toggle_save_check` |
| `plugins.uninstall` | 卸载(&amp;U) | `U` / `u` | `namespace` 文本 | 全局 · 高风险 · 不可撤销 | 用户 · `plugins.uninstall` |
| `plugins.update` | 更新(&amp;U) | `U` / `u` | `namespace` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.update` |
| `plugins.update_credential` | 应用凭据 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.update_credential` |
| `plugins.use_external_config` | 将外部版本用作草稿 | — | — | 全局 · 中风险 · 不可撤销 | 用户 · `plugins.use_external_config` |

## preview

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `preview.close` | 关闭预览窗口 | `Ctrl+W Ctrl+Z` / `Ctrl+W z` | — | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `preview.close` |
| `preview.focus` | 聚焦预览窗口 | `Ctrl+W P` | — | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `preview.focus` |
| `preview.open` | 打开文件预览窗 | — | `path` 必填 文本 | 项目 · 中风险 · 可撤销 `layout` | 用户、宏、组合命令 · `preview.open` |
| `preview.open_buffer` | 预览编辑缓冲区 | — | `selector` 文本 = `""`，`command` 受保护的文本（需 `edit.vim`） | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `preview.open` |
| `preview.open_location` | 在预览窗口打开指定位置 | — | `path` 文本，`row` 非负整数 = `0`，`column` 非负整数 = `0` | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `preview.open` |

## project

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `project.cancel_remove` | 取消移除 | `Escape` / `N` / `n` | — | 全局 · 低风险 | 用户 · `project.cancel_remove` |
| `project.close_all` | 关闭所有项目 | — | — | 全局 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `project.close_all` |
| `project.close_tab` | 关闭项目标签 | — | — | 全局 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `project.close_tab` |
| `project.confirm_remove` | 确认从最近项目移除 | `Y` / `y` | — | 全局 · 低风险 | 用户 · `project.confirm_remove` |
| `project.move` | 将当前项目标签向左 / 向右移动一位。按住 Ctrl 和 Alt，按 h 或 k 左移，按 l 或 j 右移。移动后仍选中当前标签。 | `Ctrl+Alt+Home` `{"to":"first"}`，`Ctrl+Alt+End` `{"to":"last"}`，`Ctrl+Alt+J` / `Ctrl+Alt+L` `{"to":"next"}`，`Ctrl+Alt+H` / `Ctrl+Alt+K` `{"to":"previous"}` | `index` 非负整数，`to` `next` / `previous` / `first` / `last` = `"next"` | 全局 · 低风险 · 连按 · 可撤销 `layout` | 用户、宏、组合命令 · `project.move` |
| `project.new_start` | 新建启动页 | `<Leader> p a` / `\ p a` | — | 全局 · 低风险 | 用户、宏、组合命令 · `project.new_start` |
| `project.open` | 打开项目 | `Enter` | `path` 文本 | 全局 · 工作区 · 中风险 | 用户、宏、组合命令、后台 · `project.open` |
| `project.recent` | 最近项目 | `<Leader> p r` / `\ p r` | — | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent` |
| `project.recent_back` | 返回 | `Escape` | — | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent_back` |
| `project.recent_clear` | 清空项目筛选 | `Ctrl+U` | — | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent_clear` |
| `project.recent_close_pane` | 关闭最近项目窗格 | — | `pane` 必填 `list` / `preview` | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent_close_pane` |
| `project.recent_filter` | 筛选 | `/` | `byte` 非负整数，`extend` 布尔 = `false` | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent_filter` |
| `project.recent_move` | 浏览最近项目 | — | `to` `up` / `down` / `page_up` / `page_down` = `"down"`，`count` 非负整数 | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `project.recent_move` |
| `project.recent_up` | 上一个最近项目 | `Ctrl+K` / `Up` / `k` | → `project.recent_move` `{"to":"up"}` | 别名 | 同主命令 |
| `project.recent_down` | 下一个最近项目 | `Ctrl+J` / `Down` / `j` | → `project.recent_move` `{"to":"down"}` | 别名 | 同主命令 |
| `project.recent_page_up` | 最近项目向上翻页 | `PageUp` | → `project.recent_move` `{"to":"page_up"}` | 别名 | 同主命令 |
| `project.recent_page_down` | 最近项目向下翻页 | `PageDown` | → `project.recent_move` `{"to":"page_down"}` | 别名 | 同主命令 |
| `project.recent_scroll_preview` | 滚动最近项目预览 | — | `rows` 整数 = `1` | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `project.recent_scroll_preview` |
| `project.recent_select` | 选择最近项目 | — | `index` 必填 非负整数 | 全局 · 低风险 | 用户、宏、组合命令 · `project.recent_select` |
| `project.recent_text` | 编辑最近项目筛选条件 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `project.recent_text` |
| `project.remove_recent` | 从最近项目中移除？ | `d` | `path` 文本 | 全局 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `project.remove_recent` |
| `project.select` | 切换到上一个 / 下一个项目标签。按住 Alt，按 k 向前切换，按 l 或 j 向后切换。标签顺序保持不变。 | `Alt+J` / `Alt+L` `{"to":"next"}`，`Alt+K` `{"to":"previous"}` | `index` 非负整数，`to` `next` / `previous` / `first` / `last` = `"next"` | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `project.select` |

## prompt

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `prompt.cancel` | 取消命令提示 | `Escape` / `N` / `n` | — | 全局 · 低风险 | 用户 · `prompt.cancel` |
| `prompt.confirm` | 提交参数或批准已审阅的命令 | `Enter` / `Y` / `y` | — | 全局 · 低风险 | 用户 · `prompt.confirm` |
| `prompt.next_page` | 下一页命令风险说明 | `PageDown` | — | 全局 · 低风险 | 用户 · `prompt.next_page` |
| `prompt.paste` | 粘贴到命令参数 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+Shift+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `prompt.paste` · `clipboard.read` |
| `prompt.previous_page` | 上一页命令风险说明 | `PageUp` | — | 全局 · 低风险 | 用户 · `prompt.previous_page` |
| `prompt.text` | 编辑命令参数 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `prompt.text` |

## recovery

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `recovery.checkpoint` | 保存草稿检查点 | — | — | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `recovery.checkpoint` |
| `recovery.list` | 列出草稿检查点 | — | — | 文档 · 低风险 · 返回列表〈文本〉 | 用户、宏、组合命令 · `recovery.list` |
| `recovery.restore` | 恢复草稿 | — | `path` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `recovery.restore` |

## results

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `results.close` | 关闭结果列表 | `q` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `results.close` |
| `results.filter` | 筛选当前结果列表 | — | `location` 布尔 = `false`，`pattern` 必填 文本，`inverted` 布尔 = `false` | 文档 · 低风险 | 用户、宏、组合命令 · `results.filter` |
| `results.open` | 打开选中结果 | `Enter` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `results.open` |
| `results.quickfix` | 浏览 Quickfix 或位置列表 | — | `location` 布尔 = `false`，`action` 必填 `open` / `close` / `window` / `current` / `current_line` / `next` / `previous` / `next_file` / `previous_file` / `next_visible` / `previous_visible` / `first` / `last` / `list` / `list_next` / `older` / `newer` / `history`，`count` 非负整数，`from` 整数，`to` 整数 | 文档 · 低风险 | 用户、宏、组合命令 · `results.quickfix` |
| `results.search` | 搜索结果列表 | `<Leader> s D` / `\ s D` `{"list":"buffer"}`，`<Leader> s l` / `\ s l` `{"list":"location"}`，`<Leader> s d` / `\ s d` `{"list":"project"}`，`<Leader> s q` / `\ s q` `{"list":"quickfix"}` | `list` 必填 `project` / `buffer` / `quickfix` / `location` | 文档 · 低风险 | 用户、宏、组合命令 · `results.search` |
| `results.toggle` | 开关结果列表 | `<Leader> x X` / `\ x X` `{"list":"buffer"}`，`<Leader> x L` / `<Leader> x l` / `\ x L` / `\ x l` `{"list":"location"}`，`<Leader> x x` / `\ x x` `{"list":"project"}`，`<Leader> x Q` / `<Leader> x q` / `\ x Q` / `\ x q` `{"list":"quickfix"}` | `list` 必填 `project` / `buffer` / `quickfix` / `location` | 文档 · 低风险 | 用户、宏、组合命令 · `results.toggle` |

## search

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `search.close` | 关闭查找 | `Escape` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `search.next` | 查找下一个 | `Enter` / `F3` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `search.open` | 查找文本 | `/` / `Ctrl+F` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |
| `search.previous` | 查找上一个 | `Shift+Enter` / `Shift+F3` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.navigate` |

## sequence

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `sequence.back` | 返回上级按键组 | `Backspace` | — | 全局 · 低风险 | 用户、宏、组合命令 · `sequence.back` |
| `sequence.cancel` | 取消按键序列 | `Escape` | — | 全局 · 低风险 | 用户、宏、组合命令 · `sequence.cancel` |
| `sequence.page_down` | 下一页按键提示 | `PageDown` | — | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `sequence.page_down` |
| `sequence.page_up` | 上一页按键提示 | `PageUp` | — | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `sequence.page_up` |

## session

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `session.restore` | 恢复会话布局 | — | `path` 文本 = `"Session.vim"` | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `session.restore` |
| `session.save` | 保存会话布局 | — | `path` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `session.save` |

## settings

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `settings.accept_cleanup` | 确认已预览的历史清理 | `Alt+Shift+Y` / `Alt+Y` / `Y` / `y` | — | 全局 · 中风险 · 不可撤销 | 用户 · `settings.edit` · `settings.write` |
| `settings.apply` | 应用当前设置页 | `A` / `a` | — | 全局 · 中风险 · 不可撤销 | 用户 · `settings.edit` · `settings.write` |
| `settings.browse_executable` | 浏览可执行文件 | `B` / `b` | `index` 非负整数 | 全局 · 中风险 | 用户 · `settings.edit` · `settings.executable` |
| `settings.cancel` | 取消并还原已应用的设置 | `C` / `Escape` / `c` | — | 全局 · 工作区 · 中风险 · 不可撤销 | 用户、后台 · `settings.edit` · `settings.write` |
| `settings.choose` | 选择设置选项 | `Space` | `index` 非负整数 | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.code` | 编辑设置代码行 | `Tab` `{"action":"indent","extend":false}`，`Enter` `{"action":"newline","extend":false}`，`Down` `{"action":"next","extend":false}`，`Shift+Down` `{"action":"next","extend":true}`，`PageDown` `{"action":"page_down","extend":false}`，`Shift+PageDown` `{"action":"page_down","extend":true}`，`PageUp` `{"action":"page_up","extend":false}`，`Shift+PageUp` `{"action":"page_up","extend":true}`，`Up` `{"action":"previous","extend":false}`，`Shift+Up` `{"action":"previous","extend":true}` | `action` 必填 `newline` / `indent` / `next` / `previous` / `page_up` / `page_down`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |
| `settings.collapse` | 折叠分支或前往上级 | `Left` / `h` | — | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |
| `settings.confirm` | 保存并关闭设置 | `O` / `o` | — | 全局 · 工作区 · 中风险 · 不可撤销 | 用户、后台 · `settings.edit` · `settings.write` |
| `settings.copy` | 复制设置选区 | `Ctrl+C` / `Meta+C` | — | 全局 · 中风险 | 用户 · `settings.edit` · `clipboard.write` |
| `settings.cut` | 剪切设置选区 | `Ctrl+X` / `Meta+X` | — | 全局 · 中风险 | 用户 · `settings.edit` · `clipboard.write` |
| `settings.detect_executable` | 识别本机程序 | `F` / `f` | `index` 非负整数 | 全局 · 中风险 | 用户 · `settings.edit` · `settings.executable` |
| `settings.discard_edit` | 取消字段编辑 | `Escape` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.dismiss_cleanup` | 取消历史清理 | `Alt+C` / `Alt+Shift+C` / `C` / `Enter` / `Escape` / `c` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.edit` | 编辑选中的设置 | `Enter` / `Space` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.expand` | 展开分支或进入表单 | `Right` / `l` | — | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |
| `settings.finish_edit` | 完成设置编辑 | `Ctrl+Enter` / `Enter` / `Meta+Enter` / `Tab` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.move` | 移动设置选中项 | `Home` `{"to":"first"}`，`End` `{"to":"last"}`，`Down` / `j` `{"to":"next"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"previous"}` | `to` 必填 `next` / `previous` / `first` / `last` / `page_up` / `page_down` | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |
| `settings.open` | 设置 | `<Leader> ,` / `\ ,` | `page` 文本 | 全局 · 低风险 | 用户、宏、组合命令 · `settings.open` |
| `settings.paste` | 粘贴到设置字段 | `Ctrl+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `settings.edit` · `clipboard.read` |
| `settings.place_caret` | 定位设置光标 | — | `index` 必填 非负整数，`line` 非负整数，`column` 必填 数值 | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.reset` | 恢复当前页默认值 | `D` / `d` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.restore` | 还原当前设置页 | `R` / `r` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.scroll` | 滚动设置区域 | — | `region` 必填 `tree` / `form` / `code` / `selector`，`rows` 必填 数值 | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |
| `settings.select_field` | 选择设置字段 | — | `index` 必填 非负整数，`edit` 布尔 = `false` | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.select_node` | 选择设置分类 | — | `index` 必填 非负整数 | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.set_divider` | 设置导航树宽度 | — | `width` 必填 非负整数 | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.shortcuts` | 转到快捷键管理 | `S` / `s` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.switch_pane` | 切换设置分栏 | `Tab` | — | 全局 · 低风险 | 用户 · `settings.edit` |
| `settings.text` | 编辑设置字段 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `settings.edit` |

## shell

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `shell.filter` | 用 Shell 命令过滤行 | — | `command` 必填 文本，`output` `interactive` / `script` / `silent` / `silent_errors` = `"interactive"`，`start` 必填 非负整数，`end` 必填 非负整数，`keep_marks` 布尔，`lock_marks` 布尔，`keep_jumps` 布尔 | 焦点 · 高风险 · 条件撤销 `document` | 用户、宏、组合命令 · `shell.filter` · `edit.vim` |
| `shell.run` | 执行 Shell 命令 | — | `command` 必填 文本，`output` `interactive` / `script` / `silent` / `silent_errors` = `"interactive"` | 焦点 · 高风险 · 不可撤销 | 用户、宏、组合命令 · `shell.run` |

## shortcuts

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `shortcuts.apply_filter` | 确认快捷键筛选 | `Enter` | — | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.backspace` | 删除筛选末字 | `Backspace` | — | 全局 · 低风险 · 连按 | 用户 · `shortcuts.control` |
| `shortcuts.cancel_filter` | 清空快捷键筛选 | `Escape` | — | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.close` | 关闭快捷键帮助 | `q` | — | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.count` | 输入帮助列表次数 | `0` `{"digit":0}`，`1` `{"digit":1}`，`2` `{"digit":2}`，`3` `{"digit":3}`，`4` `{"digit":4}`，`5` `{"digit":5}`，`6` `{"digit":6}`，`7` `{"digit":7}`，`8` `{"digit":8}`，`9` `{"digit":9}` | `digit` 必填 非负整数 | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.filter` | 筛选快捷键 | `/` | — | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.move` | 移动帮助列表选中项 | `g g` `{"to":"first"}`，`G` `{"to":"last"}`，`Down` / `j` `{"to":"next"}`，`PageDown` `{"to":"page_down"}`，`PageUp` `{"to":"page_up"}`，`Up` / `k` `{"to":"previous"}` | `to` `next` / `previous` / `page_down` / `page_up` / `first` / `last` = `"next"` | 全局 · 低风险 · 连按 | 用户 · `shortcuts.control` |
| `shortcuts.open` | 查看快捷键 | `<Leader> ?` / `\ ?` | — | 全局 · 低风险 | 用户、宏、组合命令 · `shortcuts.open` |
| `shortcuts.paste` | 粘贴快捷键筛选 | `Ctrl+V` / `Meta+V` | — | 全局 · 中风险 | 用户 · `shortcuts.control` · `clipboard.read` |
| `shortcuts.repeat_search` | 转到快捷键匹配项 | `n` `{"backward":false}`，`N` `{"backward":true}` | `backward` 布尔 = `false` | 全局 · 低风险 · 连按 | 用户 · `shortcuts.control` |
| `shortcuts.scroll` | 滚动快捷键帮助 | — | `rows` 必填 整数 | 全局 · 低风险 · 连按 | 用户 · `shortcuts.control` |
| `shortcuts.select` | 选择快捷键行 | — | `row` 必填 非负整数，`top` 非负整数 | 全局 · 低风险 | 用户 · `shortcuts.control` |
| `shortcuts.select_scope` | 切换快捷键帮助页 | `Ctrl+L` / `Ctrl+Right` `{"scope":"next"}`，`Ctrl+H` / `Ctrl+Left` `{"scope":"previous"}` | `scope` `previous` / `next` / `vim` / `window` / `global` = `"next"` | 全局 · 低风险 | 用户 · `shortcuts.control` |

## start

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `start.activate` | 执行启动页操作 | `Enter`，`C` / `c` `{"action":"config"}`，`O` / `o` `{"action":"open"}`，`P` / `p` `{"action":"projects"}`，`Q` / `q` `{"action":"quit"}` | `action` `projects` / `open` / `config` / `quit` | 全局 · 中风险 | 用户、宏、组合命令 · `start.activate` |
| `start.move` | 移动启动页选中项 | `Down` / `j` `{"to":"next"}`，`Up` / `k` `{"to":"previous"}` | `to` `next` / `previous` = `"next"` | 全局 · 低风险 · 连按 | 用户、宏、组合命令 · `start.move` |

## surface

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `surface.activate` | 激活插件画布按钮 | — | — | 项目 · 中风险 | 用户 · `surface.activate` |
| `surface.close` | 关闭插件视图 | `Escape` | — | 项目 · 低风险 | 用户 · `surface.close` |
| `surface.paste` | 粘贴到插件输入 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+Shift+V` / `Meta+V` | — | 项目 · 中风险 | 用户 · `surface.paste` · `clipboard.read` |
| `surface.place` | 定位插件输入框光标或扩展选区 | — | `cursor` 必填 非负整数，`extend` 布尔 = `false` | 项目 · 低风险 | 用户 · `surface.text` |
| `surface.release_focus` | 移出画布键盘焦点 | `Escape` | — | 项目 · 低风险 | 用户 · `surface.release_focus` |
| `surface.submit` | 提交插件输入 | `Enter` | — | 项目 · 中风险 | 用户 · `surface.submit` |
| `surface.text` | 编辑插件输入 | `Backspace` `{"action":"backspace","extend":false}`，`Shift+Backspace` `{"action":"backspace","extend":true}`，`Delete` `{"action":"delete","extend":false}`，`Shift+Delete` `{"action":"delete","extend":true}`，`End` `{"action":"end","extend":false}`，`Shift+End` `{"action":"end","extend":true}`，`Home` `{"action":"home","extend":false}`，`Shift+Home` `{"action":"home","extend":true}`，`Left` `{"action":"left","extend":false}`，`Shift+Left` `{"action":"left","extend":true}`，`Right` `{"action":"right","extend":false}`，`Shift+Right` `{"action":"right","extend":true}`，`Ctrl+A` / `Meta+A` `{"action":"select_all","extend":false}` | `action` 必填 `left` / `right` / `home` / `end` / `backspace` / `delete` / `select_all`，`extend` 布尔 = `false` | 项目 · 低风险 · 连按 | 用户 · `surface.text` |

## system

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `system.open_external` | 用系统默认程序打开 | — | `target` 必填 文本 | 文档 · 高风险 · 不可撤销 | 用户、宏、组合命令 · `system.open_external` |

## tabpage

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `tabpage.close` | 关闭当前标签页 | `<Leader> Tab d` / `\ Tab d` | — | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `tabpage.close` |
| `tabpage.list` | 列出标签页 | — | — | 项目 · 低风险 | 用户、宏、组合命令 · `tabpage.list` |
| `tabpage.move` | 移动标签页 | — | `index` 必填 非负整数 | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `tabpage.move` |
| `tabpage.navigate` | 切换项目内页面 | `Ctrl+Tab` / `Ctrl+W Ctrl+G Ctrl+Tab` / `Ctrl+W Ctrl+G Tab` / `Ctrl+W g Ctrl+Tab` / `Ctrl+W g Tab` / `g Ctrl+I` / `g Tab` `{"direction":"last_used"}`，`Ctrl+W Ctrl+G Ctrl+T` / `Ctrl+W Ctrl+G t` / `Ctrl+W g Ctrl+T` / `Ctrl+W g t` / `g t` `{"direction":"next"}`，`Ctrl+W Ctrl+G T` / `Ctrl+W g T` / `g T` `{"direction":"previous"}` | `count` 非负整数，`direction` `next` / `previous` / `last_used` / `first` / `last` = `"next"` | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `tabpage.navigate` |
| `tabpage.new` | 新建标签页 | `<Leader> Tab Tab` / `\ Tab Tab` | `path` 文本 | 项目 · 中风险 · 可撤销 `layout` | 用户、宏、组合命令 · `tabpage.new` |
| `tabpage.only` | 关闭其他标签页 | — | — | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `tabpage.only` |
| `tabpage.open_file` | 在新标签页打开文件 | `Ctrl+W Ctrl+G Ctrl+F` / `Ctrl+W Ctrl+G f` / `Ctrl+W g Ctrl+F` / `Ctrl+W g f` `{"source":"cursor"}`，`Ctrl+W Ctrl+G F` / `Ctrl+W g F` `{"source":"cursor_line"}` | `source` `cursor` / `cursor_line` = `"cursor"` | 项目 · 中风险 | 用户、宏、组合命令 · `tabpage.open_file` |
| `tabpage.select` | 切换到标签页 | — | `index` 必填 非负整数 | 项目 · 低风险 | 用户、宏、组合命令 · `tabpage.select` |

## terminal

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `terminal.close` | 关闭已退出的终端 | `Enter` | — | 项目 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.close` |
| `terminal.copy` | 复制终端文字 | `y` `{"action":"copy"}`，`Y` `{"action":"to_end"}` | `action` `copy` / `to_end` = `"copy"`，`count` 非负整数 | 项目 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.copy` |
| `terminal.input` | 终端输入 | `A` / `I` / `a` / `i` | — | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.input` |
| `terminal.move` | 移动终端回看光标 | `B` `{"action":"back_token"}`，`g E` `{"action":"back_token_end"}`，`b` `{"action":"back_word"}`，`g e` `{"action":"back_word_end"}`，`%` `{"action":"bracket"}`，`Ctrl+N` / `Down` / `j` `{"action":"down"}`，`g g` `{"action":"first"}`，`^` `{"action":"first_text"}`，`H` `{"action":"high"}`，`G` `{"action":"last"}`，`Backspace` / `Left` / `h` `{"action":"left"}`，`$` / `End` `{"action":"line_end"}`，`0` / `Home` `{"action":"line_start"}`，`L` `{"action":"low"}`，`M` `{"action":"middle"}`，`}` `{"action":"paragraph_down"}`，`{` `{"action":"paragraph_up"}`，`Right` / `l` `{"action":"right"}`，`W` `{"action":"token"}`，`E` `{"action":"token_end"}`，`Ctrl+P` / `Up` / `k` `{"action":"up"}`，`w` `{"action":"word"}`，`e` `{"action":"word_end"}` | `action` `left` / `down` / `up` / `right` / `first` / `last` / `line_start` / `line_end` / `first_text` / `word` / `back_word` / `word_end` / `back_word_end` / `token` / `back_token` / `token_end` / `back_token_end` / `high` / `middle` / `low` / `bracket` / `paragraph_up` / `paragraph_down` = `"left"`，`count` 非负整数 | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `terminal.move` |
| `terminal.once` | 执行一条普通命令后恢复终端输入 | `Ctrl+\ Ctrl+O` | — | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.once` |
| `terminal.open` | 在当前目录打开终端 | — | — | 项目 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.open` |
| `terminal.open_ex` | 打开 Ex 命令行 | `:` | — | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.open_ex` · `edit.vim` |
| `terminal.open_in` | 在选中目录打开终端 | — | `source` `explorer` = `"explorer"`，`root` 布尔 = `false` | 项目 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.open_in` |
| `terminal.paste` | 粘贴到终端 | `Ctrl+Shift+V` | — | 项目 · 中风险 · 不可撤销 | 用户 · `terminal.paste` |
| `terminal.place_cursor` | 定位终端回看光标 | — | `column` 必填 非负整数，`row` 必填 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `terminal.place_cursor` |
| `terminal.review` | 切回终端普通模式 | `Ctrl+\ Ctrl+N` / `Escape` | — | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.review` |
| `terminal.run` | 在终端运行外部命令 | — | `program` 必填 受保护的文本（需 `shell.run`） | 文档 · 高风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.open` · `shell.run` |
| `terminal.scroll` | 滚动终端回看区域 | `Ctrl+D` `{"action":"half_down"}`，`Ctrl+U` `{"action":"half_up"}`，`Ctrl+E` `{"action":"line_down"}`，`Ctrl+Y` `{"action":"line_up"}`，`Ctrl+F` / `PageDown` `{"action":"page_down"}`，`Ctrl+B` / `PageUp` `{"action":"page_up"}` | `action` `page_up` / `page_down` / `half_up` / `half_down` / `line_up` / `line_down` = `"page_up"`，`count` 非负整数 | 项目 · 低风险 · 连按 | 用户、宏、组合命令 · `terminal.scroll` |
| `terminal.search` | 搜索终端输出 | `F` `{"action":"back_find"}`，`T` `{"action":"back_until"}`，`#` `{"action":"back_word"}`，`?` `{"action":"backward"}`，`f` `{"action":"find"}`，`/` `{"action":"forward"}`，`n` `{"action":"next"}`，`N` `{"action":"previous"}`，`;` `{"action":"repeat"}`，`,` `{"action":"reverse"}`，`t` `{"action":"until"}`，`*` `{"action":"word"}` | `action` `forward` / `backward` / `next` / `previous` / `word` / `back_word` / `find` / `back_find` / `until` / `back_until` / `repeat` / `reverse` = `"forward"`，`count` 非负整数 | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.search` |
| `terminal.select` | 选择终端文字 | `Ctrl+V` `{"action":"block"}`，`v` `{"action":"characters"}`，`Escape` `{"action":"clear"}`，`V` `{"action":"lines"}` | `action` `characters` / `lines` / `block` / `clear` = `"characters"`，`count` 非负整数 | 项目 · 低风险 | 用户、宏、组合命令 · `terminal.select` |
| `terminal.send_escape` | 向终端发送转义字符 | `Ctrl+[` | — | 项目 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `terminal.send_escape` |
| `terminal.toggle_panel` | 打开底部终端，或将焦点移回已打开的终端。终端获得焦点后再按一次即可收起，正在运行的命令会继续执行。 | `Ctrl+/` | — | 项目 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `terminal.toggle_panel` |

## text

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `text.commit` | 输入已上屏文字 | — | `text` 必填 文本，`paste` 布尔 = `false` | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.input` |
| `text.commit_field` | 向当前普通输入框提交文本 | — | `text` 必填 文本 | 全局 · 中风险 | 用户 · `edit.input` |
| `text.paste` | 粘贴剪贴板文本 | `Ctrl+Shift+V` / `Ctrl+V` / `Meta+V` | — | 焦点 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `clipboard.read` · `edit.input` |

## trust

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `trust.manage` | 管理项目信任 | — | — | 全局 · 低风险 | 用户 · `trust.manage` |
| `trust.respond` | 确认范围 | `C` / `Enter` / `Escape` / `c` `{"choice":"close"}`，`Y` / `y` `{"choice":"confirm"}`，`T` / `t` `{"choice":"project"}`，`R` / `r` `{"choice":"restricted"}`，`I` / `i` `{"choice":"review_inherit"}`，`D` / `d` `{"choice":"review_parent"}`，`U` / `u` `{"choice":"review_remove"}` | `choice` 必填 `project` / `restricted` / `review_parent` / `review_remove` / `review_inherit` / `confirm` / `close` | 全局 · 中风险 · 不可撤销 | 用户 · `trust.respond` |

## ui

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `ui.cancel_locale` | 取消语言选择 | `Escape` | — | 全局 · 低风险 | 用户、宏、组合命令 · `ui.language` |
| `ui.language` | 切换界面语言 | `<Leader> L` / `\ L` | — | 全局 · 低风险 | 用户、宏、组合命令 · `ui.language` |
| `ui.select_locale` | 选择界面语言 | `Up` / `k` `{"locale":"en"}`，`Down` / `j` `{"locale":"zh-CN"}` | `locale` 必填 `en` / `zh-CN` | 全局 · 低风险 · 连按 | 用户 · `ui.select_locale` |
| `ui.set_appearance` | 设置界面主题、字体、字号或缩放比例 | — | `option` 必填 `theme` / `font` / `fontsize` / `zoom`，`value` 必填 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `ui.set_appearance` |
| `ui.set_locale` | 应用界面语言 | `Enter` | `locale` `en` / `zh-CN` | 全局 · 中风险 · 不可撤销 | 用户 · `ui.set_locale` |

## update

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `update.check` | 检查更新 | — | `version` 文本 | 全局 · 低风险 | 用户 · `update.check` |
| `update.download` | 下载并验证更新 | — | `version` 文本 | 全局 · 中风险 · 不可撤销 | 用户 · `update.download` |
| `update.restart` | 重启并安装更新 | — | `version` 文本 | 全局 · 高风险 · 不可撤销 | 用户 · `update.restart` |

## vim

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `vim.append` | 在光标后追加 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.append_end` | 在行尾追加 | `A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.first_argument` | 首个文件参数 | `A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.first_buffer` | 首个或指定缓冲区 | `B` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.first_diagnostic` | 首条诊断 | `D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.first_location` | 位置列表首项 | `L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.first_quickfix` | 首条 Quickfix 条目 | `Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.last_argument` | 末尾文件参数 | `A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.last_buffer` | 末尾或指定缓冲区 | `B` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.last_diagnostic` | 末条诊断 | `D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.last_location` | 位置列表末项 | `L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.last_quickfix` | 末条 Quickfix 条目 | `Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_argument` | 下一个文件参数 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_buffer` | 下一个缓冲区 | `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_definition` | 跳转到宏定义 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_diagnostic` | 下一条诊断 | `d` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_error` | 下一条错误 | `e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_file` | 打开光标下的文件 | `f` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_identifier` | 显示标识符匹配项 | `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_identifiers` | 显示标识符匹配项 | `I` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_line` | 在下方插入空行 | `Space` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_location` | 位置列表下一项 | `l` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_location_file` | 位置列表下一个文件 | `Ctrl+L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_put` | 向后粘贴并对齐缩进 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_put_before` | 向前粘贴并对齐缩进 | `P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_quickfix` | 下一条 Quickfix 条目 | `q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_quickfix_file` | Quickfix 下一个文件 | `Ctrl+Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.next_warning` | 下一条警告 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_argument` | 上一个文件参数 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_buffer` | 上一个缓冲区 | `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_definition` | 跳转到宏定义 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_diagnostic` | 上一条诊断 | `d` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_error` | 上一条错误 | `e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_file` | 打开光标下的文件 | `f` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_identifier` | 显示标识符匹配项 | `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_identifiers` | 显示标识符匹配项 | `I` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_line` | 在上方插入空行 | `Space` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_location` | 位置列表上一项 | `l` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_location_file` | 位置列表上一个文件 | `Ctrl+L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_put` | 向前粘贴并对齐缩进 | `P` / `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_quickfix` | 上一条 Quickfix 条目 | `q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_quickfix_file` | Quickfix 上一个文件 | `Ctrl+Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.bracket.previous_warning` | 上一条警告 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.change.next` | 较新的修改位置 | `,` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.change.previous` | 较旧的修改位置 | `;` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.change_line` | 替换整行 | `S` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.change_tail` | 替换至行尾 | `C` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.character_info` | 显示字符码点 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.cancel` | 停止补全 | `Ctrl+Z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.definition` | 从本地包含文件补全宏定义 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.dictionary` | 从词典补全单词 | `Ctrl+K` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.ex` | 补全 Ex 命令和参数 | `Ctrl+Q` / `Ctrl+V` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.files` | 补全文件路径 | `Ctrl+F` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.identifier` | 从本地包含文件补全标识符 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.lines` | 从当前文件补全整行 | `Ctrl+L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.next_word` | 下一补全项 | `Ctrl+N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.plugin` | 补全光标处内容 | `Ctrl+O` / `Ctrl+U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.previous_word` | 上一补全项 | `Ctrl+P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.register` | 从寄存器补全单词 | `Ctrl+R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.scroll_down` | 视口向下滚动一行 | `Ctrl+E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.scroll_up` | 视口向上滚动一行 | `Ctrl+Y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.spelling` | 提供拼写更正候选 | `Ctrl+S` / `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.complete.thesaurus` | 从同义词词库补全 | `Ctrl+T` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.config.export` | 将 Vim 设置导出为脚本 | — | `path` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险），`format` 必填 `vimrc` / `exrc` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.config.export` |
| `vim.config.save` | 保存 Vim 配置 | — | — | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.config.save` |
| `vim.copy_lines` | 复制行到指定行后 | — | `first` 非负整数，`last` 非负整数，`after` 必填 非负整数 | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.decrement` | 减少数字 | `Ctrl+X` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.delete_char` | 删除当前字符或选区 | `Delete` / `x` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.delete_line` | 删除整行 | — | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.delete_previous` | 删除前一字符 | `X` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.delete_tail` | 删除至行尾 | `D` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.digraph` | 输入双字符组合 | `Ctrl+K` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.discard_and_close` | 放弃更改并退出 | `Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.enter_insert` | 进入插入模式 | `Insert` / `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.ex_mode` | 进入连续 Ex 命令模式 | `Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.execute_clipboard` | 执行剪贴板中的 Ex 命令 | — | — | 焦点 · 高风险 · 条件撤销 `document` | 用户、宏 · `clipboard.read` · `edit.vim` · `vim.source` |
| `vim.file_statistics` | 显示缓冲区或选区统计 | `Ctrl+G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.files.recent` | 列出编号标记中的文件 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.files.recent` |
| `vim.fold.close` | 展开或收起折叠 | `c` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.close_all` | 调整折叠层级 | `M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.close_level` | 调整折叠层级 | `m` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.close_recursive` | 展开或收起折叠 | `C` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.create_lines` | 折叠指定行数 | `F` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.delete` | 删除折叠 | `d` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.delete_all` | 删除折叠 | `E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.delete_recursive` | 删除折叠 | `D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.disable` | 控制折叠开关 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.enable` | 控制折叠开关 | `N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.open` | 展开或收起折叠 | `o` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.open_all` | 调整折叠层级 | `R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.open_level` | 调整折叠层级 | `r` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.open_recursive` | 展开或收起折叠 | `O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.reset` | 显示光标行或刷新折叠 | `X` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.reset_reveal` | 显示光标行或刷新折叠 | `x` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.reveal` | 显示光标行或刷新折叠 | `v` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.toggle` | 切换折叠 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.toggle_enabled` | 控制折叠开关 | `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.fold.toggle_recursive` | 切换折叠 | `A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.health` | 查看 Vim 健康检查 | — | `components` 文本 = `""` | 文档 · 低风险 | 用户、宏、组合命令 · `vim.health` |
| `vim.help` | 打开 Vim 帮助 | — | `topic` 文本 = `""` | 文档 · 低风险 | 用户、宏、组合命令 · `vim.help` · `file.open` |
| `vim.help.ex` | 列出可用 Ex 命令 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.help.ex` |
| `vim.help.index` | 生成 Vim 帮助索引 | — | `directory` 文本，`all` 布尔 = `false`，`list_self` 布尔 = `false` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.help.index` |
| `vim.help.intro` | 显示 Vim 简介 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.help.intro` |
| `vim.help.version` | 显示编辑器版本 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.help.version` |
| `vim.help_code` | 帮助示例 | `=` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.history.newer` | 较新的撤销状态 | `+` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.history.older` | 较旧的撤销状态 | `-` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.increment` | 增加数字 | `Ctrl+A` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.info.read` | 读取编号标记 | — | `path` 文本，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.info.read` |
| `vim.info.write` | 写入编号标记 | — | `path` 文本，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.info.write` |
| `vim.insert.backspace` | 删除前一个字素 | `Backspace` / `Ctrl+H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.completion` | 选择补全方式 | `Ctrl+X` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.control` | 选择插入模式控制操作 | `Ctrl+G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.copy_above` | 复制上方字符 | `Ctrl+Y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.copy_below` | 复制下方字符 | `Ctrl+E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.delete` | 删除后一个字素 | `Delete` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.delete_start` | 删除至插入起点 | `Ctrl+U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.delete_word` | 删除前一个词 | `Ctrl+W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.down` | 插入模式下移 | `Down` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.end` | 插入模式行尾 | `End` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.expand` | 展开缩写 | `Ctrl+]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.indent` | 增加缩进 | `Ctrl+T` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.language` | 切换输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.left` | 插入模式左移 | `Left` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.newline` | 插入换行 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.next` | 下一补全项 | `Ctrl+N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.next_row_start` | 移到下一行的初始插入列 | `Ctrl+J` / `Down` / `j` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.once` | 执行一次普通模式命令 | `Ctrl+O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.outdent` | 减少缩进 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.previous` | 上一补全项 | `Ctrl+P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.previous_row_start` | 移到上一行的初始插入列 | `Ctrl+K` / `Up` / `k` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.register` | 插入寄存器内容 | `Ctrl+R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.repeat` | 重复上次插入 | `Ctrl+A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.repeat_exit` | 重复上次插入并退出 | `Ctrl+@` / `Ctrl+Shift+2` / `Ctrl+Space` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.right` | 插入模式右移 | `Right` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.start` | 插入模式行首 | `Home` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.tab` | 插入制表或缩进 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.toggle_replace` | 切换插入或替换 | `Insert` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.undo_break` | 开始新的撤销单元 | `u` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.undo_keep` | 下次移动保留撤销单元 | `U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert.up` | 插入模式上移 | `Up` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert_last` | 回到上次插入处 | `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert_line_start` | 从行首插入 | `I` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.insert_start` | 在行首插入 | `I` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.join` | 合并行 | `J` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.join_without_space` | 合并行并保留空格 | `J` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.jump.file_mark` | 跳转到文件标记 | — | `name` 必填 `A` / `B` / `C` / `D` / `E` / `F` / `G` / `H` / `I` / `J` / `K` / `L` / `M` / `N` / `O` / `P` / `Q` / `R` / `S` / `T` / `U` / `V` / `W` / `X` / `Y` / `Z` / `0` / `1` / `2` / `3` / `4` / `5` / `6` / `7` / `8` / `9`，`linewise` 布尔 = `false` | 焦点 · 中风险 | 用户、宏、组合命令 · `edit.vim` · `file.open` |
| `vim.jump.history` | 浏览跳转历史 | — | `forward` 布尔 = `false`，`count` 非负整数 = `1` | 焦点 · 中风险 | 用户、宏、组合命令 · `edit.vim` · `file.open` |
| `vim.jump_newer` | 跳至较新位置 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.jump_older` | 跳至较早位置 | `Ctrl+O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.keep_visual_exit` | 阻止映射或菜单结束后恢复选择模式 | `V` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.leave_and_save` | 保存并退出 | `Z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.leave_mode` | 取消操作或退出当前模式 | `Ctrl+C` / `Ctrl+[` / `Ctrl+\ Ctrl+G` / `Ctrl+\ Ctrl+N` / `Escape` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.literal_input` | 按字面插入按键或字符编码 | `Ctrl+Q` / `Ctrl+V` | — | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.input` |
| `vim.macro.play` | 回放寄存器宏 | `Q` | `register` 文本 | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.macro.record` | 开始或结束宏录制 | `q` | — | 焦点 · 中风险 · 条件撤销 `document` | 用户 · `edit.vim` |
| `vim.macro.select` | 选择要回放的宏寄存器 | `@` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.marks.clear` | 清除编号标记 | — | `slots` 必填 列表〈非负整数〉 | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.marks.clear` |
| `vim.menu.execute` | 执行 Vim 菜单项 | — | `path` 必填 列表〈文本〉 | 焦点 · 中风险 · 条件撤销 `document` | 用户 · `menu.control` · `edit.vim` |
| `vim.messages.clear` | 清除消息历史 | — | `count` 非负整数 | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.messages.clear` |
| `vim.messages.list` | 显示消息历史 | — | `count` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.messages.list` |
| `vim.motion.big_word_backward` | 上一个空白分隔词首 | `B` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.big_word_end` | 下一个空白分隔词尾 | `E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.big_word_forward` | 下一个空白分隔词首 | `W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.byte` | 跳转到字节位置 | `o` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.close_brace` | 向后找未配对的右括号 | `}` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.close_parenthesis` | 向后找未配对的右括号 | `)` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.column` | 跳至指定列 | `\|` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.comment_end` | 下一个块注释的结尾 | `*` / `/` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.comment_start` | 上一个块注释的开头 | `*` / `/` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.count_line` | 指定相对行首个非空白字符 | `_` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.directive_end` | 下一条条件预处理指令 | `#` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.directive_start` | 上一条条件预处理指令 | `#` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.down` | 下移 | `Ctrl+J` / `Ctrl+N` / `Down` / `j` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.enter` | 打开折叠或移动至下一行 | `Enter` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.find` | 向后查找字符 | `f` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.find_back` | 向前查找字符 | `F` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.first_line` | 首行或指定行 | `Ctrl+Home` / `g` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.first_nonblank` | 行首非空白字符 | `^` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.fold_end` | 折叠终点 | `z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.fold_next` | 下一折叠 | `j` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.fold_previous` | 上一折叠 | `k` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.fold_start` | 折叠起点 | `z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.global_declaration` | 文件中首次出现的位置 | `D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.last_line` | 跳至末行或指定行 | `Ctrl+End` / `G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.last_nonblank` | 行尾非空白字符 | `_` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.left` | 左移 | `Backspace` / `Ctrl+H` / `Left` / `h` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.line_end` | 行尾 | `$` / `End` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.line_middle` | 行中点或百分比位置 | `M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.line_start` | 行首 | `0` / `Home` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.local_declaration` | 当前作用域的声明 | `d` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.local_mark` | 跳转到标记并保留跳转历史 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.local_mark_line` | 跳转到标记并保留跳转历史 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.mark` | 跳至标记位置 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.mark_line` | 跳至标记行 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.match_next` | 选择下一个匹配 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.match_pair` | 匹配括号或跳至百分比 | `%` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.match_previous` | 选择上一个匹配 | `N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_line` | 下一行首个非空白字符 | `+` / `Ctrl+M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_mark` | 下一个标记的位置 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_mark_line` | 下一个标记所在行 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_method` | 下一个方法开头 | `m` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_method_end` | 下一个方法结尾 | `M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_section` | 下一个节的开头 | `]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_section_end` | 下一个节的结尾 | `[` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.next_spelling` | 下一个拼写错误 | `S` / `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.open_brace` | 向前找未配对的左括号 | `{` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.open_parenthesis` | 向前找未配对的左括号 | `(` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.paragraph_next` | 下一段 | `}` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.paragraph_previous` | 上一段 | `{` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_big_word_end` | 上一个长词尾 | `E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_line` | 上一行首个非空白字符 | `-` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_mark` | 上一个标记的位置 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_mark_line` | 上一个标记所在行 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_method` | 上一个方法开头 | `m` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_method_end` | 上一个方法结尾 | `M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_section` | 上一个节的开头 | `[` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_section_end` | 上一个节的结尾 | `]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_spelling` | 上一个拼写错误 | `S` / `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.previous_word_end` | 上一个词尾 | `e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.repeat_find` | 重复字符查找 | `;` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.reverse_find` | 反向重复字符查找 | `,` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.right` | 右移 | `Right` / `Space` / `l` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_bottom` | 屏幕底部 | `L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_down` | 向下移动一显示行 | `Down` / `j` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_end` | 屏幕行右缘 | `$` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_last_nonblank` | 屏幕行末非空白字符 | `End` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_middle` | 屏幕中部 | `M` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_midpoint` | 屏幕行中点 | `m` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_nonblank` | 首个可见非空白字符 | `^` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_start` | 屏幕行左缘 | `0` / `Home` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_top` | 屏幕顶部 | `H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.screen_up` | 向上移动一显示行 | `Up` / `k` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.search` | 正向搜索 | `/` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.search_back` | 反向搜索 | `?` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.search_next` | 下一处匹配 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.search_previous` | 上一处匹配 | `N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.sentence_next` | 下一句 | `)` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.sentence_previous` | 上一句 | `(` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.till` | 向后查找至字符前 | `t` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.till_back` | 向前查找至字符后 | `T` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.up` | 上移 | `Ctrl+P` / `Up` / `k` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.word_backward` | 上一个词首 | `Ctrl+Left` / `Shift+Left` / `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.word_end` | 下一个词尾 | `e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.word_forward` | 下一个词首 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.motion.word_next_start` | 按词移动 | `Ctrl+Right` / `Shift+Right` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.move_lines` | 移动行到指定行后 | — | `first` 非负整数，`last` 非负整数，`after` 必填 非负整数 | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around` | 外围对象 | `a` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_angles` | 包含边界的尖括号 | `<` / `>` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_backticks` | 包含边界的反引号 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_big_word` | 包含边界的空白分隔词 | `W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_braces` | 包含边界的大括号 | `B` / `{` / `}` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_brackets` | 包含边界的方括号 | `[` / `]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_double_quotes` | 包含边界的双引号 | `"` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_node` | 父语法节点 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_paragraph` | 包含边界的段落 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_parentheses` | 包含边界的圆括号 | `(` / `)` / `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_sentence` | 包含边界的句子 | `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_single_quotes` | 包含边界的单引号 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_tag` | 包含边界的标签 | `t` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.around_word` | 包含边界的单词 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.comment` | 连续注释行 | `c` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner` | 内部对象 | `i` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_angles` | 内部尖括号 | `<` / `>` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_backticks` | 内部反引号 | `` ` `` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_big_word` | 内部空白分隔词 | `W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_braces` | 内部大括号 | `B` / `{` / `}` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_brackets` | 内部方括号 | `[` / `]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_double_quotes` | 内部双引号 | `"` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_node` | 子语法节点 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_paragraph` | 内部段落 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_parentheses` | 内部圆括号 | `(` / `)` / `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_sentence` | 内部句子 | `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_single_quotes` | 内部单引号 | `'` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_tag` | 内部标签 | `t` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.object.inner_word` | 内部单词 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_above` | 上方新建一行 | `O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_below` | 下方新建一行 | `o` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_ex` | 打开 Ex 命令行 | `:` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_external` | 用系统程序打开路径或链接 | `x` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_path` | 打开光标处的文件 | `f` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.open_path_line` | 打开文件并跳到指定行 | `F` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.change` | 修改 | `c` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.comment` | 切换注释 | `c` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.delete` | 删除 | `d` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.filter` | 过滤 | `!` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.fold` | 折叠 | `F` / `f` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.format` | 排版 | `q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.format_keep` | 排版并保留光标 | `w` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.indent` | 缩进 | `>` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.lowercase` | 小写 | `u` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.outdent` | 反向缩进 | `<` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.reindent` | 重排缩进 | `=` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.rot13` | ROT13 | `?` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.swap_case` | 切换大小写 | `~` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.trim_yank` | 复制 | `y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.uppercase` | 大写 | `U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.user` | 调用配置的操作符函数 | `@` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.operator.yank` | 复制 | `y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.options.apply` | 将选中设置应用到来源窗格 | — | — | 文档 · 中风险 | 用户、宏、组合命令 · `vim.options.apply` · `edit.vim` |
| `vim.options.help` | 查看选中 Vim 选项的说明 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.options.help` |
| `vim.options.open` | 打开 Vim 选项页 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.options.open` |
| `vim.outline` | 打开文档大纲 | `O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prefix.back` | 向前查找 | `[` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prefix.forward` | 向后查找 | `]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prefix.go` | 跳转 | `g` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prefix.quit` | 退出 | `Z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prefix.view` | 滚动 | `z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.previous_message` | 显示上次反馈 | `<` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.all` | 插入所有候选 | `Ctrl+A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.backspace` | 命令行删除前一个字素 | `Backspace` / `Ctrl+H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.common` | 插入公共前缀 | `Ctrl+L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.complete` | 补全下一项 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.complete_back` | 补全上一项 | `Shift+Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.delete` | 命令行删除字素 | `Delete` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.delete_start` | 清除命令行前半部分 | `Ctrl+U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.delete_word` | 删除命令行前一个词 | `Ctrl+W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.digraph` | 向命令行输入双字符组合 | `Ctrl+K` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.end` | 命令行末尾 | `End` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.expand` | 展开命令行缩写 | `Ctrl+]` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.finish` | 取消补全或跳至末尾 | `Ctrl+E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.history` | 打开历史窗口 | `Ctrl+F` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.language` | 切换命令行输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.left` | 命令行左移 | `Left` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.list` | 列出所有候选 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.literal` | 向命令行输入字面字符 | `Ctrl+Q` / `Ctrl+Shift+Q` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.newer` | 更新的历史或补全项 | `Ctrl+N` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.next` | 下一条匹配历史 | `Down` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.older` | 更早的历史或补全项 | `Ctrl+P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.page_down` | 下一条历史 | `PageDown` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.page_up` | 上一条历史 | `PageUp` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.previous` | 上一条匹配历史 | `Up` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.register` | 向命令行插入寄存器 | `Ctrl+R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.replace_expression` | 用表达式结果替换命令行 | `Ctrl+\ e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.right` | 命令行右移 | `Right` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.search_extend` | 用匹配字符扩展搜索 | `Ctrl+L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.search_next` | 预览下一个匹配 | `Ctrl+G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.search_previous` | 预览上一个匹配 | `Ctrl+T` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.start` | 命令行开头 | `Ctrl+B` / `Home` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.submit` | 执行命令或搜索 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.toggle_replace` | 命令行切换覆盖输入 | `Insert` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.word_left` | 命令行前一个词 | `Ctrl+Left` / `Shift+Left` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.prompt.word_right` | 命令行下一个词 | `Ctrl+Right` / `Shift+Right` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_after` | 在光标后粘贴寄存器内容 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_and_advance` | 向后粘贴并移到末尾 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_before` | 在光标前粘贴寄存器内容 | `P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_before_and_advance` | 向前粘贴并移到末尾 | `P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_block` | 粘贴时省略块末尾补空格 | `p` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.put_block_before` | 粘贴时省略块末尾补空格 | `P` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.redirect.clipboard` | 将 Vim 输出重定向到剪贴板 | — | `append` 布尔 = `false` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `clipboard.write` |
| `vim.redirect.file` | 将 Vim 输出重定向到文件 | — | `path` 必填 文本，`mode` `create` / `replace` / `append` = `"create"`（`"replace"` 时高风险） | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.redirect.file` |
| `vim.repeat` | 重复上次编辑 | `.` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.repeat_substitution` | 重复上次替换 | `&` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.replace` | 进入替换模式 | `R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.replace_char` | 替换字符 | `r` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.replace_range` | 按范围替换文本 | — | `first` 非负整数，`last` 非负整数，`pattern` 必填 文本，`replacement` 必填 文本，`global` 布尔 = `false`，`quiet` 布尔 = `false`，`count_only` 布尔 = `false`，`confirm` 布尔 = `false`，`ignore_case` 布尔，`magic` 布尔，`print` `p` / `l` / `#` | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.reselect` | 恢复上次选区 | `v` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.retab` | 重新对齐制表符 | — | `first` 非负整数，`last` 非负整数，`force` 布尔 = `false`，`indent_only` 布尔 = `false`，`width` 非负整数 = `0` | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.retab_force` | 强制重新对齐空白 | — | → `vim.retab` `{"force":true}` | 别名 | 同主命令 |
| `vim.runtime` | 执行运行时目录的 Vim 脚本 | — | `patterns` 必填 文本，`all` 布尔 = `false` | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏 · `vim.runtime` · `edit.vim` · `vim.source` |
| `vim.scripts.list` | 列出已加载的 Vim 脚本 | — | — | 文档 · 低风险 | 用户、宏、组合命令 · `vim.scripts.list` |
| `vim.scripts.open` | 编辑已加载的 Vim 脚本 | — | `address` 非负整数，`path` 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.scripts.open` · `file.open` |
| `vim.scroll.back` | 定位相邻屏幕 | `^` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.bottom` | 将光标行滚到底部 | `b` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.bottom_nonblank` | 定位到首个非空白字符 | `-` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.center` | 将光标行滚到中间 | `z` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.center_nonblank` | 定位到首个非空白字符 | `.` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.column_end` | 对齐光标列 | `e` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.column_start` | 对齐光标列 | `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.down` | 视口向下滚动一行 | `Ctrl+E` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.forward` | 定位相邻屏幕 | `+` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.half_down` | 下移半页 | `Ctrl+D` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.half_up` | 上移半页 | `Ctrl+U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.left` | 水平滚动 | `Left` / `h` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.left_half` | 水平滚动 | `H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.page_down` | 下移一页 | `Ctrl+F` / `PageDown` / `Shift+Down` / `Shift+Enter` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.page_up` | 上移一页 | `Ctrl+B` / `PageUp` / `Shift+Up` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.right` | 水平滚动 | `Right` / `l` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.right_half` | 水平滚动 | `L` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.top` | 将光标行滚到顶部 | `t` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.top_nonblank` | 定位到首个非空白字符 | `Ctrl+J` / `Ctrl+M` / `Enter` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.scroll.up` | 视口向上滚动一行 | `Ctrl+Y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.search_partial` | 向后搜索词片段 | `*` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.search_partial_back` | 向前搜索词片段 | `#` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.search_word` | 搜索当前单词 | `*` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.search_word_back` | 反向搜索当前单词 | `#` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.block` | 进入矩形选择模式 | `Backspace` / `Ctrl+H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.character` | 进入字符选择模式 | `h` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.delete` | 删除选中的文字 | `Backspace` / `Delete` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.down` | 下移 | `Down` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.end` | 行尾 | `End` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.left` | 左移 | `Left` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.line` | 进入整行选择模式 | `H` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.once` | 执行一次可视模式命令 | `Ctrl+O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.right` | 右移 | `Right` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.start` | 行首 | `Home` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.up` | 上移 | `Up` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select.visual` | 从 Select 切换到可视模式 | `Ctrl+G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.select_register` | 选择寄存器 | `"` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.block` | 按块选择或限定操作范围 | `Ctrl+V` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.character` | 按字符选择或限定操作范围 | `v` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.decrement_sequence` | 逐行递减选中的数字 | `Ctrl+X` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.increment_sequence` | 逐行递增选中的数字 | `Ctrl+A` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.line` | 按行选择或限定操作范围 | `V` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.lowercase` | 选区转小写 | `u` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.select` | 切换至选择模式 | `Ctrl+G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.switch_corner` | 交换块选区角点 | `O` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.switch_end` | 交换选区首尾 | `o` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.syntax_next` | 选中下一个同级语法节点 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.syntax_previous` | 选中上一个同级语法节点 | `n` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.selection.uppercase` | 选区转大写 | `U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.set_mark` | 设置标记 | `m` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.sign.define` | 定义 Vim 标记 | — | `name` 必填 文本，`icon` 文本，`text` 文本，`linehl` 文本，`texthl` 文本，`numhl` 文本，`culhl` 文本，`priority` 整数 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.define` |
| `vim.sign.jump` | 跳转到已放置的 Vim 标记 | — | `file` 文本，`buffer` 非负整数，`group` 文本，`id` 必填 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.jump` · `file.open` |
| `vim.sign.list` | 列出 Vim 标记定义 | — | `name` 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.list` |
| `vim.sign.list_placed` | 列出已放置的 Vim 标记 | — | `file` 文本，`buffer` 非负整数，`group` 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.list_placed` |
| `vim.sign.place` | 放置 Vim 标记 | — | `name` 必填 文本，`file` 文本，`buffer` 非负整数，`group` 文本，`id` 必填 非负整数，`priority` 整数，`line` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.place` |
| `vim.sign.undefine` | 删除 Vim 标记定义 | — | `name` 必填 文本 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.undefine` |
| `vim.sign.unplace` | 移除已放置的 Vim 标记 | — | `file` 文本，`buffer` 非负整数，`group` 文本，`id` 非负整数 | 文档 · 低风险 | 用户、宏、组合命令 · `vim.sign.unplace` |
| `vim.sleep` | 暂停指定秒数（Ctrl+C 取消） | `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.sort` | 排序行 | — | `first` 非负整数，`last` 非负整数，`reverse` 布尔 = `false`，`options` 文本 = `""` | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.sort_reverse` | 反向排序行 | — | → `vim.sort` `{"reverse":true}` | 别名 | 同主命令 |
| `vim.source` | 执行 Vim 脚本 | — | `path` 文本，`first` 非负整数，`last` 非负整数 | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏 · `vim.source` · `edit.vim` |
| `vim.spell.bad` | 标记正确或错误拼写 | `w` | — | 焦点 · 中风险 · 连按 · 不可撤销 | 用户、宏、组合命令 · `edit.vim` · `vim.spell.write` |
| `vim.spell.bad_session` | 标记正确或错误拼写 | `W` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.spell.choose` | 选择拼写候选词 | `0` `{"index":10}`，`a` `{"index":11}`，`b` `{"index":12}`，`c` `{"index":13}`，`d` `{"index":14}`，`e` `{"index":15}`，`f` `{"index":16}`，`g` `{"index":17}`，`h` `{"index":18}`，`i` `{"index":19}`，`1` `{"index":1}`，`j` `{"index":20}`，`2` `{"index":2}`，`3` `{"index":3}`，`4` `{"index":4}`，`5` `{"index":5}`，`6` `{"index":6}`，`7` `{"index":7}`，`8` `{"index":8}`，`9` `{"index":9}` | `index` 必填 非负整数 | 焦点 · 中风险 · 可撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.spell.good` | 标记正确或错误拼写 | `g` | — | 焦点 · 中风险 · 连按 · 不可撤销 | 用户、宏、组合命令 · `edit.vim` · `vim.spell.write` |
| `vim.spell.good_session` | 标记正确或错误拼写 | `G` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.spell.suggestions` | 拼写建议 | `=` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.spell.undo` | 移除拼写标记 | `u` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.spell.update` | 更新个人拼写词表 | — | `word` 必填 文本，`list` 非负整数 = `1`，`operation` 必填 `good` / `bad` / `rare` / `remove` | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.spell.write` |
| `vim.substitute` | 删除字符并插入 | `s` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.substitute_all` | 在全文重复替换 | `&` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.tab.next` | 下一个或指定标签 | `t` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.tab.previous` | 上一个标签 | `T` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.tab.recent` | 上次访问的标签 | `Ctrl+I` / `Tab` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.toggle_case` | 切换大小写 | `~` | — | 焦点 · 公开 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令、后台 · `edit.vim` |
| `vim.undo_file.read` | 读取 Vim 撤销文件 | — | `path` 必填 文本 | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.undo_file.read` |
| `vim.undo_file.write` | 写入 Vim 撤销文件 | — | `path` 必填 文本，`force` 布尔 = `false`（`true` 时高风险） | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.undo_file.write` |
| `vim.undo_line` | 撤销当前行修改 | `U` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.utf8_info` | 显示字符的 UTF-8 字节 | `8` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.view.load` | 载入 Vim 视图 | — | `slot` 非负整数 | 焦点 · 中风险 · 条件撤销 `document` | 用户、宏 · `vim.view.load` · `vim.source` · `edit.vim` |
| `vim.view.save` | 保存当前 Vim 视图 | — | `path` 文本 = `""`，`force` 布尔 = `false`（`true` 时高风险），`slot` 非负整数 | 文档 · 中风险 · 不可撤销 | 用户、宏、组合命令 · `vim.view.save` |
| `vim.virtual_replace` | 进入虚拟替换 | `R` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.virtual_replace_char` | 替换显示单元 | `r` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.wait` | 暂停 Vim 输入 | — | `millis` 必填 非负整数，`hide_caret` 布尔 = `false` | 焦点 · 低风险 | 用户、宏、组合命令 · `edit.vim` |
| `vim.yank_line` | 复制整行 | — | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |
| `vim.yank_tail` | 复制至行尾 | `Y` | — | 焦点 · 中风险 · 连按 · 条件撤销 `document` | 用户、宏、组合命令 · `edit.vim` |

## window

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `window.minimize` | 最小化窗口 | — | — | 全局 · 低风险 | 用户 · `window.minimize` |
| `window.zoom` | 最大化或还原窗口 | — | — | 全局 · 低风险 | 用户 · `window.zoom` |

## workspace

| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |
| --- | --- | --- | --- | --- | --- |
| `workspace.cancel_drag` | 取消分隔条拖动 | `Escape` | — | 全局 · 低风险 | 用户 · `workspace.cancel_drag` |
| `workspace.close_window` | 关闭对应窗格 | `<Leader> w d` / `\ w d`，`Ctrl+W c` `{"quit":false}`，`Ctrl+W Ctrl+Q` / `Ctrl+W q` `{"quit":true}`，`Alt+Escape` `{"target":"editor"}` | `count` 非负整数，`force` 布尔 = `false`（`true` 时高风险），`quit` 布尔 = `false`，`pane` 非负整数，`target` `focused` / `editor` / `explorer` / `ex` / `help` = `"focused"` | 项目 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `workspace.close_window` |
| `workspace.equalize` | 均分编辑窗格 | `<Leader> w =` / `Ctrl+W =` / `\ w =` | — | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.equalize` |
| `workspace.exchange` | 交换窗格 | `Ctrl+W Ctrl+X` / `Ctrl+W x` | `count` 非负整数 | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.exchange` |
| `workspace.focus` | 移动窗格焦点 | `Ctrl+W W` `{"direction":"backward"}`，`<Leader> w j` / `Ctrl+J` / `Ctrl+W Ctrl+J` / `Ctrl+W Down` / `Ctrl+W j` / `\ w j` `{"direction":"down"}`，`Ctrl+W Ctrl+T` / `Ctrl+W t` `{"direction":"first"}`，`Ctrl+W Ctrl+B` / `Ctrl+W b` `{"direction":"last"}`，`<Leader> w h` / `Ctrl+H` / `Ctrl+W Backspace` / `Ctrl+W Ctrl+H` / `Ctrl+W Left` / `Ctrl+W h` / `\ w h` `{"direction":"left"}`，`Ctrl+W Ctrl+W` / `Ctrl+W w` `{"direction":"next"}`，`Ctrl+W Ctrl+P` / `Ctrl+W p` `{"direction":"previous"}`，`<Leader> w l` / `Ctrl+L` / `Ctrl+W Ctrl+L` / `Ctrl+W Right` / `Ctrl+W l` / `\ w l` `{"direction":"right"}`，`<Leader> w k` / `Ctrl+K` / `Ctrl+W Ctrl+K` / `Ctrl+W Up` / `Ctrl+W k` / `\ w k` `{"direction":"up"}` | `count` 非负整数，`direction` `next` / `backward` / `left` / `right` / `up` / `down` / `first` / `last` / `previous` / `editor` / `explorer` = `"next"`，`pane` 非负整数，`index` 非负整数 | 项目 · 低风险 · 连按 · 条件撤销 `layout` | 用户、宏、组合命令 · `workspace.focus` |
| `workspace.get_directory` | 显示工作目录 | — | — | 文档 · 低风险 · 返回文本 | 用户、宏、组合命令 · `workspace.get_directory` |
| `workspace.line_diagnostics` | 显示当前行的诊断 | `<Leader> c d` / `Ctrl+W d` / `\ c d` | — | 项目 · 低风险 | 用户、宏、组合命令 · `workspace.line_diagnostics` |
| `workspace.move_pane` | 移动窗格 | `Ctrl+W J` `{"direction":"down"}`，`Ctrl+W H` `{"direction":"left"}`，`Ctrl+W L` `{"direction":"right"}`，`Ctrl+W K` `{"direction":"up"}` | `count` 非负整数，`direction` 必填 `left` / `right` / `up` / `down` | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.move_pane` |
| `workspace.move_to_tabpage` | 将编辑窗格移到新标签页 | `Ctrl+W T` | `count` 非负整数 | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.move_to_tabpage` |
| `workspace.only` | 只保留一个窗格 | `Ctrl+W Ctrl+O` / `Ctrl+W o` | `count` 非负整数，`target` `focused` / `splits` = `"focused"` | 项目 · 低风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `workspace.only` |
| `workspace.open_listing` | 在分屏中打开可编辑列表 | — | `text` 受保护的文本（需 `edit.vim`） | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `workspace.split_horizontal` |
| `workspace.open_location` | 在分屏中打开指定位置 | — | `path` 文本，`row` 非负整数 = `0`，`column` 非负整数 = `0` | 文档 · 中风险 · 条件撤销 `layout` | 用户、宏、组合命令 · `workspace.split_horizontal` |
| `workspace.redo_group` | 整组重做文档编辑 | — | `kind` `latest` / `batch` / `plugin` / `restore` / `invocation` = `"latest"` | 项目 · 中风险 · 条件撤销 `workspace` | 用户、宏、组合命令 · `workspace.history` |
| `workspace.redo_layout` | 重做布局变更 | — | — | 全局 · 低风险 | 用户、宏、组合命令 · `workspace.redo_layout` |
| `workspace.resize` | 普通模式或文件管理器中调整当前窗格。向上 / 下增加 / 减少两行，向左 / 右减少 / 增加两列。需要对应方向有可调节的分隔线。 | `Ctrl+Right` `{"axis":"columns","change":"grow","count":2}`，`Ctrl+W >` `{"axis":"columns","change":"grow"}`，`Ctrl+W \|` `{"axis":"columns","change":"set"}`，`Ctrl+Left` `{"axis":"columns","change":"shrink","count":2}`，`Ctrl+W <` `{"axis":"columns","change":"shrink"}`，`Ctrl+Up` `{"axis":"rows","change":"grow","count":2}`，`Ctrl+W +` `{"axis":"rows","change":"grow"}`，`Ctrl+W Ctrl+Shift+-` / `Ctrl+W _` `{"axis":"rows","change":"set"}`，`Ctrl+Down` `{"axis":"rows","change":"shrink","count":2}`，`Ctrl+W -` `{"axis":"rows","change":"shrink"}` | `count` 非负整数，`axis` `columns` / `rows` = `"columns"`，`change` `grow` / `shrink` / `set` = `"grow"`，`target` `pane` / `view` = `"pane"`，`window` 非负整数 | 项目 · 低风险 · 连按 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.resize` |
| `workspace.rotate` | 向下或向右轮换窗格 | `Ctrl+W Ctrl+R` / `Ctrl+W r` `{"reverse":false}`，`Ctrl+W R` `{"reverse":true}` | `count` 非负整数，`reverse` 布尔 = `false` | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.rotate` |
| `workspace.set_directory` | 切换工作目录 | — | `path` 文本 = `""`，`scope` `global` / `tab` / `window` = `"global"`，`force` 布尔 = `false` | 文档 · 低风险 | 用户、宏、组合命令 · `workspace.set_directory` |
| `workspace.set_divider` | 设置分隔条位置 | — | `divider` 非负整数，`position` 必填 非负整数 | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.set_divider` |
| `workspace.split_horizontal` | 上下分屏编辑区 | `Ctrl+W Ctrl+S` / `Ctrl+W S` / `Ctrl+W s`，`<Leader> -` / `\ -` `{"first":false}`，`Ctrl+W Ctrl+6` / `Ctrl+W Ctrl+Shift+6` / `Ctrl+W ^` `{"source":"alternate"}`，`Ctrl+W Ctrl+F` / `Ctrl+W f` `{"source":"cursor"}`，`Ctrl+W F` `{"source":"cursor_line"}`，`Ctrl+W Ctrl+D` `{"source":"definition"}`，`Ctrl+W Ctrl+N` / `Ctrl+W n` `{"source":"empty"}`，`Ctrl+W Ctrl+I` / `Ctrl+W Ctrl+Tab` / `Ctrl+W Tab` / `Ctrl+W i` `{"source":"include"}` | `count` 非负整数，`source` `current` / `empty` / `file` / `cursor` / `cursor_line` / `alternate` / `include` / `definition` / `explorer` / `buffer` = `"current"`，`path` 文本，`line` 非负整数，`size` 非负整数，`first` 布尔 = `true` | 项目 · 中风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.split_horizontal` |
| `workspace.split_vertical` | 左右分屏编辑区 | `Ctrl+W Ctrl+V` / `Ctrl+W v`，`<Leader> \|` / `\ \|` `{"first":false}` | `count` 非负整数，`source` `current` / `empty` / `file` / `cursor` / `cursor_line` / `alternate` / `include` / `definition` / `explorer` / `buffer` = `"current"`，`path` 文本，`line` 非负整数，`size` 非负整数，`first` 布尔 = `true` | 项目 · 中风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.split_vertical` |
| `workspace.sync_scroll` | 同步绑定窗口的滚动位置 | — | — | 项目 · 低风险 | 用户、宏、组合命令 · `workspace.sync_scroll` |
| `workspace.toggle_fullscreen` | 切换全屏 | `Alt+F` `{"mode":"content"}`，`Alt+Shift+F` `{"mode":"screen"}` | `mode` `content` / `screen` = `"content"` | 窗格 · 低风险 · 返回布尔 | 用户、宏、组合命令 · `workspace.presentation` |
| `workspace.undo_group` | 整组撤销文档编辑 | — | `kind` `latest` / `batch` / `plugin` / `restore` / `invocation` = `"latest"` | 项目 · 中风险 · 条件撤销 `workspace` | 用户、宏、组合命令 · `workspace.history` |
| `workspace.undo_batch` | 整组撤销文档编辑 | — | → `workspace.undo_group` `{"kind":"batch"}` | 别名 | 同主命令 |
| `workspace.undo_plugin` | 整组撤销文档编辑 | — | → `workspace.undo_group` `{"kind":"plugin"}` | 别名 | 同主命令 |
| `workspace.undo_layout` | 撤销布局变更 | — | — | 全局 · 低风险 | 用户、宏、组合命令 · `workspace.undo_layout` |
| `workspace.zoom` | 最大化或还原编辑窗口 | `<Leader> w m` / `\ w m` | — | 项目 · 低风险 · 可撤销 `layout` | 用户、宏、组合命令 · `workspace.zoom` |

## Vim 操作参数

文件预览用 `picker.vim`，命令历史用 `command_history.edit`。两者的 `operation` 参数使用下表的 ID。只读限制和 Vim 语法位置仍生效。原生插件面板使用 [panel.vim](#panelvim) 下的独立命令。

| 操作 ID | 操作 | 文件预览默认键 | 命令历史默认键 |
| --- | --- | --- | --- |
| `vim.append` | 在光标后追加 | `a` | `a` |
| `vim.append_end` | 在行尾追加 | `A` | `A` |
| `vim.bracket.first_argument` | 首个文件参数 | `A` | `A` |
| `vim.bracket.first_buffer` | 首个或指定缓冲区 | `B` | `B` |
| `vim.bracket.first_diagnostic` | 首条诊断 | `D` | `D` |
| `vim.bracket.first_location` | 位置列表首项 | `L` | `L` |
| `vim.bracket.first_quickfix` | 首条 Quickfix 条目 | `Q` | `Q` |
| `vim.bracket.last_argument` | 末尾文件参数 | `A` | `A` |
| `vim.bracket.last_buffer` | 末尾或指定缓冲区 | `B` | `B` |
| `vim.bracket.last_diagnostic` | 末条诊断 | `D` | `D` |
| `vim.bracket.last_location` | 位置列表末项 | `L` | `L` |
| `vim.bracket.last_quickfix` | 末条 Quickfix 条目 | `Q` | `Q` |
| `vim.bracket.next_argument` | 下一个文件参数 | `a` | `a` |
| `vim.bracket.next_buffer` | 下一个缓冲区 | `b` | `b` |
| `vim.bracket.next_definition` | 跳转到宏定义 | `Ctrl+D` | `Ctrl+D` |
| `vim.bracket.next_diagnostic` | 下一条诊断 | `d` | `d` |
| `vim.bracket.next_error` | 下一条错误 | `e` | `e` |
| `vim.bracket.next_file` | 打开光标下的文件 | `f` | `f` |
| `vim.bracket.next_identifier` | 显示标识符匹配项 | `i` | `i` |
| `vim.bracket.next_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.bracket.next_identifiers` | 显示标识符匹配项 | `I` | `I` |
| `vim.bracket.next_line` | 在下方插入空行 | `Space` | `Space` |
| `vim.bracket.next_location` | 位置列表下一项 | `l` | `l` |
| `vim.bracket.next_location_file` | 位置列表下一个文件 | `Ctrl+L` | `Ctrl+L` |
| `vim.bracket.next_put` | 向后粘贴并对齐缩进 | `p` | `p` |
| `vim.bracket.next_put_before` | 向前粘贴并对齐缩进 | `P` | `P` |
| `vim.bracket.next_quickfix` | 下一条 Quickfix 条目 | `q` | `q` |
| `vim.bracket.next_quickfix_file` | Quickfix 下一个文件 | `Ctrl+Q` | `Ctrl+Q` |
| `vim.bracket.next_warning` | 下一条警告 | `w` | `w` |
| `vim.bracket.previous_argument` | 上一个文件参数 | `a` | `a` |
| `vim.bracket.previous_buffer` | 上一个缓冲区 | `b` | `b` |
| `vim.bracket.previous_definition` | 跳转到宏定义 | `Ctrl+D` | `Ctrl+D` |
| `vim.bracket.previous_diagnostic` | 上一条诊断 | `d` | `d` |
| `vim.bracket.previous_error` | 上一条错误 | `e` | `e` |
| `vim.bracket.previous_file` | 打开光标下的文件 | `f` | `f` |
| `vim.bracket.previous_identifier` | 显示标识符匹配项 | `i` | `i` |
| `vim.bracket.previous_identifier_jump` | 跳转到标识符匹配项 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.bracket.previous_identifiers` | 显示标识符匹配项 | `I` | `I` |
| `vim.bracket.previous_line` | 在上方插入空行 | `Space` | `Space` |
| `vim.bracket.previous_location` | 位置列表上一项 | `l` | `l` |
| `vim.bracket.previous_location_file` | 位置列表上一个文件 | `Ctrl+L` | `Ctrl+L` |
| `vim.bracket.previous_put` | 向前粘贴并对齐缩进 | `P` / `p` | `P` / `p` |
| `vim.bracket.previous_quickfix` | 上一条 Quickfix 条目 | `q` | `q` |
| `vim.bracket.previous_quickfix_file` | Quickfix 上一个文件 | `Ctrl+Q` | `Ctrl+Q` |
| `vim.bracket.previous_warning` | 上一条警告 | `w` | `w` |
| `vim.change.next` | 较新的修改位置 | `,` | `,` |
| `vim.change.previous` | 较旧的修改位置 | `;` | `;` |
| `vim.change_line` | 替换整行 | `S` | `S` |
| `vim.change_tail` | 替换至行尾 | `C` | `C` |
| `vim.character_info` | 显示字符码点 | `a` | `a` |
| `vim.complete.cancel` | 停止补全 | `Ctrl+Z` | `Ctrl+Z` |
| `vim.complete.definition` | 从本地包含文件补全宏定义 | `Ctrl+D` | `Ctrl+D` |
| `vim.complete.dictionary` | 从词典补全单词 | `Ctrl+K` | `Ctrl+K` |
| `vim.complete.ex` | 补全 Ex 命令和参数 | `Ctrl+Q` / `Ctrl+V` | `Ctrl+Q` / `Ctrl+V` |
| `vim.complete.files` | 补全文件路径 | `Ctrl+F` | `Ctrl+F` |
| `vim.complete.identifier` | 从本地包含文件补全标识符 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.complete.lines` | 从当前文件补全整行 | `Ctrl+L` | `Ctrl+L` |
| `vim.complete.next_word` | 下一补全项 | `Ctrl+N` | `Ctrl+N` |
| `vim.complete.plugin` | 补全光标处内容 | `Ctrl+O` / `Ctrl+U` | `Ctrl+O` / `Ctrl+U` |
| `vim.complete.previous_word` | 上一补全项 | `Ctrl+P` | `Ctrl+P` |
| `vim.complete.register` | 从寄存器补全单词 | `Ctrl+R` | `Ctrl+R` |
| `vim.complete.scroll_down` | 视口向下滚动一行 | `Ctrl+E` | `Ctrl+E` |
| `vim.complete.scroll_up` | 视口向上滚动一行 | `Ctrl+Y` | `Ctrl+Y` |
| `vim.complete.spelling` | 提供拼写更正候选 | `Ctrl+S` / `s` | `Ctrl+S` / `s` |
| `vim.complete.thesaurus` | 从同义词词库补全 | `Ctrl+T` | `Ctrl+T` |
| `vim.decrement` | 减少数字 | `Ctrl+X` | `Ctrl+X` |
| `vim.delete_char` | 删除当前字符或选区 | `Delete` / `x` | `Delete` / `x` |
| `vim.delete_line` | 删除整行 | — | — |
| `vim.delete_previous` | 删除前一字符 | `X` | `X` |
| `vim.delete_tail` | 删除至行尾 | `D` | `D` |
| `vim.digraph` | 输入双字符组合 | `Ctrl+K` | `Ctrl+K` |
| `vim.discard_and_close` | 放弃更改并退出 | `Q` | `Q` |
| `vim.enter_insert` | 进入插入模式 | `Insert` / `i` | `Insert` / `i` |
| `vim.ex_mode` | 进入连续 Ex 命令模式 | `Q` | `Q` |
| `vim.file_statistics` | 显示缓冲区或选区统计 | `Ctrl+G` | `Ctrl+G` |
| `vim.fold.close` | 展开或收起折叠 | `c` | `c` |
| `vim.fold.close_all` | 调整折叠层级 | `M` | `M` |
| `vim.fold.close_level` | 调整折叠层级 | `m` | `m` |
| `vim.fold.close_recursive` | 展开或收起折叠 | `C` | `C` |
| `vim.fold.create_lines` | 折叠指定行数 | `F` | `F` |
| `vim.fold.delete` | 删除折叠 | `d` | `d` |
| `vim.fold.delete_all` | 删除折叠 | `E` | `E` |
| `vim.fold.delete_recursive` | 删除折叠 | `D` | `D` |
| `vim.fold.disable` | 控制折叠开关 | `n` | `n` |
| `vim.fold.enable` | 控制折叠开关 | `N` | `N` |
| `vim.fold.open` | 展开或收起折叠 | `o` | `o` |
| `vim.fold.open_all` | 调整折叠层级 | `R` | `R` |
| `vim.fold.open_level` | 调整折叠层级 | `r` | `r` |
| `vim.fold.open_recursive` | 展开或收起折叠 | `O` | `O` |
| `vim.fold.reset` | 显示光标行或刷新折叠 | `X` | `X` |
| `vim.fold.reset_reveal` | 显示光标行或刷新折叠 | `x` | `x` |
| `vim.fold.reveal` | 显示光标行或刷新折叠 | `v` | `v` |
| `vim.fold.toggle` | 切换折叠 | `a` | `a` |
| `vim.fold.toggle_enabled` | 控制折叠开关 | `i` | `i` |
| `vim.fold.toggle_recursive` | 切换折叠 | `A` | `A` |
| `vim.help_code` | 帮助示例 | `=` | `=` |
| `vim.history.newer` | 较新的撤销状态 | `+` | `+` |
| `vim.history.older` | 较旧的撤销状态 | `-` | `-` |
| `vim.increment` | 增加数字 | `Ctrl+A` | `Ctrl+A` |
| `vim.insert.backspace` | 删除前一个字素 | `Backspace` / `Ctrl+H` | `Backspace` / `Ctrl+H` |
| `vim.insert.completion` | 选择补全方式 | `Ctrl+X` | `Ctrl+X` |
| `vim.insert.control` | 选择插入模式控制操作 | `Ctrl+G` | `Ctrl+G` |
| `vim.insert.copy_above` | 复制上方字符 | `Ctrl+Y` | `Ctrl+Y` |
| `vim.insert.copy_below` | 复制下方字符 | `Ctrl+E` | `Ctrl+E` |
| `vim.insert.delete` | 删除后一个字素 | `Delete` | `Delete` |
| `vim.insert.delete_start` | 删除至插入起点 | `Ctrl+U` | `Ctrl+U` |
| `vim.insert.delete_word` | 删除前一个词 | `Ctrl+W` | `Ctrl+W` |
| `vim.insert.down` | 插入模式下移 | `Down` | `Down` |
| `vim.insert.end` | 插入模式行尾 | `End` | `End` |
| `vim.insert.expand` | 展开缩写 | `Ctrl+]` | `Ctrl+]` |
| `vim.insert.indent` | 增加缩进 | `Ctrl+T` | `Ctrl+T` |
| `vim.insert.language` | 切换输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` |
| `vim.insert.left` | 插入模式左移 | `Left` | `Left` |
| `vim.insert.newline` | 插入换行 | `Ctrl+J` / `Ctrl+M` / `Enter` | — |
| `vim.insert.next` | 下一补全项 | `Ctrl+N` | `Ctrl+N` |
| `vim.insert.next_row_start` | 移到下一行的初始插入列 | `Ctrl+J` / `Down` / `j` | `Ctrl+J` / `Down` / `j` |
| `vim.insert.once` | 执行一次普通模式命令 | `Ctrl+O` | `Ctrl+O` |
| `vim.insert.outdent` | 减少缩进 | `Ctrl+D` | `Ctrl+D` |
| `vim.insert.previous` | 上一补全项 | `Ctrl+P` | `Ctrl+P` |
| `vim.insert.previous_row_start` | 移到上一行的初始插入列 | `Ctrl+K` / `Up` / `k` | `Ctrl+K` / `Up` / `k` |
| `vim.insert.register` | 插入寄存器内容 | `Ctrl+R` | `Ctrl+R` |
| `vim.insert.repeat` | 重复上次插入 | `Ctrl+A` | `Ctrl+A` |
| `vim.insert.repeat_exit` | 重复上次插入并退出 | `Ctrl+@` / `Ctrl+Shift+2` / `Ctrl+Space` | `Ctrl+@` / `Ctrl+Shift+2` / `Ctrl+Space` |
| `vim.insert.right` | 插入模式右移 | `Right` | `Right` |
| `vim.insert.start` | 插入模式行首 | `Home` | `Home` |
| `vim.insert.tab` | 插入制表或缩进 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.insert.toggle_replace` | 切换插入或替换 | `Insert` | `Insert` |
| `vim.insert.undo_break` | 开始新的撤销单元 | `u` | `u` |
| `vim.insert.undo_keep` | 下次移动保留撤销单元 | `U` | `U` |
| `vim.insert.up` | 插入模式上移 | `Up` | `Up` |
| `vim.insert_last` | 回到上次插入处 | `i` | `i` |
| `vim.insert_line_start` | 从行首插入 | `I` | `I` |
| `vim.insert_start` | 在行首插入 | `I` | `I` |
| `vim.join` | 合并行 | `J` | `J` |
| `vim.join_without_space` | 合并行并保留空格 | `J` | `J` |
| `vim.jump_newer` | 跳至较新位置 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.jump_older` | 跳至较早位置 | `Ctrl+O` | `Ctrl+O` |
| `vim.keep_visual_exit` | 阻止映射或菜单结束后恢复选择模式 | `V` | `V` |
| `vim.leave_and_save` | 保存并退出 | `Z` | `Z` |
| `vim.leave_mode` | 取消操作或退出当前模式 | `Ctrl+C` / `Ctrl+[` / `Ctrl+\ Ctrl+G` / `Ctrl+\ Ctrl+N` / `Escape` | `Ctrl+[` / `Ctrl+\ Ctrl+G` / `Ctrl+\ Ctrl+N` / `Escape` |
| `vim.macro.record` | 开始或结束宏录制 | `q` | `q` |
| `vim.macro.select` | 选择要回放的宏寄存器 | `@` | `@` |
| `vim.motion.big_word_backward` | 上一个空白分隔词首 | `B` | `B` |
| `vim.motion.big_word_end` | 下一个空白分隔词尾 | `E` | `E` |
| `vim.motion.big_word_forward` | 下一个空白分隔词首 | `W` | `W` |
| `vim.motion.byte` | 跳转到字节位置 | `o` | `o` |
| `vim.motion.close_brace` | 向后找未配对的右括号 | `}` | `}` |
| `vim.motion.close_parenthesis` | 向后找未配对的右括号 | `)` | `)` |
| `vim.motion.column` | 跳至指定列 | `\|` | `\|` |
| `vim.motion.comment_end` | 下一个块注释的结尾 | `*` / `/` | `*` / `/` |
| `vim.motion.comment_start` | 上一个块注释的开头 | `*` / `/` | `*` / `/` |
| `vim.motion.count_line` | 指定相对行首个非空白字符 | `_` | `_` |
| `vim.motion.directive_end` | 下一条条件预处理指令 | `#` | `#` |
| `vim.motion.directive_start` | 上一条条件预处理指令 | `#` | `#` |
| `vim.motion.down` | 下移 | `Ctrl+J` / `Ctrl+N` / `Down` / `j` | `Ctrl+N` / `Down` / `j` |
| `vim.motion.enter` | 打开折叠或移动至下一行 | `Enter` | — |
| `vim.motion.find` | 向后查找字符 | `f` | `f` |
| `vim.motion.find_back` | 向前查找字符 | `F` | `F` |
| `vim.motion.first_line` | 首行或指定行 | `Ctrl+Home` / `g` | `Ctrl+Home` / `g` |
| `vim.motion.first_nonblank` | 行首非空白字符 | `^` | `^` |
| `vim.motion.fold_end` | 折叠终点 | `z` | `z` |
| `vim.motion.fold_next` | 下一折叠 | `j` | `j` |
| `vim.motion.fold_previous` | 上一折叠 | `k` | `k` |
| `vim.motion.fold_start` | 折叠起点 | `z` | `z` |
| `vim.motion.global_declaration` | 文件中首次出现的位置 | `D` | `D` |
| `vim.motion.last_line` | 跳至末行或指定行 | `Ctrl+End` / `G` | `Ctrl+End` / `G` |
| `vim.motion.last_nonblank` | 行尾非空白字符 | `_` | `_` |
| `vim.motion.left` | 左移 | `Backspace` / `Ctrl+H` / `Left` / `h` | `Backspace` / `Ctrl+H` / `Left` / `h` |
| `vim.motion.line_end` | 行尾 | `$` / `End` | `$` / `End` |
| `vim.motion.line_middle` | 行中点或百分比位置 | `M` | `M` |
| `vim.motion.line_start` | 行首 | `0` / `Home` | `0` / `Home` |
| `vim.motion.local_declaration` | 当前作用域的声明 | `d` | `d` |
| `vim.motion.local_mark` | 跳转到标记并保留跳转历史 | `` ` `` | `` ` `` |
| `vim.motion.local_mark_line` | 跳转到标记并保留跳转历史 | `'` | `'` |
| `vim.motion.mark` | 跳至标记位置 | `` ` `` | `` ` `` |
| `vim.motion.mark_line` | 跳至标记行 | `'` | `'` |
| `vim.motion.match_next` | 选择下一个匹配 | `n` | `n` |
| `vim.motion.match_pair` | 匹配括号或跳至百分比 | `%` | `%` |
| `vim.motion.match_previous` | 选择上一个匹配 | `N` | `N` |
| `vim.motion.next_line` | 下一行首个非空白字符 | `+` / `Ctrl+M` | `+` |
| `vim.motion.next_mark` | 下一个标记的位置 | `` ` `` | `` ` `` |
| `vim.motion.next_mark_line` | 下一个标记所在行 | `'` | `'` |
| `vim.motion.next_method` | 下一个方法开头 | `m` | `m` |
| `vim.motion.next_method_end` | 下一个方法结尾 | `M` | `M` |
| `vim.motion.next_section` | 下一个节的开头 | `]` | `]` |
| `vim.motion.next_section_end` | 下一个节的结尾 | `[` | `[` |
| `vim.motion.next_spelling` | 下一个拼写错误 | `S` / `s` | `S` / `s` |
| `vim.motion.open_brace` | 向前找未配对的左括号 | `{` | `{` |
| `vim.motion.open_parenthesis` | 向前找未配对的左括号 | `(` | `(` |
| `vim.motion.paragraph_next` | 下一段 | `}` | `}` |
| `vim.motion.paragraph_previous` | 上一段 | `{` | `{` |
| `vim.motion.previous_big_word_end` | 上一个长词尾 | `E` | `E` |
| `vim.motion.previous_line` | 上一行首个非空白字符 | `-` | `-` |
| `vim.motion.previous_mark` | 上一个标记的位置 | `` ` `` | `` ` `` |
| `vim.motion.previous_mark_line` | 上一个标记所在行 | `'` | `'` |
| `vim.motion.previous_method` | 上一个方法开头 | `m` | `m` |
| `vim.motion.previous_method_end` | 上一个方法结尾 | `M` | `M` |
| `vim.motion.previous_section` | 上一个节的开头 | `[` | `[` |
| `vim.motion.previous_section_end` | 上一个节的结尾 | `]` | `]` |
| `vim.motion.previous_spelling` | 上一个拼写错误 | `S` / `s` | `S` / `s` |
| `vim.motion.previous_word_end` | 上一个词尾 | `e` | `e` |
| `vim.motion.repeat_find` | 重复字符查找 | `;` | `;` |
| `vim.motion.reverse_find` | 反向重复字符查找 | `,` | `,` |
| `vim.motion.right` | 右移 | `Right` / `Space` / `l` | `Right` / `Space` / `l` |
| `vim.motion.screen_bottom` | 屏幕底部 | `L` | `L` |
| `vim.motion.screen_down` | 向下移动一显示行 | `Down` / `j` | `Down` / `j` |
| `vim.motion.screen_end` | 屏幕行右缘 | `$` | `$` |
| `vim.motion.screen_last_nonblank` | 屏幕行末非空白字符 | `End` | `End` |
| `vim.motion.screen_middle` | 屏幕中部 | `M` | `M` |
| `vim.motion.screen_midpoint` | 屏幕行中点 | `m` | `m` |
| `vim.motion.screen_nonblank` | 首个可见非空白字符 | `^` | `^` |
| `vim.motion.screen_start` | 屏幕行左缘 | `0` / `Home` | `0` / `Home` |
| `vim.motion.screen_top` | 屏幕顶部 | `H` | `H` |
| `vim.motion.screen_up` | 向上移动一显示行 | `Up` / `k` | `Up` / `k` |
| `vim.motion.search` | 正向搜索 | `/` | `/` |
| `vim.motion.search_back` | 反向搜索 | `?` | `?` |
| `vim.motion.search_next` | 下一处匹配 | `n` | `n` |
| `vim.motion.search_previous` | 上一处匹配 | `N` | `N` |
| `vim.motion.sentence_next` | 下一句 | `)` | `)` |
| `vim.motion.sentence_previous` | 上一句 | `(` | `(` |
| `vim.motion.till` | 向后查找至字符前 | `t` | `t` |
| `vim.motion.till_back` | 向前查找至字符后 | `T` | `T` |
| `vim.motion.up` | 上移 | `Ctrl+P` / `Up` / `k` | `Ctrl+P` / `Up` / `k` |
| `vim.motion.word_backward` | 上一个词首 | `Ctrl+Left` / `Shift+Left` / `b` | `Ctrl+Left` / `Shift+Left` / `b` |
| `vim.motion.word_end` | 下一个词尾 | `e` | `e` |
| `vim.motion.word_forward` | 下一个词首 | `w` | `w` |
| `vim.motion.word_next_start` | 按词移动 | `Ctrl+Right` / `Shift+Right` | `Ctrl+Right` / `Shift+Right` |
| `vim.object.around` | 外围对象 | `a` | `a` |
| `vim.object.around_angles` | 包含边界的尖括号 | `<` / `>` | `<` / `>` |
| `vim.object.around_backticks` | 包含边界的反引号 | `` ` `` | `` ` `` |
| `vim.object.around_big_word` | 包含边界的空白分隔词 | `W` | `W` |
| `vim.object.around_braces` | 包含边界的大括号 | `B` / `{` / `}` | `B` / `{` / `}` |
| `vim.object.around_brackets` | 包含边界的方括号 | `[` / `]` | `[` / `]` |
| `vim.object.around_double_quotes` | 包含边界的双引号 | `"` | `"` |
| `vim.object.around_node` | 父语法节点 | `n` | `n` |
| `vim.object.around_paragraph` | 包含边界的段落 | `p` | `p` |
| `vim.object.around_parentheses` | 包含边界的圆括号 | `(` / `)` / `b` | `(` / `)` / `b` |
| `vim.object.around_sentence` | 包含边界的句子 | `s` | `s` |
| `vim.object.around_single_quotes` | 包含边界的单引号 | `'` | `'` |
| `vim.object.around_tag` | 包含边界的标签 | `t` | `t` |
| `vim.object.around_word` | 包含边界的单词 | `w` | `w` |
| `vim.object.comment` | 连续注释行 | `c` | `c` |
| `vim.object.inner` | 内部对象 | `i` | `i` |
| `vim.object.inner_angles` | 内部尖括号 | `<` / `>` | `<` / `>` |
| `vim.object.inner_backticks` | 内部反引号 | `` ` `` | `` ` `` |
| `vim.object.inner_big_word` | 内部空白分隔词 | `W` | `W` |
| `vim.object.inner_braces` | 内部大括号 | `B` / `{` / `}` | `B` / `{` / `}` |
| `vim.object.inner_brackets` | 内部方括号 | `[` / `]` | `[` / `]` |
| `vim.object.inner_double_quotes` | 内部双引号 | `"` | `"` |
| `vim.object.inner_node` | 子语法节点 | `n` | `n` |
| `vim.object.inner_paragraph` | 内部段落 | `p` | `p` |
| `vim.object.inner_parentheses` | 内部圆括号 | `(` / `)` / `b` | `(` / `)` / `b` |
| `vim.object.inner_sentence` | 内部句子 | `s` | `s` |
| `vim.object.inner_single_quotes` | 内部单引号 | `'` | `'` |
| `vim.object.inner_tag` | 内部标签 | `t` | `t` |
| `vim.object.inner_word` | 内部单词 | `w` | `w` |
| `vim.open_above` | 上方新建一行 | `O` | `O` |
| `vim.open_below` | 下方新建一行 | `o` | `o` |
| `vim.open_ex` | 打开 Ex 命令行 | `:` | `:` |
| `vim.open_external` | 用系统程序打开路径或链接 | `x` | `x` |
| `vim.open_path` | 打开光标处的文件 | `f` | `f` |
| `vim.open_path_line` | 打开文件并跳到指定行 | `F` | `F` |
| `vim.operator.change` | 修改 | `c` | `c` |
| `vim.operator.comment` | 切换注释 | `c` | `c` |
| `vim.operator.delete` | 删除 | `d` | `d` |
| `vim.operator.filter` | 过滤 | `!` | `!` |
| `vim.operator.fold` | 折叠 | `F` / `f` | `F` / `f` |
| `vim.operator.format` | 排版 | `q` | `q` |
| `vim.operator.format_keep` | 排版并保留光标 | `w` | `w` |
| `vim.operator.indent` | 缩进 | `>` | `>` |
| `vim.operator.lowercase` | 小写 | `u` | `u` |
| `vim.operator.outdent` | 反向缩进 | `<` | `<` |
| `vim.operator.reindent` | 重排缩进 | `=` | `=` |
| `vim.operator.rot13` | ROT13 | `?` | `?` |
| `vim.operator.swap_case` | 切换大小写 | `~` | `~` |
| `vim.operator.trim_yank` | 复制 | `y` | `y` |
| `vim.operator.uppercase` | 大写 | `U` | `U` |
| `vim.operator.user` | 调用配置的操作符函数 | `@` | `@` |
| `vim.operator.yank` | 复制 | `y` | `y` |
| `vim.outline` | 打开文档大纲 | `O` | `O` |
| `vim.prefix.back` | 向前查找 | `[` | `[` |
| `vim.prefix.forward` | 向后查找 | `]` | `]` |
| `vim.prefix.go` | 跳转 | `g` | `g` |
| `vim.prefix.quit` | 退出 | `Z` | `Z` |
| `vim.prefix.view` | 滚动 | `z` | `z` |
| `vim.previous_message` | 显示上次反馈 | `<` | `<` |
| `vim.prompt.all` | 插入所有候选 | `Ctrl+A` | `Ctrl+A` |
| `vim.prompt.backspace` | 命令行删除前一个字素 | `Backspace` / `Ctrl+H` | `Backspace` / `Ctrl+H` |
| `vim.prompt.common` | 插入公共前缀 | `Ctrl+L` | `Ctrl+L` |
| `vim.prompt.complete` | 补全下一项 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.prompt.complete_back` | 补全上一项 | `Shift+Tab` | `Shift+Tab` |
| `vim.prompt.delete` | 命令行删除字素 | `Delete` | `Delete` |
| `vim.prompt.delete_start` | 清除命令行前半部分 | `Ctrl+U` | `Ctrl+U` |
| `vim.prompt.delete_word` | 删除命令行前一个词 | `Ctrl+W` | `Ctrl+W` |
| `vim.prompt.digraph` | 向命令行输入双字符组合 | `Ctrl+K` | `Ctrl+K` |
| `vim.prompt.end` | 命令行末尾 | `End` | `End` |
| `vim.prompt.expand` | 展开命令行缩写 | `Ctrl+]` | `Ctrl+]` |
| `vim.prompt.finish` | 取消补全或跳至末尾 | `Ctrl+E` | `Ctrl+E` |
| `vim.prompt.history` | 打开历史窗口 | `Ctrl+F` | `Ctrl+F` |
| `vim.prompt.language` | 切换命令行输入语言表 | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` | `Ctrl+6` / `Ctrl+Shift+6` / `Ctrl+^` |
| `vim.prompt.left` | 命令行左移 | `Left` | `Left` |
| `vim.prompt.list` | 列出所有候选 | `Ctrl+D` | `Ctrl+D` |
| `vim.prompt.literal` | 向命令行输入字面字符 | `Ctrl+Q` / `Ctrl+Shift+Q` | `Ctrl+Q` / `Ctrl+Shift+Q` |
| `vim.prompt.newer` | 更新的历史或补全项 | `Ctrl+N` | `Ctrl+N` |
| `vim.prompt.next` | 下一条匹配历史 | `Down` | `Down` |
| `vim.prompt.older` | 更早的历史或补全项 | `Ctrl+P` | `Ctrl+P` |
| `vim.prompt.page_down` | 下一条历史 | `PageDown` | `PageDown` |
| `vim.prompt.page_up` | 上一条历史 | `PageUp` | `PageUp` |
| `vim.prompt.previous` | 上一条匹配历史 | `Up` | `Up` |
| `vim.prompt.register` | 向命令行插入寄存器 | `Ctrl+R` | `Ctrl+R` |
| `vim.prompt.replace_expression` | 用表达式结果替换命令行 | `Ctrl+\ e` | `Ctrl+\ e` |
| `vim.prompt.right` | 命令行右移 | `Right` | `Right` |
| `vim.prompt.search_extend` | 用匹配字符扩展搜索 | `Ctrl+L` | `Ctrl+L` |
| `vim.prompt.search_next` | 预览下一个匹配 | `Ctrl+G` | `Ctrl+G` |
| `vim.prompt.search_previous` | 预览上一个匹配 | `Ctrl+T` | `Ctrl+T` |
| `vim.prompt.start` | 命令行开头 | `Ctrl+B` / `Home` | `Ctrl+B` / `Home` |
| `vim.prompt.submit` | 执行命令或搜索 | `Ctrl+J` / `Ctrl+M` / `Enter` | `Ctrl+J` / `Ctrl+M` / `Enter` |
| `vim.prompt.toggle_replace` | 命令行切换覆盖输入 | `Insert` | `Insert` |
| `vim.prompt.word_left` | 命令行前一个词 | `Ctrl+Left` / `Shift+Left` | `Ctrl+Left` / `Shift+Left` |
| `vim.prompt.word_right` | 命令行下一个词 | `Ctrl+Right` / `Shift+Right` | `Ctrl+Right` / `Shift+Right` |
| `vim.put_after` | 在光标后粘贴寄存器内容 | `p` | `p` |
| `vim.put_and_advance` | 向后粘贴并移到末尾 | `p` | `p` |
| `vim.put_before` | 在光标前粘贴寄存器内容 | `P` | `P` |
| `vim.put_before_and_advance` | 向前粘贴并移到末尾 | `P` | `P` |
| `vim.put_block` | 粘贴时省略块末尾补空格 | `p` | `p` |
| `vim.put_block_before` | 粘贴时省略块末尾补空格 | `P` | `P` |
| `vim.repeat` | 重复上次编辑 | `.` | `.` |
| `vim.repeat_substitution` | 重复上次替换 | `&` | `&` |
| `vim.replace` | 进入替换模式 | `R` | `R` |
| `vim.replace_char` | 替换字符 | `r` | `r` |
| `vim.reselect` | 恢复上次选区 | `v` | `v` |
| `vim.scroll.back` | 定位相邻屏幕 | `^` | `^` |
| `vim.scroll.bottom` | 将光标行滚到底部 | `b` | `b` |
| `vim.scroll.bottom_nonblank` | 定位到首个非空白字符 | `-` | `-` |
| `vim.scroll.center` | 将光标行滚到中间 | `z` | `z` |
| `vim.scroll.center_nonblank` | 定位到首个非空白字符 | `.` | `.` |
| `vim.scroll.column_end` | 对齐光标列 | `e` | `e` |
| `vim.scroll.column_start` | 对齐光标列 | `s` | `s` |
| `vim.scroll.down` | 视口向下滚动一行 | `Ctrl+E` | `Ctrl+E` |
| `vim.scroll.forward` | 定位相邻屏幕 | `+` | `+` |
| `vim.scroll.half_down` | 下移半页 | `Ctrl+D` | `Ctrl+D` |
| `vim.scroll.half_up` | 上移半页 | `Ctrl+U` | `Ctrl+U` |
| `vim.scroll.left` | 水平滚动 | `Left` / `h` | `Left` / `h` |
| `vim.scroll.left_half` | 水平滚动 | `H` | `H` |
| `vim.scroll.page_down` | 下移一页 | `Ctrl+F` / `PageDown` / `Shift+Down` / `Shift+Enter` | `Ctrl+F` / `PageDown` / `Shift+Down` / `Shift+Enter` |
| `vim.scroll.page_up` | 上移一页 | `Ctrl+B` / `PageUp` / `Shift+Up` | `Ctrl+B` / `PageUp` / `Shift+Up` |
| `vim.scroll.right` | 水平滚动 | `Right` / `l` | `Right` / `l` |
| `vim.scroll.right_half` | 水平滚动 | `L` | `L` |
| `vim.scroll.top` | 将光标行滚到顶部 | `t` | `t` |
| `vim.scroll.top_nonblank` | 定位到首个非空白字符 | `Ctrl+J` / `Ctrl+M` / `Enter` | `Ctrl+J` / `Ctrl+M` / `Enter` |
| `vim.scroll.up` | 视口向上滚动一行 | `Ctrl+Y` | `Ctrl+Y` |
| `vim.search_partial` | 向后搜索词片段 | `*` | `*` |
| `vim.search_partial_back` | 向前搜索词片段 | `#` | `#` |
| `vim.search_word` | 搜索当前单词 | `*` | `*` |
| `vim.search_word_back` | 反向搜索当前单词 | `#` | `#` |
| `vim.select.block` | 进入矩形选择模式 | `Backspace` / `Ctrl+H` | `Backspace` / `Ctrl+H` |
| `vim.select.character` | 进入字符选择模式 | `h` | `h` |
| `vim.select.delete` | 删除选中的文字 | `Backspace` / `Delete` | `Backspace` / `Delete` |
| `vim.select.down` | 下移 | `Down` | `Down` |
| `vim.select.end` | 行尾 | `End` | `End` |
| `vim.select.left` | 左移 | `Left` | `Left` |
| `vim.select.line` | 进入整行选择模式 | `H` | `H` |
| `vim.select.once` | 执行一次可视模式命令 | `Ctrl+O` | `Ctrl+O` |
| `vim.select.right` | 右移 | `Right` | `Right` |
| `vim.select.start` | 行首 | `Home` | `Home` |
| `vim.select.up` | 上移 | `Up` | `Up` |
| `vim.select.visual` | 从 Select 切换到可视模式 | `Ctrl+G` | `Ctrl+G` |
| `vim.select_register` | 选择寄存器 | `"` | `"` |
| `vim.selection.block` | 按块选择或限定操作范围 | `Ctrl+V` | `Ctrl+V` |
| `vim.selection.character` | 按字符选择或限定操作范围 | `v` | `v` |
| `vim.selection.decrement_sequence` | 逐行递减选中的数字 | `Ctrl+X` | `Ctrl+X` |
| `vim.selection.increment_sequence` | 逐行递增选中的数字 | `Ctrl+A` | `Ctrl+A` |
| `vim.selection.line` | 按行选择或限定操作范围 | `V` | `V` |
| `vim.selection.lowercase` | 选区转小写 | `u` | `u` |
| `vim.selection.select` | 切换至选择模式 | `Ctrl+G` | `Ctrl+G` |
| `vim.selection.switch_corner` | 交换块选区角点 | `O` | `O` |
| `vim.selection.switch_end` | 交换选区首尾 | `o` | `o` |
| `vim.selection.syntax_next` | 选中下一个同级语法节点 | `n` | `n` |
| `vim.selection.syntax_previous` | 选中上一个同级语法节点 | `n` | `n` |
| `vim.selection.uppercase` | 选区转大写 | `U` | `U` |
| `vim.set_mark` | 设置标记 | `m` | `m` |
| `vim.sleep` | 暂停指定秒数（Ctrl+C 取消） | `s` | `s` |
| `vim.spell.bad` | 标记正确或错误拼写 | `w` | `w` |
| `vim.spell.bad_session` | 标记正确或错误拼写 | `W` | `W` |
| `vim.spell.good` | 标记正确或错误拼写 | `g` | `g` |
| `vim.spell.good_session` | 标记正确或错误拼写 | `G` | `G` |
| `vim.spell.suggestions` | 拼写建议 | `=` | `=` |
| `vim.spell.undo` | 移除拼写标记 | `u` | `u` |
| `vim.substitute` | 删除字符并插入 | `s` | `s` |
| `vim.substitute_all` | 在全文重复替换 | `&` | `&` |
| `vim.tab.next` | 下一个或指定标签 | `t` | `t` |
| `vim.tab.previous` | 上一个标签 | `T` | `T` |
| `vim.tab.recent` | 上次访问的标签 | `Ctrl+I` / `Tab` | `Ctrl+I` / `Tab` |
| `vim.toggle_case` | 切换大小写 | `~` | `~` |
| `vim.undo_line` | 撤销当前行修改 | `U` | `U` |
| `vim.utf8_info` | 显示字符的 UTF-8 字节 | `8` | `8` |
| `vim.virtual_replace` | 进入虚拟替换 | `R` | `R` |
| `vim.virtual_replace_char` | 替换显示单元 | `r` | `r` |
| `vim.yank_line` | 复制整行 | — | — |
| `vim.yank_tail` | 复制至行尾 | `Y` | `Y` |

## 更新方式

此页由宿主注册表和默认绑定生成。请按[测试说明](../development/testing.md#内置命令参考)重新生成并验证。
