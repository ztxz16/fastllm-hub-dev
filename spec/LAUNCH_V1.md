# FastLLM Hub Launch v1

FastLLM Hub 选择模型、设备和预算。引擎检查权重、生成候选方案、转换本机参数。Web、Tauri 和 [CLI](CLI_V1.md) 共用同一套控制协议。一个 Hub 节点可管理一个文本模型服务，允许使用一张或两张 GPU。并发指该服务同时处理的请求数。图片、视频和世界模型可[分别部署](CLI_V1.md#媒体部署)，与文本服务共享资源预算。

## 工作台

在「模型库」点击「启动」，Hub 会按当前设备和已保存的选项重新规划。点击卡片上的「启动配置」或「编辑」可修改原项。保存不会中断正在运行的服务，下次启动时生效。要保留原方案，可先点击「复制」。

在「模型库 → 新增启动项」中选择模型，按需修改场景、上下文、并发、前缀缓存与推测解码。点「保存启动项」后从首页启动。「高级参数」根据引擎与权重的实际能力显示双卡并行、专家放置等选项。

上下文可快捷选择 64K、128K、256K 或 1M，超出模型上限的档位不可用，也可手动输入 token 数。在「高级参数 → KVMem（GPU 常驻 KV）」选择自动、4K、8K、16K、32K 或 64K。设置后可在启动预览中查看 KV 显存和主存的估算变化。Qwen4 设置 KVMem 后使用单卡内存池，严格模式关闭。

在模型库点启动项旁的「资源限制」，可以按顺序选择一张或两张显卡，分别填写每卡显存预算和整机系统内存预算。界面支持 GiB 和 MiB，保存时精确到整数 MiB。自动选卡时由 Hub 选择兼容的设备。两张卡使用同一个每卡预算，例如填写 16 GiB 时，每张卡各按 16 GiB 规划。

修改资源限制后，Hub 会重新规划并提醒核对启动配置。点「调整启动配置」可以修改参数，原有手动值会保留。若当前设备或预算无法满足要求，预览会提示原因并禁止启动。预算限制的是启动方案中的预估用量，实际占用可能因引擎、驱动和临时分配而波动。已运行的模型需重启后才应用新限制。

数值输入框留空或填 0 表示自动。切换自动方案会保留手动指定的精度、上下文、并发、KV 格式和草稿长度等参数。单独指定并行方式会请求两张卡。点击参数旁的「恢复自动」可只取消该项限制。「参数恢复自动」会切回高速，保留资源限制。「清除资源限制」只重置选卡与预算。

| 用途 | 目标上下文 | 并发目标 | 前缀缓存 | 推测偏好 |
|---|---:|---:|---|---|
| 高速（默认） | 128K | 1 | 开 | 动态推测解码 |
| 长上下文 | 模型上限 | 1 | 关 | 自动 |
| 多并发 | 128K | 4 | 关 | 关闭 |

高速在 Launch v1 中使用 `auto`，CLI 也接受 `--profile speed`。旧配置中的 `chat`、`agent` 映射到高速。长上下文和多并发分别使用 `long`、`api`。

「推测解码」可选择动态、固定长度、固定置信阈值或关闭。动态模式下，预览的数字是草稿上限。高速默认按引擎和权重选择推测方式，缺少可用草稿或预算不足时允许普通解码。可在高级参数中指定推测方式。手动设置优先于场景默认值。

FastMuse 通过历史统计选择 DFlash2 图，动态模式不传固定长度，不提供固定置信阈值。DeepSeek 的 DSpark 动态选宽要求单并发混推、单卡或双卡 TP，草稿上限为 2 至 7。预览的 `draft_mode` 表示本次规划的策略，值为 `dynamic`、`fixed`、`threshold`、`off` 或 `limited`（当前布局限制动态选宽）。实际每轮的选宽由引擎决定。

Qwen4 NVFP4 在引擎声明支持相应精度的 SM120 上，高速优先用 W4A4 专家预填充。4 位激活可能影响输出质量。长上下文和多并发优先用 W4A8。可在「高级参数 → 计算精度」或通过 `--precision w4a8` 覆盖。投影精度独立于此选择。FastQ4 在 SM120 上默认将适用的 NVFP4 模型投影加载为 FP8，保留原始磁盘文件。

Qwen4 单卡 safetensors 在主存预算充足且引擎支持时，启动时将 N-gram 表载入主存。预算不足时保留按需读取。单卡、单请求且专家全在 GPU 时，若已安装匹配的 DFlash2，Hub 会试算能否用它替换严格模式下的默认 MTP。高速模式下，缺少内置 MTP 的 GGUF 也会尝试 DFlash2。若需要缩短上下文或转入混推，则保留原方案。手动指定推测方法、草稿长度或阈值时不切换方法。

高速模式在 SM120 单卡、单并发、全 GPU 池化方案下，也会为带 MTP 的 Qwen4 GGUF 试算 DFlash2。IQ3_XXS 的草稿上限为 3，UD-Q2/3/4_K_XL 先试 7，资源不足时试 3。没有兼容草稿或预算不足时保留 MTP。已指定、已导入或由模型库管理的草稿优先。外部模型只按目录和文件的标准名称匹配相邻草稿，遇到多个匹配项时不自动关联。

Qwen4 35B A3B 原版 BF16 仅支持本地导入。Hub 检查 40 层堆叠专家的分片头，并要求引擎声明 `bf16-stacked`。以单卡、单并发、严格模式运行，支持 MTP 或关闭推测。专家在载入时转为 FP16。

K 为 1024 tokens。自动规划先满足并发目标，再优先保留上下文长度。长度相同时优先让专家驻留显存。模型上限低于目标时，按模型上限规划。手动指定的上下文不会自动缩短。

「长上下文」的自动目标取引擎报告的模型上限，当前 Launch v1 最多支持 1M tokens。若上限超出可用资源，Hub 在引擎已确认可用的长度和上限之间做最多 7 次二分试算，选取通过预算检查的最长方案。若引擎未报告模型上限，则沿用引擎推荐的长度。其他场景在资源不足时按 96K、64K、32K 等档位尝试更短的长度。

桌面端、Web 和 `fastllm-hub` 命令行使用同一套规划。Hub 将最终选定的长度用于本次启动，配置中的自动项仍保留自动。直接调用独立引擎时，默认值由对应版本的引擎决定。

自动选卡先尝试剩余显存预算最大的兼容显卡。单卡无法在显存内达到目标时，如果引擎和参数允许双卡，Hub 会再比较双卡方案。DeepSeek 混推在并发和上下文目标相同、推测能力不降低时，若双卡 TP 可增加专家缓存合计容量，就选择双卡。其他同等条件下保留单卡。预览会说明上下文或并发的调整，以及是否使用 CPU 混合推理。当前是启发式估算，没有根据测速结果自动调优。分块是传给引擎的分块参数，实际每次执行行数还受引擎调度约束。

启动配置按模型 ID 和名称保存在运行 Hub 的机器上。更改名称会重命名原项，使用首页的复制按钮可以另存为新项。旧浏览器预设可在「从旧版预设导入」中选中并保存。只保存用户选项。加载预设后会重新检查引擎和设备，不持久化进程、临时计划或探测到的空闲显存。温度、系统提示和每次输出长度属于请求参数。

## 控制协议

使用现有 /api/v1 或桌面 rpc。下面每行只列出 method 与 params。外层信封及取值约束见 [request.v1.schema.json](request.v1.schema.json)。

```json
{"method":"engine.plan","params":{"id":"fastq4","options":{"profile":"api","context":65536,"concurrency":2,"prefix_cache":"on","gpu_mib":32768}}}
{"method":"engine.plan.read","params":{"id":"<plan_id>"}}
{"method":"engine.start","params":{"id":"fastq4","plan_id":"<plan_id>","candidate":0}}
```

- 预览中的 commands 与 plans 按下标对应，用于复制所选方案的启动命令。用户预设通过 preset.list、preset.save、preset.delete 管理。
- 请求规划会立即返回 plan_id。轮询至 status 为 ready。资源不足时 plans 为空，gpu_short_mib 和 host_short_mib 表示最接近的候选还需多少显存和主存。不兼容参数或模型损坏返回错误。
- 预览中 `description` 为引擎声明，`hardware` 为本机可见显卡，`target` 为目标上下文与并发数，`dflash` 表示 Hub 是否找到了草稿目录。devices 使用 nvidia-smi 的物理编号。显存预算取所选 GPU 的最小可用值，每卡至少保留 1024 MiB 且预算至多为总量的 90%。仅计入可确认属于当前引擎 PID 的可回收显存。主存使用可用物理内存减去 2048 MiB。预算用于筛选和布局，驱动、图、缓存、映射页和临时分配会影响实际用量，不能作为操作系统配额。
- plans 至多三项。estimate_mib 除 host 外均为每卡估算，steady 包含固定权重、专家缓存、KV、工作区、图和草稿，peak 另含启动余量。mode 表示专家放置，GPU 模式仍可有映射表或分层 KV。显式 offload=deny 禁止专家混推。
- 指定 `options.resident` 时，预览可返回与 `plans` 同序的 `kvmem` 数组。每项的 `kv_saved_mib` 是全量 GPU KV 相比当前方案多用的每卡 KV 显存，`host_delta_mib` 是当前方案相比全量方案的整机主存增量，单位均为 MiB。无可比数据时数组可省略或对应项为 `null`。对照只供预览，不参与候选排序和启动。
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
printf '%s\n' '{"schema":1,"sm":120,"cards":1,"gpu_mib":32768,"host_mib":65536,"profile":"auto"}' | fastq4 --plan-json "$MODEL"
printf '%s\n' '{"schema":1,"sm":120,"cards":1,"gpu_mib":32768,"host_mib":65536,"profile":"auto","candidate":0}' | fastq4 --config - "$MODEL" 8000 fastq4
```

通过 --plan-json 和 --config 传入的请求只接收一行 JSON。FastLLM Hub 管理 schema、sm、cards、budget_locked、实际预算和物理 GPU 到 CUDA UUID 的映射。可执行文件、权重目录、端口和附加参数不接受客户端输入。Qwen4 的 DFlash2 读取 FASTLLM_HUB_FASTQ4_DFLASH_DIR，Muse 单独读取 FASTLLM_HUB_FASTMUSE_DFLASH_DIR。两个引擎各自读取专属目录。节点需要可用的 nvidia-smi。当前不支持 MIG 设备掩码。

引擎的 `--describe-json` 可提供可选对象 `limits`。其中 concurrency、chunk、threads、draft_tokens 为整数上限，resident、experts、threshold 为是否开放对应选项的布尔值。parallel 为空数组表示仅支持单卡。界面据此显示可用项，显式参数仍由启动规划器验证。

设备可匹配引擎描述中的主架构 `sm` 或附加的 `supported_sms` 列表。旧描述的 `sm=0` 表示未限定目标。
