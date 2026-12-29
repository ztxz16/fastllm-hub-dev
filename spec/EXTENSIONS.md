# 平台扩展接口 v1

[入口](../README.md) · [请求 Schema](request.v1.schema.json) · [Agent 演练](../examples/agent.json) · [CUA 演练](../examples/cua.json)

桌面、浏览器和外接前端共用同一份消息结构。以 `hello` 返回的能力为准。`agent.*` 接口提供真实的版本管理、会话和可选文件读写。`job.submit` 中的 Agent 和 CUA 动作仅用于开发者演练。**演练批准不具备任何真实授权效力。**

## 传输

- 桌面用 `invoke('rpc', { message })`，由本机应用直接在进程内处理。
- 运行 `fastllm-hub serve` 后，可同源 POST 到 `http://127.0.0.1:17861/api/v1`，也可用本机原生客户端。Host 允许 127.0.0.1 或 localhost 和实际服务端口，Origin 如存在必须同源。使用 Content-Length，UTF-8 JSON 负载不超过 65,536 字节。请求头要求 `Content-Type: application/json` 和 `X-FastLLM-Hub: 1`。远程访问见[无桌面部署](HEADLESS.md)。
- 服务仅面向可信的单用户主机。回环访问没有账号认证，同机进程也能操作模型。不要直接对外开放。
- 客户端的 `request_id` 用于响应关联，`params.key` 用于任务去重。两者均以小写字母或数字开头，长度 1 至 96，可用小写字母、数字、下划线、点和连字符，不能含连续点或末尾点。请求不接受扩展字段。版本不符或方法未知时拒绝。

在预览包解压目录启动后台后，在另一终端运行

```powershell
$uri = 'http://127.0.0.1:17861/api/v1'
$headers = @{ 'X-FastLLM-Hub' = '1' }
function Invoke-FastLLMHubPreview([string]$Json) {
  Invoke-RestMethod -Method Post -Uri $uri -Headers $headers -ContentType 'application/json' -Body $Json
}
$hello = Invoke-FastLLMHubPreview '{"version":1,"request_id":"h1","method":"hello","params":{}}'
$hello.result
$job = Invoke-FastLLMHubPreview (Get-Content -Raw -Encoding UTF8 examples/agent.json)
$job.result.preview
Invoke-FastLLMHubPreview '{"version":1,"request_id":"e1","method":"events.list","params":{"after":0}}'
```

打开同一 Web 服务的浏览器可看到这个任务。终端再次发送同一个样例会返回原任务。需要新演练时更换 key。

## 消息与能力

请求包含 `version`、`request_id`、`method`、`params`，成功返回 `{version, request_id, result}`，业务错误返回 `{version, request_id, error}`。HTTP 状态 200 仍需检查 error。错误的来源、格式、长度、媒体类型会在传输层被拒绝。

| 方法 | params | result |
| --- | --- | --- |
| hello | 空对象 | version、mode、live_execution、capabilities、providers |
| catalog.inspect | 空对象 | 示例发布目录及两份模拟设备状态 |
| update.plan | device、selected，引擎 ID 数组 | transfers、bytes、full_bytes，见[发布规范](RELEASE.md) |
| job.submit | key、action | 任务对象，含固定操作预览、审批 ID 和过期时间 |
| job.list | 空对象 | 当前服务全部模拟任务，按提交排序 |
| job.cancel | job_id | 取消后的任务 |
| approval.decide | job_id、approval_id、allow 布尔值 | 对应的终态任务 |
| events.list | after 非负整数 | cursor 和该序号之后的 events 数组 |

`hello` 在平台中返回 `mode=studio` 和 `inference=true`。`live_execution=false` 仅适用于演练动作。判断 Agent 是否可用时检查 `capabilities` 中的 `agent.state` 和该接口返回的 `enabled`。独立的演练测试使用 `mode=fixture`。客户端仅展示本地认识且服务声明了 `api=1`、`simulation=true` 的组合。平台负责生成预览，客户端不能覆盖操作目标。

| provider | action | 范围 | 演练目标 |
| --- | --- | --- | --- |
| agent | agent_draft | workspace.propose_write | demo/summary.md |
| cua | cua_click | computer.propose_click | demo://canvas/export |

## 本地模型接口

以下接口独立于工具审批。下载、引擎进程和生成请求均实际执行。模型 ID 来自 `studio.state`，运行库和权重目录由服务端配置。

| 方法 | params | 返回内容 |
| --- | --- | --- |
| studio.state | 空对象 | `models` 为可接入文本推理的模型，`assets` 为媒体模型和仅下载的主模型，`drafts` 为推测模块。另含下载进度、运行库、引擎状态及错误 |
| model.preflight | id | 只检查当前节点的引擎、模型架构和可见 GPU。返回 checking 为 true 时稍后再查，完成后 warning 为空或包含风险说明。不会下载权重 |
| model.advice / model.recheck | 空 | 获取或重新检查节点资源、标准布局估算与受信任的引擎包。checking 为 true 时轮询 model.advice。返回的 ticket 用于确认当前方案。单卡模拟只供比较 |
| setup.begin | id、ticket，可选 storage、draft_revision、shared | 确认后按需安装引擎、下载校验权重、规划并启动。shared 包含解析后的 Launch 参数、运行方式、草稿上限、资源估算及可选权重版本，禁止指定设备编号。仅在候选匹配时启动。storage 用于确认任务的预期位置，主模型已安装时校对缺失草稿的位置。节点一次只接受一个准备任务，不切换运行中的引擎。用 studio.state 查看 setup 和 engine |
| setup.cancel | id | 传入 setup.token，撤销自动启动并保留已入队的下载和进行中的组件安装。进入加载阶段后改用 engine.stop |
| model.download、model.verify | id | 加入下载或校验队列，返回工作台状态。相同任务合并 |
| model.install | id、revision，可选 storage、draft_revision | 按已确认的清单版本入队。storage 仅校对预期位置，位置变化时需重新确认，draft_revision 指定配套的 DFlash2 版本 |
| model.repair | id、revision | 修复 Hub 管理的主模型或草稿 |
| model.catalog | 空 | 获取发布目录的模型和草稿摘要，不受本地权重关联影响。`category` 为用途，`series` 为分组名，`module` 为推测模块名，`download_only` 标记仅提供下载的版本。主模型的 `draft_id` 指向配套草稿，多个精度可共用同一草稿 |
| workbench.generate | id、prompt、width、height、steps，可选 seed、first、last、frames、seconds、fps | id 为媒体启动项。H3 视频传 frames，MAGI-2 传 seconds 和 fps，图片与世界模型省略时长。上传图片通过同源 `POST /api/workbench` 提交，限 9 MiB，仅接受此方法 |
| workbench.list | 空对象 | 获取工作台任务及活动场景 world，cursor 为最新完成的片段 ID |
| workbench.move、workbench.release | id、cursor，move 还需 action | 仅操作当前启动项的最新场景。历史片段不能恢复场景 |
| workbench.read | id、offset | 读取作品分块，返回总字节数和 Base64 数据，每次最多读取 512 KiB |
| workbench.cancel、workbench.remove | id | 取消生成或删除已结束的记录及作品 |
| storage.places | 空 | 返回可选的服务器数据位置 roots。每项含 id、path 和 registered |
| storage.browse、storage.choose | id、parts | 在服务器提供的位置内选择模型。parts 是子目录名数组，根目录传空数组。browse 返回 folders 和 files，choose 可在末尾追加 GGUF 文件名，返回 id 和 state 或媒体配置的 media |
| storage.library | id、parts、可选 create | 使用选定的文件夹作为模型库。create 为 true 时先在该位置新建 FastLLM-Models，已有同名目录时拒绝覆盖 |
| storage.scan、storage.results | id | 按需查找已授权的外部目录，不能扫描当前模型库和内置目录。scanning 为 false 时读取 items 和 key |
| storage.import、storage.detach | id | 导入使用扫描结果 key，取消关联使用模型或草稿 ID。只读访问原文件 |
| storage.default、storage.remove | id | 切换模型库文件夹或移除空闲位置的登记。locations 的 library_allowed 表示能否设为模型库。路径由本机 CLI 或内嵌桌面端提供 |
| model.pause、model.resume、model.prioritize、model.cancel | id | 暂停、恢复或重试、移至等候队首、取消或清除记录。取消保留文件，活动任务需先暂停 |
| model.remove | id、revision、partial | 清理未完成下载或移除受管权重。正在使用、排队和外部目录不可移除 |
| metrics.recent | 空对象 | 节点硬件、引擎信息、请求样本、活动状态和保存状态，见[节点指标](ENGINE_API.md) |
| bench.run | 模型 id | 执行固定提示词，使用 chat.read、chat.cancel 查询或取消 |
| api.state、api.rotate | 空对象 | 获取状态或重置会话密钥，仅返回密钥尾号 |
| api.configure | enabled 布尔值 | 开关本机推理服务 |
| api.key | 空对象 | 仅在开启后返回当前推理密钥，供用户复制 |
| preset.list | 可选 id | 查询节点全量或指定模型的预设 |
| preset.save | id、name、options、可选 replace | 按模型保存启动选项，同名覆盖需要 replace 为 true |
| preset.delete | id、name | 删除指定预设，返回该模型剩余预设 |
| engine.plan | id、可选 options | 返回 plan_id，见 [Launch v1](LAUNCH_V1.md) |
| engine.plan.read | id 为 plan_id | 查询预览，返回 planning 或 ready，完成后含 plans 和对应的 [commands](CLI_V1.md) |
| engine.start | id、plan_id、candidate 或兼容的 id、context | 当前状态，等待 engine.status 为 ready 再生成 |
| engine.stop | id | 停止引擎或取消正在进行的加载 |
| chat.send | id、messages、temperature、max_tokens，可选 top_k、reasoning_effort | 本次生成的独立 id |
| chat.read、chat.cancel | 生成 id | 累计文本、耗时、结束原因、done 和错误信息 |

消息数组最多 80 条，system 仅可放在首条，最后一条必须为 user。按生成 id 读取或取消各次请求，done 为 true 后停止读取。客户端自行保存历史，每次发送时带上需要的上下文。

模型就绪后，`studio.state` 返回的 `engine.reasoning_efforts` 列出当前模型可选的思考强度。省略 `reasoning_effort` 时沿用模型默认行为，`none` 表示关闭思考。选项只影响本次生成，不修改启动配置。

## Agent 工作台

已结束的推理任务通过 usage 汇总 calls、failed、prompt、cached、tokens、elapsed_ms。调用数和累计耗时包括失败调用，token 合计只含成功调用。CLI 自身报告的 tokens 和任务总耗时 elapsed 独立保留。

先按[节点说明](HEADLESS.md#启用-agent)配置运行环境。适配器使用 [FastAgent Studio](https://github.com/ztxz16/fastagent)、[Codex app-server](https://developers.openai.com/codex/app-server/)、[DeepSeek Harness Web](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/bundle/web-app/README.md) 和 [OpenCode CLI](https://opencode.ai/docs/cli/)，保留 Harness headless 兼容入口。模型由平台选择，调用者只能选择节点提供的项目名，不能设置 CLI 参数、任意主机路径、软件源、工具或远端推理地址。

| 方法 | params | 返回内容 |
| --- | --- | --- |
| agent.state | 空对象 | enabled、四个 Agent 的当前版本和安装状态、current 任务、history 摘要与 webs 工作区列表 |
| agent.workspace.create | name | 在节点的 `/workspace` 下创建一级项目目录，返回更新后的 agent.state。未启用时 workspaces 为 null |
| agent.web.open | version、model、可选 agent | 启动或复用 fastagent 或 dsh（默认）。返回 id、agent、version、model、busy、path |
| agent.web.close | id | 关闭匹配的工作区并返回 Agent 状态 |
| agent.install | agent、version | 异步安装任务 id。仅接受内置版本 |
| agent.select | agent、version | 切换后的 Agent 状态，可选择旧版本 |
| agent.run | agent、version、model、prompt，可选 workspace、history、Codex thread、reasoning_effort | 异步任务 id。可传 workspaces 中的项目名，仅支持 Codex 和 OpenCode。省略时只读。必须匹配当前版本和正在运行的模型 |
| agent.read、agent.cancel | id | 任务状态、标题、版本、模型、结果 text、错误、耗时 elapsed（毫秒）与输出 tokens |

Codex 和 OpenCode 支持按任务指定 `reasoning_effort`，可选值来自 `studio.state` 的 `engine.reasoning_efforts`。省略时沿用 Agent 和模型的默认行为。设置仅对当前任务内的模型请求生效，包括工具调用后的继续生成。

例如，在已激活相应版本并启动模型的节点调用

```json
{"version":1,"request_id":"review-1","method":"agent.run","params":{"agent":"dsh","version":"0.3.0-rc.4","model":"fastq4","prompt":"用一句话解释 C++ 的 RAII。"}}
```

任务类型为 install 或 run。轮询 agent.read 至状态为 done、failed 或 cancelled。取消后可能短暂处于 cancelling。安装超时 900 秒，运行超时 240 秒。运行期间占用模型的一个请求槽位，暂停模型停止和版本变更。服务只在内存中保存最近 16 个结束任务，连接同一节点的客户端均可读取。客户端提供最多 32 轮历史，每项只允许包含 user 和 assistant 两段文本，合计与本轮正文不超过 48 KiB。对 Codex，agent.read 会提供启动与恢复阶段 phase，成功后返回 thread。下轮可传回同一版本和模型的 thread，使用原生会话恢复，此时 history 应为空。其他 CLI 使用临时进程，FastLLM Hub 注入此前的消息对。附件以 UTF-8 文本合入 prompt，合计最多 32 KiB，JSON 请求仍受传输上限约束。

FastAgent 和 Harness 可同时打开，各自管理会话。FastAgent 的任务使用工作区接口，由同一 Studio 进程处理 Web 与 CLI 请求。轮询 `agent.state` 的 `webs`，按 `agent` 或 `id` 选择工作区。启动中 path 为 null，就绪后为该工作区的相对路径。停止后只移除对应的工作区。单项字段 `web` 保留最近启动且仍在运行的工作区，没有工作区时为 null。桌面 IPC 另返回 surface_port。路径随进程重启作废，调用者无需接触 Harness 登录凭据。官方会话的模型请求进入 metrics.recent，不占用 agent.read 的任务列表。

四个适配器通过公共网关访问所需协议。FastAgent 使用 Studio 的工具控制和隔离环境。FastLLM Hub 在任务期间使用临时回环端点，屏蔽不支持的工具声明，只将公开的正文增量返回 agent.read。模型输出中的操作描述不代表节点执行了命令。客户端需根据 status 判断结果是否完整，服务端按正常流程回收临时目录。

## 演练任务生命周期

1. 首次提交生成 `job_id`、`approval_id`、`preview`、`expires`（UTC Unix 秒）和 `simulation=true`，状态为 waiting。进程内相同 key 和 action 返回原任务。相同 key 不同操作返回 key_conflict。
2. 等待期间可取消。批准或拒绝必须同时匹配两个 ID。批准转为 simulated，拒绝为 rejected，取消为 cancelled。超过 300 秒后，在下次有效服务调用时标为 expired。所有终态拒绝再次处理。
3. 每次变更生成一条 `{seq, at, job_id, status}` 事件，序号从 1 开始。首次读取传 after=0，随后传上次的 cursor。遇到 cursor_reset 或后台重启，要重新获取任务快照并重置游标。最多 256 个任务，重启后记录消失，无持久审计能力。

## 接入有外部操作权限的工具前

工作区写入、CUA、图像生成等应通过独立版本化适配器注册，沿用能力协商、任务、取消和事件模型。真实操作另开协议版本或新方法，禁止将旧演练请求解释为可执行动作。

- 身份与范围由服务绑定用户、工作区、执行节点和会话，工具只收到单项操作所需权限。后台需有受保护的本机传输、持久任务记录和可撤销授权。
- 文件类操作先展示差异与目标，批准绑定内容摘要及旧版本。CUA 绑定本机窗口、页面状态、动作与可见目标，焦点或目标变化后重新审批。远端推理节点不能直接控制本机输入。
- 必须在执行端验证权限、有效期和单次消费，提供立即停止、拒绝和撤销。文件、截图等大对象通过限权引用传递。日志只写脱敏后的摘要和结果。
- 新提供方需补齐能力声明、消息 Schema、前端展示、错误与取消语义，以及重复、过期、目标变化、断线后的测试。模型输出和网页内容不能授予执行权限。
