# FastLLM Hub 命令行部署与调参

在运行模型的机器上使用 `fastllm-hub`。下载、选卡、预估显存、保存启动项、启动推理和测速都能在终端完成。CLI、Web 和桌面端使用同一个启动规划器。普通推理不需要桌面、浏览器、Python 或系统 Node.js。

[快速启动](#快速启动) · [模型和下载](#模型和下载) · [服务和端口](#服务和端口) · [启动参数](#启动参数) · [按模型调参](#按模型调参) · [预设和复现](#预设和复现) · [测速和排查](#测速和排查) · [媒体部署](#媒体部署) · [Agent](#agent) · [环境与更新](#环境与更新)

## 快速启动

示例使用 Linux shell。先解压匹配显卡的[绿色包](PORTABLE.md)，进入包含 `fastllm-hub` 和 `engines/` 的目录。每个新终端都要将此目录加入 `PATH`，或用 `./fastllm-hub` 代替命令名。Windows PowerShell 使用 `.\fastllm-hub.exe`，本机推理还需要对应的 Windows 引擎。

```sh
export PATH="$PWD:$PATH"
fastllm-hub --version
fastllm-hub --help
fastllm-hub doctor
fastllm-hub list
```

**已有模型，先试一条问答。** 将示例路径换成已有的完整模型目录，或指向 GGUF 的首个分片。这里的 `run` 直接加载路径，退出后不保留关联。

```sh
MODEL=/data/models/Hy4.1-flash-INT4
fastllm-hub run "$MODEL" --devices 0 --context 8K --dry-run
fastllm-hub run "$MODEL" --devices 0 --context 8K --prompt "用一句话介绍杭州" --max-tokens 128
```

**从模型库部署一个常驻服务。** 下面以 Qwen4 NVFP4 为例。先看诊断结果和磁盘空间，再下载。已有对应权重的用户可以跳过下载，按下一节登记目录。

```sh
fastllm-hub doctor --model qwen4
fastllm-hub pull qwen4
fastllm-hub run qwen4 --profile speed --dry-run
fastllm-hub serve qwen4 --profile speed --port 8000
```

保持这个终端运行。在第二个终端进入同一目录，确认 `ready` 后试问、测速。`--connect` 指向 Hub 的端口。

```sh
export PATH="$PWD:$PATH"
fastllm-hub ps --connect 8000
fastllm-hub run qwen4 --connect 8000 --prompt "只输出 17 加 25 的结果"
fastllm-hub bench --connect 8000
fastllm-hub metrics --connect 8000
fastllm-hub api status --connect 8000
```

对已就绪的同一模型，单独传 `--prompt` 会复用原进程。**再传任何启动参数、预设或候选编号，都可能触发重启**。只想比较方案时一定要加 `--dry-run`。

### 终端内查参数

在没有网络的服务器上同样可以查看帮助。完整手册随程序编译，和当前二进制版本对应。

```sh
fastllm-hub help --chunk
fastllm-hub help --kvmem
fastllm-hub help --threshold
fastllm-hub run --help
fastllm-hub help media
fastllm-hub help cli > CLI.md
```

### 桌面操作对应的命令

| 想做什么 | 命令 |
|---|---|
| 查看可下载的模型、草稿、媒体 | `list all` |
| 修改模型库位置、登记外部模型 | `storage library DIR`、`storage import PATH` |
| 下载主模型和匹配草稿 | `downloads add MODEL --with-draft`，需要常驻节点 |
| 新增启动项、调整资源限制 | `preset save NAME MODEL --devices 0 --gpu-memory 24G` |
| 长上下文、限制 GPU 常驻 KV | `run qwen4 --context 128K --kvmem 16K --dry-run` |
| 查看候选、复制启动命令 | `run MODEL --dry-run`，脚本可读取 `--json` 的 `commands` |
| 启动、查看、卸载文本模型 | `run MODEL --preset NAME`、`ps`、`stop` |
| 开关推理 API、查看密钥 | `api on`、`api off`、`api-key` |
| 查看近期速度、运行基准 | `metrics`、`bench`、`bench card --json` |
| 管理图片、视频和世界模型 | `media sources`、`media save`、`media start`、`media list` |

表中的命令都省略了 `fastllm-hub`。`MODEL` 是快捷名或模型 ID，`NAME` 是自定义名称，`DIR` 是目录，`PATH` 是本机路径。命令中的大写占位符需要替换。

## 模型和下载

### 选择权重

`list` 与 `list text` 只列出文本主模型。`list draft` 查看草稿，`list media` 查看图片、视频和世界模型权重，`list all` 包含这三类和其他下载资源。输出依次为快捷名、ID、状态、名称。`installed` 表示权重已登记且文件就绪，启动前仍需检查引擎与硬件。`--json` 返回数组，可查 `id`、`quant`、`status`、`supported`、`draft_id`、`file`。`download_only` 为真的条目不能当文本模型启动。

| 输入名称 | Hub ID | 对应模型 | 推测方式 |
|---|---|---|---|
| `qwen4` | `fastq4` | Qwen4 35B A3B NVFP4 | MTP 或匹配的 DFlash2 |
| `qwen4-fp8` | `fastq4-fp8` | Qwen4 FP8 | MTP 或匹配的 DFlash2 |
| `qwen4-bf16` | `fastq4-bf16` | 本地导入的堆叠 BF16 | MTP |
| `muse` | `muse-1.5-fp8` | Muse Glimmer 1.5 FP8 | 对应版本的 DFlash2 |
| `nano` | `fastnano` | NemoChonk Nano 95B A7B Preview | MTP |
| `deepseek-v41` | `fastdsv41` | DeepSeek V4.1 Flash | DSpark |
| `hy4.1-flash` 或 `hy4flash` | `fasthy4flash` | 腾讯混元 Hy4.1 Flash INT4 | DFly2.1 |

同系列不同精度可能对应不同 ID 和草稿。GGUF、Muse 1.5 INT4 等以当前 `list` 输出为准。`muse` 指向 1.5 FP8，`fastmuse` 是引擎名，也曾用作旧权重 ID。指定 `--engine` 不会转换模型格式。草稿需与主模型配套，不能独立启动。

### 设置模型库或导入本地权重

首次部署建议先完成存储设置，再启动服务。使用相同的系统账号和 `FASTLLM_HUB_HOME`。以下三种方式任选其一。

| 目标 | 操作与效果 |
|---|---|
| Hub 管理下载文件 | 先创建独立目录，运行 `fastllm-hub storage library /data/hub-models`。新下载使用该目录，已有权重和续传文件留在原处 |
| 长期使用自己下载的文件 | `fastllm-hub storage import /data/external/Hy4.1-flash-INT4`。也可以传 GGUF 首个分片的绝对路径。用 `list` 核对 ID，`storage detach ID` 仅取消关联 |
| 临时启动 | `fastllm-hub serve /data/external/Hy4.1-flash-INT4 --port 8000`。只对当前进程有效。相对路径可写 `./qwen4`，避免与快捷名混淆 |

`storage library DIR`、`storage add DIR`、`storage import PATH` 直接在本机执行，要求已存在的绝对路径，不能加 `--connect`。外部模型放在模型库之外，保留配置、分词器、索引与全部分片。正在运行的节点只接受已登记 ID，先停掉占用资源的模型并等下载结束，再改变导入关联。

高级目录管理可用 `storage list` 查看位置和容量，`storage add DIR` 登记额外目录，`storage default ID` 选择默认位置，`storage remove ID` 移除空闲位置的登记。只有手动执行 `storage scan ID` 才按该位置查找可导入模型，再用 `storage import ID KEY` 导入指定结果。日常使用直接选一个目录或文件即可。

### 下载、恢复与校验

`pull MODEL` 从 ModelScope 固定版本前台下载，支持续传和文件校验。`pull` 只下载指定项。`pull qwen4-dflash2` 和 `pull muse-dflash2` 分别用于匹配的 Qwen4 和 Muse 1.5 FP8。其他变体优先用 `--with-draft`，或查看 `list --json` 中相应的 `draft_id`。

后台队列需先启动节点。终端 A 运行 `fastllm-hub serve 17861`，终端 B 执行以下命令。每个节点同时运行一个模型下载任务。

```sh
fastllm-hub downloads add qwen4 --with-draft
fastllm-hub downloads list
fastllm-hub downloads list --json
```

| 命令 | 作用 |
|---|---|
| `downloads add MODEL` | 排队下载。可加 `--with-draft` 同时排入匹配的外置草稿 |
| `downloads pause MODEL` / `downloads resume MODEL` | 暂停或续传。以 `downloads list` 中的实际任务 ID 为准 |
| `downloads next MODEL` | 将等待中的任务优先安排到下一项 |
| `downloads cancel MODEL` | 从队列取消，保留文件。正在下载时先暂停 |
| `model verify MODEL` | 核对受管文件摘要，耗时随模型大小变化 |
| `model repair MODEL` | 校验并重新下载缺失、损坏的受管文件 |
| `model discard MODEL confirm` | 删除该未完成下载的暂存数据，将失去续传进度 |
| `model remove MODEL confirm` | 删除 Hub 管理的已下载权重，先确认 ID 并停止占用该模型的服务 |

下载前的硬件提示不阻止提前备货。`pull --json` 跳过交互式预检，自动化部署应先调用 `doctor`。同内容文件的复用规则见[模型管理](MODELS.md#相同文件复用)。

## 服务和端口

### 选择节点的运行方式

| 命令 | 有效范围 | 推理 API |
|---|---|---|
| `serve` 或 `serve 17861` | 新建前台节点，初始不加载模型。带 Web 的版本同时提供网页 | 初始关闭，用 `api on` 开启 |
| `serve MODEL --port 8000` | 独立前台节点并加载模型，省略端口时默认 8000 | 自动开启 |
| `run MODEL` | 优先使用本机 17861 的 Hub，没有时在该端口前台运行 | 新建时关闭，复用时沿用原状态 |
| `run MODEL --port 9000` | 强制新建独立节点，端口冲突会失败 | 初始关闭 |
| `run MODEL --prompt "问题"` | 优先复用节点。没有节点时在当前进程生成后退出 | 无需开启 |
| `probe 9001` / `attach 9001 --port 8000` | 先探测，再接入本机已有的 Engine API v1，`9001` 为引擎端口 | `attach` 开启 Hub 网关，退出时外部引擎继续运行 |

- `--connect PORT` 只接受本机非零端口，找不到服务就报错。管理非默认端口时，每条命令都要带它。既有节点上的 `run` 不能直接传临时路径。`serve` 不接受 `--connect`。
- `--port PORT` 指定新节点监听端口，`0` 表示自动分配。与 `--connect`、`--prompt` 互斥。空节点使用 `serve 端口号`。`--profile api` 只改变规划偏好，不负责开放接口。
- `ps` 显示文本模型状态，`ps --json` 可查 `plan`、`options`、`command`、`gpus`、`pid`、`loaded_ms` 和 `top_k`。加载中可查看阶段、读取进度和耗时。加载进度只是估计。
- `stop` 卸载当前文本模型或取消加载，保留 Hub 节点和媒体服务。切换模型前需等待在途请求结束。前台节点按 Ctrl+C 退出，关闭浏览器不会停止服务。

### 提供本机推理 API

启动 `serve qwen4 --port 8000` 后另开终端。`api status` 显示当前端点和容量，`api-key` 读取本次密钥。示例通过命令替换读取密钥，不把明文写入脚本。若改用其他模型，先查 `/v1/models`，将 `fastq4` 换成返回的 ID。

```sh
fastllm-hub api status --connect 8000
key=$(fastllm-hub api-key --connect 8000)
base=http://127.0.0.1:8000/v1
curl -fsS -H "Authorization: Bearer $key" "$base/models"
curl -fsS -N -H "Authorization: Bearer $key" -H 'Content-Type: application/json' \
  "$base/chat/completions" -d '{"model":"fastq4","messages":[{"role":"user","content":"用一句话解释 KV 缓存"}],"stream":true,"stream_options":{"include_usage":true},"max_tokens":128}'
unset key
```

`api on` 开启服务，`api off` 关闭推理入口，`api rotate` 立即轮换已启用的密钥。关闭、轮换、重启后需重新读取。`api-key --json` 也含明文，勿写入共享日志。使用 `/v1/capabilities` 查询实际能力。支持范围和请求字段见[推理接口](ENGINE_API.md)。

**只在可信的本机环境使用管理端口。** Hub 监听 IPv4 回环地址，管理接口能改变模型状态和读取推理密钥。不要将整个端口映射到公网。远程操作可登录服务器直接运行 CLI，或按[SSH 本地转发](HEADLESS.md#启动和访问)访问网页。桌面应用的推理端口仅用于推理，不能作为 `--connect` 的管理端口。

## 启动参数

```sh
fastllm-hub run qwen4 --profile speed --devices 0 --context 32K --dry-run
fastllm-hub run qwen4 --prompt "用一句话介绍自己"
```

先选场景，再固定必要的限制。下文的规划参数供 `run`、`serve MODEL` 和 `preset save` 使用。第一条只预览，第二条按当前服务或默认设置提问，不继承前一条的参数。`--参数 值` 和 `--参数=值` 都可以，同一项只能写一次。支持值是 Hub 接受的范围，实际还受权重、引擎、SM 和预算约束。`--dry-run --json` 中的 `description` 会列出本机引擎声明的能力，`plans` 是这组参数下的候选。

### 三个自动场景

| 场景参数 | 使用场景 | 自动上下文目标 | 并发目标 | 前缀缓存偏好 | 推测偏好 |
|---|---|---:|---:|---|---|
| `speed` 默认 | 单人对话、编程、交互 | 128K | 1 | 开 | 动态 |
| `long` | 长文档、整库分析 | 尽量接近模型上限 | 1 | 关 | 自动 |
| `api` | 多用户同时请求 | 128K | 4 | 关 | 关闭 |

`speed` 在配置中存为 `auto`。旧值 `chat` 和 `agent` 也按高速处理。自动目标会按模型上限和预算调整。规划器优先保留并发，其次保留上下文，再比较专家驻留情况。`long` 在引擎提供上限时试算更长的可用方案。手动固定的上下文不会因预算不足悄悄缩短。指定 `--profile long --context 32K` 时目标仍是 32K。

### 设备、显存与混推

| 参数 | 可用值 | 影响和建议 |
|---|---|---|
| `--engine` | `auto`、`fastq4`、`fastnano`、`fastmuse`、`fastdsv41`、`fasthy4flash` | 通常让 Hub 按模型匹配。手动值必须与模型架构一致 |
| `--devices` | `auto`、`0`、`0,1` 等 | 一或两张不同的物理 GPU，编号看 `nvidia-smi`。指定两张时按所写顺序使用。自动选卡按可用预算排序 |
| `--parallel` | `auto`、`tp`、`pp` | TP 拆分张量，PP 按层划分流水线。明确指定并行方式会要求双卡，引擎需声明支持 |
| `--gpu-memory` | `auto` 或每卡 1～1,048,576 MiB | 同一额度分别应用到每张卡。`--devices 0,1 --gpu-memory 24G` 表示每卡最多按 24 GiB 规划 |
| `--host-memory` | `auto` 或整机 1～16,777,216 MiB | CPU 专家、大表和工作区共享这份预算。混推时同时检查主存余量 |
| `--offload` | `auto`、`allow`、`deny` | 允许或禁止专家卸载到主存。`allow` 仍可能得到全 GPU 方案。要比较混推，可同时限制显存，检查 `mode` |
| `--threads` | `auto` 或 1～256 | 引擎主机线程参数。混推时影响 CPU 专家计算，部分引擎用于加载。按实际核数和同机负载调整，无需手选 NUMA |
| `--engram` | `auto`、`cpu`、`mmap` | 大表放置。`cpu` 预载入主存，启动需要更多时间和内存。`mmap` 按需映射，冷读受磁盘影响。仅适用于有对应表的模型 |

内存裸数字按 MiB。`16384`、`16384M`、`16G`、`16GiB` 等价，按 1024 换算，限整数。需要 15.5 GiB 时填 `15872M`。自动预算会计入可回收的当前模型显存和其他服务预留，每卡通常取可用显存减 1 GiB 与总显存 90% 的较小值。双卡受预算较小的卡约束。预算用于选择方案，驱动和临时工作区仍可能使实际占用波动。

单卡混推使用自动显存预算时，如果加载阶段明确报告 GPU 显存不足，Hub 会重新检查原卡和主存的可用量，尝试将约四分之一的 GPU 专家缓存移到主存。只有上下文、并发、精度等运行设置保持一致时才会重试一次。重试记录写入引擎日志，保存的启动项保持不变。显式指定显存上限或使用多卡时不会自动重试。

### 上下文、吞吐与精度

| 参数 | 可用值 | 影响和建议 |
|---|---|---|
| `--context` | `auto` 或 2K～1M | 单请求上下文容量，包含模板、历史、输入和输出。界面快捷档为 64K、128K、256K、1M。自定义长度受模型上限与资源预算约束 |
| `--concurrency` | `auto` 或 1～128 | 同时处理的请求数。提高可能增加吞吐，也会提高占用和单请求延迟。对话、Agent、API 共享容量 |
| `--chunk` | `auto` 或 64～128K | 预填充每块的 token 数。可对比 512、2048、4096。大块可能提高 Prefill，也可能增大工作区和其他请求等待时间 |
| `--kvmem`、`--resident` | `auto` 或 1～1M | 两个名字任选其一。指定 GPU 常驻 KV 的 token 数，不能超过上下文。其余 KV 使用主存，访问长历史时可能变慢 |
| `--prefix-cache` | `auto`、`on`、`off` | 相同前缀可以复用 KV。多轮问答适合开启，比较纯预填充时关闭或更换输入前缀 |
| `--kv` | `auto`、`fp16`、`bf16`、`fp8`、`fp4` | KV 缓存格式。低位格式节省 KV 显存，对长上下文更有用，需核对质量和硬件支持 |
| `--memory` | `auto`、`strict`、`pooled` | 严格模式在预热时准备资源，池化模式复用内存池。选择会影响分层 KV、并发和双卡兼容性 |
| `--precision` | `auto`、`w4a4`、`w4a8`、`fp8`、`bf16`、`a8` | 控制当前引擎支持的计算路径。权重版本由模型 ID 决定。修改计算精度不会改写磁盘权重 |
| `--gguf-a8` | 无参数开关 | Muse GGUF 的 `--precision a8` 简写，不能和 `--precision` 同用 |
| `--vision` | `auto`、`on`、`off` | 混元图片输入。开启时需要支持视觉的引擎和非 GGUF 权重，使用单槽并关闭前缀缓存和推测 |

长度按 token，`1K = 1024`，`1M = 1048576`。上下文、并发、分块、常驻长度、线程、显存和主存填 `0` 或 `auto` 可取消手动限制。具体上限可查 `description.limits`、`max_context`。`--max-tokens` 属于单次请求，不会改变 `--context`。

### KVMem 分层缓存

显存充足时，先保留自动。长上下文遇到显存瓶颈、主存还有余量时，可让部分 KV 常驻 GPU。先预览，再决定是否启动。

```sh
fastllm-hub run qwen4 --context 128K --kvmem 16K --dry-run
fastllm-hub serve qwen4 --context 128K --kvmem 16K --port 8000
```

这组参数允许单请求使用 128K 上下文，GPU 常驻 16K。图形界面的「高级参数 → KVMem」对应 `--kvmem`，可选自动、4K、8K、16K、32K、64K，也可填写整数 token 数。`--kv` 控制存储精度，`--gpu-memory` 控制整张卡的规划预算。

预览按相同上下文、并发、分块和内存模式比较全量 GPU KV，显示预计每卡 KV 显存节省量和整机主存变化。混推可能把腾出的显存用于专家缓存，整卡用量请看峰值估算。无法得到匹配方案时仅显示当前估算。

如果想尝试更长的上下文，可根据目标选择以下方式。

```sh
# 资源不足时允许缩短上下文
fastllm-hub run qwen4 --profile long --context auto --kvmem 16K --dry-run
# 必须达到 1M，不能满足时报告原因
fastllm-hub run qwen4 --context 1M --kvmem 16K --dry-run
```

Qwen4 需要单卡内存池，内存管理留空即可自动切换。显式指定严格模式、双卡或堆叠 BF16 时不支持分层 KV。混元的常驻长度至少为 256，且需覆盖手动指定的预填充分块。FastNano 和 FastDSV41 也支持该参数，FastMuse 暂不支持。用 `--kvmem auto` 取消预设里的常驻限制。预设和分享配置统一保存为 `resident`，复制的命令使用 `--resident`。

### 动态推测和固定草稿

| 参数 | 值 | 如何选择 |
|---|---|---|
| `--speculative` | `auto`、`off`、`mtp`、`dflash2`、`dspark`、`dfly` | 自动选择、关闭、指定推测方式。强制外置草稿时必须有匹配文件 |
| `--draft-tokens` | `auto`、`0` 或 1～8 | 草稿候选数，不含锚点。`0` 表示自动，关闭请用 `--speculative off`。上限由引擎和推测方式决定 |
| `--threshold` | `auto`、`0`、`0.1`、`0.2`、`0.3`、`0.5` | `auto` 根据历史或置信度动态选宽。`0` 固定长度。正值设固定置信阈值，提高阈值通常会提前结束低置信草稿。Muse 例外见下节 |

```sh
fastllm-hub run qwen4 --speculative mtp --draft-tokens 3 --threshold auto --dry-run
fastllm-hub run qwen4 --speculative mtp --draft-tokens 3 --threshold 0 --dry-run
fastllm-hub run qwen4 --speculative off --dry-run
```

第一条允许动态调整，上限为 3。第二条固定为 3，第三条提供普通解码基线。关闭推测时不要同时指定正数长度或数值阈值。预览中的 `draft_mode` 包括 `dynamic`、`fixed`、`threshold`、`limited`、`off`。它描述规划策略。实际效果看 `metrics --json` 中 `native.speculative` 的计数增量，并与相同输入的 Decode 速度一起比较。

### 启动与控制开关

| 参数 | 用途 |
|---|---|
| `--profile` | `speed` 高速单请求（默认）、`long` 尽量接近上下文上限、`api` 优先多并发。显式设置优先于场景默认值 |
| `--dry-run` | 读取权重元数据、检查预算、列出方案，不加载整套权重或替换当前模型。需要能访问匹配的引擎和权重 |
| `--candidate` | 传候选编号，默认 0。仅当预览列出了备选时才能选 1 或 2。每次启动都会重新核算 |
| `--preset` | 传预设名，按模型载入保存的启动项，显式参数优先 |
| `--prompt` | 仅 `run`。传入一条消息，温度 0.65。默认流式显示正文，`--json` 等生成完成后返回结构化结果。不能与 `--dry-run` 或 `--port` 一起用 |
| `--max-tokens` | 仅配合 `--prompt`，默认 512，范围 1～4096。自定义采样、历史或更长输出请使用推理 API |
| `--json` | 将可机读结果输出到标准输出。用于计划、状态、测速、列表及其他支持的命令。加载时隐藏进度行，错误仍写入标准错误 |
| `--port` | 新建服务的本机端口，0 自动分配。加载模型的 serve 默认为 8000，run 默认为 17861 |
| `--connect` | 传运行中的本机 Hub 端口，范围 1～65535。连接失败时不会新建节点 |
| `--model` | 仅 `doctor`，传入模型名限定诊断范围。启动时直接将模型名写在 `run` 或 `serve` 后 |
| `--replace` | 允许 `preset save` 或 `media save` 覆盖同名配置 |
| `--with-draft` | 仅用于 `downloads add`，同时将主模型对应的外置草稿加入队列 |

启动参数支持 `--context=64K` 这类等号形式。以 `--` 开头的提示词可写成 `--prompt="--help 的作用是什么"`。温度、`top_p`、`top_k`、惩罚系数、思考强度和系统消息属于请求。Hub 优先读取权重的采样配置，缺少有效 `top_k` 时回退到 20。详见[采样和请求协议](ENGINE_API.md)。

## 按模型调参

以下示例只规划，不启动。先用 `list` 确认对应 ID 已安装。若需要显式选卡，请用本机 `nvidia-smi` 显示的编号。

### Qwen4

```sh
fastllm-hub run qwen4 --profile speed --devices 0 --precision w4a8 --dry-run
fastllm-hub run qwen4 --profile long --kv fp8 --dry-run
fastllm-hub run qwen4 --profile api --context 64K --concurrency 4 --dry-run
fastllm-hub run qwen4 --devices 0,1 --parallel tp --memory pooled --dry-run
fastllm-hub run qwen4 --devices 0 --gpu-memory 16G --host-memory 64G --offload allow --context 8K --dry-run
```

- NVFP4 在支持相应路径的 SM120 上，高速优先 W4A4 专家预填充。长上下文和多并发优先 W4A8。关注质量时可手动选 `w4a8` 并做同题对照。投影精度由引擎单独决定，SM120 上适用的 NVFP4 投影默认加载为 FP8。
- `--precision fp8` 需要 FP8 权重，先选 `qwen4-fp8`。本地堆叠 BF16 专家载入时转为 FP16，限单卡、单并发、严格模式，支持 MTP 或普通解码。
- 双卡使用内存池，不能同时固定分层 KV。严格模式也不能指定常驻 KV。`--engram cpu` 仅支持适配的单卡 safetensors 权重。主存充足时自动方案会尝试常驻 N-gram。
- 有匹配的 DFlash2 时，Hub 会在部分单卡、单槽、全 GPU 方案中试算它。想固定方法，请传 `--speculative mtp` 或 `--speculative dflash2`。缺少草稿时先看 `list draft`。

### 混元 Hy4.1 Flash

```sh
fastllm-hub run hy4.1-flash --devices 0 --context 8K --concurrency 1 \
  --speculative dfly --draft-tokens 4 --threshold auto --chunk 512 --dry-run
fastllm-hub run hy4.1-flash --vision on --concurrency 1 \
  --prefix-cache off --speculative off --context 8K --dry-run
```

[DFly2.1](FASTHY4FLASH.md) 支持单请求、单卡或 TP，最多 7 个候选，不能与 PP 或图片输入同时启用。新版引擎在静态专家放置下支持采样验证，动态交换时的采样、语法约束和要求返回 logprobs 的请求会使用普通解码。要优化单机混推，先比较 `--chunk`，再比较 `--threads` 和 `--engram mmap` 或 `--engram cpu`。最后一项会显著改变主存需求。

### Muse、Nano 和 DeepSeek

```sh
fastllm-hub run muse --speculative dflash2 --dry-run
fastllm-hub run muse-1.5-ista-iq3_s --precision auto --dry-run
fastllm-hub run nano --speculative mtp --draft-tokens 3 --threshold auto --dry-run
fastllm-hub run deepseek-v41 --devices 0,1 --parallel tp --offload allow \
  --concurrency 1 --speculative dspark --draft-tokens 4 --threshold auto --dry-run
```

- [Muse 1.5](FASTMUSE.md) 的 DFlash2 省略草稿长度时按历史统计在 0、3、7 个候选间切换。显式设 1～7 时固定长度，不支持数值阈值。普通文本模型用单卡严格模式，W8A8 需要两张 SM75 做 TP。GGUF 可选 `auto`、`bf16` 或 `a8`。A8 只改变适用计算路径的激活，可能影响生成结果。
- Nano 使用 MTP，草稿上限以本机 `draft_limit` 为准。多并发时先比较关闭推测和自动模式的总吞吐。
- DeepSeek 的 DSpark 动态策略适用于单请求混推、单卡或双卡 TP、2～7 个候选。其他布局可能显示 `limited`。混推时 Hub 会比较双卡合计专家缓存。部分 GGUF 需要另配 DSpark 文件。当前 Linux 绿色包只在 SM120 提供 FastDSV41。

## 预设和复现

### 保存启动项

预设和桌面启动项保存在同一节点的数据目录。按「模型 ID + 名称」区分，名称为 1～64 个字符，首尾不留空格。CLI 可以在没有运行中模型时先保存手动参数。

```sh
fastllm-hub preset save 日常 qwen4 --profile speed --devices 0 --context 32K
fastllm-hub preset list qwen4
fastllm-hub run qwen4 --preset 日常 --dry-run
fastllm-hub run qwen4 --preset 日常 --context 64K --dry-run
fastllm-hub run qwen4 --preset 日常 --context auto --dry-run
fastllm-hub serve qwen4 --preset 日常 --port 8000
```

- 临时覆盖的优先级是显式参数、保存的参数、场景默认值。`--context auto` 只恢复上下文自动选择。`--speculative off` 会一并清除预设中继承的草稿长度和阈值。
- 另开终端用 `fastllm-hub preset save 日常副本 --connect 8000` 保存当前模型的用户设置。省略模型名会读取就绪模型，再叠加本次参数。显式写出模型名时从空配置开始。
- `fastllm-hub preset save 日常 qwen4 --profile speed --devices 0 --context 64K --replace` 会**整体替换**已有设置，未写出的字段回到自动。保存不改变正在运行的模型，下一次启动生效。`preset delete 日常 qwen4` 仅删除该启动项。
- 预设保存调参意图，每次针对本机资源重新规划。若要复现某个候选，使用预览输出的 `fastllm-hub serve ...` 命令，或在 `ps --json` 查看 `command`。复制的命令默认写入 `--port 8000`，按需修改。目标机器仍需准备对应权重和引擎。临时路径加载时请把导出的模型名换回实际路径。

### 读懂预览

```sh
fastllm-hub run qwen4 --profile speed --dry-run --json > plan.json
```

| 字段 | 检查重点 |
|---|---|
| `engine`、`devices`、`hardware` | 使用哪个引擎和哪些物理显卡，卡的 SM、容量与可用资源 |
| `target`、`max_context` | 希望达到的上下文、并发和模型上限 |
| `gpu_mib`、`host_mib` | 每张卡和整机主存的规划预算 |
| `plans[i]` | `mode` 为 `gpu` 或 `hybrid`。检查 `context`、`concurrency`、`parallel`、`chunk`、`kv`、`precision`、`prefix_cache`、`memory` |
| `plans[i].estimate_mib` | `peak` 为预计每卡峰值，`host` 为预计主存。引擎还可能报告 `expert_cache`、`kv`、`graphs`、`workspace` 等分项 |
| `plans[i].resident`、`kvmem[i]` | 前者是 GPU 常驻 token 数，0 表示未指定分层。后者的 `kv_saved_mib` 是每卡 KV 显存节省量，`host_delta_mib` 是整机主存增量，正值表示增加，单位均为 MiB。缺少该数组或对应项为 `null` 时没有可比数据 |
| `draft_limit`、`plans[i].draft_mode` | 区分最大草稿长度、实际方案和动态策略。`speculative` 表示方法 |
| `commands[i]` | 对应候选的可复制命令，下标从 0 开始。重点检查端口和目标模型名 |
| `gpu_short_mib`、`host_short_mib` | 无方案时检查哪类资源缺口更大。明确不兼容的选项可能直接报错 |

脚本先检查退出码，再读 JSON。`status=ready` 表示规划已经结束，仍要检查 `plans` 是否有对应下标。选择不存在的候选、预算不足或参数冲突会返回非零状态。`doctor --json` 的诊断本身执行成功时可以返回退出码 0，即使检查发现问题，也要读取报告里的 `status`。

### 保持服务运行

在只提供终端的服务器上，可以让系统服务管理前台进程。下面是 Linux 用户级 systemd 示例。假设绿色包解压在 `~/opt/fastllm-hub`，且同一用户已安装模型并保存上面的「日常」预设。先在终端结束占用 8000 的临时服务，再将以下内容保存为 `~/.config/systemd/user/fastllm-hub.service`。

```ini
[Unit]
Description=FastLLM Hub

[Service]
Type=simple
WorkingDirectory=%h/opt/fastllm-hub
ExecStart=%h/opt/fastllm-hub/fastllm-hub serve qwen4 --preset 日常 --port 8000
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
```

```sh
systemctl --user daemon-reload
systemctl --user enable --now fastllm-hub
journalctl --user -u fastllm-hub -f
```

如果交互终端设置了 `FASTLLM_HUB_HOME` 或 `CUDA_VISIBLE_DEVICES`，在 `[Service]` 中添加一致的 `Environment=变量名=值`。用户会话退出后的行为由服务器的用户服务策略决定。`systemctl --user restart fastllm-hub` 会中断请求、重新加载模型并生成新密钥。停用整个服务用 `systemctl --user disable --now fastllm-hub`。

## 测速和排查

### 先读指标，再改参数

```sh
fastllm-hub ps --connect 8000 --json
fastllm-hub bench --connect 8000
fastllm-hub metrics --connect 8000
fastllm-hub metrics --connect 8000 --json > metrics.json
fastllm-hub bench card --connect 8000 --json > bench.json
```

- `bench` 在当前模型上发一轮固定提示词，温度 0，最多输出 128 个 token。`bench card --json` 对受管模型跑四轮并导出[分享数据](BENCH.md)。运行基准会占用推理容量。
- `metrics` 查看最近 10 条请求，最新的在前。`--json` 返回仪表盘快照，包括最近 24 小时最多 512 条记录、硬件情况、当前引擎和最近一次可用的原生计数。`native` 或某个字段为空表示未上报或正在刷新。
- TTFT 是从节点发起请求到首次非空输出的时间。有效 Prefill = 未命中的输入 token 数 ÷ TTFT 秒数，包含分词、排队和首次输出。Decode =（输出 token 数 − 1）÷ 首末输出间隔秒数。非流式、全命中或极短输出可能缺少相应速率。比较时只取成功请求。
- 相同提示反复运行可能命中缓存。测纯 Prefill 时确认 `cached` 很小，测多轮对话时保留前缀缓存。并发能力要用同时到达的多个请求评估，单轮 `bench` 无法代表并发吞吐。

### 调参示例

以混元单卡为例，保持上下文、并发和推测策略一致，只改预填充分块。先执行下列循环，它只列方案，不占用第二份模型显存。

```sh
for chunk in 512 2048 4096
do
  fastllm-hub run hy4.1-flash --devices 0 --context 8K --concurrency 1 \
    --speculative dfly --draft-tokens 4 --threshold auto \
    --prefix-cache off --chunk "$chunk" --dry-run
done
```

选出可行的两档后，在空闲节点分别加载。用相同长度的真实输入各测几轮，记录 TTFT、未缓存输入、Decode、峰值显存和回答质量。每次只改一项。长输入用自己的请求，固定的 `bench` 提示可能比要比较的分块还短。若生产环境使用前缀缓存，选定参数后再打开复测。

| 现象 | 优先检查 | 下一步 |
|---|---|---|
| 已下载却无法启动 | `list all` 的 ID、`doctor --model MODEL`、对应引擎和 SM | 区分草稿、媒体和主模型。对受管权重执行 `model verify` |
| 显存或主存不足 | `plans`、`gpu_short_mib`、`host_short_mib`，以及其他进程占用 | 先还原 `--devices auto` 和预算，再减并发、上下文或分块，最后对比混推和低位 KV |
| 需要长上下文但显存不足 | 先看主存余量和模型上限，再检查并发、KV 精度及内存模式 | 支持分层的模型可试 `--kvmem 16K`。Qwen4 用单卡并保留 `--memory auto`。若主存不足或生成变慢，增大常驻长度或用 `--kvmem auto` 恢复自动 |
| Prefill 慢 | 输入长度、`cached`、`chunk`、是否混推和磁盘冷读 | 固定上下文对比不同分块，主存足够时试算 `--engram cpu` |
| Decode 慢、推测没有生效 | `plan.speculative`、`draft_mode`、实际提出和接受的候选数 | 检查草稿配对、采样与并行限制，对照 `--speculative off` 和动态方案 |
| API 返回 401 / 403 / 429 / 503 | 密钥、服务开关、在途数、模型状态 | 用 `api status`、`ps` 检查。401 重读密钥，403 查是否启用，429 减少同发请求，503 等待模型就绪 |
| 找不到服务或看到另一套模型 | `--connect` 端口、运行用户、`FASTLLM_HUB_HOME` | `serve MODEL` 默认 8000，管理命令默认 17861。服务与 CLI 使用相同数据目录 |
| 需要向维护者反馈 | `--version`、`doctor --model MODEL --json`、预览、复现命令 | 检查报告中的路径与硬件信息，删去密钥、用户内容和敏感环境信息 |

## 媒体部署

媒体模型分两步，先找到完整权重，再把设备和资源配置保存成启动项。一个节点可同时运行一个文本模型和图片、视频、世界模型各一个服务，实际要有足够的显存和主存。同类服务切换前先停止原模型。

在终端 A 启动 `fastllm-hub serve 17861`。终端 B 查看模型，按需下载。已有本地权重时，可用 `fastllm-hub storage add /data/external/Qwen-Image-2.1` 登记该目录，跳过 `pull`。只登记打算交给 Hub 访问的目录。

```sh
fastllm-hub list media
fastllm-hub pull qwen-image-2.1
fastllm-hub media sources
```

`media sources` 返回尚未建立启动项的本地媒体来源。下面用 `Qwen-Image-2.1` 作为来源标题，也可以复制第一列完整 ID。如果对应权重已经保存，请从 `media list` 选已有启动项。

```sh
fastllm-hub media plan Qwen-Image-2.1 --devices 0
fastllm-hub media save 绘图 Qwen-Image-2.1 --devices 0
fastllm-hub media start 绘图
fastllm-hub media list --json
fastllm-hub media stop 绘图
```

- `media plan SOURCE` 只检查资源，`--json` 可看设备、预算、`can_save` 和原因。资源暂时被占用时可能允许保存，启动时还会重新检查引擎与预算。
- `media save NAME SOURCE` 从来源或已有启动项复制设置。修改同一份权重的同名项用 `media save 绘图 绘图 --devices 1 --replace`。重启该媒体服务后生效。名称不唯一时用完整 ID 选择来源。
- `media start NAME` 等待就绪，`media stop NAME` 停止指定服务，`media remove NAME confirm` 删除启动项并保留权重。保存、启停和删除都需要运行中的节点。可用 `--connect 8000` 指定端口。

| 媒体参数 | 作用与限制 |
|---|---|
| `--devices` | 媒体服务自动选择一张卡，也可指定一或两张。MAGI-2 要求 SM80 或更新架构和完整本地目录 |
| `--gpu-memory` | 每卡预算。H3 系列支持下发预算，其他媒体引擎可能拒绝过低值。Qwen-Image 至少 20 GiB，其他媒体至少 16 GiB，实际需求以规划为准 |
| `--host-memory` | 整机手动预算为 2 GiB～1 TiB。部分模型只按预算调度或设置专家缓存 |
| `--generate-only` | `on` 只向 Agent 提供基础生成工具，`off` 保留编辑、动画等可选工具 |
| `--parallel` | H3 系列选择两张卡后可指定 `tp` 或 `sp`，分别表示张量并行或序列并行。用 `auto` 取消手动选择 |
| `--vae-precision` | H3 系列可选 `auto`、`bf16`、`fp32`，支持该项的视频引擎还可设 `fp16` |

这些命令负责部署和工具注册。素材上传、画面参数编辑和作品预览见[工作台](MODELS.md#工作台)，自动化任务可在文本与媒体模型就绪后交给 FastAgent。

## Agent

先启动同一节点上的文本模型。以下命令默认管理 17861 节点，其他端口追加 `--connect PORT`。

```sh
fastllm-hub agent list
fastllm-hub agent plugins
fastllm-hub agent open
fastllm-hub agent send "阅读当前项目的 README，概括主要功能"
fastllm-hub agent state
fastllm-hub agent threads
```

`agent list` 查看安装情况，`agent plugins` 查看插件信息。`agent install NAME VERSION` 安装清单中的版本，`agent select NAME VERSION` 切换已安装版本，例如 `agent select fastagent 0.1.3`。需要额外浏览器时，在 Linux 节点上运行 `agent browser install`，也可提供本地 `CHROME_ZIP VENDOR_TGZ` 两个包。

`open`、`send`、`state`、`threads`、`diff`、`interrupt` 和 `close` 操作 FastAgent 工作区。`send` 创建任务并返回会话标识，默认关闭联网搜索并使用审阅权限。`diff` 查看待审阅补丁，`interrupt` 中断当前任务，`close` 关闭空闲工作区。其他 Agent 的交互方式及工作区权限见[节点配置](HEADLESS.md#启用-agent)。

## 环境与更新

一般部署只需设置模型库目录。需要分离数据时，在启动前设置 `FASTLLM_HUB_HOME`。Linux 默认 `$XDG_DATA_HOME/fastllm-hub` 或 `~/.local/share/fastllm-hub`，Windows 默认 `%LOCALAPPDATA%\FastLLM Hub`。`FASTLLM_HUB_AGENT_HOME` 单独指定 Agent 数据。将 `CUDA_VISIBLE_DEVICES` 设为允许使用的 GPU 编号或唯一 GPU UUID 前缀。Hub 的 `--devices` 仍按可见集合中的物理编号填写。

引擎可位于程序旁或数据目录下的 `engines/<引擎名>/<引擎名>`。管理员也可通过绝对路径指定程序和已有权重。普通绿色包无需设置这些变量。修改后要重启读取它们的节点。

| 引擎程序变量 | 权重目录变量 | 外部草稿变量 |
|---|---|---|
| `FASTLLM_HUB_FASTQ4` | `FASTLLM_HUB_QWEN4_DIR`、`FASTLLM_HUB_QWEN4_FP8_DIR` | `FASTLLM_HUB_FASTQ4_DFLASH_DIR` |
| `FASTLLM_HUB_FASTMUSE` | `FASTLLM_HUB_FASTMUSE_DIR` | `FASTLLM_HUB_FASTMUSE_DFLASH_DIR` |
| `FASTLLM_HUB_FASTNANO` | `FASTLLM_HUB_FASTNANO_DIR` | 内置 |
| `FASTLLM_HUB_FASTDSV41` | `FASTLLM_HUB_FASTDSV41_DIR` | `FASTLLM_HUB_FASTDSV41_DSPARK_FILE` |
| `FASTLLM_HUB_FASTHY4FLASH` | `FASTLLM_HUB_FASTHY4FLASH_DIR` | 官方权重内置，GGUF 见[混元说明](FASTHY4FLASH.md) |

Ubuntu 正式包已配置组件源。先运行 `update check`，从 `result.available` 查找匹配本机的组件。安装使用 `id`，回退与锁定使用 `slot`。以下示例适用于 SM120 的 FastQ4。

```sh
fastllm-hub update check --json
fastllm-hub update install fastq4-linux-x86_64-sm120
fastllm-hub update status
fastllm-hub update pin fastq4-sm120
fastllm-hub update unpin fastq4-sm120
fastllm-hub update rollback fastq4-sm120
```

检查后也可执行 `fastllm-hub update all`，仅升级本机兼容且已安装的组件。每一项独立校验、安装和报告结果。锁定或启动失败的版本会跳过。手动回退后如需长期保留旧版，请锁定该版本。

在已启动的服务上执行检查或安装时，给命令追加 `--connect PORT`。运行中可单独更新引擎，原进程继续工作。更新 Hub 后从原入口重启。模型目录用 `models`，Hub 用 `fastllm-hub`，FastAgent Studio 用 `fastagent-studio` 作为回退和锁定名称。详见[便携包说明](PORTABLE.md)和[发布规范](RELEASE.md)。

### 使用独立引擎

五个文本引擎提供 `--hub-help` 和 `--describe-json`。需要直接调用时，在模型路径后加 `--hub` 明确选择统一规划入口，避免与原生参数混用。独立引擎的 `--hub` 入口使用 `--resident` 设置分层 KV，`--kvmem` 别名由 `fastllm-hub` 解析。独立模式没有 Hub 预设、工作台或密钥网关。

```sh
fastq4 /models/qwen4 --hub --context 64K --concurrency 2 --dry-run
fastmuse /models/muse --hub --context 16K --dry-run
fastnano /models/nano --hub --context 64K --dry-run
fastdsv41 /models/deepseek --hub --context 32K --dry-run
fasthy4flash /models/hunyuan --hub --context 8K --dry-run
```
