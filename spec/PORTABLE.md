# FastLLM Hub 快速启动

请从受信渠道取得平台包并核对校验值。Hub 已内置该频道的发布公钥。升级后退出旧进程，再从原入口打开。模型、配置与安装记录保存在当前用户的数据目录中。

## Linux x86_64 节点

在解压目录运行 `./fastllm-hub serve 17861`，使用浏览器打开 http://127.0.0.1:17861/ 。下载需要系统 curl。Hub 本身使用静态 musl 构建。GPU 引擎单独安装，需要匹配的 NVIDIA 显卡、驱动和运行库。引擎版本不同，对 glibc、CUDA、NCCL 等系统库的要求也可能不同。

在「运行管理 → 更新中心」检查更新并安装兼容引擎，在模型库选择模型。下载和推理都在当前连接的节点上执行。下载前检查不能保证当前显存能容纳完整上下文，启动预览会再核算预算。

## Windows x64 客户端

请安装 WebView2，解压后双击 FastLLM Hub.exe。若本机没有可用引擎，可通过 SSH 连接自己的 Linux 推理节点。在 Windows 终端执行下列命令并保持连接，将 user@server 替换为你的账号与地址。

```powershell
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:17861:127.0.0.1:17861 user@server
```

在另一个 PowerShell 窗口进入解压目录，执行 `& '.\FastLLM Hub.exe' --connect 17861`，或用浏览器访问 http://127.0.0.1:17861/ 。连接远程节点后，更新中心管理该节点。更新 Windows 客户端时请从本机入口启动。

Hub 会检查请求的主机名和端口。若本机 17861 已被占用，请在 Linux 节点执行 `./fastllm-hub serve 18080`，同时将 SSH 命令中的两个端口、桌面连接端口和浏览器地址都改为 18080。

## 恢复与离线使用

在节点上使用 `fastllm-hub update status` 查看当前选择。命令行可用 `fastllm-hub update rollback fastllm-hub` 恢复已安装的上一版。也可以在更新中心选择校验并修复。离线安装需要完整的签名目录以及经过独立核对的公钥。预览包仅供内测。

管理端供单用户使用，请保持回环监听。官网 https://fastllm.com.cn
