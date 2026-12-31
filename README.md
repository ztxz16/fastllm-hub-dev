# FastLLM Hub

在自己的显卡上运行大模型。可以从桌面启动对话，也可以在没有显示器的 Linux 服务器上，直接用一条命令启动模型和推理 API。

[下载与版本](https://github.com/ztxz16/fastllm-hub/releases) · [ModelScope 镜像](https://modelscope.cn/models/huangyuyang/fastllm-hub) · [官网](https://fastllm.com.cn) · [命令行手册](spec/CLI_V1.md) · [从源码构建](#从源码构建)

| 使用方式 | 从这里开始 |
|---|---|
| 桌面应用 | [选择安装包](spec/PORTABLE.md) → 模型库 → 新增启动项 → 启动 → 对话 |
| 纯命令行 | [准备权重](spec/CLI_V1.md#模型和下载) → `run MODEL --dry-run` 预览 → `serve MODEL` 启动 → `bench` 测速 |
| 无桌面服务器上的网页 | 服务器运行 `./fastllm-hub serve 17861`，通过 [SSH 本地转发](spec/HEADLESS.md#启动和访问)访问 |
| 接入已有应用 | [推理 API](spec/ENGINE_API.md) 支持 Chat Completions、Completions、Responses 和 Messages，具体能力随模型变化 |

模型、下载、GPU 和进程都由运行 Hub 的机器管理。网页和桌面共用操作界面，命令行使用同一套[自动规划和启动配置](spec/LAUNCH_V1.md)。

在「模型库 → 查找配置」按显卡、模型和上下文筛选实测方案，选择「使用配置」核对资源和下载量。也可以浏览[在线配置库](https://fastllm.com.cn/bench/configs/)，或在模型库首页直接粘贴[速度图或配置码](spec/BENCH.md)。确认后才会下载或运行。

## 快速开始

Linux x86_64 只需下载一个 `fastllm-hub-linux-x86_64.tar.xz`，支持 NVIDIA SM70、75、80、86、89、120。Hub 根据所选 GPU 自动选择对应引擎。解压后保留 `engines/`、`agents/` 和共享库的目录结构。模型权重单独下载。Windows 客户端需要 WebView2，本机推理还需匹配的 Windows 引擎。

### 已有权重

在解压目录执行。把路径改成模型目录或 GGUF 首个分片。

```sh
./fastllm-hub doctor
./fastllm-hub run /data/models/Hy4.1-flash-INT4 --devices 0 --context 8K --dry-run
./fastllm-hub serve /data/models/Hy4.1-flash-INT4 --devices 0 --context 8K --port 8000
```

### 从模型库下载

在桌面或网页中，进入「模型库 → 模型管理 → 模型库」，选精度并下载。回到首页新增启动项，选择模型和场景。已有文件也可直接导入，取消关联会保留原文件。

在终端可以完成相同的文本部署流程。下面使用 Qwen4 NVFP4，下载前先检查设备和磁盘。

```sh
./fastllm-hub list
./fastllm-hub doctor --model qwen4
./fastllm-hub pull qwen4
./fastllm-hub preset save 日常 qwen4 --profile speed
./fastllm-hub run qwen4 --preset 日常 --dry-run
./fastllm-hub serve qwen4 --preset 日常 --port 8000
```

两种方式任选一种。等待 `ready` 后，在同机另一个终端执行以下命令。带 Web 的版本可直接打开 [http://127.0.0.1:8000/](http://127.0.0.1:8000/)。

```sh
./fastllm-hub ps --connect 8000
./fastllm-hub bench --connect 8000
./fastllm-hub metrics --connect 8000
./fastllm-hub api status --connect 8000
```

推理地址为 `http://127.0.0.1:8000/v1`。用 `./fastllm-hub api-key --connect 8000` 在可信终端读取密钥。`stop --connect 8000` 卸载模型，Ctrl+C 退出前台服务。Hub 的管理端口仅适用于可信单用户本机环境，请勿直接暴露到公网。

## 调参从场景开始

直接查单个参数用 `./fastllm-hub help --chunk`。完整中文手册已内置，运行 `./fastllm-hub help cli` 即可离线阅读。

| 场景 | 目标 | 预览示例 |
|---|---|---|
| 高速 | 单人交互，优先动态推测，目标 128K | `./fastllm-hub run qwen4 --profile speed --dry-run` |
| 长上下文 | 在资源允许时尽量接近模型上限 | `./fastllm-hub run qwen4 --profile long --dry-run` |
| 多并发 | 默认目标 4 路，可指定容量 | `./fastllm-hub run qwen4 --profile api --concurrency 2 --dry-run` |

加 `--devices 0` 固定显卡，`--gpu-memory 24G` 设定**每卡**显存预算，`--host-memory 64G` 设定整机主存预算。`--dry-run` 会列出候选和对应启动命令，方便检查是否用到混推、预填充分块、KV 精度与推测解码。

「启动配置」可以快速选择自动、64K、128K、256K 或 1M，也可手填 token 数。模型上限和预算决定可用长度。选择「长上下文」并保持长度自动，Hub 会尝试用足可用容量。

显存紧张时，试试 `./fastllm-hub run qwen4 --context 128K --kvmem 16K --dry-run`。这会保留 128K 上下文，让 16K KV 常驻 GPU，其余使用主存。图形界面在「启动配置 → 高级参数 → KVMem」设置，预览会提示显存和主存变化。详见[界面设置](spec/MODELS.md#选择上下文和-kvmem)和[命令行用法](spec/CLI_V1.md#kvmem-分层缓存)。

[参数范围和取舍](spec/CLI_V1.md#启动参数) · [各模型配置示例](spec/CLI_V1.md#按模型调参) · [保存与复现](spec/CLI_V1.md#预设和复现) · [测速和排查](spec/CLI_V1.md#测速和排查)

## 模型与工作台

| 类型 | 支持的模型 | 入口 |
|---|---|---|
| 文本、代码、工具调用 | Qwen4 35B A3B、[Muse Glimmer 1.5 30B](spec/FASTMUSE.md)、NemoChonk Nano 95B A7B Preview、DeepSeek V4.1 Flash、[混元 Hy4.1 Flash](spec/FASTHY4FLASH.md) | [模型库](spec/MODELS.md) · `list` |
| 图片 | Qwen-Image-2.1、MiniMax-H3-Image | [工作台](spec/MODELS.md#工作台) · `list media` |
| 视频 | MiniMax-H3、Pika-H3-Flex、MAGI-2 NVFP4 | [媒体部署](spec/CLI_V1.md#媒体部署) · `media sources` |
| 世界模型 | HY-NOMAS | [媒体引擎](spec/FASTPLUGIN.md) · `media list` |

- **模型管理** 支持选择模型库目录、从 ModelScope 断点续传、校验与修复、复用相同文件、只读导入外部权重。用 `list draft` 查看外置草稿。具体架构和精度支持以实际引擎与预检为准。
- **对话和 Agent** 共用运行中的文本模型。支持 [FastAgent](spec/HEADLESS.md#fastagent)、DeepSeek Harness、Codex 和 OpenCode。文本模型和媒体服务就绪后，FastAgent 可使用可用的媒体工具。一个节点同时管理一个文本服务及图片、视频、世界模型各一个服务。
- **仪表盘** 显示显存、设备活动、首字时间、Prefill、Decode 和缓存命中。可[导出测速图、分享配置或按相同设备复现](spec/BENCH.md)。无桌面时用 `metrics --json` 获取同源数据。
- **更新** 在「运行管理 → 更新中心」查看绿色包版本。模型和应用分开管理。更换目录前请保留 Agent 数据，详见[安装与更新](spec/PORTABLE.md)。

<details>
<summary>Agent 工作区与会话</summary>

- FastAgent 使用原生 Studio。项目、会话、文件审阅和撤销记录保存在节点，模型和上下文由 Hub 管理。支持在隔离环境中执行命令，默认审阅后写入。[安装与使用](spec/HEADLESS.md#fastagent)
- DeepSeek Harness 默认打开随所选版本发布的官方 Web 工作区。顶部可返回 FastLLM Hub、切换版本、停止工作区或访问旧版会话。官方会话保存在推理节点。[启用节点工作区](spec/HEADLESS.md#节点工作区)后，可从原生目录选择器打开项目、浏览文件和保存修改。
- Codex 使用官方 app-server 创建和恢复线程。FastLLM Hub 提供任务侧栏、输入框和补丁审阅界面。节点保存已发送的内容和回复，本机删除会话只清理客户端记录。
- Codex、OpenCode 和 Harness 旧版会话独立管理项目、置顶、搜索、分支、归档与导出。Ctrl+K 搜索会话，Ctrl+Shift+O 新建会话，Enter 发送，Shift+Enter 换行。生成时可停止，重新打开会话时会查询尚未完成的任务。
- Codex 和 OpenCode 从「打开工作区」选择或创建项目，保存的文件与 Harness 的 `/workspace` 子目录共享。切换工作区新建会话。
- 选择本机项目文件夹后，在输入框键入 @ 引用文件，或直接拖放多个 UTF-8 文本。模型只接收选中的内容和最近的会话上下文。会话与已发附件保存在当前客户端的本地存储中。刷新后需重新选择文件夹以引用其他文件。请勿发送密钥或敏感内容。
- 支持代码块复制和标准 unified diff 补丁的分文件预览与下载。只读模式仅提供建议。Codex 和 OpenCode 选定项目后可写入文件，终端命令仍关闭。Agent 进程由 Linux 节点运行，通过当前模型声明的兼容协议推理。Codex 使用官方 CLI 和本地模型，不接入 ChatGPT 账号或同步云端会话。

</details>

## 运行环境

普通文本推理无需安装 Python、Node.js 或 npm。Linux 绿色包包含 Agent 所需的运行组件，下载权重需要 curl，部分媒体工作流需要 ffmpeg。`FASTLLM_HUB_HOME` 指定 Hub 数据目录，`CUDA_VISIBLE_DEVICES` 限制可见显卡。管理员可按需[指定程序、权重和外置草稿路径](spec/CLI_V1.md#环境与更新)。

<details>
<summary>仪表盘统计口径</summary>

Agent 工作台单独记录每次任务的总耗时和 CLI 报告的输出 token 数。任务耗时包含进程启动。展开工作区的「模型调用」可查看模型调用次数、累计推理时间、输入、命中与输出。仪表盘按真实模型请求计数，一个任务可对应多条记录。

- 统计经过 FastLLM Hub 的对话、Agent、API 与性能测试。非流式仅统计用量与总耗时。服务端采集请求开始、首次非空输出、最后一次非空输出和结束时间，并读取引擎报告的 token 数。浏览器轮询和 SSH 传输不计入。
- 有效 Prefill 采用未命中缓存的输入 token 总量除以相应请求的首字时间总和，含分词、排队和首次输出。Decode 用输出数减一除以首末输出间隔，按时间加权。峰值取输出至少 16 个 token 的单轮最高值。P50 与 P95 取首字延迟升序排列后的最近秩。
- 后台在 `metrics-v1.json` 中保存最近 24 小时最多 512 轮推理统计。错误与取消在明细中显示，不参与速度和用量汇总。直连引擎的请求只进入原生计数，不进入历史明细。统计文件不保存正文和密钥。
- 在仪表盘点击「性能测试」执行固定英文提示词，温度 0，最多输出 128 tokens。按实际输入输出、命中和上下文对比最近两轮。节点资源由后台采集。引擎区域显示本次启动的累计值、逻辑 KV 与可用的推测和图回放计数。前缀复用及可用指标以当前服务上报为准。

</details>

## 从源码构建

[源码仓库](https://github.com/ztxz16/fastllm-hub-dev) 与 [发行仓库](https://github.com/ztxz16/fastllm-hub) 分开维护。单独克隆 Hub 可构建 CLI、Web 和桌面客户端。推理引擎独立编译，也可使用匹配的发行包。早期源码克隆可用 `git remote -v` 核对远端，源码应指向 `ztxz16/fastllm-hub-dev`。

准备 Rust stable、Cargo、原生 C 编译器与链接器。按需要选一条构建路线。

```sh
# 仅 CLI 和本机服务，无需前端依赖
cargo build --locked --release -p fastllm-hub
```

Web 和桌面端需要 Node.js 24 与 npm。桌面另需 [Tauri 系统开发依赖](https://v2.tauri.app/start/prerequisites/)。Windows 可用 `npm.cmd`。

```sh
npm ci --ignore-scripts
npm run build
# 带 Web 页面的服务
cargo build --locked --release -p fastllm-hub --features web
# 需要桌面端时再构建
cargo build --locked --release -p fastllm-hub-desktop
```

产物位于 `target/release/`。`npm run desktop` 启动桌面调试版。前端热更新可在两个终端分别执行 `cargo run --locked -- serve` 和 `npm run dev`，访问 [开发页面](http://127.0.0.1:5173/)。

<details>
<summary>代码入口、协议与维护者工具</summary>

[引擎与指标规范](spec/ENGINE_V1.md) · [扩展接口](spec/EXTENSIONS.md) · [控制请求](spec/request.v1.schema.json) · [统一发布](spec/RELEASE.md) · [发布目录](spec/catalog.v1.schema.json)

| 入口 | 用途 |
|---|---|
| `src/model_cli.rs`、`src/model_cli/` | 用户命令行和本机节点控制 |
| `src/studio/launch.rs`、`planner.rs`、`ui/Launch.tsx` | 解析参数、规划设备与资源、生成预览和启动命令 |
| `src/studio/`、`ui/Studio.tsx` | 模型管理、服务、推理 API、Agent 与媒体工具 |
| `src/server.rs`、`src/control.rs`、`desktop/` | 回环服务、控制协议与桌面入口 |
| `src/catalog.rs`、`src/release.rs`、`src/cli.rs` | 组件目录、离线发布与校验工具 |

`cargo test --locked` 运行源码内测试，`npm run check` 检查前端类型。独立回归套件位于相邻的 `fastllm-acceptance/hub`，维护者安装其依赖后可使用 `npm test` 和 `npm run test:rust`。`release-tools` 提供离线打包和签名工具。macOS 端到端支持尚未确认。

</details>
