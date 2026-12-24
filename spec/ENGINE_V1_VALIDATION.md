# Engine API v1 与 Metrics v1 首轮验收

2026-12-23，Linux x86-64，NVIDIA RTX PRO 5000 72GB，SM120。按[引擎规范](ENGINE_V1.md)运行隔离实例。下列计数用于验证协议、资源释放和指标一致性。模型、采样方式、提示词长度各有差异，不能据此比较性能或模型质量。

## 托管与原生接口

FastLLM Hub 启动每个模型，设置 4096 上下文、单槽位。在同一进程上先用工作台和网关发起生成，再用原生端口检查 Schema、JSON、SSE、非法参数、满载、用量差分和断流。

| 模型 | 通过的生成路径 | 成功请求 | 输入 / 前缀命中 / 输出 token |
| --- | --- | ---: | ---: |
| Qwen4 35B A3B NVFP4 | Chat、Completions、Responses、Messages | 8 | 2052 / 0 / 318 |
| Qwen4 35B A3B FP8 | Chat、Completions、Responses、Messages | 8 | 2052 / 0 / 336 |
| NemoChonk Nano 95B A7B Preview | Chat、Responses | 6 | 1965 / 896 / 304 |
| DeepSeek V4.1 Flash 1017 | Chat、Completions | 6 | 1896 / 0 / 304 |

每个实例另外主动制造一次满载拒绝和一次流中断。四组均得到 HTTP 503、rejected 增加 1、failed 增加 1、active 归零。中断未改变成功用量和最近成功耗时。两种非零加法惩罚分别返回 400，均未计入推理。未提供的可选协议在网关返回 404。停止后 native 为 null。

fastdsv41 保留默认关闭的历史复用，采用 mmap Engram，配置 8192 MiB 主机池和 6144 MiB 设备池。DSpark 接受 168 / 370。另在生成期间采集 107 份快照，均符合 Schema、计数关系与单调性，采到的最高活跃 KV 为 1024 tokens。冷加载约 1937 秒，预热约 281 秒，耗时依赖存储与硬件。

## 额外覆盖

- fastq4 严格模式双槽位 MTP 测到批量图回放。另一次动态 DFlash2 使用 8 行块，接受 150 / 269，输入 1904，命中 952。兼容调度器的不可用指标返回 null。旧版 fastq4 无原生路由时可继续聊天。
- fastnano 双槽位 MTP 接受 156 / 381，输入 2826，命中 1792。fastq4 和 fastnano 均在中断后独立验证了再次发起请求。
- fastdsv41 早期独立测试开启历史复用，输入 1862，命中 930。该次测试早于实时 KV 与 HTTP 惩罚校验改动，未用于上表。
- fastdsv41 实机测试基于 b3ddfc9 加本次接口修改。另一次构建包含工作区同期的推理改动，验证到链接成功为止。

## 后续接入

[FastMuse 接入与验收](FASTMUSE.md) 记录了新增引擎、双槽位网关和指标回归的独立验证结果。

## 首轮未覆盖项

未测试 1214 权重、其他 SM、Windows 原生推理或 Agent CLI 完整会话。React 组件用节点数据做过静态渲染校验，未验收桌面窗口或浏览器实际布局。首轮工作台网关一次只接受一路生成，双槽位测试直接访问引擎。队列深度与专家缓存计数尚无可用数据。
