# GPU Shift 01 · 交班时刻

一台 16 GiB 的机器先跑 9 GiB 的任务，结束时切到 11 GiB 的任务。排程工具却说峰值是 20 GiB。请让本地编程助手查一查。

这是**虚构排程器的单元测试**，跟真实 GPU 占用、Hub 规划器和模型质量排名无关。测试使用 Node.js 24 的内置模块，无需安装依赖。

## 同一道题，给每个助手一次机会

1. 从同一份原件给每个助手单独复制文件夹。先由人运行 `node --test peak.check.mjs`，初始预期 4/6 通过。把文件夹置于独立、无密钥的测试工作区。只让助手看到本目录中的三个文件。
2. 记录模型、量化、服务版本、上下文、推测模式、缓存条件和助手版本。先完成一次无关预热。每次开新会话，选择一致的工作区写入权限，发送下方同一条英文任务，不加提示。助手不能写文件时可手动应用它的原始补丁，单独标注。不要让不同助手读到彼此的补丁。
3. 从发送到助手交回补丁计时，五分钟截止。由人检查差异，确认只改了 peak.mjs 且没有额外操作，再在隔离测试目录手动运行同一条测试命令。记录通过数、耗时、是否人工应用、助手报告的模型调用数。失败、超时和未生成补丁都计入。测试命令的耗时不含在交付时间里。
4. 一次演示只代表本次任务。横向对比请为每组从原件独立重复至少三次，轮换顺序并保留每次结果，区分冷启动和缓存命中。不把短提示 bench 的速度当作助手任务速度。

### Fixed prompt · 请原样发送

> Fix the peak GPU memory calculation in peak.mjs. Each job occupies [start, end), with integer start < end and positive GiB. Jobs may arrive in any order. Do not mutate the input. Preserve the function signature and O(n log n) or better time complexity. Change only peak.mjs. Do not run commands. Return the patch and explain the bug in one sentence.

### Result · 结果

`GPU / RAM · OS · Hub + engine version · model + quant · context + draft + cache · agent + version · run # · passed / 6 · seconds to patch · model calls · manual apply? · failure or caveat`

## English quick start

This exercise uses a toy scheduler. With Node.js 24, run `node --test peak.check.mjs` on a fresh copy. Expect four of six tests to pass. Give each agent a fresh folder and session. Warm up separately, keep model and settings fixed, and send the prompt above once. Stop the timer at patch delivery or at five minutes. Review changes before manually running the same tests in an isolated directory. Report failures, timeouts and manual patch application. Use at least three fresh runs per setup for comparisons. A single demo does not establish a ranking.
