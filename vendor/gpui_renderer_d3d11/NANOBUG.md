# GPUI D3D11 呈现采样

来源为 Zed 发布的 [gpui_renderer_d3d11 0.3.0](https://crates.io/crates/gpui_renderer_d3d11/0.3.0)，对应 [531fd5d](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_renderer_d3d11)，许可见 [LICENSE-APACHE](LICENSE-APACHE)。原始 crate 的 SHA-256 为 `45d177a9bb51b2ce8ec40209b89bee463d9571e4cb6844546ee8455512e07447`。保留发布包的规范化清单、源码和许可，禁用二次发布。

`src/gpui_renderer_d3d11.rs` 仅在上游特性 `test-support` 下导出 `src/presentation_trace.rs`。`src/directx_renderer.rs` 在窗口交换链成功 Present 后记录窗口标识和单调时钟，离屏读回不计入采样。测试须持有 `presentation_trace::start()` 返回的守卫，同一进程内串行执行。采样上限为 4,096 条。正常发布构建不编入这段代码。

运行[终端与复选框呈现测试](../../docs/development/testing.md#原生输入与呈现)。若上游提供同一时刻的可靠回调，可移除本包路径覆盖和 Windows 平台重导出。
