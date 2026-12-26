# FastLLM Hub Launch v1

FastLLM Hub 选择模型、设备和预算。引擎检查权重、生成候选方案、转换本机参数。Web、Tauri 和 [CLI](CLI_V1.md) 共用同一套控制协议。当前支持一个受管模型进程，允许一张或两张 GPU。并发指该进程的请求容量。

## 工作台

在「模型库 → 启动模型」或「运行管理 → 调整配置」选择用途。数值为空或 0 表示自动。显式上下文、并发、KV 格式、草稿长度等保持固定。单独指定并行方式会请求两张卡。指定设备时保留顺序。启动前可选推荐或备选，点击启动后才会替换空闲模型。

| 用途 | 目标上下文 | 并发目标 | 前缀缓存 | 推测偏好 |
|---|---:|---:|---|---|
| 自动、对话 | 32K | 1 | 开 | 模型自带草稿 |
| Agent | 64K | 1 | 开 | 模型自带草稿 |
| API 吞吐 | 16K | 4 | 关 | 关闭 |
| 长上下文 | 256K | 1 | 关 | 模型自带草稿 |

K 为 1024 tokens。自动项按模型支持和资源余量调整。API 优先保并发，长上下文优先保长度。其他场景优先让专家全部驻留 GPU。相同目标优先使用草稿。当前是启发式估算，没有根据测速结果自动调优。分块是传给引擎的分块参数，实际每次执行行数还受引擎调度约束。

节点预设按模型 ID 和名称保存在 Rust 端。旧浏览器预设可在「节点预设」里选中并保存到节点。只保存用户选项。加载预设后会重新检查引擎和设备，不持久化进程、临时计划或探测到的空闲显存。温度、系统提示和每次输出长度属于请求参数。

## 控制协议

使用现有 /api/v1 或桌面 rpc。下面每行只列出 method 与 params。外层信封及取值约束见 [request.v1.schema.json](request.v1.schema.json)。

```json
{"method":"engine.plan","params":{"id":"fastq4","options":{"profile":"agent","context":65536,"concurrency":2,"prefix_cache":"on","gpu_mib":32768}}}
{"method":"engine.plan.read","params":{"id":"<plan_id>"}}
{"method":"engine.start","params":{"id":"fastq4","plan_id":"<plan_id>","candidate":0}}
```

- 预览中的 commands 与 plans 按下标对应，用于复制所选方案的启动命令。用户预设通过 preset.list、preset.save、preset.delete 管理。
- 请求规划会立即返回 plan_id。轮询至 status 为 ready。资源不足时 plans 为空，gpu_short_mib 和 host_short_mib 表示最接近的候选还需多少显存和主存。不兼容参数或模型损坏返回错误。
- 预览中 description 为引擎声明，hardware 为当前节点可见显卡。devices 使用 nvidia-smi 的物理编号。显存预算取所选 GPU 的最小可用值，每卡至少保留 1024 MiB 且预算至多为总量的 90%。仅计入可确认属于当前引擎 PID 的可回收显存。主存使用可用物理内存减去 2048 MiB。预算用于筛选和布局，驱动、图、缓存、映射页和临时分配会影响实际用量，不能作为操作系统配额。
- plans 至多三项。estimate_mib 除 host 外均为每卡估算，steady 包含固定权重、专家缓存、KV、工作区、图和草稿，peak 另含启动余量。mode 表示专家放置，GPU 模式仍可有映射表或分层 KV。显式 offload=deny 禁止专家混推。
- 计划绑定模型与当前进程，最多保存 24 项、有效 5 分钟。启动时只提交 plan_id 和从 0 开始的 candidate。平台重新读取设备、检查预算、复算选中项，验证空闲后才关闭原进程。状态变更使旧计划失效。新进程预热后核对模型、上下文、并发、前缀缓存和可用的推测指标。检查失败会停止新进程，当前没有自动重启原模型的机制。
- 旧调用 engine.start 仍接受 id 和 context（2048、4096、8192、16384）并要求节点空闲。兼容启动使用旧引擎适配器，不应用预设。
- 通过 studio.state 查询 engine.status、实际并发和前缀状态。engine.options 为用户设置，engine.plan 为所选方案。网关限流见 [ENGINE_API.md](ENGINE_API.md)。
- 启动期间读取 `engine.stage`，可能依次出现 `preparing`、`weights`、`experts`、`warmup`、`checking`。仅在引擎有对应信号时切换阶段，短阶段可能跳过。仅以 `status=ready` 确认服务就绪。
- `stage_percent` 为引擎输出的阶段百分比。缺少该值时，权重加载阶段可参考 `read_percent`，由进程读取量 `read_bytes` 与预计启动读取量 `expected_read_bytes` 估算。规划启动会扣除按需读取的 PLE 或映射 Engram 表。缓存、重复读取和映射方式会影响估算，超过预计量时不再显示百分比。`elapsed` 单位为毫秒，`idle_seconds` 表示未观测到新进展的秒数。

## 引擎接入

| 模型族 | 引擎 | 主要选项 |
|---|---|---|
| qwen4 | fastq4 | NVFP4、FP8，MTP、DFlash2，严格或内存池模式，双卡使用内存池 |
| muse_glimmer | fastmuse | FP8 Block、BF16 KV，单卡严格模式，可选 DFlash2，详见[接入说明](FASTMUSE.md) |
| nemo_nano | fastnano | 原生 KV、MTP，PP 不启用 MTP，threads 传给加载线程 |
| deepseek_v41 | fastdsv41 | DSpark、Engram 映射或主存、分组专家缓存，当前构建要求 SM120 |
| hy_v4_flash | fasthy4flash | [混元 Hy4.1 Flash](FASTHY4FLASH.md)，混推、Engram、DFly2.1、可选图片输入，首批目标 SM120 |

引擎维护各自的 `launch_policy.h`，并引用 Runtime 的 [Launch v1 和 CLI 头文件](https://github.com/ztxz16/fastllm-runtime/tree/master/include/fastllm_runtime/hub)。公共代码解析[统一参数](CLI_V1.md)、搜索候选方案并输出计划。策略继承 `fhlaunch::LaunchDefaults`，负责检查权重、能力与预算，输出原生参数，可覆盖帮助和草稿上限。标准输出为 JSON，诊断写到标准错误。检查模型时读取配置、分片索引和有大小上限的 safetensors 头部，无需加载权重或进行 CUDA 预热。

```sh
fastq4 --describe-json
fastq4 --inspect-json "$MODEL"
printf '%s\n' '{"schema":1,"sm":120,"cards":1,"gpu_mib":32768,"host_mib":65536,"profile":"chat"}' | fastq4 --plan-json "$MODEL"
printf '%s\n' '{"schema":1,"sm":120,"cards":1,"gpu_mib":32768,"host_mib":65536,"profile":"chat","candidate":0}' | fastq4 --config - "$MODEL" 8000 fastq4
```

通过 --plan-json 和 --config 传入的请求只接收一行 JSON。FastLLM Hub 管理 schema、sm、cards、budget_locked、实际预算和物理 GPU 到 CUDA UUID 的映射。可执行文件、权重目录、端口和附加参数不接受客户端输入。Qwen4 的 DFlash2 读取 FASTLLM_HUB_FASTQ4_DFLASH_DIR，Muse 单独读取 FASTLLM_HUB_FASTMUSE_DFLASH_DIR。两个引擎各自读取专属目录。节点需要可用的 nvidia-smi。当前不支持 MIG 设备掩码。

引擎的 `--describe-json` 可提供可选对象 `limits`。其中 concurrency、chunk、threads、draft_tokens 为整数上限，resident、experts、threshold 为是否开放对应选项的布尔值。parallel 为空数组表示仅支持单卡。界面据此显示可用项，显式参数仍由启动规划器验证。

设备可匹配引擎描述中的主架构 `sm` 或附加的 `supported_sms` 列表。旧描述的 `sm=0` 表示未限定目标。
