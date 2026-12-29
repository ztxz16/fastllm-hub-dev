# FastPlugin 媒体引擎

在模型库同时启动文本模型、所需的图片、视频或世界模型，Hub 通过内置的 [FastPlugin](https://github.com/ztxz16/fastplugin) 为 [FastAgent](https://github.com/ztxz16/fastagent) 注册对应工具。允许写入的 Studio 会话可按授权调用，审阅模式需要确认。只读模式和独立浏览器任务不启用媒体工具。

| 服务仓库 | 模型 | 支持的操作 |
| --- | --- | --- |
| [fastqwenimage](https://github.com/ztxz16/fastqwenimage) | Qwen-Image-2.1 | 图片生成与编辑 |
| [fasth3image](https://github.com/ztxz16/fasth3image) | MiniMax-H3-Image | 图片生成与编辑 |
| [fasth3](https://github.com/ztxz16/fasth3) | MiniMax-H3、Pika-H3-Flex | 视频生成与首尾帧动画 |
| [fastmagi2](https://github.com/ztxz16/fastmagi2) | MAGI-2 NVFP4 | 带声音的文生视频、首帧图生视频 |
| [fastnomas](https://github.com/ztxz16/fastnomas) | HY-NOMAS | 创建交互世界、连续移动 |

## 从模型库启动

Hub 推荐 FastAgent 0.1.2。已有 0.1.1 的节点安装新包后需执行 `fastllm-hub agent select fastagent 0.1.2`，或从版本管理页切换。切回 0.1.1 会关闭媒体工具，保留普通工作区。Hub 根据当前选中的已校验版本决定是否传入插件配置。

1. 在运行 Hub 的 Linux 机器上安装所需引擎及其 CUDA 依赖。将服务程序放到 Hub 数据目录或程序所在目录下的 `engines/fastqwenimage/fastqwenimage`、`engines/fasth3image/fasth3image`、`engines/fastmagi2/fastmagi2`、`engines/fastnomas/fastnomas` 或 `engines/fasth3/fasth3`。视频服务还需按引擎说明准备 FFmpeg。模型库使用已下载的完整权重。
2. 按[部署说明](HEADLESS.md)启用 Agent，提供 Node.js 22.16 或更新版本。Hub 依次查找 Agent 根目录下的 `node/bin/node`、`/usr/bin/node`、`/usr/local/bin/node`。运行账户需能执行该程序。普通文本会话无需安装媒体依赖。
3. 在「新增启动项」中选择图片、视频或世界模型，或点「导入本地模型」打开权重文件夹。Hub 会列出模型库及已登记目录的根目录和一级子目录中可用的媒体模型。填写名称和参数后点「保存启动项」。多个启动项共享同一份权重。
4. 在模型库启动所需服务。每类同时运行一个，支持自动选择单卡或指定一到两张卡。Hub 只在本机回环地址启动媒体服务，验证服务和工具清单后注册工具。文本模型就绪后点击「打开 FastAgent」，例如输入「画一张月光下的海港」。首次生成可能需要加载权重。任务执行期间请先完成或中断任务，再切换服务。首次接入或移除最后一项服务时，空闲的 FastAgent 工作区会重新连接。

每个启动项可以选择 FastAgent 的工具范围。默认开放生成与编辑，选择「仅生成图片」或「仅生成视频」会关闭该项的编辑或首尾帧工具。H3 系列支持指定 VAE 精度，选定两张显卡后还可指定 TP 或 SP。画幅和步数由每次请求决定。运行时编辑的参数或授权将在下次启动时生效。

### 显存与内存

显卡暂时被占用时，可以先保存硬件容量允许的配置。服务启动时按当前可用空间复核每卡预算。Hub 为未加载的媒体权重以及文本模型预计峰值留出余量，已计入显卡占用的进程显存不会重复扣减。系统内存按预算保守预留。停止服务后解除相应预留。

- Qwen-Image 自动优先为每卡预留 36 GiB，显存较少时按分阶段加载预估，Hub 规划下限为 20 GiB。显存和主存预算仅用于 Hub 规划，无法限制该引擎的实际分配。
- MAGI-2 需要 SM80 或更新的 GPU，单卡或双卡专家并行。预留所选卡的可用显存，主存自动规划会为系统保留 16 GiB。手动指定主存时，扣除 2 GiB 后按整 GiB 设置专家缓存上限，进程额外内存另计。通过 Agent 生成时使用 12.5 FPS、5 秒预设，可在工作台调整时长和帧率。
- H3 系列默认每卡最多规划 60 GiB，资源较少时会下调。Hub 规划下限为每卡 16 GiB，显存和主存预算会传给引擎。大画幅、参考图和长视频可能需要更多空间。

## 外部服务与交互世界

使用独立部署的服务时，可手动配置外部路由。已设置 `FASTPLUGIN_CONFIG` 的节点始终使用管理员的授权清单，Hub 不会自动加入其他工具。

1. 按对应引擎的说明单独安装权重、分配 GPU 并启动服务。使用本机回环地址。外部服务自行管理显存。
2. 配置 FastPlugin。可从下例删去闲置引擎、未授权操作和相关绑定。若同一操作有两个提供者，要明确选择一个。需要鉴权的服务在各自的引擎配置中设置 `tokenFile` 的绝对路径，保持文件仅对所需账户可读。

```json
{
  "engines": [
    {"engine":"fastqwenimage","endpoint":"http://127.0.0.1:8008"},
    {"engine":"fasth3image","endpoint":"http://127.0.0.1:8009"},
    {"engine":"fasth3","endpoint":"http://127.0.0.1:8010"},
    {"engine":"fastnomas","endpoint":"http://127.0.0.1:8007"}
  ],
  "allow": ["image.generate","image.edit","video.generate","video.animate","world.create","world.move"],
  "bindings": {"image.generate":"fastqwenimage","image.edit":"fasth3image"}
}
```

3. 按[节点部署说明](HEADLESS.md#启用-agent)准备 Agent 目录。指定管理员维护的绝对路径，确保 Studio 运行账户能读取配置、执行 Node.js 22.16 或更高版本。示例使用外部 Node.js，省略 `FASTPLUGIN_NODE` 时使用 Agent 根目录下的 `node/bin/node`。

```sh
export FASTPLUGIN_CONFIG=/etc/fastllm-hub/media.json
export FASTPLUGIN_CLI=/opt/fastplugin/cli.mjs
export FASTPLUGIN_NODE=/usr/bin/node
fastllm-hub serve 17861
```

4. 在运行管理中展开 FastPlugin，或执行 `fastllm-hub agent plugins --connect 17861`。该列表展示兼容范围和节点配置状态。使用「环境诊断 → 当前节点」或 `fastllm-hub doctor --connect 17861` 按需发现实际可用的工具。诊断不会提交生成任务，报告仅包含已知工具名称或配置提示。更新配置后重新打开 Studio。

## 版本管理

引擎可独立升级。维护者在 [plugins.json](../src/studio/plugins.json) 登记服务与能力。相邻目录备齐独立验收仓库、FastAgent、FastPlugin 和五个媒体仓库后，在 Hub 执行 `npm run test:media` 核对各仓库的 `plugin.json`、路由与授权。普通 Hub 构建无需克隆这些仓库。

发布新版 FastAgent 时使用新版本号，按[发布规范](RELEASE.md#首装包和运行库)固定安装包和两个程序文件的 SHA-256。确认 Studio 可用后，在 [agents.json](../src/studio/agents.json) 中把该版本加入 FastAgent 的 `fastplugin` 数组。发布工具检查安装包内的程序摘要和接入标记，真实会话与附件交付需要另行验收。
