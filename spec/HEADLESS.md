# 在无桌面服务器上运行 FastLLM Hub

`fastllm-hub` 内嵌页面和 API。Linux x86_64 绿色包解压后保留同级的 `engines/` 和 `agents/` 即可使用预装组件。自行部署单文件时另行准备引擎和 CUDA 运行库。下载需要系统 curl，基础服务无需显示器、桌面会话、WebView、浏览器、Node.js 或 Python。Windows x64 包使用 `fastllm-hub.exe`。

## 仅使用终端

在解压目录执行 `./fastllm-hub help cli` 查看完整的[命令行手册](CLI_V1.md)。同一套命令适用于带网页和不带网页的服务端。下例使用现有的混元权重，在单卡上先检查预算再启动。

```sh
./fastllm-hub run /data/models/Hy4.1-flash-INT4 --devices 0 --context 8K --dry-run
./fastllm-hub serve /data/models/Hy4.1-flash-INT4 --devices 0 --context 8K --port 8000
```

另开终端运行 `./fastllm-hub ps --connect 8000`。就绪后用 `./fastllm-hub bench --connect 8000` 测速，`./fastllm-hub metrics --connect 8000` 查看近期请求。参阅[模型和下载](CLI_V1.md#模型和下载)、[资源与推测参数](CLI_V1.md#启动参数)、[预设与系统服务](CLI_V1.md#预设和复现)、[媒体服务](CLI_V1.md#媒体部署)。

### 长上下文与显存

单卡 Qwen4 可用以下命令比较同一上下文下的全量 GPU KV 与分层 KV。两次都采用内存池，预览不会启动模型。

```sh
./fastllm-hub run qwen4 --devices 0 --context 128K --memory pooled --dry-run
./fastllm-hub run qwen4 --devices 0 --context 128K --memory pooled --kvmem 16K --dry-run
```

显存宽裕时可保留默认设置。若需要分层，先核对整机主存预算，再将选定参数用于 `serve`。运行 `./fastllm-hub help --kvmem` 可查看单位和范围。详见 [KVMem 分层缓存](CLI_V1.md#kvmem-分层缓存)。

## 启动和访问

Ubuntu x86_64 使用统一绿色包，普通用户即可运行。从同一版本下载压缩包和 `SHA256SUMS`，核对后解压。

```sh
grep '  fastllm-hub-linux-x86_64\.tar\.xz$' SHA256SUMS | sha256sum -c - &&
tar -xJf fastllm-hub-linux-x86_64.tar.xz &&
cd fastllm-hub-linux-x86_64
chmod +x ./fastllm-hub
./fastllm-hub serve
```

绿色包已预装对应架构的引擎，在[模型库](MODELS.md)下载权重即可。「模型管理 → 模型库文件夹」可以直接选择或新建服务器上的下载位置。已有模型从「新增启动项 → 导入本地模型」选择。更新中心会列出引擎需要由节点提供的系统库和随包安装的运行库。

已有自己的引擎或权重时，可以在启动前按需配置下列变量。管理员指定的引擎由管理员自行更新。

```sh
# 替换为推理节点的实际路径与设备编号
export CUDA_VISIBLE_DEVICES=0
export FASTLLM_HUB_FASTQ4=/opt/fastq4/bin/fastq4
export FASTLLM_HUB_QWEN4_DIR=/data/models/Qwen4-35B-A3B-NVFP4
export FASTLLM_HUB_QWEN4_FP8_DIR=/data/models/Qwen4-35B-A3B-FP8
# 以下可选，程序和权重分别配置
export FASTLLM_HUB_FASTMUSE=/opt/fastmuse/bin/fastmuse
export FASTLLM_HUB_FASTMUSE_DIR=/data/models/Muse-Glimmer-30B-FP8-block
# 仅在有匹配的 Muse 草稿时设置
# export FASTLLM_HUB_FASTMUSE_DFLASH_DIR=/data/models/Muse-DFlash2
export FASTLLM_HUB_FASTNANO=/opt/fastnano/fastnano
export FASTLLM_HUB_FASTNANO_DIR=/data/models/Nano
export FASTLLM_HUB_FASTDSV41=/opt/fastdsv41/fastdsv41
export FASTLLM_HUB_FASTDSV41_DIR=/data/models/DeepSeek-V4.1-Flash
export FASTLLM_HUB_FASTHY4FLASH=/opt/fasthy4flash/fasthy4flash
export FASTLLM_HUB_FASTHY4FLASH_DIR=/data/models/Hy4.1-flash-INT4
./fastllm-hub serve
```

[混元](FASTHY4FLASH.md) 手动部署时保留程序旁的 `engine/libhy4_engine.so`，对应安装时的 `$ORIGIN/engine`。将 `fastq4` 与 `libfastq4core.so` 放在一起。FastDSV41 应保留 `libdsv41_engine.so` 的运行时搜索路径。[FastMuse](FASTMUSE.md) 普通文本模型使用单卡，W8A8 需要两张 SM75 显卡做 TP。具体设备和并发容量以 `run MODEL --dry-run` 的预览为准。

大模型冷加载最长等待一小时，期间可取消。桌面和 Web 显示当前阶段、读取量和耗时。命令行在阶段变化时和加载期间定期向标准错误输出进度，`--json` 保持静默。各引擎所需主存、显存和权重大小不同，请先确认节点容量。下载、校验和模型推理都在服务器端执行。已有权重可用环境变量配置，无对应模型时省略该变量，见[运行环境](../README.md#运行环境)。

直接下载单个二进制文件时，将它命名为 `fastllm-hub` 并执行 `chmod +x ./fastllm-hub`。Windows 在解压目录的 PowerShell 中执行 `.\fastllm-hub.exe serve`。

看到 `FastLLM Hub Web UI + API http://127.0.0.1:17861/` 后，在自己的电脑上运行下面的命令。用自己的 SSH 账号和服务器地址替换 `user@server`。

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:17861:127.0.0.1:17861 user@server
```

保持 SSH 连接，在自己电脑的浏览器中打开 [FastLLM Hub](http://127.0.0.1:17861/)。如果客户端和服务在同一台机器上，直接打开该地址即可。默认端口冲突可用 `./fastllm-hub serve 18080`，并将隧道两端及浏览器中的端口统一换成 18080。传 0 可自动选择空闲端口，以启动输出为准。

网页和管理 API 由同一个 Hub 进程提供，下载、推理、Agent 和硬件采样均在服务器本地执行。浏览器打开页面后即可操作。多个浏览器共享模型进程、下载、审批与事件，对话记录分别保存在各自的浏览器中。桌面版独立管理其所在电脑。

## 启用 Agent

Linux 绿色包已内置 FastAgent、Codex、DeepSeek Harness、OpenCode 以及 Node.js 和 npm。直接启动 Hub，默认使用解压目录下的 `agents/`。下方手动安装步骤适用于自行部署或使用独立 Agent 目录的情况。显式配置 `FASTLLM_HUB_AGENT_HOME` 将优先使用指定目录中的版本与数据。

在「新增启动项」中选择图片、视频或世界模型，或使用「导入本地模型」打开媒体权重文件夹。自动接入 FastAgent 的媒体工具需要 Node.js 22.16 或更高版本，Hub 已内置 FastPlugin。部署路径、显存规划与外部工具配置见[媒体引擎](FASTPLUGIN.md)。

### FastAgent

使用 Linux x86_64 单用户节点。需要 glibc 2.39、Git、Bash、GNU tar、coreutils、util-linux，以及用户、挂载、进程、网络命名空间和递归只读挂载支持。沙箱优先使用 iproute2 或 net-tools。FastAgent 0.1.2 起也可使用节点已有的 `/usr/bin/python3` 启用隔离网络的回环接口。FastAgent 不使用 npm。下例以普通用户运行。

```sh
export FASTLLM_HUB_AGENT_HOME="$HOME/.local/share/fastllm-hub-agents"
mkdir -p "$FASTLLM_HUB_AGENT_HOME/jobs" "$FASTLLM_HUB_AGENT_HOME/cache"
chmod 700 "$FASTLLM_HUB_AGENT_HOME"
# 可选，离线预置与 Hub 清单匹配的原始包
# cp fastagent-0.1.3-linux-x86_64.tar.gz "$FASTLLM_HUB_AGENT_HOME/cache/"
fastllm-hub serve 17861
```

打开「Agent 工作台 → FastAgent → 版本管理」并安装版本，启动上下文至少 4096 的模型。安装及浏览器配置优先使用本地缓存，缺失时从 [Hub 发布源](RELEASE.md#6-独立组件的安装与切换)取得签名目录中的集成包。私有频道沿用节点的只读凭据。Hub 对照[内置清单](../src/studio/agents.json)校验归档及两个运行文件的 SHA-256，选择版本时再次校验。自行打包后需将本次产物的校验值写入清单并重新构建 Hub。

工作区通过私有 Unix 套接字连接，托管时只使用当前模型。Hub 将节点项目目录加入可选列表，FastAgent 的默认工作目录、会话和补丁保存在 Agent 根目录的 `fastagent/`，安装目录为 `packages/fastagent/<版本>`。切换前先完成或中断任务。FastAgent 与 Harness 同时只打开一个原生工作区。启用联网搜索可能会向外部服务发送搜索词。默认安装不含 Chromium 组件。

需要浏览器功能时，在同一 Linux 节点以相同用户、相同 Agent 根目录执行 `fastllm-hub agent browser install`。先在 cache 中放入对应 FastAgent 原始发行包。安装器仅从校验过的包读取脚本，需有 curl、unzip、tar 和 sha256sum。也可在命令后依次传入匹配的 Chrome ZIP 和提供 bwrap 的归档路径。运行管理会显示组件是否已安装，实际可用性还取决于系统库和命名空间权限。

Windows 原生批处理程序 `fastagent.exe` 使用 Messages API 和 Docker 或 Podman 的 Linux 容器，配置 `FASTAGENT_BASE_URL`、`FASTAGENT_MODEL` 和 `FASTAGENT_API_KEY`。Studio 工作区仍由 Linux 节点提供。

### 其他 Agent

其他 Agent 运行在 Linux x86_64 节点上，需要 glibc、/usr/bin/setpriv、带 npm 的 Node.js 24。普通对话无需 Node.js。下例假定已将校验过的 Node.js 发行包解压到 /opt/node-v24.24.0-linux-x64，用专用普通用户首次配置。

```sh
export FASTLLM_HUB_AGENT_HOME="$HOME/.local/share/fastllm-hub-agents"
mkdir -p "$FASTLLM_HUB_AGENT_HOME/jobs" "$FASTLLM_HUB_AGENT_HOME/cache"
chmod 700 "$FASTLLM_HUB_AGENT_HOME"
ln -s /opt/node-v24.24.0-linux-x64 "$FASTLLM_HUB_AGENT_HOME/node"
"$FASTLLM_HUB_AGENT_HOME/node/bin/node" --version
```

在同一环境下按上文启动服务。打开「Agent → 版本管理」，安装所需版本。安装时节点需可访问 npm 官方仓库。首次安装自动启用，后续安装保留当前选择。切换对所有连接生效，服务重启后仍保留。安装与任务串行。建议使用 16K 上下文，最低 4096。通过 agent.run 发送时正文和附件合计上限 32 KiB，仍需为模型和 Agent 的提示词预留空间。

打开 [Harness](http://127.0.0.1:17861/#agents/dsh) 会自动启动所选版本的官方 Web 工作区。FastLLM Hub 托管进程，通过同一回环端口转发页面、接口和 WebSocket。桌面版从本机临时回环端口加载工作区。只有模型生成期间占用推理名额。返回 FastLLM Hub 可继续保留工作区，停止工作区、切换 Harness 版本或停止模型会关闭对应进程。工作区由同一节点的客户端共享，只读配置的数据保存在 `$FASTLLM_HUB_AGENT_HOME/harness`。以前的本地会话仍从「旧版会话」进入。

[Codex](http://127.0.0.1:17861/#agents/codex) 每轮通过标准输入输出启动官方 app-server。线程与索引按版本和模型保存在 `$FASTLLM_HUB_AGENT_HOME/codex-<版本>-<模型>/profile`。删除本机会话不会清理服务器记录。分支、切换模型或版本后，首次发送会用最近的本地上下文建立新线程。

服务使用[内置版本清单](../src/studio/agents.json)，关闭 npm 安装脚本，核对主包的锁文件版本、完整性字段和入口。传递依赖由 npm 解析。各进程使用独立的运行环境和当前模型的回环接口。只读配置关闭命令与项目文件工具。任务输入包含正文、主动选择的附件以及当前会话的最近消息。Codex 使用 [本地配置模板](../src/studio/codex.toml) 和 [只读提示](../src/studio/codex-instructions.md)，不需要 OpenAI API Key。普通用户启动时进程沿用服务用户身份，这些设置不提供系统级沙箱。仅用于可信的单用户节点。浏览器模式下官方工作区和控制台同源，请只使用受信任的 Agent 发行包。


### 节点工作区

可选，适用于独占的 Linux x86_64 推理节点。当前部署脚本按 Ubuntu 24.04 和官方 Node.js 24 的目录布局编写。需要 root 启动服务并允许 chroot，安装和任务分别使用专用 UID/GID 61329 和 61330，请确认没有与现有用户冲突。管理员须控制 Agent 根目录和上级目录，允许这两个 UID 穿越目录，jobs 可穿越，cache 由 61329 独占。普通用户配置默认保留只读模式。

安装所需版本后，暂停 Agent 服务，以 root 在仓库根目录执行 `FASTLLM_HUB_AGENT_HOME=/绝对路径 sh examples/prepare-workspaces.sh`，再启动服务。新增 Harness 版本后需再次执行。脚本不迁移旧版会话。运行环境位于 `$FASTLLM_HUB_AGENT_HOME/workspace-runtime`，包括以下目录。

- `home/.dsh` 保存官方 Harness 工作区与会话。Harness 在独立文件系统根下运行，目录选择器默认打开 `/workspace`，侧栏可查看项目文件。
- `workspace/<项目名>` 供各 Agent 共用。新建一级目录，或将可信项目副本放入这里，确保 61330 能够读写。项目名支持中英文、数字、空格、连字符、点、下划线和括号。隐藏目录、符号链接和嵌套目录不会出现在 FastLLM Hub 列表中。
- Codex、OpenCode 在新会话中点击「打开工作区」。选择项目后可直接写文件，切换项目新开会话。Codex 的项目线程按项目独立保存。未选工作区时只处理对话上下文和用户添加的附件。选择浏览器本地文件夹只提供附件，不同步目录。

Harness 和 Codex 文件工具使用 chroot，OpenCode 需要 procfs，使用低权限账户和 OpenCode 自身的目录权限。仅启用文件工具，未启用终端命令。工作区和会话由节点用户共用，没有多租户隔离或网络隔离。请选择可信的单用户环境，不要放入密钥或不受信任的项目。

若由 root 运行，先核实 61329、61330 两组 UID/GID 均未被其他服务占用。安装进程降权到 61329，运行进程降权到 61330。此时使用独立目录，确保两者能穿过所有父目录并读取 Node.js 和软件包。根目录和 jobs 由 root 持有，权限分别为 0755、0711，cache 由 61329 持有，权限为 0700。不要放宽用户家目录的权限。

## 行为与边界

- 两端使用同一份 React、TypeScript 与 CSS 构建产物。桌面使用 Tauri IPC，浏览器同源访问 `/api/v1`。相同版本提供相同的对话、Agent、仪表盘、[API 服务](ENGINE_API.md)、模型库、运行管理和开发者演练，浏览器外框、系统字体、缩放、剪贴板权限和窗口宽度由访问端决定。
- 服务只绑定 IPv4 回环地址。Host 接受 127.0.0.1 或 localhost，端口必须与服务一致。浏览器的 Origin 必须与 Host 一致。请使用上面的本地隧道，避免将端口暴露给其他主机。
- 仅适用于可信的单用户环境。同机能访问该端口的进程也能管理下载、启动和停止模型。管理接口没有账号认证。推理接口的密钥不能隔离本机其他用户。请勿映射至公网或不受信任的共享网络。
- 关闭浏览器不影响独立后台。关闭隧道仅断开访问。Ctrl+C 结束服务后，已下载权重与未完成的 .part 文件保留。重新启动服务后可继续下载或重新加载模型。
- 启动输出为 `API only` 时说明该程序没有嵌入页面。使用 server 包或按下文重新构建。

## 在构建机上编译

在源码根目录使用 Rust stable 和 Node.js 24。打包服务器无需安装 Tauri 系统依赖。

```sh
npm ci --ignore-scripts
npm run build:server
```

可选的服务器回归测试由相邻的 `fastllm-acceptance` 仓库提供。构建完成后从 Hub 根目录运行 `npm run test:server`。

将 `target/server/release/fastllm-hub` 或 `fastllm-hub.exe` 单独复制到相同架构和系统的服务器。发布用 Linux x86-64 还可在 Linux 构建机上运行

```sh
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --locked --release -p fastllm-hub --target x86_64-unknown-linux-musl --no-default-features --features web
```

产物位于 `target/x86_64-unknown-linux-musl/release/fastllm-hub`。使用前先构建前端。测试默认检查本机 server 产物，设置 `FASTLLM_HUB_SERVER` 可指定其他可在当前系统执行的版本。

精简版保留模型 CLI、Web 和 API，省去打包、签发、验签和还原命令。需要同时使用离线发布工具时，前端构建完成后运行 `cargo build --locked --release -p fastllm-hub --features web`，产物在 `target/release/`。仅需终端和 API 时可直接运行 `cargo build --locked --release -p fastllm-hub`，无需构建前端。
