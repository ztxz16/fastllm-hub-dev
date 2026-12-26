# FastPlugin 媒体引擎

FastLLM Hub 的模型库管理文本推理引擎，包括[混元 Hy4.1 Flash](FASTHY4FLASH.md)。媒体服务单独部署，使用 [FastPlugin](https://github.com/ztxz16/fastplugin) 提供的能力发现与路由。[FastAgent](https://github.com/ztxz16/fastagent) 在允许写入的 Studio 会话中按授权调用工具。只读模式和独立浏览器任务不启用媒体工具。

| 服务仓库 | 模型 | 支持的操作 |
| --- | --- | --- |
| [fastqwenimage](https://github.com/ztxz16/fastqwenimage) | Qwen-Image-2.1 | 图片生成与编辑 |
| [fasth3image](https://github.com/ztxz16/fasth3image) | MiniMax-H3-Image | 图片生成与编辑 |
| [fasth3](https://github.com/ztxz16/fasth3) | MiniMax-H3、Pika-H3-Flex | 视频生成与首尾帧动画 |
| [fastnomas](https://github.com/ztxz16/fastnomas) | HY-NOMAS | 创建交互世界、连续移动 |

## 节点配置

Hub 推荐 FastAgent 0.1.2。已有 0.1.1 的节点安装新包后需执行 `fastllm-hub agent select fastagent 0.1.2`，或从版本管理页切换。切回 0.1.1 会关闭媒体工具，保留普通工作区。Hub 根据当前选中的已校验版本决定是否传入插件配置。

1. 在 Linux 节点按对应引擎的说明单独安装权重、分配 GPU 并启动服务。使用本机回环地址。Hub 不会自动分配媒体引擎的显存。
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

引擎可独立升级。维护者在 [plugins.json](../src/studio/plugins.json) 登记服务与能力。相邻目录备齐独立验收仓库、FastAgent、FastPlugin 和四个媒体仓库后，在 Hub 执行 `npm run test:media` 核对各仓库的 `plugin.json`、路由与授权。普通 Hub 构建无需克隆这些仓库。

发布新版 FastAgent 时使用新版本号，按[发布规范](RELEASE.md#首装包和运行库)固定安装包和两个程序文件的 SHA-256。确认 Studio 可用后，在 [agents.json](../src/studio/agents.json) 中把该版本加入 FastAgent 的 `fastplugin` 数组。发布工具检查安装包内的程序摘要和接入标记，真实会话与附件交付需要另行验收。
