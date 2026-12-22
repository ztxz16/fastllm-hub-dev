# FastLLM Hub · 本地大模型与智能体工作台

Local AI & Agent Workspace

FastLLM Hub 用同一份 React / TypeScript 界面提供 Tauri 2 桌面端和无桌面服务器的浏览器端。Rust 管理下载、文件校验、推理进程和流式输出。引擎独立运行。平台无需修改 fastq4、fastnano、fastdsv41 仓库。

## 开始使用

推理由 Linux 节点上的 fastq4 执行。当前模型库提供 Qwen4-35B-A3B 的 NVFP4 和 FP8 两个版本。fastnano 和 fastdsv41 保留独立发布接口，暂未开放直接加载。

1. 按[无桌面部署](spec/HEADLESS.md)启动服务并转发端口。浏览器或 Windows 桌面均能连接推理节点。使用 WebView2 的桌面端可执行 `fastllm-hub-desktop.exe --connect 17862`。不传端口时 `--connect` 默认访问 17861。
2. 在「模型库」选择已安装模型或发起下载。点击「启动模型」，完成预热后进入对话。可调整温度、系统提示词和输出上限。上下文设置在下次启动时生效。
3. 进入「仪表盘」查看每轮吞吐、首字时间、输入输出及缓存命中。可按量化版本、15 分钟、1 小时、24 小时筛选。浏览器可直接打开 [默认服务的仪表盘](http://127.0.0.1:17861/#dashboard)。
4. 在「运行管理」核对启动时间、进程、设备和权重目录。每个后台同时支持一个推理进程、一个对话请求和一个下载任务。切换模型需要确认。

已建立本地隧道到 17862 时，可以运行 `fastllm-hub.exe serve 17861 --connect 17862`，在 17861 使用本地页面并让推理节点处理全部工作台请求。两个入口共享运行状态和仪表盘。对话记录保留在各自的客户端和浏览器来源中，最多携带最近 40 条非空历史消息。

## 运行环境

| 配置项 | 用途 |
| --- | --- |
| FASTLLM_HUB_HOME | 数据根目录。Windows 默认为 `%LOCALAPPDATA%\FastLLM Hub`，Linux 默认为 `$XDG_DATA_HOME/fastllm-hub` 或 `~/.local/share/fastllm-hub` |
| FASTLLM_HUB_FASTQ4 | fastq4 可执行文件绝对路径。默认查找数据目录或程序旁的 `engines/fastq4/fastq4` |
| FASTLLM_HUB_QWEN4_DIR | 已有 NVFP4 权重目录的绝对路径 |
| FASTLLM_HUB_QWEN4_FP8_DIR | 已有 FP8 权重目录的绝对路径 |

可直接挂载匹配的模型目录。启动前核对[内置清单](src/studio/models.json)中每个文件的名称和大小。新下载使用系统 curl 从清单指定的 Hugging Face 仓库拉取分片，支持断点续传，每个分片通过 SHA-256 校验后整套目录才会被启用。下载路径为数据根目录下的 models。当前清单依据已验证的两套本地权重生成。远端仓库若受限或发生文件变更，下载可能失败。可在「运行管理」检查模型来源。发布包不包含引擎或权重。Windows 完整推理需连接 Linux 节点。

## 指标口径

- 指标来自 FastLLM Hub 转给 fastq4 的流式对话。服务端采集请求开始、首次非空输出、最后一次非空输出和结束时间，并读取引擎报告的 token 数。浏览器轮询和 SSH 传输不计入。
- 有效 Prefill 采用未命中缓存的输入 token 总量除以相应请求的首字时间总和，含分词、排队和首次输出。Decode 用输出数减一除以首末输出间隔，按时间加权。峰值取输出至少 16 个 token 的单轮最高值。
- 后台在 `metrics-v1.json` 中保存最近 24 小时最多 512 轮成功请求的统计，下次写入会清理过期样本。仅保存数值、模型 ID 和结束状态。错误、取消、直接访问引擎端口的请求不计入。切换模型或刷新页面后仍可查看。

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

产物位于 `target/release/`。在有桌面会话的环境运行 `fastllm-hub-desktop --smoke-test`，隐藏窗口成功读取模型清单后返回 0，读取失败返回 1，20 秒超时返回 2。加 `--connect` 可检查已启动的独立后台。前端热更新使用 `cargo run --locked -- serve` 和另一个终端的 `npm run dev`，访问 http://127.0.0.1:5173/ 。`npm run desktop` 构建静态页面并启动调试版桌面。

## 代码入口

| 文件 | 职责 |
| --- | --- |
| src/catalog.rs | 发布目录、组件合并、运行库依赖、兼容性与下载计划 |
| src/release.rs、src/cli.rs | 本地打包、差分恢复、签名和临时目录发布 |
| src/studio/、ui/Studio.tsx | 模型下载与校验、进程管理、对话和运行界面 |
| src/control.rs、src/server.rs | 版本化接口、任务状态机和回环 HTTP |
| desktop/ | Tauri 窗口、内嵌服务或固定回环地址的客户端 |
| ui/api.ts、ui/main.tsx | 类型化请求、目标设备演练、审批和事件视图 |
| tests/、examples/、spec/ | 回归测试、样例、可机读协议与接入说明 |

Linux 节点实测覆盖 NVFP4 和 FP8 的加载、回复及仪表盘。Windows 已验证浏览器与桌面连接。macOS 尚未实测。
