# FastLLM Hub · 本地大模型与智能体工作台

Local AI & Agent Workspace

FastLLM Hub 用同一份 React / TypeScript 界面提供 Tauri 2 桌面端和无桌面服务器的浏览器端。Rust 管理下载、文件校验、推理进程和流式输出。引擎独立运行。四个引擎按 [Engine API v1 与 Metrics v1](spec/ENGINE_V1.md) 独立构建与发布。

## 开始使用

Linux 节点可用 fastq4 加载 Qwen4-35B-A3B 的 NVFP4 和 FP8 版本，用 [fastmuse](spec/FASTMUSE.md) 加载 Muse Glimmer 30B FP8 Block，也可挂载 fastnano 与 fastdsv41 的本地 Safetensors 权重。

1. 按[无桌面部署](spec/HEADLESS.md)启动服务并转发端口。浏览器或 Windows 桌面均能连接推理节点。使用 WebView2 的桌面端可执行 `& '.\FastLLM Hub.exe' --connect 17862`。不传端口时 `--connect` 默认访问 17861。
2. 在「模型库」选择已安装模型或发起下载。点击「启动模型」，在[启动配置](spec/LAUNCH_V1.md)预览设备、上下文、并发和显存估算，确认后等待预热。温度、系统提示词和输出上限按请求调整。
3. 进入「仪表盘」查看每轮吞吐、首字时间、输入输出及缓存命中。可按量化版本、15 分钟、1 小时、24 小时筛选。浏览器可直接打开 [默认服务的仪表盘](http://127.0.0.1:17861/#dashboard)。
4. 在 [Agent 工作台](http://127.0.0.1:17861/#agents) 打开 [Codex](http://127.0.0.1:17861/#agents/codex)、[DeepSeek Harness](http://127.0.0.1:17861/#agents/dsh) 或 [OpenCode](http://127.0.0.1:17861/#agents/opencode)。在工作台或各自侧栏可安装、切换或切回已保留的版本。首次使用见[节点配置](spec/HEADLESS.md#启用-agent)。
5. 点击侧栏底部的节点进入「运行管理」，核对启动时间、进程、设备和权重目录。每个后台同时支持一个推理进程和一个模型下载任务。Agent、对话和 API 共享引擎报告的并发容量。调整运行配置需要重启模型，切换前会检查在途请求。

已建立本地隧道到 17862 时，可以运行 `fastllm-hub.exe serve 17861 --connect 17862`，在 17861 使用本地页面并让推理节点处理全部工作台请求。两个入口共享运行状态和仪表盘。对话记录保留在各自的客户端和浏览器来源中，最多携带最近 40 条非空历史消息。

## 统一命令行

[FastLLM Hub CLI v1](spec/CLI_V1.md) 支持模型别名、本机目录、节点预设和预览。图形界面可直接复制选中方案的启动命令。四个独立引擎也可使用相同的启动参数。

```sh
fastllm-hub list
fastllm-hub run muse --context 16K --concurrency 2 --dry-run
fastllm-hub run qwen4 --profile agent --context 64K --concurrency 2 --dry-run
fastllm-hub serve qwen4 --port 8000 --context 64K --concurrency 2
```

另开终端运行 `fastllm-hub ps --connect 8000`、`fastllm-hub bench --connect 8000` 或 `fastllm-hub stop --connect 8000`。

## Agent 子页面

- DeepSeek Harness 默认打开随所选版本发布的官方 Web 工作区。顶部可返回 FastLLM Hub、切换版本、停止工作区或访问旧版会话。官方会话保存在推理节点。[启用节点工作区](spec/HEADLESS.md#节点工作区)后，可从原生目录选择器打开项目、浏览文件和保存修改。
- Codex 使用官方 app-server 创建和恢复线程。FastLLM Hub 提供任务侧栏、输入框和补丁审阅界面。节点保存已发送的内容和回复，本机删除会话只清理客户端记录。
- Codex、OpenCode 和 Harness 旧版会话独立管理项目、置顶、搜索、分支、归档与导出。Ctrl+K 搜索会话，Ctrl+Shift+O 新建会话，Enter 发送，Shift+Enter 换行。生成时可停止，重新打开会话时会查询尚未完成的任务。
- Codex 和 OpenCode 从「打开节点工作区」选择或创建项目，保存的文件与 Harness 的 `/workspace` 子目录共享。切换工作区新建会话。
- 选择本机项目文件夹后，在输入框键入 @ 引用文件，或直接拖放多个 UTF-8 文本。模型只接收选中的内容和最近的会话上下文。会话与已发附件保存在当前客户端的本地存储中。刷新后需重新选择文件夹以引用其他文件。请勿发送密钥或敏感内容。
- 支持代码块复制和标准 unified diff 补丁的分文件预览与下载。只读模式仅提供建议。节点工作区允许写入，终端命令仍关闭。Agent 进程由 Linux 节点运行，通过当前模型声明的兼容协议推理。Codex 使用官方 CLI 和本地模型，不接入 ChatGPT 账号或同步云端会话。

## 模型选择与更新

- 模型库在节点空闲且只检测到一张可见 GPU 时估算候选。可用显存扣除总容量的 10% 或 2 GiB 中较大者，再按权重文件大小筛选，优先已安装、体积较小的版本。此估算无法保证当前驱动、架构或上下文能加载。运行中显示实测模型和最近一次同上下文测试的 Decode。
- 在「运行管理」的更新中心查看平台版本、引擎配置、已安装权重和三个 Agent 的版本。可从本机发布清单安装或切换 Agent。平台及推理引擎仍由部署端升级，没有连接线上更新源。

## 运行环境

| 配置项 | 用途 |
| --- | --- |
| FASTLLM_HUB_HOME | 数据根目录。Windows 默认为 `%LOCALAPPDATA%\FastLLM Hub`，Linux 默认为 `$XDG_DATA_HOME/fastllm-hub` 或 `~/.local/share/fastllm-hub` |
| FASTLLM_HUB_FASTQ4 | fastq4 可执行文件绝对路径。默认查找数据目录或程序旁的 `engines/fastq4/fastq4` |
| FASTLLM_HUB_QWEN4_DIR | 已有 NVFP4 权重目录的绝对路径 |
| FASTLLM_HUB_QWEN4_FP8_DIR | 已有 FP8 权重目录的绝对路径 |
| FASTLLM_HUB_FASTQ4_DFLASH_DIR | Qwen4 专用 DFlash2 草稿目录 |
| FASTLLM_HUB_FASTMUSE / FASTLLM_HUB_FASTMUSE_DIR | fastmuse 程序与可选的 Muse Glimmer 30B FP8 Block 本地权重目录的绝对路径。省略权重目录时可用 `fastllm-hub pull muse` |
| FASTLLM_HUB_FASTMUSE_DFLASH_DIR | 可选的 Muse DFlash2 草稿目录。未设置时 Muse 使用普通解码 |
| FASTLLM_HUB_FASTNANO / FASTLLM_HUB_FASTNANO_DIR | fastnano 程序与 NemoChonk Nano 95B A7B Preview 原始四分片权重目录的绝对路径 |
| FASTLLM_HUB_FASTDSV41 / FASTLLM_HUB_FASTDSV41_DIR | fastdsv41 程序与 DeepSeek V4.1 Flash HF 权重目录的绝对路径 |
| FASTLLM_HUB_AGENT_HOME | 可选的 Linux x86_64 节点专用目录，存放 Node.js、缓存、临时任务、各 Agent 版本、Harness 工作区与 Codex 线程 |

fastnano、fastdsv41 在设置各自目录后显示。程序也可放入数据目录或平台程序旁的 `engines/<引擎名>/<引擎名>`。两者只读挂载，由管理员提供权重。启动时读取索引，检查所需文件存在且非空，加载前复核文件大小，不做下载或完整哈希校验。

Qwen4 可直接挂载匹配的模型目录。启动前核对[内置清单](src/studio/models.json)中每个文件的名称和大小。新下载使用系统 curl 从清单指定的 Hugging Face 仓库拉取分片，支持断点续传，每个分片通过 SHA-256 校验后整套目录才会被启用。下载路径为数据根目录下的 models。当前下载清单包含两套 Qwen4 与一套 Muse 权重。远端仓库若受限或发生文件变更，下载可能失败。可在「运行管理」检查模型来源。发布包不包含引擎或权重。Windows 完整推理需连接 Linux 节点。

## API 服务

打开 [API 服务](http://127.0.0.1:17861/#api)，开启后复制本机 Base URL、模型 ID 和密钥。支持 Chat Completions、传统 Completions、无状态 Responses 及 Messages 的引擎子集。通过 `/v1/capabilities` 查看当前支持范围，通过 `/v1/metrics` 读取仪表盘。详见[接口说明与三引擎对照](spec/ENGINE_API.md)。密钥仅用于推理 API，工作台管理接口仍限可信单用户本机访问。

## 指标口径

Agent 工作台单独记录每次任务的总耗时和 CLI 报告的输出 token 数。任务耗时包含进程启动。展开工作区的「模型调用」可查看模型调用次数、累计推理时间、输入、命中与输出。仪表盘按真实模型请求计数，一个任务可对应多条记录。

- 统计经过 FastLLM Hub 的对话、Agent、API 与性能测试。非流式仅统计用量与总耗时。服务端采集请求开始、首次非空输出、最后一次非空输出和结束时间，并读取引擎报告的 token 数。浏览器轮询和 SSH 传输不计入。
- 有效 Prefill 采用未命中缓存的输入 token 总量除以相应请求的首字时间总和，含分词、排队和首次输出。Decode 用输出数减一除以首末输出间隔，按时间加权。峰值取输出至少 16 个 token 的单轮最高值。P50 与 P95 取首字延迟升序排列后的最近秩。
- 后台在 `metrics-v1.json` 中保存最近 24 小时最多 512 轮推理统计。错误与取消在明细中显示，不参与速度和用量汇总。直连引擎的请求只进入原生计数，不进入历史明细。统计文件不保存正文和密钥。
- 在仪表盘点击「性能测试」执行固定英文提示词，温度 0，最多输出 128 tokens。按实际输入输出、命中和上下文对比最近两轮。节点资源由后台采集。引擎区域显示本次启动的累计值、逻辑 KV 与可用的推测和图回放计数。前缀复用及可用指标以当前服务上报为准。

## 开发者功能

[统一发布规范](spec/RELEASE.md) · [Agent 和 CUA](spec/EXTENSIONS.md) · [发布目录 Schema](spec/catalog.v1.schema.json) · [请求 Schema](spec/request.v1.schema.json)

「开发者演练」保留共享库、差分更新规划和工具审批演示，使用示例数据，不执行 Agent 或 CUA。命令行的离线打包、签名和暂存需要启用 release-tools 的完整版 CLI。精简服务器只提供 Web 和 API。

```sh
fastllm-hub check examples/catalog.json
fastllm-hub plan examples/catalog.json examples/device.json fastq4 fastnano
```

## 从源码构建

后端使用 Rust stable、Cargo、原生 C 编译器与链接器。桌面需要对应平台的 [Tauri 系统开发依赖](https://v2.tauri.app/start/prerequisites/)。前端开发和测试使用 Node.js 24 与 npm。Windows 可使用 npm.cmd。两份依赖锁文件都在仓库内。

仅构建 CLI 和本机 API 时，在根目录运行 `cargo build --locked --release`。不需要前端、桌面库或 Node.js，此构建不包含浏览器页面。

完整构建及验证按顺序运行

```sh
npm ci --ignore-scripts
npm test
npm run build
cargo fmt --all --check
cargo test --locked --workspace --features web
cargo clippy --locked --workspace --features web --all-targets -- -D warnings
cargo build --locked --release --workspace --features web
```

产物位于 `target/release/`。Windows 发布时将 `fastllm-hub-desktop.exe` 命名为 `FastLLM Hub.exe`，命令行程序保留 `fastllm-hub.exe`。在有桌面会话的环境运行 `fastllm-hub-desktop --smoke-test`，隐藏窗口成功读取模型清单后返回 0，读取失败返回 1，20 秒超时返回 2。加 `--connect` 可检查已启动的独立后台。前端热更新使用 `cargo run --locked -- serve` 和另一个终端的 `npm run dev`，访问 http://127.0.0.1:5173/ 。`npm run desktop` 构建静态页面并启动调试版桌面。

## 代码入口

| 文件 | 职责 |
| --- | --- |
| src/catalog.rs | 发布目录、组件合并、运行库依赖、兼容性与下载计划 |
| src/release.rs、src/cli.rs | 本地打包、差分恢复、签名和临时目录发布 |
| src/studio/、ui/Studio.tsx | 模型下载与校验、进程管理、对话和运行界面 |
| src/studio/agents.rs、src/studio/harness.rs、src/studio/surface.rs、src/studio/codex.rs、src/studio/bridge.rs、ui/Agents.tsx、ui/agentThreads.ts、ui/AgentReview.tsx | 版本管理、Agent 任务执行与历史结果 |
| src/studio/planner.rs、ui/Launch.tsx、spec/launch_v1.h | 自动规划、参数预设和启动前复核 |
| src/studio/gateway.rs、ui/ApiService.tsx | 本机推理入口、协议转发与密钥管理 |
| src/studio/metrics.rs、src/studio/hardware.rs、ui/Dashboard.tsx | 请求统计、资源采集与性能测试 |
| src/control.rs、src/server.rs | 版本化接口、任务状态机和回环 HTTP |
| desktop/ | Tauri 窗口、内嵌服务或固定回环地址的客户端 |
| ui/api.ts、ui/main.tsx | 类型化请求、目标设备演练、审批和事件视图 |
| tests/、examples/、spec/ | 回归测试、样例、可机读协议与接入说明 |

Linux 节点实测覆盖 NVFP4 和 FP8 的加载、回复及仪表盘。Windows 已验证浏览器与桌面连接。macOS 尚未实测。
