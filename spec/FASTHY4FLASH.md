# 腾讯混元 Hy4.1 Flash

Hub 使用独立引擎 [fasthy4flash](https://github.com/ztxz16/fasthy4flash)。首批发行目标为 Linux x86_64、NVIDIA SM120。Windows 可用 Hub 管理 Linux 节点，引擎的 Windows 主机组件不代表支持本地 CUDA 推理。

## 下载与导入

在模型库搜索「混元」即可查看官方 INT4。Hub 固定 ModelScope 的 `Tencent-Hunyuan/Hy4.1-flash-INT4` 版本 `12e42c7617bb392c74dfbabe5178c8d9f8e4bd88`，共 140 个文件，约 200.6 GiB。下载前检查目标盘可用空间。Engram 可按需映射，建议把权重放在本地高速盘。

已有权重可登记模型目录。支持识别 INT4、BF16、NVFP4 和带配套配置与分词器的 GGUF v3 目录。GGUF 的可选草稿放在 `dfly/` 下。识别结果仅用于选择引擎，实际可用的格式、图片输入、显存和并发以当前引擎预检为准。

## 启动

安装相应引擎包，或按[无桌面部署](HEADLESS.md)指定本地程序和模型目录。主程序需要找到 `engine/libhy4_engine.so`。先检查环境并预览方案，再启动服务。

```sh
fastllm-hub doctor --model hy4.1-flash
fastllm-hub run hy4.1-flash --context 4K --concurrency 1 --speculative dfly --draft-tokens 4 --dry-run
fastllm-hub serve hy4.1-flash --context 4K --concurrency 1 --speculative dfly --draft-tokens 4
```

DFly2.1 仅支持单请求，候选数为 1 到 7，不能与流水线并行组合。支持贪心验证。自引擎提交 `72cf5d2` 起，静态专家放置也支持采样验证。动态交换专家时的采样、带语法约束或要求返回 `logprobs` 的请求会使用普通解码。

多并发时可使用 `--speculative off`。图片模式须由引擎声明能力，使用非 GGUF 权重，并指定 `--vision on --concurrency 1 --prefix-cache off --speculative off`。

模型库给出的内存值是下载前估算。混推时专家权重可以分布在 GPU 和主存，映射文件的实际占用会受访问量与操作系统页缓存影响。启动前请以已安装引擎针对实际设备和权重生成的方案为准。
