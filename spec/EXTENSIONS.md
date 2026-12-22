# 平台扩展接口 v1 · 演练版

[入口](../README.md) · [请求 Schema](request.v1.schema.json) · [Agent 请求](../examples/agent.json) · [CUA 请求](../examples/cua.json)

桌面、浏览器和外接前端共用同一份消息结构。以 `hello` 返回的能力为准。Agent 和 CUA 只登记两种模拟动作。这两种动作均不调用模型，不产生文件、屏幕或系统输入操作。**演练批准不具备任何真实授权效力。**

## 传输

- 桌面用 `invoke('rpc', { message })`，默认在进程内处理，`--connect [PORT]` 仅转发到指定的本机回环端口。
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

以 `--connect` 打开的桌面或同一服务的浏览器可看到这个任务。终端再次发送同一个样例会返回原任务。需要新演练时更换 key。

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

`hello` 在平台中返回 `mode=studio` 和 `inference=true`。`live_execution=false` 仅说明 Agent 和 CUA 没有执行权限。独立的演练测试使用 `mode=fixture`。客户端仅展示本地认识且服务声明了 `api=1`、`simulation=true` 的组合。平台负责生成预览，客户端不能覆盖操作目标。

| provider | action | 范围 | 演练目标 |
| --- | --- | --- | --- |
| agent | agent_draft | workspace.propose_write | demo/summary.md |
| cua | cua_click | computer.propose_click | demo://canvas/export |

## 本地模型接口

以下接口独立于工具审批。下载、引擎进程和生成请求均实际执行。模型 ID 来自 `studio.state`，运行库和权重目录由服务端配置。

| 方法 | params | 返回内容 |
| --- | --- | --- |
| studio.state | 空对象 | 模型、下载进度、运行库、引擎状态及错误 |
| model.download、model.pause | id | 更新后的工作台状态，下载与验证异步完成 |
| metrics.recent | 空对象 | 后台时间 at、请求统计 samples、当前 phase 及保存状态 saved，见[指标口径](../README.md#指标口径) |
| engine.start | id、context | 当前状态，等待 engine.status 为 ready 再生成 |
| engine.stop | id | 停止引擎或取消正在进行的加载 |
| chat.send | id、messages、temperature、max_tokens | 本次生成的独立 id |
| chat.read、chat.cancel | 生成 id | 累计文本、耗时、结束原因、done 和错误信息 |

消息数组最多 80 条，system 仅可放在首条，最后一条必须为 user。生成过程中轮询 chat.read，done 为 true 后停止读取。客户端自行保存历史，每次发送时带上需要的上下文。同一服务只保留最近一次生成的输出。

## 生命周期

1. 首次提交生成 `job_id`、`approval_id`、`preview`、`expires`（UTC Unix 秒）和 `simulation=true`，状态为 waiting。进程内相同 key 和 action 返回原任务。相同 key 不同操作返回 key_conflict。
2. 等待期间可取消。批准或拒绝必须同时匹配两个 ID。批准转为 simulated，拒绝为 rejected，取消为 cancelled。超过 300 秒后，在下次有效服务调用时标为 expired。所有终态拒绝再次处理。
3. 每次变更生成一条 `{seq, at, job_id, status}` 事件，序号从 1 开始。首次读取传 after=0，随后传上次的 cursor。遇到 cursor_reset 或后台重启，要重新获取任务快照并重置游标。最多 256 个任务，重启后记录消失，无持久审计能力。

## 接入真实工具前

真实 Agent、CUA、图像生成等应通过独立版本化适配器注册，沿用能力协商、任务、取消和事件模型。真实操作另开协议版本或新方法，禁止将旧演练请求解释为可执行动作。

- 身份与范围由服务绑定用户、工作区、执行节点和会话，工具只收到单项操作所需权限。后台需有受保护的本机传输、持久任务记录和可撤销授权。
- 文件类操作先展示差异与目标，批准绑定内容摘要及旧版本。CUA 绑定本机窗口、页面状态、动作与可见目标，焦点或目标变化后重新审批。远端推理节点不能直接控制本机输入。
- 必须在执行端验证权限、有效期和单次消费，提供立即停止、拒绝和撤销。文件、截图等大对象通过限权引用传递。日志只写脱敏后的摘要和结果。
- 新提供方需补齐能力声明、消息 Schema、前端展示、错误与取消语义，以及重复、过期、目标变化、断线后的测试。模型输出和网页内容不能授予执行权限。
