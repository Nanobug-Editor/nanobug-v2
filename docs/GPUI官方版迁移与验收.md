# GPUI 官方版迁移与验收

2026-12-12 · Nanobug V2 · 基线 `81b3b7e2f8a1a37ff4b6be05e5fdf2d028cfb5a4` · 迁移分支 `codex/gpui-030`

宿主已从 `gpui-pre 0.3.10` 迁至 Zed 独立仓库发布的 [GPUI 0.3.0](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9)。两套包使用独立版本序列。核心来自 [crates.io](https://crates.io/crates/gpui/0.3.0)，原始包 SHA-256 为 `92c8921628e3982138048a3f759d156040a440ca299c99977a8472e4c311035c`。所有目标的依赖树只解析到一套 GPUI 0.3.0。Windows 和 Linux 使用下文列出的三处本地包覆盖。

## 主分支合并验证

2026-12-12 将迁移提交 `61aebf0` 合入 `main` 的 `b140225`，保留主分支的启动页布局、插件接口和标签数字上标。下文工单、基准数据及原包哈希记录的是合并前的独立工作树。

- 合并后 Windows 工作区通过 1249 项测试，Linux（WSL）通过 1213 项，均无失败。另在 Windows 使用发布版插件运行时复测 23 项原生测试，全部通过。SQL 和 Rust 插件的 README 测试使用从插件源码重新打包、包含说明文件的临时 ZIP。
- 主目录运行 `./Build.ps1` 成功，新窗口已自动重启。便携包 `Nanobug-Windows-Preview.zip` 的 SHA-256 为 `CC0E97AA64C34B13B60572698D70AE111C3C378C1637054924A39651F9C2C245`。本机合并验证日志保存在 `test-output/gpui030-merge/`。

## 工单执行记录

| 范围 | 实施与验收 |
| --- | --- |
| 01 迁移前快照 | 记录原提交、旧发布包哈希、依赖树、画布与弹窗图像、启动和呈现延迟。在独立工作树修改，保留原工作区和正在运行的旧版。 |
| 02 官方依赖解析 | [Cargo.toml](../Cargo.toml) 精确锁定版本，提交时须同时带上 [Cargo.lock](../Cargo.lock)。项目级 [Rust 1.100.1](../rust-toolchain.toml) 兼容新宏依赖，原 1.98.1 编译时遇到不稳定的 `trim_prefix`。 |
| 03 核心与启动 | [应用入口](../crates/nanobug/src/app/mod.rs) 持有异步开窗任务，成功后激活窗口并运行重启命令。失败时输出原因并退出。原生测试同步适配异步开窗。 |
| 04 平台与纹理图集 | [平台代理](../crates/nanobug/src/ui/native_atlas.rs) 转发文本缩放、电源模式、调试状态及通知任务，继续按窗口跟踪插件 SVG 资源。 |
| 05 窗口与文本 | 适配显示器居中、窗口文本系统的所有权、字形切片及字体测量。验证中英文、下划线、字体回退、Markdown 源文和预览。 |
| 06 路径几何 | [宿主路径](../crates/nanobug/src/ui/path.rs) 保留逻辑坐标、变换、填充规则、虚线和 CPU 三角形。常规路径交给 GPUI 的曲线渲染器，非对称端帽或自定义容差使用同向三角形轮廓。 |
| 07 网格与弹窗 | 窗口边框、图形、斜线、复选框、悬浮提示和模糊背景共用宿主几何。标题间断处重新计算虚线，弹窗关闭后恢复原图。 |
| 08 插件画布 | 路径配额计算包含保留的几何和顶点。区分图层分组与内容裁剪，保留 SDK 的坐标、描边及嵌套图层语义。未改插件协议。 |
| 09 Windows 平台 | [Windows 补丁](../vendor/gpui_platform_windows/NANOBUG.md) 保留并行设备初始化、输入法 Escape 路由和悬停光标更新。发布使用 D3D11。 |
| 10 呈现采样 | [D3D11 补丁](../vendor/gpui_renderer_d3d11/NANOBUG.md) 只在测试特性下采样，发布依赖树已核对。 |
| 11 Linux 平台 | [Linux 补丁](../vendor/gpui_platform_linux/NANOBUG.md) 保留 XIM 和 Wayland text-input-v3 路由。验证跨输入框迟到的提交和序列号回绕。 |
| 12 macOS 平台 | 去掉旧 Apple 后端覆盖，采用官方 Metal 图集的在途帧保护。[原生探针](../crates/nanobug/tests/macos_svg_atlas.rs) 改为通过公开窗口行为验证复用。仍需 Mac 构建与真机验证。 |
| 13 测试基础设施 | [运行时定位](../crates/nanobug/src/plugins/pipe.rs) 同时识别旧 Cargo 的 `deps` 目录和新测试产物目录，要求包名和哈希匹配。信任测试读取会话授权请求和工具状态，避免依赖过时的英文日志。 |
| 14 交互与图形回归 | 验证下文的原生交互、画布和图集。修正隐藏测试窗口未获得真实客户区、拖动带采样位置过时，以及选中行光标侵入祖先行截图边缘的问题。 |
| 15 性能与便携包 | 用相同项目、独立空配置对比新旧启动。执行 [Build.ps1](../Build.ps1)，解包核对程序、启动命令和第三方声明，使用解压后的编辑器做微软拼音测试。 |
| 16 交付与回退 | 保留新旧版本、补丁说明、验证命令和未验事项。原工作区运行版本保持原状。最终合并前复核平台缺口。 |

## 验证结果

Windows 通过全目标编译、1,228 项工作区常规测试、26 项 Windows 平台测试及 3 项 D3D11 测试。常规套件另有 310 项默认忽略的测试，单独运行了其中 48 项 Release 原生场景及 DirectX 图集集成测试，均通过。并行打包期间，双项目画布压力测试曾返回插件管理器忙，独立连续三轮和限制为四个测试线程的全量复测均通过。没有修改该测试的超时或通过条件。

Linux 在 Ubuntu 24.04 的 WSL 环境通过全目标编译、1,193 项工作区常规测试和 67 项 Linux 平台测试。工具链、开发库与桌面测试依赖均位于隔离的临时目录。X11 窗口比对使用 Xvfb 和 WGPU，Wayland 图集探针报告的设备是 llvmpipe 软件渲染器，无法代表独立 Linux 桌面显卡的性能。

| 项目 | 观测 |
| --- | --- |
| Windows 真实输入 | 使用解压出的 EXE 和独立临时文档。微软拼音预编辑期间连续发送 Escape 和 2，搜索关闭且第一个命令切到第二页。重新进入后成功提交候选。首键 i 进入插入模式，保存结果为 `你fixture`，仅插入一个汉字。 |
| Linux 真实输入 | 在独立 D-Bus 和配置目录运行 Fcitx 5 拼音。X11 使用 Xvfb，Wayland 使用无头 Sway。验证搜索选词、取消未提交候选、退出后首个 q、重入文本区和保存一个汉字。旧脚本中的 ZIP 安装入口已经变化，此次直接进入搜索框。X11 在输入前用退格激活空输入框，Wayland 使用当前词库的首选字「中」。 |
| 编辑交互 | 覆盖分隔条两个方向的 6 像素命中、布局过渡、全屏恢复、缓冲区标题中键和 Shift 滚轮、重开编辑器间隔、滚动、差异折叠、文件历史和跨窗口输入。 |
| 插件与提示 | 覆盖项目授权、Git 面板、复选框、终端、Markdown 代码块、悬浮菜单、提示与图片弹窗。通过 Git 面板实测标签和远程分支的 Enter、Esc、双击及已删除文件差异。 |
| 绘制精度 | 100%、125%、150%、200% 分别对比同一新版渲染器的原生绘制与 SDK 绘制。DirectX 的变换边缘差异分别为 0、1、1、4 个像素，WGPU 各 1 个，另测 X11 真实窗口 100% 有 2 个。下划线范围、位置和样式一致。沿用原测试允许的边缘误差。 |
| 新旧画面 | 新旧渲染器间的渐变与路径抗锯齿存在差异。150% SDK 测试图有 13,673 / 175,500 个像素值变化。图片弹窗开启时有 3,131 / 3,240,000 个像素值变化。新版关闭弹窗后的画面和打开前的 PNG 哈希一致。 |
| 图集回收 | Windows 和 Linux 各运行 120 轮、创建并释放 2,880 个插件 SVG 键。Windows 复用 2 个插件纹理槽，Linux 复用 1 个。关闭探针窗口后跟踪键归零。 |

### Windows 启动与呈现

对原便携版与新 ZIP 解压版各预热一次，交替顺序各采样 10 次。计时起点为进程内 `process_enter`，终点为 `core_ready`，工作集取自就绪后约 570 ms 的主进程。这里没有重启系统或清空文件缓存。

| 场景 | 旧版中位数 | 新版中位数 | 旧版最大值 | 新版最大值 | 工作集中位数变化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 启动页 | 206.2 ms | 204.7 ms | 223.1 ms | 213.6 ms | 137.1 → 135.7 MiB |
| 打开 Nanobug 目录 | 205.7 ms | 202.9 ms | 219.9 ms | 214.7 ms | 149.4 → 148.6 MiB |

在 NVIDIA GeForce RTX 5080 上交替测试两个版本各三轮，下表取各轮 P95 的中位数。每轮终端采样 30 次，复选框采样 40 次。两个版本均通过 33.334 ms 的发布到 Present 延迟检查。复选框略慢，单轮 P95 最高为 6.76 ms。交换链提交不含显示器扫描时间。

| 项目 | 旧版 | 新版 |
| --- | ---: | ---: |
| 终端本地输入处理 | 357 µs | 300 µs |
| 终端发布到 Present | 2.18 ms | 2.22 ms |
| 终端输入、回显到 Present | 75.38 ms | 68.83 ms |
| 复选框发布到 Present | 5.22 ms | 5.65 ms |

每次运行的详细数据保存在本次工作树的 `test-output/gpui030/`。启动记录见 `startup-final/bench.csv`，延迟见 `latency-{old,new}-{1,2,3}/`，工作区及原生测试见 `workspace6.log`、`linux-final.log` 和 `rel5/`，输入记录见 `ime-x5.log`、`ime-w3.log` 和 `win-pinyin-*/trace.jsonl`。这些输出按仓库惯例不纳入版本控制。

发布脚本退出码为 0。ZIP 中的主程序、运行时、启动命令和第三方声明均与发布目录逐一核验。此次构建的 SHA-256 如下。

| 文件 | SHA-256 |
| --- | --- |
| `Nanobug.exe` | `c94c1629874edee8e69d987e6fc6b856f8f17a040a2e5a27233ef4d3ec7b348a` |
| `nanobug-plugin-runtime.exe` | `af99c07d31b1f701cf60d84834cccd77cc536a05be4bbcbfb1c8bc81aeeacabf` |
| `Nanobug-Windows-Preview.zip` | `f8933456b9d9e6913737091fea24eb0b88b27f2f99873061aea7135be30e25c6` |

## 构建与复核

首次使用需安装 rustup 并获取依赖。主机与测试机器人应使用根目录锁文件。Windows 在仓库根目录运行以下命令。

```powershell
cargo fetch --locked
cargo tree --locked --target all --prefix none
cargo check --locked --all-targets
cargo test --locked --workspace --no-fail-fast -- --test-threads=4
cargo test --locked -p gpui_platform_windows -p gpui_renderer_d3d11 --lib
cargo clippy --locked -p nanobug --no-deps --all-targets
./Build.ps1
```

原生测试需要可用的图形设备和同一构建配置下的插件运行时。Git 与 Rust 语言包场景分别读取 `NANOBUG_GIT_PLUGIN_ZIP` 与 `NANOBUG_RUST_PLUGIN_ZIP`。每个 GPUI 测试建议使用独立进程。示例命令如下。

```powershell
cargo test --locked --release --test directx_svg_atlas -- --ignored --nocapture
cargo test --locked --release --bin nanobug sdk_canvas_matches_native_directx_pixels -- --ignored --nocapture
cargo test --locked --release --bin nanobug checkbox_publication_paints -- --ignored --nocapture
cargo test --locked --release --bin nanobug native_terminal_updates_share_frames -- --ignored --nocapture
cargo test --locked --release --bin nanobug native_svg_atlas_frame_retirement_soak -- --ignored --nocapture
```

Linux 需先构建插件运行时，准备可用的 WGPU 设备、DejaVu 与 Noto Color Emoji 字体。X11 真实窗口测试仅在隔离显示器中设置 `NANOBUG_PARITY_X11=1`，并提供 xdotool 和 ImageMagick 的 import。

```sh
cargo build --locked -p nanobug-plugin-runtime
cargo test --locked -p gpui_platform_linux --lib
cargo test --locked --bin nanobug sdk_canvas_matches_native_wgpu_pixels -- --ignored --nocapture
cargo test --locked --test linux_svg_atlas -- --run
```

### 待验范围

当前 Windows 主机无法完成 macOS 本机验收。交叉编译在 `ring` 查找目标 C 编译器时停止。需要在安装 Xcode 的 Mac 上完成以下验证，并检查 Metal 渲染时有无贴图串用、闪烁或持续增长。

```sh
cargo check --locked --all-targets
cargo build --release --locked -p nanobug-plugin-runtime
cargo test --release --locked --bin nanobug sdk_canvas_matches_native_metal_pixels -- --ignored --nocapture
NANOBUG_ATLAS_CYCLES=240 cargo test --release --locked --test macos_svg_atlas -- --run
```

宿主 Clippy 检查存在警告。全仓 `cargo fmt --all -- --check` 在基线已有格式差异，例如 `crates/change_store/src/change_sets.rs`。全仓以 `-D warnings` 执行 Clippy 时，`crates/ui_model` 有四处既有警告被视为错误。这些模块未随本次迁移批量重排。

## 后续升级与回退

1. 保存工作区版本、锁文件、旧发布包和基准数据。将每个目标平台的 GPUI 包作为一组升级，核对发布包内的 `.cargo_vcs_info.json`、SHA-256、规范化清单和 Apache 许可。
2. 对各 `vendor` 目录分别与其原始版本比对。用新发布包重建必要覆盖，优先尝试上游已有行为。同步更新各自的 `NANOBUG.md`、Cargo 的覆盖和排除列表、便携包声明。避免编辑本机 Cargo 缓存。
3. 检查全部目标的依赖树和 Windows 生产特性，确认没有重复核心、旧预发布包或测试采样代码进入发布版。逐平台复跑原生输入、画布、图集、延迟和交互测试。
4. 在新目录解压并验证便携包。保留原版本和用户配置，待验收后再切换。需要回退时关闭本次测试实例，继续从原发布目录启动。源码回退须一起恢复依赖清单、锁文件、工具链选择、平台覆盖、宿主适配及打包声明，避免混用新旧后端。
