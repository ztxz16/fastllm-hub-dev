# FastMuse 接入

[FastMuse](https://github.com/ztxz16/fastmuse) 独立维护 C++20 / CUDA 引擎。FastLLM Hub 用 `muse_glimmer` 识别模型架构，使用运行时 ID `fastmuse`。命令行的 `muse` 和 `muse-glimmer` 指向 Muse Glimmer 1.5 30B FP8。

## 在 Linux 节点使用

按引擎 README 构建并安装，在运行 FastLLM Hub 的节点设置绝对路径。默认不需要草稿。下方示例使用 FP8 Block。其他版本可在[模型库](MODELS.md)下载，或通过本地导入关联。

```sh
export FASTLLM_HUB_FASTMUSE=/opt/fastmuse/bin/fastmuse
export FASTLLM_HUB_FASTMUSE_DIR=/data/models/Muse-Glimmer-1.5-30B-FP8
# 可选
# export FASTLLM_HUB_FASTMUSE_DFLASH_DIR=/data/models/Muse-Glimmer-1.5-30B-assistant
fastllm-hub run muse --context 16K --concurrency 2 --dry-run
fastllm-hub run muse --context 16K --concurrency 2
```

也可以不设置 `FASTLLM_HUB_FASTMUSE_DIR`，在模型库下载或执行 `fastllm-hub pull muse`。Hub 按[清单](../src/studio/bundles.json)下载 [Muse Glimmer 1.5 FP8](https://www.modelscope.cn/models/nullskymc/Muse-Glimmer-1.5-30B-FP8)，核对文件大小和 SHA-256。已有旧版模型仍可本地导入，启动时使用原模型 ID 或目录。

在[模型库](MODELS.md)可勾选 DFlash2，也可以执行 `fastllm-hub pull muse-dflash2`。Muse 只读取 `FASTLLM_HUB_FASTMUSE_DFLASH_DIR`，Qwen4 只读取 `FASTLLM_HUB_FASTQ4_DFLASH_DIR`。Hub 为规划和启动子进程设置匹配的目录，管理员显式指定的目录优先。Muse 没有草稿时自动使用普通解码，强制指定 DFlash2 会报错。

## GGUF 激活精度

在启动配置中选择「激活精度」，或执行 `fastllm-hub run muse-1.5-ista-iq3_s --precision auto --dry-run`。启动预览和导出的命令显示实际选用的精度，启动项仍保留自动设置。

- `auto` 在 SM120 单卡、BF16 KV、并发不超过 2、上下文不超过 128K 时，对匹配的 Muse Glimmer 1.5 30B GSQ-RCO IQ3_S 单文件布局启用 A8。加载草稿时还需匹配 Q4_K 布局。其他 GGUF 配置默认 BF16。
- `bf16` 保留原始激活路径。
- `a8` 在适用的 1～8 行量化投影中使用 INT8 激活，可能改变生成结果。Hub 命令行与手填参数也接受 `--gguf-a8`。此选项不改变模型文件或 KV 格式。

## 能力与边界

| 项目 | 验收结果 |
|---|---|
| [Launch v1](LAUNCH_V1.md) | Linux x86-64、glibc。按引擎包声明的 SM 匹配 GPU。支持 FP8 Block、1.5 INT4、1.5 NVFP4、GGUF，均使用严格内存模式。上下文上限以模型和启动规划为准，并发上限 64，预填充分块上限 8192，加载线程上限 64，实际配置需满足资源预算 |
| 推测与缓存 | 支持前缀缓存和 DFlash2。受管启动选用 DFlash2 时，草稿长度自动档按历史接受率和耗时在 0、3、7 个候选之间切换，计划中的 7 表示上限。显式指定 1 至 7 使用固定长度。无手动阈值、常驻 KV 或专家混推 |
| [Engine API v1](ENGINE_V1.md) | 支持健康检查、模型列表、能力查询、Chat Completions JSON 和 SSE。Hub 在 Chat 上提供文本 Completions、Responses 和 Messages 转换 |
| Agent | OpenCode 可通过 Chat Completions 对话。Codex、DeepSeek Harness 与 FastAgent 通过 Hub 转换接口访问，工具能力取决于引擎及模型 |
| Metrics v1 | 请求、用量、KV、前缀、推测、批量解码回放、预填充回放行数及耗时。图计数仅覆盖整步 CUDA Graph |
| 设备 | 普通文本模型使用单卡。W8A8 仅支持 SM75 双卡 TP。引擎可在双向 P2P 不可用时使用单向访问或锁页主存中转。CPU、多模态和更长草稿使用原生接口。 |
| [发布 v1](RELEASE.md) | 已接入 fixture 频道用于检查依赖与复用计划。生产对象需基于实际发布提交重新打包、校验运行库与许可证并签发 |
