# FastLLM Hub Engine API v1 与 Metrics v1

本规范约束单个引擎 HTTP 实例与 FastLLM Hub 的边界。服务的启动参数、量化格式、CUDA、内存管理、调度器和安装包独立演进。工作台对外另有[网关与历史指标](ENGINE_API.md)。本文中的“必须”是兼容性要求。

## Engine API v1

FastLLM Hub 为单个进程分配回环地址上的端口，启动后依次检查就绪状态、能力与首份指标。进程退出、停机和模型切换均使旧实例失效。监听前允许连接失败。就绪之后必须支持以下路由。引擎默认仅供可信本地调用，外部应用经 FastLLM Hub 鉴权。所有请求使用 HTTP/1.1 和 UTF-8，POST 使用 JSON 对象及 Content-Length。允许每次响应后关闭连接。

| 方法及路径 | 成功响应 |
| --- | --- |
| GET /health | 200 JSON，字段 `status` 为 `ok`。加载期间可以尚未监听 |
| GET /v1/models | 200 JSON，`object=list`，`data` 包含当前模型的 `id` 与 `object=model` |
| GET /v1/capabilities | 200 [能力对象](engine.v1.schema.json) |
| GET /metrics | 200 [原生指标对象](metrics.v1.schema.json)，内容类型为 application/json |
| POST /v1/chat/completions | 200 JSON 或 text/event-stream，文本服务须支持流式和非流式 |
| POST /v1/images/generations | 原生图像生成服务支持非流式 JSON，可独立于 Chat 注册 |

### 能力协商与版本

- 两种对象分别以整数 `schema=1` 版本化。相同主版本允许增加字段，接收端忽略未知字段。删除、改名、改变含义或单位必须升主版本。FastLLM Hub 拒绝不匹配的能力版本。仅旧 fastq4 对能力请求返回 400 或 404 时，保留旧适配器和日志容量，原生快照为空。
- `engine` 是运行时 ID，`model` 是本次加载对外提供的模型 ID，必须与模型列表一致。非空 `instance` 由启动实例产生，两条路由必须相同。重启后更换。实例更换或计数回退时丢弃差分基线。fastnano 的 SO_REUSEPORT 多副本每个进程单独计数，平台当前启动单实例。
- `context` 是单请求上下文上限，`max_concurrent_requests` 是推理槽位上限，不包含 HTTP 监控连接。`prefix_cache` 表示本次配置是否启用前缀复用，不保证命中。文本引擎要求 `stream=true`，纯图像生成服务可声明 false。引擎声明 `metrics="/metrics"` 和 `metrics_schema=1`。客户端固定读取同端口的这条路径，不跟随重定向。
- `protocols` 是不重复的路径后缀数组，必须包含 `chat/completions` 或 `images/generations`。可选 `completions`、`responses`、`messages` 按实际支持声明，均加前缀 `/v1/`。FastLLM Hub 取本地白名单和引擎声明的交集作为原生接口。通过 Chat 转换的接口单独标记。扩展路由存在只表示支持该协议子集，工具调用、图片、推理内容和特定 Agent 版本要分别验收。

### Chat 最小交集

```json
{"model":"fastq4","messages":[{"role":"user","content":"Hello"}],"temperature":0,"max_tokens":32,"stream":true,"stream_options":{"include_usage":true}}
```

- 调用者必须使用当前模型 ID。兼容请求使用文本消息，最后一条为 user，正整数 max_tokens，temperature 在 0 到 2 之间。0 表示贪心。采样和工具的额外选项由具体引擎定义。
- 网关分别转发 `frequency_penalty`、`presence_penalty` 和 `repetition_penalty`。省略或 `null` 保留引擎默认值，显式值必须为数字。五个文本引擎均拒绝非零的前两种加性惩罚，禁止将其解释为乘性重复惩罚。
- `repetition_penalty` 是乘性系数，`1` 关闭缩放。FastQ4 接受转换为 FP32 后仍为有限正数的值，FastDSV41 接受 `[0.000001, 10]`。FastNano、FastMuse 和 FastHY4Flash 仅接受中性值 `1`。不支持的值在生成前返回 HTTP 400，离线请求遵循相同规则。
- 非流式返回 `choices[0].message`、`finish_reason` 和 `usage`。流式使用 `data: {JSON}` 后跟空行，允许注释心跳、空角色增量和独立用量尾包。文本增量在 `choices[0].delta.content`，思考增量可用 `reasoning_content`。成功流须有结束原因和 `data: [DONE]`。使用 `stream_options.include_usage=true` 时必须在 DONE 前返回用量。用量可以和结束原因在同一个事件。网关能隐藏未请求的用量，同时保留结束原因。
- `usage.prompt_tokens` 含命中，`prompt_tokens_details.cached_tokens` 只计实际读取，`completion_tokens` 按引擎输出 ID 计数，`total_tokens` 为输入输出之和。客户端不可由字符数或 SSE 事件数推算 token 数。
- 无效参数返回 400，已满的推理槽位拒绝新生成请求时返回 503。流开始后失败可返回 error 事件或中断连接。网关独立校验模型、协议与并发，未知模型或未开放路径返回 404，网关自身忙返回 429。检查成功必须同时检查状态码、流结束与错误字段。

## Metrics v1

`GET /metrics` 为只读 JSON 快照，字段类型及必填项见 [JSON Schema](metrics.v1.schema.json)。所有计数使用非负整数。不可获得的可空值必须返回 JSON null。0 只表示已测为零。采样不得触发模型推理、额外 GPU 同步、权重读取或新建 CUDA 缓冲区。响应不包含正文、文件路径、密钥、请求 ID 或 token ID。各组为相邻时刻采样，允许跨组出现短时偏差。

| 字段 | 口径 |
| --- | --- |
| requests.started / active / succeeded / failed | 通过参数校验且获准进入推理的请求。started = active + succeeded + failed。失败包含完成前被检测到的中断。以引擎完成为准，最终发送失败不追溯 |
| requests.rejected / queued | rejected 只计引擎推理槽位已满导致的拒绝。queued 为内部队列深度，未观测为 null。连接积压、非法输入和监控请求不计入 |
| tokens.input / cached / output | 只累加成功请求的 usage。cached ≤ input。前缀命中率用 cached / input |
| kv.capacity_tokens | 当前配置的逻辑 token 总预算。共享或分层缓存可能受额外内存约束，无法确定时为 null |
| kv.active_tokens | 活跃序列已提交的逻辑 KV 长度之和，允许在调度边界更新。fastdsv41 读取调度器已发布的预填充偏移或已提交解码长度，锁忙时为 null |
| kv.retained_tokens | 空闲推理槽位为复用保留的逻辑前缀长度之和。共享前缀会重复计入，不包含独立主机 LRU。以上字段不能直接换算为物理显存 |
| speculative.method / proposed / accepted | 配置为 none、mtp、dflash2、dspark、dfly 或其他非空方法名。计数来自实际验证，排除预热与锚点，包含已开展但最终取消的工作。接受率为 accepted / proposed |
| graph.batch_replays / prefill_rows | 批量图回放次数及预填充图覆盖的行数，分别累计。单行解码和可回放机会总数未计入，无法推导 Graph 命中率 |
| batch.last_decode | 最近一次完成解码步的请求数，首次解码前为 null |
| expert_cache.hits / lookups | 专家缓存累计命中和查询数。需要额外同步时均为 null |
| last.first_us / decode_us / output | 最近成功请求，从引擎接收已校验任务到首批输出、首批到末批输出的微秒数，以及输出 token 数。首次成功前为 null，无输出时耗时为 null。单批输出 decode_us 为 0 |

提议与接受、专家命中与查询各自成对上报，每一对必须同时为整数或同时为 null。接受数不能超过提议数，命中数不能超过查询数。

所有累加量以服务启动为起点。比率分母为 0、任一项为 null 或计数跨实例时不显示百分比。FastLLM Hub 在 `metrics.recent` 与鉴权后的 `/v1/metrics` 返回 `native` 和节点采样时间 `native_at`（Unix 毫秒）。后台按需采样，间隔至少 750 ms。单次请求上限 2 秒、64 KiB，缺失、超龄 5 秒、实例不符或校验失败返回 null。网关历史按流片段计时，不能与引擎累计值相加。

## 引擎接入

Engine API 和 Metrics v1 的 [C++17 参考实现](https://github.com/ztxz16/fastllm-runtime/blob/master/include/fastllm_runtime/hub/fastllm_hub_v1.h) 由 FastLLM Runtime 提供。引擎直接包含 `<fastllm_runtime/hub/fastllm_hub_v1.h>`，使用定长缓冲区输出指标。协议与 JSON Schema 由 Hub 维护。引擎构建无需 Hub 源码，Hub 应用构建无需 Runtime。

跨仓库协议、引擎和真实服务验收由独立仓库 fastllm-acceptance 维护。按 [Hub 开发说明](../README.md) 安装验收依赖并设置 `CXX` 后，可从 Hub 根目录运行 `node --test ../fastllm-acceptance/hub/native-v1.mjs` 校验 C++ 输出。Linux 可用 `g++`，Windows 可在 Visual Studio 开发者终端中使用 `cl.exe`。默认查找相邻的 `../fastllm-runtime`，也可将 `FASTLLM_RUNTIME_DIR` 指向 Runtime 源码或 SDK 安装前缀。

视觉输入由布尔值 `image_input` 声明，缺省为 false。只有当前加载的模型和配置已开启视觉输入时才设为 true。图像生成是独立能力，按 protocols 中的 `images/generations` 判断。
