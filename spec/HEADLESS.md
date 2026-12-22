# 在无桌面服务器上运行 FastLLM Hub

`fastllm-hub` 单文件内嵌页面和 API。下载需要系统 curl。运行模型需要单独部署 fastq4 和相应 CUDA 运行库。在自己的电脑上打开浏览器。服务器无需显示器、桌面会话、WebView、浏览器、Node.js 或 Python。Linux 包面向 x86-64，Windows x64 包使用 `fastllm-hub.exe`。

## 启动和访问

在 Linux 服务器上解压包并启动服务。普通用户即可运行。

```sh
tar -xzf fastllm-hub-linux-x86_64.tar.gz
cd fastllm-hub-linux-x86_64
chmod +x ./fastllm-hub
# 替换为推理节点的实际路径与设备编号
export CUDA_VISIBLE_DEVICES=0
export FASTLLM_HUB_FASTQ4=/opt/fastq4/bin/fastq4
export FASTLLM_HUB_QWEN4_DIR=/data/models/Qwen4-35B-A3B-NVFP4
export FASTLLM_HUB_QWEN4_FP8_DIR=/data/models/Qwen4-35B-A3B-FP8
./fastllm-hub serve
```

fastq4 和 libfastq4core.so 放在一起。下载、校验和模型推理都在服务器端执行。已有权重可用环境变量配置，无对应模型时省略该变量，见[运行环境](../README.md#运行环境)。

直接下载单个二进制文件时，将它命名为 `fastllm-hub` 并执行 `chmod +x ./fastllm-hub`。Windows 在解压目录的 PowerShell 中执行 `.\fastllm-hub.exe serve`。

看到 `FastLLM Hub Web UI + API http://127.0.0.1:17861/` 后，在自己的电脑上运行下面的命令。用自己的 SSH 账号和服务器地址替换 `user@server`。

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:17861:127.0.0.1:17861 user@server
```

保持 SSH 连接，在自己电脑的浏览器中打开 [FastLLM Hub](http://127.0.0.1:17861/)。如果客户端和服务在同一台机器上，直接打开该地址即可。默认端口冲突可用 `./fastllm-hub serve 18080`，并将隧道两端及浏览器中的端口统一换成 18080。传 0 可自动选择空闲端口，以启动输出为准。

桌面版也可以执行 `fastllm-hub-desktop --connect 17861` 接入本机端口的后台，包括上述隧道。此时浏览器和桌面共享下载、模型进程、审批与事件。对话记录保存在各自的客户端。桌面版默认独立运行，使用进程内状态。选择的设备、当前页、勾选项等属于各窗口的本地状态。

## 行为与边界

- 两端使用同一份 React、TypeScript 与 CSS 构建产物。桌面使用 Tauri IPC，浏览器同源访问 `/api/v1`。相同版本提供相同的对话、模型库、运行管理和开发者演练，浏览器外框、系统字体、缩放、剪贴板权限和窗口宽度由访问端决定。
- 服务只绑定 IPv4 回环地址。Host 接受 127.0.0.1 或 localhost，端口必须与服务一致。浏览器的 Origin 必须与 Host 一致。请使用上面的本地隧道，避免将端口暴露给其他主机。
- 仅适用于可信的单用户环境。同机能访问该端口的进程也能管理下载、启动和停止模型。当前没有账号认证。请勿映射至公网或不受信任的共享网络。
- 关闭浏览器不影响独立后台。关闭隧道仅断开访问。Ctrl+C 结束服务后，已下载权重与未完成的 .part 文件保留。重新启动服务后可继续下载或重新加载模型。
- 启动输出为 `API only` 时说明该程序没有嵌入页面。使用 server 包或按下文重新构建。

## 在构建机上编译

在源码根目录使用 Rust stable 和 Node.js 24。打包服务器无需安装 Tauri 系统依赖。

```sh
npm ci --ignore-scripts
npm run build:server
npm run test:server
```

将 `target/server/release/fastllm-hub` 或 `fastllm-hub.exe` 单独复制到相同架构和系统的服务器。发布用 Linux x86-64 还可在 Linux 构建机上运行

```sh
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --locked --release -p fastllm-hub --target x86_64-unknown-linux-musl --no-default-features --features web
```

产物位于 `target/x86_64-unknown-linux-musl/release/fastllm-hub`。使用前先构建前端。测试默认检查本机 server 产物，设置 `FASTLLM_HUB_SERVER` 可指定其他可在当前系统执行的版本。

精简版只带 Web 和 API，省去打包、签发、验签和还原命令。需要同时使用离线发布工具时，前端构建完成后运行 `cargo build --locked --release -p fastllm-hub --features web`，产物在 `target/release/`。两种构建都不需要图形桌面。
