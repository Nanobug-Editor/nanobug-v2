# GridToast 临时消息

文件选择器用 `GridToast` 显示文件操作的结果、警告和错误；工作区也用它提示无法打开的文件类型。消息浮在所属区域右上方，两秒后自动消失。显示期间可以继续操作下面的窗口。

## 显示与替换

在拥有消息的窗口状态里保存一个 `Option<GridToast>`。出现下一条时直接替换该字段，每条消息都有自己的两秒计时。空白文本会清除当前消息。下面的代码假设调用方将字段命名为 `toast`。

```rust
use crate::ui::components::grid_toast::{GridToast, MessageLevel};

self.toast = GridToast::show(MessageLevel::Warning, message, window, cx, |view, cx| {
    view.toast = None;
    cx.notify();
});
cx.notify();
```

`MessageLevel::Info` 显示普通反馈，`Warning` 和 `Error` 使用各自的轮廓颜色、图标和本地化标题。组件将换行和制表符替换为空格，按实际字符宽度排版，正文最多三行、每行最多 54 列，放不下的末行用省略号收尾。

## 绘制

Toast 的 `Frame` 由原生 `Panel` 的统一版本发布器接收，实际 paint 后才记录呈现。替换消息只替换可见资源，不重建底层编辑器或输入状态；隐藏后不会凭空确认一份未绘制的新消息。计时与所属窗口仍由 `GridToast` 管理。

```rust
use crate::grid::render::Frame;

let (area, frame) = Frame::toast(toast, viewport, available_columns, spacing);
```

`viewport` 是所属窗口的网格矩形，`available_columns` 是允许占用的总列数。调用方安装 `frame`，用 `area` 裁剪下层内容，并自行确定与交互弹窗的叠放顺序。消息随所属窗口一起销毁，替换或销毁都会取消旧计时器。

工作区的 `warn_file_open(path)` 只排队，不要求原生窗口上下文，也不改变焦点或创建窗格。下一次同步或绘制时启动计时并显示 `Warning`。普通界面使用编辑区域右上角；文件选择器打开时使用其预览区右上角，并暂时覆盖选择器先前的操作反馈。消息仍位于需要交互的确认弹窗下方。

原生插件面板通过 `Panel.notice` 发送提示，工作区的 `warn_native_panel(owner, message)` 复用此警告弹窗。提示按插件实例与提示 ID 去重，普通重绘不延长计时。同一所属窗口在提示可见期间重复发送相同内容，即使通知 ID 改变，也保留首次的两秒计时，不因后台重试持续占住右上角；不同内容或不同窗口仍立即显示。提示消失后，用户再次触发的新通知仍可显示。内容布局不插入状态行，键盘焦点保持原位。关闭所属面板或切换项目清除其待显示和可见消息。

其他拥有重复后台反馈的调用方可以先用 `toast.matches_message(level, text)` 比较规范化后的文本和级别；只有所属窗口也相同时，才保留原 `GridToast`，避免取消并重建消失任务。

插件从普通编辑器命令返回结果时，可以在关闭的 `Panel` 上发布新的 `notice.id`。宿主将该提示显示在当前项目内容区右上角，不打开插件面板。宿主同时消费开启和关闭帧的提示 ID，关闭面板不会重放旧提示；切换项目或实例失效后清除提示。

插件执行失败、运行额度耗尽等无法由插件自行发布的异常，由编辑器从 Session 的 `State::Failed` 收集，经过同一通知入口显示在所属窗口右上角。按实例、运行代次和错误内容去重，恢复后发生的新错误会再次提示；不会因重绘延长计时。运行时将根因放在受限诊断文本开头，避免长调用栈截掉实际原因。

插件关闭流程使用 `warn_plugin_close(message, window, cx)` 报告服务停止或等待超时。消息位于关闭对话框右上角，沿用两秒自动消失；退出该对话框后不再显示。等待失败时保留输入和重试/取消选项，不把错误正文插入操作列表。

[组件入口](../../src/ui/components/grid_toast/mod.rs) · [文件选择器反馈](../../src/grid/workspace/file_picker.rs) · [工作区反馈](../../src/grid/workspace/notifications.rs) · [网格帧绘制](../../src/grid/render/components.rs)
