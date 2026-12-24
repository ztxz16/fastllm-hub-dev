# FastMuse 接入与验收

[FastMuse](https://github.com/ztxz16/fastmuse) 独立维护 C++20 / CUDA 引擎。FastLLM Hub 用 `muse_glimmer` 识别模型架构，使用运行时 ID `fastmuse`。命令行可用 `muse` 或 `muse-glimmer`。

## 在 Linux 节点使用

按引擎 README 构建并安装，在运行 FastLLM Hub 的节点设置绝对路径。默认不需要草稿。使用已有权重时可以只保留 config.json、tokenizer.json、分片索引及索引引用的两个权重文件。

```sh
export FASTLLM_HUB_FASTMUSE=/opt/fastmuse/bin/fastmuse
export FASTLLM_HUB_FASTMUSE_DIR=/data/models/Muse-Glimmer-30B-FP8-block
# 可选
# export FASTLLM_HUB_FASTMUSE_DFLASH_DIR=/data/models/Muse-DFlash2
fastllm-hub run muse --context 16K --concurrency 2 --dry-run
fastllm-hub run muse --context 16K --concurrency 2
```

也可以不设置 `FASTLLM_HUB_FASTMUSE_DIR`，在模型库下载或执行 `fastllm-hub pull muse`。下载清单对应 [RedHatAI 权重快照](https://huggingface.co/RedHatAI/Muse-Glimmer-30B-FP8-block/tree/982206fc1cded1d2347d400c26149f51e9ab098e)，共 7 个文件、34,421,163,540 字节。下载使用仓库 main，每个文件均须通过[清单](../src/studio/models.json)中的大小和 SHA-256 校验。已挂载的本地目录只读，启动前复核文件大小。

[可选 DFlash2 草稿](https://huggingface.co/z-lab/Muse-Glimmer-30B-DFlash2) 由节点管理员单独配置。Muse 只读取 `FASTLLM_HUB_FASTMUSE_DFLASH_DIR`，Qwen4 只读取 `FASTLLM_HUB_FASTQ4_DFLASH_DIR`。没有草稿时自动使用普通解码，强制指定 DFlash2 会报错。

## 能力与边界

| 项目 | 验收结果 |
|---|---|
| [Launch v1](LAUNCH_V1.md) | Linux x86-64、glibc、单张 SM120a，FP8 Block、BF16 KV、严格内存模式。最大上下文 131072，并发上限 64，预填充分块上限 8192，加载线程上限 64，实际配置需满足资源预算 |
| 推测与缓存 | 支持前缀缓存和 DFlash2，受管草稿最多 7 个 token。无手动阈值、常驻 KV 或专家混推 |
| [Engine API v1](ENGINE_V1.md) | 支持健康检查、模型列表、能力查询、Chat Completions JSON 和 SSE。网关按声明开放 Chat。未开放传统 Completions、Responses 或 Messages |
| Agent | 实测 OpenCode 1.19.6 对话返回正确结果，未验收文件工具。Codex 和 DeepSeek Harness 分别因缺少 Responses 与 Messages 在启动前被拦截 |
| Metrics v1 | 请求、用量、KV、前缀、推测、批量解码回放、预填充回放行数及耗时。图计数仅覆盖整步 CUDA Graph |
| 原生边界 | CPU、TP2、多模态和更长草稿属于原生能力，当前 Hub 只管理单卡文本推理 |
| [发布 v1](RELEASE.md) | 已接入 fixture 频道用于检查依赖与复用计划。生产对象需基于实际发布提交重新打包、校验运行库与许可证并签发 |

## 实机验证

基线为 [69e2c4d](https://github.com/ztxz16/fastmuse/commit/69e2c4dcbbbe3e2ec5b22f9942415c8d3278708e)。该版本具备原生 HTTP 和 Launch v1 JSON 接口。独立统一 CLI、能力上限、草稿隔离与指标修正需要本次适配。引擎沿用自己的 RapidJSON 元数据校验，独立编译，无需引入 FastLLM Hub SDK。

在 RTX PRO 5000 72GB 上，采用 `-DFASTMUSE_NATIVE_CPU=OFF` 和 `-DFASTMUSE_MODEL=/path/to/model` 构建。6 项 CTest 通过。滑窗缓存与完整缓存的 4,849,152 个 logits 逐位相同。受管模式双路流式并发通过，额外请求返回 429。原生 16K 双槽位 DFlash2 测试共输出 288 个 token，命中 971 / 2916 个输入 token，接受 250 / 378 个草稿。取消、满载和输入超限分别检查失败、拒绝和计数不变。关闭整步图的对照测试中两个回放计数均为零。

另在已配置 Qwen4 的隔离节点执行以下回归。原生测试和托管测试分别使用独立端口。CLI 测试自行启动临时节点。

```sh
node tests/engine-v1.mjs http://127.0.0.1:18227 fastmuse
node tests/launch-v1.mjs http://127.0.0.1:17861 fastmuse
FASTLLM_HUB_TEST_NATIVE=1 node tests/managed-v1.mjs http://127.0.0.1:17861 fastmuse
FASTLLM_HUB_SERVER=./fastllm-hub node tests/cli.mjs muse
```

另使用本次构建与基线程序进行了单引擎离线演练。可执行文件为 2,146,256 字节，全量压缩对象为 758,347 字节，从本机基线构建生成的增量对象为 216,599 字节。临时测试目录使用公开测试种子，两条暂存路径的恢复结果均与原程序逐字节一致。数字不含公共运行库，未生成正式发布签名。

本次下载测试使用已有文件恢复、校验并安装，未做全量公网下载。未核验其他 CPU、其他 GPU 架构、Windows 原生推理或线上分发。可分发构建需审计编译器默认指令集、glibc、OpenMP 及实际 CUDA 库版本。默认的 `-march=native` 构建仅适合匹配的主机。
