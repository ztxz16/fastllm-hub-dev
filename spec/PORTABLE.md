# FastLLM Hub 快速启动

从 [GitHub Releases](https://github.com/ztxz16/fastllm-hub/releases) 下载对应平台的压缩包，用 `SHA256SUMS` 核对文件。模型、配置与安装记录保存在当前用户的数据目录中。第三方许可和源码获取方式见包内 `THIRD_PARTY_NOTICES.txt`，配套源码附件与绿色包在同一下载目录。

## Linux x86_64

`fastllm-hub-linux-x86_64.tar.xz` 覆盖 SM70、75、80、86、89、120。Hub 按所选可见 GPU 自动选择引擎。多卡并行请选择同一架构的 GPU。SM70 使用 CUDA 12 运行库，其余使用 CUDA 13。FastDSV41 目前需要 SM120。FastMAGI2 需要 SM80 或更新架构，生成视频需要另行安装支持 libx264 和 AAC 的 FFmpeg。

将完整目录解压到当前用户可写的位置，在目录内运行 `./fastllm-hub serve 17861`，使用浏览器打开 http://127.0.0.1:17861/ 。保留目录结构。包中已安装适配该架构的文本和媒体引擎、共享 GPU 运行库，以及 FastAgent、Codex、DeepSeek Harness、OpenCode 和 Node.js。首次启动无需联网安装这些组件。模型权重、账号凭据和可选浏览器需另行准备。

架构列表见 `engines/.portable`，各架构内的引擎及版本见 `engines/sm*/.portable`。驱动、glibc、基础 C++ 运行库由系统提供。下载需要 curl，部分媒体任务需要 ffmpeg。Agent 还依赖系统的 Git 和隔离工具。以 root 启动时，需确保隔离用户可穿过解压目录的各级父目录。默认使用包内 `agents/`，若指定了独立 Agent 数据目录则优先使用该目录。更换整个解压目录前请保留已有 Agent 数据。

普通文本推理和预装的 FastAgent、Codex、OpenCode 基本问答不需要系统安装 Node.js 或 npm。DeepSeek Harness、媒体工具和部分工作区功能使用包内 Node.js。npm 位于独立安装目录，仅在构建或安装新版本时使用。

在模型库选择模型并添加启动项。推测草稿需要搭配对应主模型。GGUF 多分片模型请保留原文件名和配套的配置、分词器，导入时选择首个分片。Muse W8A8 需要两张 SM75 显卡和对应引擎包，无法双向直连时可通过主存中转。下载和推理均在运行 Hub 的机器上执行。启动前会再次核算资源。已选择的更新版本优先于包内引擎。

在「模型管理」的「模型库」展开具体版本即可查看支持情况。「已验证」表示匹配的 Linux SM120 引擎和该权重版本完成过问答或草稿配对生成。「实验性」表示尚无该组合的完整生成记录。「硬件不兼容」表示可见显卡与引擎或该版本的硬件要求不匹配。资源估算单独显示，下载前请先检查剩余空间和内存。

## 纯命令行部署

在解压目录运行 `./fastllm-hub --help` 查看速查表，或运行 `./fastllm-hub help cli > CLI.md` 导出本版本的完整中文手册。手册内嵌在程序中，离线也可以查阅。

```sh
./fastllm-hub list
./fastllm-hub doctor --model qwen4
./fastllm-hub pull qwen4
./fastllm-hub run qwen4 --profile speed --dry-run
./fastllm-hub serve qwen4 --port 8000
```

已有权重可跳过下载，将 `run` 和 `serve` 后的模型名换成目录或 GGUF 首个分片。另开终端运行 `./fastllm-hub ps --connect 8000` 检查状态，`./fastllm-hub bench --connect 8000` 测速。上面的 `serve qwen4` 已同时启用推理 API，基地址为 `http://127.0.0.1:8000/v1`。在可信终端执行 `./fastllm-hub api-key --connect 8000` 读取密钥。

## 调整上下文与常驻 KV

在「启动配置」选择自动、64K、128K、256K、1M 或手填长度。显存紧张时，支持分层 KV 的模型可在「高级参数 → KVMem」指定 GPU 常驻的 token 数。其余 KV 使用主存。请查看启动预览中的显存、主存和内存管理模式。

单卡 Qwen4 示例为 `./fastllm-hub run qwen4 --context 128K --kvmem 16K --dry-run`。这会采用内存池并关闭严格模式。若想保留严格模式，将 KVMem 恢复自动。运行 `./fastllm-hub help run` 可离线查看各参数的适用范围。

## Windows x64 桌面版

请安装 WebView2，解压后双击 FastLLM Hub.exe。Windows 压缩包提供本机桌面客户端和命令行工具。运行模型需要另外安装匹配的 Windows 引擎，不能直接使用 Linux 引擎。需要接入其他本机应用时，在「API 服务」点击「开启服务」，复制界面显示的地址和密钥。

## 用浏览器访问服务器

在服务器上运行 `./fastllm-hub serve 17861`。在自己的电脑上执行 `ssh -N -L 127.0.0.1:17861:127.0.0.1:17861 user@server`，把 `user@server` 换成实际账号与地址。保持连接，访问 http://127.0.0.1:17861/ 。浏览器直接管理服务器上的模型和硬件，无需在浏览器所在电脑启动 Hub。服务只监听回环地址。

## 升级与回退

在「运行管理 → 更新中心」点击「检查更新」。Ubuntu 正式包已配置官方更新源，直接检查即可。可以单独升级 Hub、引擎、FastAgent Studio 和模型目录，或停止模型后选择「全部更新」。锁定的组件和上次启动失败的版本会被跳过。模型目录只包含模型信息，权重仍由模型库管理。

- 引擎按可见 GPU 的 SM 和驱动匹配。运行中的模型继续使用原进程，下次启动使用新版。运行库校验一致时优先复用，跨磁盘时可能需要本地复制。
- 首次启动新版引擎异常退出时，Hub 会尝试恢复上一版，包括最初解压的内置版本。按提示重新启动模型。需要手动回退时，先解除该组件的版本锁。
- 更新 Hub 后退出并从原入口重新启动。请保留解压目录和用户数据目录。使用命令行时参阅[环境与更新](CLI_V1.md#环境与更新)。
- 无网络也能使用已安装的组件。若使用早期只提供整包更新的版本，请将新包解压到新目录，保留原目录和 Agent 数据，确认可用后再清理。

管理端供单用户使用，请保持回环监听。官网 https://fastllm.com.cn
