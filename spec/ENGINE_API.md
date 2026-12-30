# FastLLM Hub 推理接口与节点指标 v1

## 接入本地应用

在「API 服务」开启服务，复制 Base URL、模型 ID 和密钥。桌面版使用当前进程的模型，仅在开启时监听本机回环地址，优先使用 17862，端口已占用时自动选择空闲端口。关闭服务后释放端口。桌面管理操作走进程内 IPC，推理端口不提供工作台或管理接口。Web 版由 `fastllm-hub serve [PORT]` 启动，推理 API 与工作台共用端口，默认为 17861。

桌面和空节点的推理 API 初始关闭。`fastllm-hub serve MODEL --port 8000` 和 `attach` 自动开启。命令行用 `fastllm-hub api status --connect 8000` 确认服务状态，将 `status` 换成 `on`、`off` 或 `rotate` 可打开、关闭或轮换密钥。用 `fastllm-hub api-key --connect 8000` 读取本次密钥，端口按实际值填写。[无桌面调用示例](CLI_V1.md#提供本机推理-api)

每次从关闭到启用都会生成新的会话密钥。重置、关闭或重启使原密钥失效。轮换密钥或关闭推理入口时，已进入引擎的请求会继续完成。所有下列接口都要求 `Authorization: Bearer <key>` 或 `x-api-key: <key>`。Web 管理接口 `/api/v1` 依赖可信单用户回环环境，同机程序可以读取或重置密钥。不要直接暴露端口。

```bash
# 从工作台复制密钥并在终端内交互输入，避免写入命令历史
read -rs FASTLLM_HUB_API_KEY
# 使用界面显示的地址，去掉末尾 /v1
base=http://127.0.0.1:17861
curl -H "Authorization: Bearer $FASTLLM_HUB_API_KEY" "$base/v1/capabilities"
curl -N -H "Authorization: Bearer $FASTLLM_HUB_API_KEY" -H 'Content-Type: application/json' \
  "$base/v1/chat/completions" -d '{"model":"fastq4","stream":true,"stream_options":{"include_usage":true},"messages":[{"role":"user","content":"Hello"}],"max_tokens":64}'
```

| 请求 | 语义 |
| --- | --- |
| GET /health | 工作台管理的引擎已就绪返回 200，未加载时返回 503 |
| GET /v1/models | 当前已就绪模型列表，模型 ID 随量化版本变化 |
| GET /v1/capabilities | 当前适配器、模型、是否就绪、推理路径、并发上限、计量能力以及指标版本 |
| GET /v1/metrics | 和工作台 metrics.recent 对应的节点快照，版本字段 schema 为 1 |
| POST /v1/chat/completions | messages 输入。可选择 SSE 并请求 usage |
| POST /v1/completions | 传统 prompt 补全 |
| POST /v1/responses | 无状态 input 请求。需要携带先前上下文 |
| POST /v1/messages | Messages 兼容子集，支持流式输出 |

请求使用 JSON 和 Content-Length，网关限制 8 MiB，引擎另有自身限制。当前引擎通过[Engine API v1](ENGINE_V1.md)声明可用路径，具体字段以引擎实现为准。缺少模型 ID 时补入当前模型，指定其他模型返回 404。未启用返回 403，密钥不符返回 401，模型未就绪返回 503。Agent、聊天、性能测试和外部 API 共享模型的并发容量，满载时返回 429 与 Retry-After。流开始后仍可能收到错误事件。网关按协议转发有效载荷，Agent 专有的工具限制仅在内部适配器上执行。

## 内置对话

对话页默认最多生成 16,384 个 token，含思考过程。用户可以在对话设置中选择最高 65,536 个 token。实际可用长度受上下文和输入消息影响。生成上限只适用于内置对话，外部调用方可按引擎接口指定长度。

同一模型的对话、Agent 和 API 共享并发额度。内置对话超出额度后按发送顺序排队，最多等待 16 条。每个请求有独立的任务 ID，通过 `chat.cancel` 只停止对应任务。Web 端使用 `/api/chat` 提交对话，使用 `/api/chat/stream` 读取逐行 JSON。中间帧只包含新增内容和排队状态，最后一帧为完整结果。`chat.read` 仍可按任务 ID 读取快照。

## 文本生成的 top_k

Hub 启动模型时读取一次主模型的采样配置。内置对话、推理 API 和 Agent 请求显式指定的 `top_k` 优先，`0` 表示不做 Top-K 截断。省略时依次读取 GGUF 的 `general.sampling.top_k`、模型目录的 `generation_config.json` 和 `config.json`。均无有效值时使用 `20`。草稿模型的参数不参与选择。

`studio.state` 中的 `engine.top_k` 显示运行中模型的默认值。外部挂载的服务沿用自身默认值。内置基准测试继续使用固定的测速参数。

## 引擎接入范围

五个引擎均有本地启动适配器。网关优先使用引擎声明的原生路径。缺少的文本路径由 [fastllm-protocol](../protocol/README.md) 通过 Chat Completions 转换。未加载时 ready=false，protocols 列出网关可识别的协议。max_concurrent_requests 为当前网关并发上限，最多 128。尚未就绪时为 0，旧引擎无法报告能力时为 1。engine_max_concurrent_requests 表示底层服务能力。api.state 的 active、capacity 表示当前已用和可用总槽位，busy 表示有在途请求。配置步骤见 [Launch v1](LAUNCH_V1.md)。

| 原生能力 | fastq4 | fastnano | fastdsv41 | fastmuse | fasthy4flash |
| --- | --- | --- | --- | --- | --- |
| health、models、Chat JSON 与 SSE | 有 | 有 | 有 | 有 | 有 |
| Chat 输入、输出、命中 token | 有 | 有 | 有 | 有 | 有 |
| Chat 流式 usage | include_usage 选项，独立尾包 | 尾包与结束原因合并 | include_usage 选项，尾包与结束原因合并 | include_usage 选项，尾包与结束原因合并 | include_usage 选项，独立尾包 |
| Responses | 子集 | 子集 | 无 | 无 | 无 |
| Messages | 子集 | 无 | 无 | 无 | 无 |
| 传统 Completions | 有 | 无 | 有 | 无 | 有 |
| 原生能力、活跃请求、累计用量、末次耗时 | 有 | 有 | 有 | 有 | 有 |
| 逻辑 KV 占用 | 严格模式 | 有 | 调度边界，锁忙时缺失 | 有 | 有 |
| 空闲槽保留前缀 | 严格模式 | 有 | 未上报 | 有 | 开启历史缓存时 |
| 推测提议、接受 | 严格模式 MTP / DFlash2 | MTP | DSpark | DFlash2 | DFly2.1 |
| 批量图回放、预填充回放行数 | 严格模式 | 未上报 | 未上报 | 有，按整步 CUDA Graph 统计 | 多槽回放，未上报预填充行数 |

OpenCode 使用 Chat，Codex 使用 Responses，FastAgent 与 DeepSeek Harness 使用 Messages。查询 `native_protocols`、`translated_protocols` 可区分引擎原生能力和网关补充的接口。支持路由不能保证适配所有 CLI 版本和工具事件。fastdsv41 带工具的请求可能集中发出结果，不能由一个输出片段推算 Decode。

## 指标与缺失值

- at 为节点 Unix 毫秒时间。phase 取 prefill、decode、running 或 null。source 标明活动来源。busy_rejections 为当前服务进程拒绝的冲突请求数。
- samples 按完成顺序记录对话、外部 API、各 Agent 和性能测试。包含 source、protocol、model、context、prompt、cached、tokens、first_us、decode_us、elapsed_ms、finish 和 status。旧样本缺少 context 时返回 null。模型外部拒绝如鉴权失败、未加载、错误 ID 和 429 不进入推理样本。
- Chat 使用 prompt_tokens、completion_tokens 和 prompt_tokens_details.cached_tokens。Responses 从 response.usage 或 usage 读取 input_tokens、output_tokens 和 input_tokens_details.cached_tokens。Messages 将 input_tokens 加上 cache_read_input_tokens 与 cache_creation_input_tokens 得到总输入。缓存只计读取命中。
- first_us 从请求开始至首个非空输出片段，decode_us 从首片段至末片段。非流式或片段不足时对应时长为 0，界面显示缺失并从对应速率分母和分子中同时排除。计时可能包含分词、调度、缓冲与客户端反压。前缀复用和实时 KV 占用是不同指标。
- hardware 是异步采样的节点资源，首轮可能为 null。Linux 读取 /proc 和 DMI，Windows 读取系统计数器和注册表。processor、board、arch、threads 分别表示处理器型号、主板型号、Hub 编译目标架构和可用并行度。cpu 需要两次采样，缺失值为 null。
- GPU 来自 nvidia-smi，按 CUDA_VISIBLE_DEVICES 的数字索引或唯一 GPU UUID 前缀筛选。返回物理索引，不返回 UUID。gpu_available 表示采集命令是否成功。内存和显存单位为 MiB，功耗和功率上限 limit 为 W，温度为摄氏度，图形时钟 clock 为 MHz，风扇转速 fan 为百分比。资源值覆盖对应主机或显卡上全部进程。
- 每张卡的 pci_bus 标识 PCI 地址。pcie_gen、pcie_width 表示当前协商代际和通道数，pcie_max_gen、pcie_max_width 表示上限。空闲时协商代际可能降低。rx_mbps、tx_mbps 沿用 nvidia-smi dmon 的 MB/s，分别是显卡 PCIe 端口接收和发送的采样值。读数可能包含其他进程和其他显卡的传输，不能据此分摊到某对设备、推理请求或 NVLink。
- hardware.links 记录可见 GPU 的两两连接路径，a、b 是物理索引，kind 取自 nvidia-smi topo -m，包括 PIX、PXB、PHB、NODE、SYS、SOC 或 NV 加链路数。路径不表示 P2P 已启用。拓扑缓存 60 秒，可见设备变化时重新采集。无路径或驱动未上报时返回 null。旧节点可能省略拓扑和端口指标。
- engine.kv 由 fastq4 启动日志中的容量、分页及预留空间构成。无法解析时返回 null。used_tokens 为 null 表示未上报。原生指标从 native 读取，逻辑 KV 含义及缺失值规则见 [Metrics v1](ENGINE_V1.md#metrics-v1)。原生计数涵盖同一引擎实例收到的全部生成请求，网关历史仅包含经由 FastLLM Hub 的请求。

## 图像能力与独立部署

`image_input` 由本次引擎配置声明。支持时，网关可把 Messages 的 base64 image 块和 Responses 的 input_image 转换为 Chat 的 image_url 部分，保留用户输入顺序。仅接受内联 PNG、JPEG，不访问文件路径或远端 URL。请求整体仍受网关大小限制。实际解码由引擎完成。

图像生成走原生 `POST /v1/images/generations`，要求非空 prompt、非流式 JSON。未声明该路径的服务不会自动获得生图能力。可用 [fastllm-gateway](../protocol/README.md) 单独接入、检查和部署。
