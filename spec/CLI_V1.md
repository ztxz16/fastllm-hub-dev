# FastLLM Hub CLI v1

FastLLM Hub 按模型选择引擎，CLI、Web 和桌面端共用 [Launch v1](LAUNCH_V1.md)。日常操作只需要一个 `fastllm-hub`。平台使用 Rust，独立引擎使用 C++ / CUDA。普通命令无需 Python 或 Node.js。

## 环境诊断

```sh
fastllm-hub doctor
fastllm-hub doctor --model qwen4
fastllm-hub doctor --connect 17861 --model muse --json > node-report.json
```

默认检查当前节点的 GPU、驱动、可用资源、下载工具和已安装引擎。指定主模型后只检查对应引擎，并查看模型目录、剩余下载空间和文件状态。最近一次启动失败提示属于节点，可能来自其他模型。独立运行时没有已退出进程的错误历史。

诊断使用引擎的 `--describe-json`，不下载、加载或校验整套权重。需要完整校验时使用 `model verify MODEL`，估算给定配置的显存需求时使用 `run MODEL --dry-run`。导出前请核对报告中的硬件和软件信息。

控制请求 `node.doctor` 接受空对象或包含主模型 `id` 的对象。收到 `{"checking":true}` 后用相同参数继续查询，直到返回 `fastllm.doctor.v1`。自动化读取报告的 `status`，取值为 `ok`、`warning` 或 `error`。诊断完成时 CLI 正常退出，命令失败才返回非零退出码。

## 第一次启动

在有权重和引擎的节点上运行。先查看可用模型，再预览和启动。

```sh
fastllm-hub list
fastllm-hub pull qwen4-35b-nvfp4
fastllm-hub run qwen4 --profile api --context 64K --concurrency 2 --dry-run
fastllm-hub run qwen4 --profile api --context 64K --concurrency 2
```

`run` 默认复用 127.0.0.1 上的 17861 节点。没有节点时在前台创建服务，Ctrl+C 退出。在另一个终端运行以下命令。

```sh
fastllm-hub ps
fastllm-hub run qwen4 --prompt "用一句话介绍你自己" --max-tokens 128
fastllm-hub bench
fastllm-hub preset save my-agent
fastllm-hub preset list
fastllm-hub stop
fastllm-hub run qwen4 --preset my-agent --context 32K
```

- 已有同名模型就绪且未指定启动选项时，`run` 复用进程。指定启动选项会重新规划并启动，替换模型前检查在途请求。只有 `--prompt` 且没有节点时，生成完即释放临时进程。
- `stop` 卸载当前模型，节点保持可用。`bench` 与仪表盘使用相同的单请求样例。Prefill 估计值用未缓存输入除以首 token 延迟，Decode 使用首末输出时间差。短输出或全缓存时相应速率可能为空。
- `pull` 支持断点续传和校验。交互输出会在下载前检查运行环境并显示警告，仍可预先下载权重。`--json` 保留直接下载行为。已安装时直接返回。所有内置模型均用 ModelScope 固定版本。使用 `model verify MODEL` 复核，`model discard MODEL confirm` 清理未完成下载，`model remove MODEL confirm` 移除由 Hub 管理的整套权重。外部挂载不允许删除。
- `downloads list` 显示任务与进度。连接运行中的节点后使用 `downloads add MODEL`、`downloads pause MODEL`、`downloads resume MODEL`、`downloads next MODEL` 和 `downloads cancel MODEL` 管理后台队列。取消保留文件，运行中的任务需要先暂停。可用 `--connect PORT` 指定服务。
- `model repair MODEL` 逐文件校验受管权重，仅重新下载缺失和损坏的文件。参见[模型库和下载管理](MODELS.md)。
- 在推理节点本机用 `storage library DIR` 指定模型库文件夹。新下载使用该位置，已有模型和续传任务保留原位置。
- 用 `storage import DIR` 只读导入一份完整的本地模型或草稿，`storage detach MODEL` 取消关联，保留磁盘文件。
- `storage add DIR` 授权 Web 端访问已有目录，登记时不会扫描。`storage list` 列出授权目录和容量，`storage default ID` 设为当前模型库，`storage remove ID` 移除空闲位置的登记。`storage scan ID` 手动查找外部模型，`storage import ID KEY` 按结果导入单个模型。
- `downloads add MODEL --with-draft` 同时添加匹配的 DFlash2，省略参数只下载主模型。已安装主模型时可单独执行 `pull qwen4-dflash2` 或 `pull muse-dflash2`。
- `--json` 输出便于脚本处理。预览用 `--dry-run`，候选编号从 0 开始，`--candidate 1` 选第一个备选。预算不足、固定参数冲突或候选不存在时 Hub 命令以非零状态退出。
- 管理命令可使用 `--connect PORT` 指定正在运行的本机 Hub 服务。该选项只接受端口号，连接失败即报错。`serve` 总是在本机启动独立服务。

- `bench card --json` 生成四轮[测速数据](BENCH.md)。用 `update status` 查看更新配置，其他升级操作见[发布规范](RELEASE.md)。

## 提供推理 API

```sh
fastllm-hub serve qwen4 --port 8000 --profile api --concurrency 4
```

此命令创建独立前台节点，开启带密钥的 [推理 API](ENGINE_API.md)。含 Web 的版本在同一端口提供工作台。另开终端执行 `fastllm-hub ps --connect 8000` 或 `fastllm-hub bench --connect 8000`。需要读取本次密钥时使用 `fastllm-hub api-key --connect 8000`，请勿将输出写入共享日志。Hub 的 `--port 0` 可自动选择可用端口。

`fastllm-hub serve 17861` 在本机启动 Web 工作台，初始不加载模型，推理 API 默认关闭。浏览器和命令行管理同一个进程。

## 外部引擎和 FastAgent

```sh
fastllm-hub attach 8000 --port 17861
```

连接本机已启动的 Engine API v1 服务并开启带密钥的公共 API。停止或退出 Hub 时，外部引擎仍由原进程管理。接入范围见[公共协议](../protocol/README.md)。

在另一个终端运行以下命令。使用其他 Hub 端口时追加 `--connect PORT`。

```sh
fastllm-hub agent list
fastllm-hub agent plugins
fastllm-hub agent install fastagent 0.1.2
fastllm-hub agent select fastagent 0.1.2
fastllm-hub agent open
fastllm-hub agent send "阅读当前项目的 README，概括主要功能"
fastllm-hub agent state
fastllm-hub agent threads
```

`send` 在当前项目新建任务，默认关闭联网搜索并使用审阅权限，返回会话 ID。`state` 查询活动会话，`diff` 读取待审阅补丁，`interrupt` 中断当前任务，`close` 关闭空闲工作区。`agent select fastagent VERSION` 可切换已安装版本。

## 模型与选项

| 名称 | 快捷名 | 引擎 | 权重配置 |
|---|---|---|---|
| qwen4-35b-nvfp4 | qwen4 | fastq4 | FASTLLM_HUB_QWEN4_DIR 或下载 |
| qwen4-35b-fp8 | qwen4-fp8 | fastq4 | FASTLLM_HUB_QWEN4_FP8_DIR 或下载 |
| muse-glimmer | muse | fastmuse | FASTLLM_HUB_FASTMUSE_DIR 或下载 |
| nano | fastnano | fastnano | FASTLLM_HUB_FASTNANO_DIR 或下载 |
| deepseek-v41 | fastdsv41 | fastdsv41 | FASTLLM_HUB_FASTDSV41_DIR 或下载 |
| hy4.1-flash、hy4.1-flash-int4、hy4flash | fasthy4flash | fasthy4flash | FASTLLM_HUB_FASTHY4FLASH_DIR 或下载 |

引擎可放在程序或数据目录的 `engines/<引擎名>/<引擎名>`，也可使用 [README](../README.md) 列出的绝对路径变量。节点本机支持 `fastllm-hub run /models/qwen4 --dry-run`。同名目录请用 `./qwen4` 明确指定。按目录加载只在当前进程挂载，按模型架构与量化类型选择内置 ID。管理运行中的 Hub 服务时只接受已登记的 ID 或别名。

| 选项 | 含义 |
|---|---|
| `--engine` / `--profile` | 自动或指定兼容引擎。可选 speed（高速，默认）、long（长上下文）、api（多并发）。旧值 auto、chat、agent 按高速处理 |
| `--devices 0,1` / `--parallel tp` | 一至两张可见 GPU 的物理编号，支持 tp 或 pp |
| `--gpu-memory 16G` / `--host-memory 64G` | 每卡预算与主存预算，默认单位 MiB，G 为 1024 MiB。预算用于规划 |
| `--context 256K` / `--concurrency 4` | 每个请求的上下文与并发容量，K 为 1024，1M 为 1048576 |
| `--resident 16K` / `--chunk 4K` | 常驻 KV 长度与预填充分块，具体限制由引擎检查 |
| `--offload` / `--memory` | 专家混推 allow 或 deny，内存管理 strict 或 pooled |
| `--prefix-cache` / `--speculative` | 前缀缓存 on 或 off，推测 off、mtp、dflash2、dspark 或 dfly |
| `--vision` | [混元](FASTHY4FLASH.md)图片输入 auto、on 或 off，开启时单并发并关闭前缀缓存与推测 |
| `--draft-tokens 3` / `--threshold auto` | 高速默认动态选宽。一般引擎以长度为上限，阈值 auto 为动态，0 为固定长度，正数为固定置信阈值。FastMuse 动态模式省略长度，指定长度即固定，不支持数值阈值 |
| `--kv` / `--precision` | KV 格式或计算精度，依赖硬件与权重支持。FastQ4 的 `--precision fp8` 要求 FP8 权重，使用模型默认的 MoE 激活类型 |
| `--precision auto` / `bf16` / `a8` | [FastMuse GGUF 激活精度](FASTMUSE.md#gguf-激活精度)。`--gguf-a8` 等效于 `--precision a8`，两者不能重复传入 |
| `--threads` / `--engram` | 引擎线程数和大表放置策略。Qwen4 的 N-gram 可选 auto、mmap（磁盘按需读取）或 cpu（常驻主存，限单卡 safetensors），DeepSeek 可选 mmap 或 cpu |

## 启动预设与复制命令

```sh
fastllm-hub preset save dev qwen4 --context 32K --gpu-memory 16G
fastllm-hub preset save dev qwen4 --profile speed --context 64K --replace
fastllm-hub run qwen4 --preset dev --context auto --dry-run
fastllm-hub preset delete dev qwen4
```

预设按模型 ID 和名称存放在 Hub 数据目录的 `presets-v1.json`。保存或删除时省略模型表示当前模型，省略模型保存时沿用当前用户选项。指定模型保存会写入刚提供的选项。同名覆盖须明确指定 `--replace`。启动时显式参数优先于预设，未指定的项自动规划。关闭推测会清除继承的草稿长度和阈值。

在启动预览里选定方案后点击「复制命令」。返回的 `fastllm-hub serve` 行固定当前候选的上下文、并发、推测等参数，保留手动设备与预算。自动探测的显存、目录和密钥不会写进命令。请在配置了相同模型的节点运行，可追加 `--dry-run` 校验当前资源。使用临时目录挂载时，请把复制出的模型名换成该目录。

[FastMuse 接入说明](FASTMUSE.md) 列出了草稿目录、受管参数和硬件限制。请使用已接入 FastLLM Hub 统一命令和环境变量的引擎构建。

## 不安装 Hub 的独立运行

```sh
fastq4 /models/qwen4 --context 64K --concurrency 4 --port 8000
fastmuse /models/muse --context 16K --concurrency 2 --dry-run
fastnano /models/nano --context 64K --concurrency 4 --dry-run
fastdsv41 /models/deepseek --context 64K --concurrency 4 --dry-run
fastq4 /models/qwen4 --hub --kv fp16 --dry-run
```

五个引擎接入统一 CLI 后均提供 `--hub-help` 和 `--describe-json`。出现 `--concurrency`、`--dry-run` 或带单位的上下文等统一写法时进入规划模式。仅使用重名参数（如纯数字的 `--context 4096`）时请在模型后加 `--hub`。旧版原生选项保持原入口，统一模式只接受统一选项。独立模式的 `--dry-run` 返回 JSON，请检查 plans 是否为空。启动时运行引擎原生 HTTP 服务，默认端口 8000，不提供 Hub 的密钥网关、工作台或启动预设。
