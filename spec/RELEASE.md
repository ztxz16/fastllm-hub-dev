# 独立引擎统一发布规范 v1

[入口](../README.md) · [目录 Schema](catalog.v1.schema.json) · [完整样例](../examples/catalog.json) · [单引擎增量样例](../examples/fastq4-next.json)

**分工**　每个引擎输出一份组件描述和对应二进制对象。FastLLM Hub 负责合并、校验和发布整个频道的快照。引擎不依赖桌面、Rust SDK 或彼此的代码。初期可在平台的构建机上读取已有构建目录，完全不改动引擎仓库。

## 首版绿色包

Hub 使用三段式版本号。命令行、桌面端和网关继承根 `Cargo.toml` 的 `[workspace.package].version`，网页使用 `package.json` 的版本。升版时同步更新这两处和 `Cargo.lock`、`package-lock.json`。平台构建会检查应用版本一致性。更新检查只提示更高的版本，已分发的试用包也应计入比较。

协议、引擎和 Agent 按各自的版本发布。引擎构建同时记录组件版本和源码提交。社区实测记录保留采集时的版本，升级后允许用户查看差异。

Ubuntu 正式绿色包内置官方稳定频道。构建前运行 `npm ci` 和 `npm run build`，然后执行 `node tools/build-platform.mjs linux stable`。官方整包和组件均无需配置签名密钥。自建源和离线源仍使用第 4 节的签名流程。

在 Linux 发布配方中设置 `"distribution": "portable"`、`"linuxPortable": { "sms": [70,75,80,86,89,120], … }` 和下一节所述的组件输入。移除 `publicKey`、`testSeed` 和 `previous`，不设置签名环境变量。按完整快照构建，正式配方指定 `initialRelease: true`、源码提交和审核后的第三方声明。执行 `node tools/release.mjs RECIPE NEW_DIR`，仅预演时追加 `--rehearse`。

正式目录含绿色包、FastAgent 包、`portable.json`、`SHA256SUMS` 和第三方声明。每次发布新整包时递增 Hub 版本号。独立引擎、模型目录和 Studio 更新使用各自版本号。用 `node tools/mirror.mjs NEW_DIR --portable` 校验镜像。Ubuntu 归档须小于 2 GiB。向 GitHub 发布同一目录后，追加 `--push` 同步至魔搭的 `portable-stable` 或 `portable-preview` 目录。预演目录禁止发布。

将第三方声明放在 `reviewedNotices` 指向的文件里。需要配套源码时，在 `correspondingSource` 指定已核对的源码归档路径。声明中引用的 `THIRD_PARTY_SOURCES.tar.gz` 必须与绿色包同目录分发，纳入 `SHA256SUMS` 和镜像校验。不要将内部审核记录或未发布的项目源码放入附件。

组件更新使用独立配方，设置 `distribution` 为 `components`，以同一份平台程序、引擎文件、运行库和版本号生成组件清单。初次指定 `initialRelease: true`。后续以 `previous` 引用上一份发布目录，指定 `minimumSequence` 和 `lastPublishedSha256`，只在 `entries` 列出本次更新的组件。发布工具核对历史摘要和序号，合并描述，打包对象并生成新序号。这个目录不包含绿色包。

## 1. 发布边界

| 发布单元 | 交付内容 | 独立性规则 |
| --- | --- | --- |
| 引擎 engine | 一个目标的主程序、专有动态库等，逐文件压缩 | 引擎各自维护 SemVer 和源码提交。不同目标使用不同 ID。同一 ID 更新必须升版 |
| 运行库 runtime | 已获分发许可、按兼容组合验证过的公共库 | 每一组内容使用固定 ID。变化就换 ID。已发布引擎继续引用旧 ID |
| 应用 application | 桌面端、Hub 命令行、独立网关、FastAgent Studio 和 CLI | 按操作系统与架构独立安装。便携包原入口自动启动选定的 Hub 版本 |
| 模型目录 models | models.json | 可跨平台更新。保留内置快照，权重按需从 ModelScope 下载 |
| 模型和驱动 | 用户权重目录、操作系统驱动 | 不打进任何组件，不计入引擎更新流量 |

不同引擎可使用不同 CUDA 运行库。新版本只更新它引用的运行库组合。文件名相同不足以共享，按解压后内容 SHA-256 去重。安装时把引擎和它依赖的库还原至同一隔离目录，仅向本次引擎进程传入动态库路径。

## 2. 描述与约束

所有输入为 UTF-8 无 BOM 的 JSON。完整目录不超过 4 MiB。JSON Schema 为 draft-07，单个组件使用 [catalog.v1.schema.json](catalog.v1.schema.json) 的 `#/definitions/package`。结构验证之后必须通过 CLI 语义校验。

- 目录字段为 `schema=1`、`channel`、`sequence`、`expires` 和非空 `packages`。频道 fixture 只做演练，preview 和 stable 独立发布。频道内序号从 1 递增，有效期为 UTC Unix 秒，两者均为不超过 2^53−1 的正整数。stable 禁用预发布版本。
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

## 4. 自建源和离线源的签名流程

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

## 6. 独立组件的安装与切换

[Ubuntu 绿色包](PORTABLE.md)直接执行检查即可。下面以 SM120 的 FastQ4 为例，安装时使用检查结果中的包 ID，锁定和回滚使用 `slot`。手动配置的源优先，官方与自建频道的缓存记录分开保存。

```sh
fastllm-hub update check
fastllm-hub update install fastq4-linux-x86_64-sm120
fastllm-hub update status
fastllm-hub update pin fastq4-sm120
fastllm-hub update unpin fastq4-sm120
fastllm-hub update rollback fastq4-sm120
```

- 官方稳定版组件使用 GitHub 的 `components-stable` 预发行标签，整包使用最新正式发行。遇到 GitHub API 限流时，Hub 从同一标签的公开页面读取清单摘要。主源不可用或清单校验失败时尝试 ModelScope 的 `master/stable/`。更新中心显示实际提供清单的源。
- 官方客户端依赖固定的 HTTPS 仓库，并检查清单的有效期、序号和摘要，按清单逐文件核对长度和 SHA-256。若发布账号失陷且清单和对象一起被替换，这些校验无法独立确认发布者身份。自建和离线频道仍需通过独立可信渠道核对公钥。
- 私有测试期间，在节点数据目录的 `releases-v1/` 下按需放置 `github.token` 或 `modelscope.token`，每个文件只写对应的只读访问令牌，权限限服务账号。GitHub 只需发行仓库的 Contents 读取权限。两个文件分别只用于上面的官方仓库。使用支持跨主机重定向凭据隔离的最新系统 curl。浏览器登录不会给节点授权。未配置令牌的源使用匿名访问。
- 自建发布源可用 `fastllm-hub update init stable public.key OWNER/REPO [MIRROR_OWNER/REPO]`，只给一个仓库时不启用镜像。预览频道将 `stable` 改为 `preview`。
- 离线源使用 `fastllm-hub update offline preview public.key DIRECTORY`。源配置命令只在节点本地运行。检查、安装、版本锁和回滚也可使用工作台的运行管理。检查返回适配本机的包 ID。安装按 ID，锁定和回滚使用检查结果中的 `slot`。绿色包引擎按 SM 分别记录。
- 在工作台检查更新后，选择当前版本的「校验并修复」，或再次运行 `fastllm-hub update install <包 ID>`。文件完好时跳过安装，修复损坏副本时保留原有的回滚目标。
- 更新前暂停下载。全部更新和切换模型目录前先停止模型。单独更新引擎时，运行中的模型使用原版本，下一次启动时验证新版。首次启动异常失败时可回滚到上一版或绿色包内置版本。取消和等待超时保留待验证版本。首次加载最长一小时，除 FastDSV41 和 FastHY4Flash 外，连续五分钟没观察到读取或日志进展会提前结束。用户回滚不降低频道序号。
- 升级不会覆盖运行中的程序。退出后使用便携包原入口即可启动新 Hub。用 `update path fastllm-hub` 查看选择。独立网关和 FastAgent CLI 可用 `update exec` 启动。Studio 版本管理见[节点配置](HEADLESS.md#fastagent)。
- 版本目录与对象缓存位于数据根目录下的 releases-v1。请预留下载与还原空间。保留上一版之前的历史文件需要部署方管理，避免清理正在运行的目录。

## 7. 发布操作

跨仓库的模型、引擎和 GPU 验收由 fastllm-acceptance 维护。仓库相邻时，从 Hub 运行 `node ../fastllm-acceptance/hub/check-models.mjs` 核对各快照的逐文件摘要、大小及权重索引。运行 `node --test ../fastllm-acceptance/hub/engine-images.mjs` 检查多架构打包规则。使用 `node tools/release.mjs RECIPE NEW_DIR` 组装发布目录。脚本不上传。默认调用本机 release 版 Hub，可用 FASTLLM_HUB_SERVER 指定。

配方包含 channel、ttlDays、reviewedNotices 和 entries。每项指定 repo（本地源码仓库）、source（提交）、id、version、kind、target、files（可执行文件或库的路径列表），以及可选的 requires 与 base（上一版本原文目录）。路径相对运行目录。Linux 引擎还须提供 compileCommands，指向构建时生成的 compile_commands.json。正式构建会校验各仓库工作区、HEAD 和第三方声明。组件变更要升版，未变的组件可省略。仅自建签名源需要额外配置 `publicKey` 和外部 `FASTLLM_SIGNING_SEED_FILE`。

### Linux 多架构引擎

引擎的日常开发构建仍使用单个目标。发行构建使用 Runtime 的 `acceptance/default-sms.json`，默认编译 SM75、80、86、89、120。下例从 Hub 仓库启动，使用相邻的 Runtime 和引擎源码目录。依赖 CUDA 工具链、Ninja 和各引擎的开发库。

```sh
set -e
for name in fastq4 fastnano fastmuse fastdsv41; do
  cmake -DROOT=.local/images -DENGINE="../$name" -DRELEASE_IMAGES=ON -DJOBS=12 \
    -P ../fastllm-runtime/acceptance/Build.cmake
done
```

[混元](FASTHY4FLASH.md) 当前仅声明 SM120。单独执行 `cmake -DROOT=.local/images -DENGINE=../fasthy4flash -DSMS=120 -DJOBS=12 -P ../fastllm-runtime/acceptance/Build.cmake`。配方可显式指定 `"sms": [120]`，同时校验主程序和 `engine/libhy4_engine.so`。

FastQ4、FastNano、FastMuse 每个 SM 独立打包，Hub 仅显示与节点可见设备匹配的目标。FastDSV41 生成一个包含多种架构的库，受管启动入口为 SM120。SM75、80、86、89 仅提供部分原生 GGUF 混推路径。编译和符号验收只证明镜像及接口存在，支持清单仍需按实际模型、精度和硬件验证。

在发布配方的 `engineBuilds` 数组中为每个引擎添加一项，脚本会展开目标并逐一核对接口、验收报告和文件摘要。下面的提交和版本仅为格式示例。驱动下限须按构建和部署环境设置。独立更新单个引擎时只列出该引擎，其他组件可用 `entries` 补充。

```json
{
  "repo": "../fastq4",
  "runtime": "../fastllm-runtime",
  "root": ".local/images",
  "source": "0000000000000000000000000000000000000000",
  "version": "0.1.0",
  "driver": 580
}
```

补充 SM70 时，对声明该目标的引擎切换到 CUDA 12.9 工具链，向上述 CMake 命令单独传入 `-DSMS=70`，并在对应配方项指定 `"sms": [70,75,80,86,89,120]`。配置编译器和配套库路径后再创建 SM70 构建目录。不同架构可以使用独立的 `driver` 和 `requires` 映射，键为 SM 数字字符串或 `default`。FastDSV41 不声明 SM70。当前引擎均未声明 SM60。

### 首装包和运行库

打包 FastAgent 前核对版本清单与归档内的 `bin/studio`、`bin/studio-box.sh`。声明 [FastPlugin](FASTPLUGIN.md) 支持的版本须包含三个配置入口。当前推荐的 Linux x86_64 原包为 `fastagent-0.1.3-linux-x86_64.tar.gz`，应列入 `agentArchives`。0.1.1 仅供回退，不提供媒体工具。媒体引擎及其依赖在各自仓库独立构建与更新。

使用 Node.js 24、Git 和完整版 Hub 组装。Linux 构建机需安装 musl 目标及对应 C 编译器。输出在 `.local/build-linux/x86_64-unknown-linux-musl/release/`。

```sh
npm ci
npm run build
node tools/build-platform.mjs linux stable
```

Ubuntu 单平台配方设置 `platforms: ["linux"]`，将 Linux 的 `fastllm-hub` 作为 application 组件。若同时交付 Windows 客户端，还需要同版本 Windows 构建结果。将与 Hub 版本匹配的 FastAgent Linux 原包列入 `agentArchives`。整包目录的 `portable.json` 记录具名下载文件的长度和 SHA-256。

Linux 绿色包在 Linux x86_64 上组装。设置 `linuxPortable.sms` 为 `[70,75,80,86,89,120]`，使用 GNU tar 和 xz 生成单个 `fastllm-hub-linux-x86_64.tar.xz`。Hub 和 Agent 各装一份。`engines/sm<SM>` 内的引擎使用各自的 `lib/`，相同内容的库通过硬链接复用。`linuxPortable.sm` 仅用于单架构开发测试，与 `sms` 互斥。每个目标都需要对应的 baseline CUDA 文本和媒体引擎。FastDSV41 只在 SM120 上启用。FastMAGI2 仅随 SM80 及以上目标组装，需要配套 CUDA 库、libcrypto 和支持 libx264 与 AAC 的 FFmpeg。分发前核对引擎 NOTICE、模型协议及编解码依赖的许可。混元非 SM120 的独立构建需要通过 `entries` 提供，须单独核对其启动描述和实际内核。

共享库通过 `requires` 指向 runtime。SM70 单独使用 CUDA 12，其余目标可使用同一套 CUDA 13 对象。包内只保存一份共享库。Linux 更新中心会在同一文件系统内复用摘要相同的只读运行库，无法建立硬链接时独立安装。缺少必需的引擎、共享库、Agent 或摘要不符时停止组装。单个更新对象仍受 v1 限制，每个独立安装包必须小于 2 GiB。

在配方中设置 `linuxPortable`，包含目标列表 `sms`、带 npm 和 LICENSE 的 Node.js 发行目录 `node`、其 bin/node 的 `nodeSha256` 以及依赖锁目录 `locks`。按 `<locks>/<agent id>/<版本>/package-lock.json` 放置 Codex、DeepSeek Harness 和 OpenCode 的审核后锁文件，在 `lockSha256` 按 Agent ID 填写对应文件的 SHA-256。版本及直接依赖的完整性值须与 `src/studio/agents.json` 首选版本一致。提供 `npmCache` 可使用离线缓存，安装时禁用生命周期脚本。FastAgent 复用 `agentArchives` 中的首选版本。审核 Node.js、npm 依赖、Agent 和 GPU 库的分发权限及声明。使用空目录解包并验证各入口，避免混入现有服务的配置和凭据。

Linux 引擎和 runtime 在组装机使用 GNU readelf 扫描直接依赖。可选字段 `system_libraries` 列出外部库与最低 glibc 版本。将经审核可分发的公共库作为 runtime 组件，使用固定 ID 和引擎的 `requires` 引用。驱动、系统加载器和 glibc 由节点提供。启动探测仍需在目标节点完成，动态加载的依赖可能未出现在 ELF 表中。

正式渠道拒绝包含 `REHEARSAL.txt` 或 `INCOMPLETE` 的目录。使用 `--rehearse` 时仅允许 preview 新目录。自建签名频道的演练使用独立测试密钥。

### 清单续期

稳定频道默认有效 90 天，预览频道默认 14 天。更新中心提前 7 天提醒。执行 `node tools/release.mjs RENEW_RECIPE NEW_DIR --if-due` 可检查是否需要续期。官方组件配方设置 `distribution: "components"`、`renewOnly: true`、空 `entries`，保留频道、已审核声明与上一份发布目录。将保存的序号和清单摘要分别填入 `minimumSequence`、`lastPublishedSha256`。续期只延长有效期并递增序号，保留原有组件。客户端拒绝过期清单。

### 同步发行频道

1. 准备 Git、Git LFS 和提交身份。运行 `node tools/mirror.mjs NEW_DIR --components`，在临时 Git 仓库检查有效期、文件清单、对象摘要和 LFS 指针。默认不上传。
2. 在[发行仓库](https://github.com/ztxz16/fastllm-hub)使用 `components-stable` 预发行标签。上传以 SHA-256 命名的对象和 `catalog-<清单摘要>.json`，核验后将发布说明首行设为 `FastLLM Hub components v1 <清单摘要>`。保留历史对象，整包正式版独立使用版本标签。
3. 运行 `node tools/mirror.mjs NEW_DIR --components --push`，使用发布机配置的魔搭写入凭据同步至 `master/stable/`。整包镜像使用 `--portable`，写入 `master/portable-stable/`。拒绝序号回退和同序号不同清单。网络失败后可用原目录重试。

### 构建和检查

Linux 引擎发布时使用 `-DFASTLLM_PORTABLE=ON -DCMAKE_EXPORT_COMPILE_COMMANDS=ON`，避免将构建机的本机 CPU 选项用于所有通用源文件。保留专用指令集的独立编译单元。FastNano 的常规 Linux 目标已不使用 native 调优。Windows 单独核对所选目标的最低指令集。构建 Rust 产物时可用 `--remap-path-prefix` 映射用户目录与 Cargo 缓存路径。将以下命令中的目录替换为实际克隆位置。

```sh
node tools/inventory.mjs .local/review ../fastllm-runtime ../fastq4 ../fastnano ../fastmuse ../fastdsv41 ../fasthy4flash ../fastagent ../fastplugin ../fastqwenimage ../fasth3image ../fasth3 ../fastnomas ../fastmagi2
```

输出为依赖和许可审阅清单，涵盖锁文件中的开发、可选依赖及仓库声明。最终分发范围与许可证文本需按实际二进制核对。

发布前应核对以下项目。

1. 版本、来源提交、依赖清单和使用许可齐备。核对模型卡条款和二进制分发权。不要把权重、用户日志、缓存、开发目录、凭据或签名种子放入附件。
2. 为每个目标单独记录可用引擎、驱动、CUDA、CPU 指令集和外部库。SM 匹配只负责选择候选，优化覆盖与实际可用性需分别验收。
3. 在空目录检查清单、全量安装、旧版更新、增量失败回退、回滚和锁定。用独立网关检查接口，模型验收覆盖启动、首条回复和停止。
4. 检查两个源的文件摘要一致。私有频道验证授权下载及匿名拒绝，公开后再验证匿名下载。留存上一份完整发布目录，在到期前续期。
