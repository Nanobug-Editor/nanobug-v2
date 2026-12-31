# GPUI Windows 平台适配

来源为 Zed 发布的 [gpui_platform_windows 0.3.0](https://crates.io/crates/gpui_platform_windows/0.3.0)，对应 [531fd5d](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_windows)，许可见 [LICENSE-APACHE](LICENSE-APACHE)。原始 crate 的 SHA-256 为 `95287a8a84146797f782a341fabb59650cb433cb24c5b02711406c3a5b30b700`。保留发布包的规范化清单、源码和许可，禁用二次发布。

- `src/platform.rs` 为宿主提供 `new_with_parallel_graphics`，允许初始化 D3D11 设备时在主线程准备 Win32 和 DirectWrite。工作线程移交设备后，交换链和绘制仍归主线程所有。默认构造器沿用上游行为。
- `src/platform.rs` 与 `src/events.rs` 的 `with_modal_escape` 让宿主在翻译键盘消息前识别无修饰的 Escape，包括输入法返回的 `VK_PROCESSKEY`。仅在焦点确实离开文本输入时取消组合并解除关联。
- `src/events.rs` 将 `VK_CANCEL` 作为 Ctrl+Break 交给宿主，即使处理消息时 Ctrl 已松开也保留该修饰键。`VK_PAUSE` 单独表示 Pause。宿主在有可中止执行时处理 Ctrl+C 和 Ctrl+Break。
- `src/platform.rs` 在调用 Windows Shell 定位文件或目录前，用 `dunce::simplified` 安全转换带扩展前缀的盘符路径。定位失败时尝试打开父目录，工作区保留原路径。
- `src/events.rs` 在悬停光标变更时检查当前鼠标所在窗口和客户区，避免停住后仍显示旧光标，保留系统边框缩放光标。
- `src/window.rs` 的 `PlatformWindow::resize` 只调整尺寸，保持窗口激活状态与 Z 顺序，隐藏窗口不会因此获得焦点。显式的窗口激活仍由 `activate` 处理。
- `src/gpui_platform_windows.rs` 仅在 `d3d11` 和 `test-support` 同时启用时导出[呈现采样](../gpui_renderer_d3d11/NANOBUG.md)。

升级时先对比同版本官方源码，按[平台升级与回退](../../docs/development/building.md#后续升级与回退)核对依赖和发布特性，再按[原生输入与呈现](../../docs/development/testing.md#原生输入与呈现)验证输入法、宏中止、呈现和图集回收。上游覆盖等价行为时逐项移除补丁及调用。
