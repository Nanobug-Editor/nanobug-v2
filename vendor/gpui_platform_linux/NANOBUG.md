# GPUI Linux 输入法适配

来源为 Zed 发布的 [gpui_platform_linux 0.3.0](https://crates.io/crates/gpui_platform_linux/0.3.0)，对应 [531fd5d](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_linux)，许可见 [LICENSE-APACHE](LICENSE-APACHE)。原始 crate 的 SHA-256 为 `661f1ddbc3dd778f083f4bdffc931dfc13ad02c6d4c1b6b434c4b85dbcf12f51`。保留发布包的规范化清单、源码和许可，禁用二次发布。

宿主通过 Cargo 显式启用两项扩展。它们分别依赖同名后端，未加入默认特性。

- `x11-modal-ime` 修改 `src/linux/x11/{client,window}.rs`，查询当前文本焦点，在同一次按下与释放中保持相同的 XIM 路由。Escape 和离开文本输入会清理预编辑，命令模式忽略迟到的提交。
- `wayland-modal-ime` 修改 `src/linux/wayland/{client,window}.rs`，按当前 surface 和文本输入会话启停 text-input-v3。预编辑和提交在有效的 done 批次内处理，排除上一输入框的回调并处理序列号回绕。

使用 `cargo test --locked -p gpui_platform_linux --lib` 运行后端测试。真实输入法验证方法与边界见[迁移记录](../../docs/GPUI官方版迁移与验收.md)。后续升级优先验证上游默认路径，再决定是否继续启用各特性。
