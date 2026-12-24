# 独立引擎统一发布规范 v1

[入口](../README.md) · [目录 Schema](catalog.v1.schema.json) · [完整样例](../examples/catalog.json) · [单引擎增量样例](../examples/fastq4-next.json)

**分工**　每个引擎输出一份组件描述和对应二进制对象。FastLLM Hub 负责合并、验证和签发整个频道的快照。引擎不依赖桌面、Rust SDK 或彼此的代码。初期可在平台的构建机上读取已有构建目录，完全不改动引擎仓库。

## 1. 发布边界

| 发布单元 | 交付内容 | 独立性规则 |
| --- | --- | --- |
| 引擎 engine | 一个目标的主程序、专有动态库等，逐文件压缩 | 引擎各自维护 SemVer 和源码提交。不同目标使用不同 ID。同一 ID 更新必须升版 |
| 运行库 runtime | 已获分发许可、按兼容组合验证过的公共库 | 每一组内容使用固定 ID。变化就换 ID。已发布引擎继续引用旧 ID |
| 平台 | 桌面程序、后台 CLI 及协议版本 | 当前单独分发。平台自身升级不进入 engine 或 runtime 目录 |
| 模型和驱动 | 用户权重目录、操作系统驱动 | 不打进任何组件，不计入引擎更新流量 |

不同引擎可使用不同 CUDA 运行库。新版本只更新它引用的运行库组合。文件名相同不足以共享，按解压后内容 SHA-256 去重。未来运行时为每个引擎进程绑定它自己的库目录，避免全局修改 PATH 或覆盖其他版本。v1 只做依赖校验、计划与单组件暂存。

## 2. 描述与约束

所有输入为 UTF-8 无 BOM 的 JSON。完整目录不超过 4 MiB。JSON Schema 为 draft-07，单个组件使用 [catalog.v1.schema.json](catalog.v1.schema.json) 的 `#/definitions/package`。结构验证之后必须通过 CLI 语义校验。

- 目录字段为 `schema=1`、`channel`、`sequence`、`expires` 和非空 `packages`。频道 fixture 只做演练，preview 和 stable 独立签发。频道内序号从 1 递增，有效期为 UTC Unix 秒，两者均为不超过 2^53−1 的正整数。stable 禁用预发布版本。
- 同一目录每个 `id` 只能出现一次。最长 96 个字符，小写 ASCII 字母或数字开头，还允许点、下划线和连字符，禁止连续点或末尾点。建议生产引擎使用 `fastq4-linux-x86_64-cuda-sm120` 一类目标明确的 ID。演练数据简写为 fastq4、fastnano、fastdsv41、fastmuse，另有 fastnano-sm75。
- `version` 按 SemVer，不允许加号构建元数据。`source` 为可追溯的 40 位小写十六进制 Git 提交 ID。供应商库记录打包配方的提交，并另存上游来源、授权记录和原始摘要。示例中的提交、版本、哈希、驱动门槛均为占位值。
- `target.os` 取 linux、windows、macos，`arch` 取 x86_64 或 aarch64，`backend` 取 cuda、cpu、metal。CUDA 引擎必须给出精确 SM（SM 12.0 写 120）与正整数驱动分支下限。CUDA 通用运行库可填 SM 0。其他后端要求 SM 和驱动为 0。`cpu` 为 baseline 或精确匹配的指令集标签。只按声明匹配，发布方负责验证实际硬件与驱动小版本。
- `protocol.min/max` 为平台对接协议的闭区间，当前客户端版本 1。现有引擎可通过外部适配器接入。该字段不代表已实现原生引擎 RPC。
- `requires` 精确引用同目录的 runtime ID。只允许 engine → runtime 一层。运行库目标、最低驱动、协议区间应覆盖该引擎声明。禁止未知、重复和传递引用。
- `files` 非空。每个 `file` 是单层 ASCII 文件名，首字符为字母或数字，另允许点、连字符、下划线，最长 160 字符，禁止路径、连续点、尾点、Windows 保留设备名与忽略大小写后重名。文件大小为 1 字节至 1 GiB。v1 不封装 Unix 执行位、符号链接或安装脚本。
- 每个文件必须提供 `content`（原始文件）、`full`（压缩对象）、`deltas`（允许为空）。Blob 由字节数 `bytes` 与 64 位小写十六进制 `sha256` 组成。相同摘要不能有不同大小。每个差分条目为 `{from_sha256, patch}`，起点为旧文件原文摘要，patch 为压缩对象。所有压缩对象都存入 `objects/<sha256>`，不从清单读取下载 URL。

## 3. 演练一次独立更新

在解压目录执行以下 PowerShell 命令。输出目录文件使用新名称，重复运行需另选名称。

```powershell
$expiry = [DateTimeOffset]::UtcNow.AddDays(7).ToUnixTimeSeconds()
.\fastllm-hub.exe compose examples/catalog.json fixture $expiry next.json examples/fastq4-next.json
.\fastllm-hub.exe check next.json
.\fastllm-hub.exe plan next.json examples/device.json fastq4 fastnano
```

新目录为第 2 版，fastq4 从 0.3.5 更新到 0.3.6。另六个条目保持原状。样例设备上的核心库来自更早版本，不能直接使用 0.3.5 → 0.3.6 补丁，因此该文件走全量。该示例没有实际对象文件。

`compose` 首次发布用 `-` 代替基准目录。后续以同频道可信快照为输入，每次自动增加序号。输入若有重复 ID、原地改变运行库、改变引擎平台或对同版引擎改包，都会拒绝。相同组件可原样重用。此工具不会验证基准目录的签名，发布系统须先验证基准并锁定输入。

## 4. 用真实文件生产对象

1. 在独立构建机固定源码提交、目标、编译参数和依赖。按平台和架构分别构建。收集主程序与动态库，不扫描权重目录。
2. 对每个文件运行 `fastllm-hub pack FILE OBJECTS [BASE]`。可选 BASE 指向上一版原始文件。标准输出是一条完整的文件描述。将其组装到该组件 JSON 的 files 数组，禁止手写摘要。保存重定向输出时使用 UTF-8 无 BOM，Windows PowerShell 5 可用 `[IO.File]::WriteAllText` 配合 UTF8Encoding(false)。
3. 运行 `compose`，提交聚合目录供审核。下例假设有经审核的两个真实组件文件、签名种子、独立固定的公钥以及已存在的 objects 目录。命令中的文件名均为示意。

```sh
fastllm-hub compose - preview 1893456000 catalog.json runtime.json engine.json
fastllm-hub check catalog.json
fastllm-hub sign catalog.json preview /offline/preview.seed catalog.sig
fastllm-hub verify catalog.json preview /trusted/preview.pub catalog.sig 1
fastllm-hub stage catalog.json preview /trusted/preview.pub catalog.sig 1 fastq4 objects staged-q4 old-q4
```

4. `sign` 读取仅离线使用的 32 字节 Ed25519 种子文件（64 个十六进制字符）。对原始目录字节签名，以十六进制写入新文件，标准输出为公钥。生产客户端须通过独立可信渠道固定 32 字节公钥。签名为 64 字节。换行或格式化会破坏签名。测试密钥禁止用于发布。
5. `verify` 和 `stage` 都校验签名、频道、有效期、序号下限和目录。FLOOR 来自该频道已接受的最高序号。当前工具不持久化 FLOOR，首次测试可填 1。生产端还需固定同序号的目录摘要，防止同序号不同内容。
6. 发布前核对每个组件的来源、目标机器加载、输出正确性、精度、启动时间、prefill/decode、依赖许可、全量与差分恢复。先上传不可变对象，再公开配对的目录与签名，最后切换频道指针。并发发布需串行合并，以最新已验证目录重新生成。这里规定发布顺序，当前 CLI 不上传也不自动发布。

## 5. 下载与恢复

`check`、`plan` 只检查结构和语义，不建立信任。设备输入见 [device.json](../examples/device.json)。`installed` 用 `组件ID/文件名` 映射本地原文摘要。计划按所选引擎及依赖展开。

| 模式 | 选择条件 |
| --- | --- |
| shared | 本次计划已有相同目标内容，只传一次 |
| reuse | 本地清单已有相同目标摘要 |
| delta | 同组件同名旧文件摘要匹配，补丁小于压缩全量的 70% |
| full | 其余情况均选全量 |

`bytes` 为预计传输量，`full_bytes` 为完全空缓存下按内容去重的全量。当前实现用 Zstd 级别 5、窗口参数 27、长距离匹配，补丁以旧原文作为前缀字典。恢复只跨一跳。补丁缺失、损坏、旧版不匹配或还原结果不符均尝试完整对象。完整对象及输出都要通过字节数和 SHA-256 检查。

`stage` 每次只还原指定的一个组件。它读取本地对象和可选旧目录的同名文件，不根据设备再筛选，也不自动解析跨目录的复用项。应先核对计划，分别暂存依赖和引擎。调用方提供可写的私有父目录，避免竞争写入。所有文件成功才将同级临时目录改名，目标已存在时退出。当前按文件在内存处理，大文件需要为原文、补丁和结果预留内存。没有启动或切换模型的副作用。

后续安装服务应持久化已验签的组合、版本固定项与频道进度，等待在途请求结束，切换独立进程并检查健康状态。失败恢复上一份组合。回退运行版本不降低频道序号，重新发布修复时使用新序号和新版本。

源码中的 `cargo test --locked --test release` 可直接复现真实文件的完整离线流程，无需引擎和签名凭据。
