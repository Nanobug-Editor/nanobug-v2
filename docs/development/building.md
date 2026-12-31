# 构建、打包与回退

从仓库根目录执行命令。工作区由 [Cargo.toml](../../Cargo.toml) 和 [Cargo.lock](../../Cargo.lock) 定义，工具链固定在 [rust-toolchain.toml](../../rust-toolchain.toml)。首次构建提前下载依赖。缓存齐备后可以附加 `--offline`。

```powershell
cargo fetch --locked
cargo tree --locked --target all --prefix none
cargo check --locked --all-targets
cargo test --locked --workspace --no-fail-fast -- --test-threads=4
cargo test --locked -p gpui_platform_windows -p gpui_renderer_d3d11 --lib
cargo clippy --locked -p nanobug --no-deps --all-targets
./Build.ps1
```

## Windows 发布

- 使用**安装版**时，运行 `Nanobug-Windows-Setup-x64.exe`，默认装到 `C:\Program Files (x86)\Nanobug`，也可在向导里选择其他目录。完成后可从开始菜单打开 Nanobug。构建安装包时，在 Windows 上准备 Inno Setup 6.5 或更新版本，运行 `.\Build.ps1 -Installer`。安装包和便携 ZIP 都会生成在 `dist/`。
- 构建**便携版**时，依赖已缓存即可运行 `.\Build.ps1`，生成 `dist/Nanobug-Windows-Preview.zip`。解压到可写目录，双击 `Nanobug.exe` 或 `启动 Nanobug.cmd` 即可进入启动页。

- 发布时更新 `crates/nanobug/Cargo.toml` 中的版本号，运行 `.\Build.ps1 -Installer`。在 [Nanobug Releases](https://github.com/Nanobug-Editor/nanobug-v2/releases) 发布对应的正式版标签（如 `v0.1.2`），同时附上 `Nanobug-Windows-Preview.zip` 和 `Nanobug-Windows-Setup-x64.exe`。客户端只接受比本机版本新的正式版，按 GitHub API 返回的大小和 SHA-256 校验目标附件。缺少校验值会拒绝安装。

[Build.ps1](../../Build.ps1) 负责便携版。检查 `dist/Nanobug.exe`、`dist/nanobug-plugin-runtime.exe` 和 `dist/Nanobug-Windows-Preview.zip`。若打包前此目录的发布版已运行，确认新版正常重启。未保存内容由用户决定如何处理。

## 平台适配

GPUI 的平台补丁位于 [vendor](../../vendor/)。先核对根清单中的覆盖与排除项，再检查实际依赖树。窗口、输入、图集及绘制测试必须区分真实平台与交叉编译。

Linux 需先构建插件运行时，准备可用的 WGPU 设备、DejaVu 与 Noto Color Emoji 字体。X11 真实窗口测试仅在隔离显示器中设置 `NANOBUG_PARITY_X11=1`，并提供 xdotool 和 ImageMagick 的 import。

```sh
cargo build --locked -p nanobug-plugin-runtime
cargo test --locked -p gpui_platform_linux --lib
cargo test --locked --bin nanobug sdk_canvas_matches_native_wgpu_pixels -- --ignored --nocapture
cargo test --locked --test linux_svg_atlas -- --run
```

## 后续升级与回退

1. 保存工作区版本、锁文件、旧发布包和基准数据。将每个目标平台的 GPUI 包作为一组升级，核对发布包内的 `.cargo_vcs_info.json`、SHA-256、规范化清单和 Apache 许可。
2. 对各 `vendor` 目录分别与其原始版本比对。用新发布包重建必要覆盖，优先尝试上游已有行为。同步更新各自的 `NANOBUG.md`、Cargo 的覆盖和排除列表、便携包声明。避免编辑本机 Cargo 缓存。
3. 检查全部目标的依赖树和 Windows 生产特性，确认没有重复核心、旧预发布包或测试采样代码进入发布版。逐平台复跑原生输入、画布、图集、延迟和交互测试。
4. 在新目录解压并验证便携包。保留原版本和用户配置，待验收后再切换。需要回退时关闭本次测试实例，继续从原发布目录启动。源码回退须一起恢复依赖清单、锁文件、工具链选择、平台覆盖、宿主适配及打包声明，避免混用新旧后端。

更多测试前提见[验证入口](testing.md)。插件发布见[开发指南](../plugins/overview.md)。
