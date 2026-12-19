---
title: "声学原理与 Cleanroom"
description: "深入理解 QuaAudio 的时域无损编码、IntMDCT 三步整数剪切旋转、QAA-Spatial 双耳空间编码、3 流固实压缩与 Cleanroom 知识产权依据。"
image: "/brand/quaaudio.png"
order: 5
---

QuaAudio（`@quajs/quaaudio` / `quaaudio`）从第一性原理数学与公开学术文献出发独立实现，不使用第三方编解码库、专有码表或受专利约束的算法构造（依据清单见仓库 [CLEANROOM.md](https://github.com/QuaDevTeam/QuaAudio/blob/main/CLEANROOM.md)）。

## 无损编码

`mode: 'lossless'` 可在任意采样率下逐比特还原 8/16/24/32-bit 整数与 32-bit 浮点 PCM。容器版本 2 用时域编码器（`CLUSTER_FLAG_TD`）编码每个 65,536 采样的帧簇。每个帧簇自成一体，因此跳转、流式播放与并行解码都以帧簇为单位进行。

1. 首尾静音与全零簇：首尾数字静音只记录在头部的 `u64` 计数中，曲中全零簇标注 `CLUSTER_FLAG_ALL_ZERO`。
2. Float32 整数化：浮点输入按帧簇内最大指数映射到同一整数网格。由整数 PCM 转来的浮点数不需要额外比特；更细的尾数位按原样存储，`NaN`、无穷、非规格化数与 `-0` 均逐比特转义保存。
3. 冗余低位与立体声：先剥离所有声道共有的全零低位，再按帧簇在 `L/R`、`M/S`（$S = L - R$，$M = R + \lfloor S/2 \rfloor$）、`L/S` 与 `R/S` 中选择立体声模式；每个声道还会再剥离自己的全零低位。
4. 自适应线性预测：每个声道在自适应二叉分块（1,024–16,384 采样，按估算成本自底向上合并）上使用最高 32 阶的前向自适应 LPC。系数来自 Tukey 窗自相关与 Levinson-Durbin 递推，以 12–15 bit 精度量化后用 Rice 码存储；预测历史跨越块边界连续使用。预测累加和能放进 32 位的块会被标记，解码器可对这些块使用 32 位 SIMD 运算。
5. 上下文建模的 rANS 残差编码：残差幅度的滑动均值选择 18 个上下文之一及原始低位位数；移位后的幅度映射为 72 个符号之一，用每帧簇静态 rANS 表编码，低位写入独立的原始比特流。每声道两个交错的 rANS 状态，加上滞后两个采样的上下文，让解码器同时推进多条互不依赖的计算链。

`compressionLevel: 'high'` 会按真实编码大小选择立体声模式，并用更细的分块和更多预测候选重新编码，保留最小的结果，因此高压缩档的帧簇不会比默认档更大。对 8–24-bit PCM，高压缩档还会让下文的版本 1 频域编码器逐帧簇参与竞选。

### 版本 1 频域编码器（`IntMDCT`）

版本 1 文件仍可逐比特解码，其帧簇使用纯整数可逆重叠余弦变换（`IntMDCT`）：

- 三步整数剪切旋转（3-Shear Givens Lifting）：将每个 $2 \times 2$ 正交旋转 $R(\theta) \in SO(2)$ 在象限归一化至 $[-\pi/2, \pi/2]$（保证乘子 $|s| \le 1$）后分解为三步可逆整数三角剪切，从代数上保证 $\text{IntMDCT}^{-1}(\text{IntMDCT}(x)) \equiv x$。
- 确定性 `Q24` 定点三角函数：旋转因子全部采用基于 `i64` 的 `Q24` 整数多项式近似计算，消除不同 CPU 与编译器的 `libm` 浮点舍入差异，在 `x86_64`、`aarch64` 与 `wasm32` 上输出一致的逐比特无损结果。

### 多级空白与冗余省略管线

在进入熵编码前，频域管线对每个帧簇依次执行冗余剔除并按真实压缩后字节数择优：

1. 首尾数字静音计数与全零簇：同上。
2. 可逆 Mid/Side 整数提升：对立体声执行 $S = L - R$、$M = R + \lfloor S/2 \rfloor$；当录音实质为单声道居中时（$S = 0$），仅以 1 bit 标记省略整段 Side 声道。
3. 有效 LSB 位平面剥离与 32 频带活动掩码：剥离未使用的低位全零比特平面，并在 32 频带掩码中跳过能量全零的空白频段。
4. 声道编码器竞选：逐声道按真实 3 流压缩成本在直通 `IntMDCT`（`CH_MODE_SPECTRAL`）、二阶可逆预加重 `IntMDCT`（`CH_MODE_PREEMPH_SPECTRAL`）与 Levinson-Durbin 八阶整数 `LPC`（`CH_MODE_WAVE_DELTA`）之间择优。
5. 频域预测与微元组紧凑打包：结合纯整数后向自适应 `AR(2)`、前向 `AR(2)` 正弦预测与音高追踪移位 `Lag-2`，跳过全零残差频带，并用 Base-3 五元组与 Base-5 三元组打包低幅值残差。

## 心理声学掩蔽与 `QAA-Spatial`（空间 VBR）

当配置 `mode: 'lossy'` 与 `targetRatio` 时，QuaAudio 切换至全频带感知编码管线：

- 自适应 Princen-Bradley TDAC 窗切换：采用 `2048` 采样长窗（`FRAME_SAMPLES = 1024` 步长）与 `8 × 256` 瞬态短窗（`SHORT_SAMPLES = 128` 步长）搭配无混叠桥接窗（满足 $\sin^2\theta + \cos^2\theta = 1$ 解析构造）。
- 全频带高频保持：基于解析式 Zwicker/Terhardt Bark 临界频带同时掩蔽与 10 kHz 以下时域后掩蔽模型分配比特，保留 `10–24 kHz` 高频泛音，并通过基于基带折叠的能量守恒相干高频微结构重建抑制传统编码器在高频出现的量化失真。
- 双耳空间立体声（`QAA-Spatial`）：
  - `2.6 kHz` 以下锁定精确 Mid/Side 相位，保留双耳时间差（ITD）；
  - `2.6 kHz` 以上帧间差分编码 Gram-Schmidt 正交投影声像系数 `alpha` 与正交扩散侧声道能量 `ortho_rms`，同时保留双耳声级差（ILD）与双耳相干度（IC），防止高压缩率下混响与声场塌缩为单声道。
- 全局双遍率失真二分求解器：自动求解全局 `q_db`，使输出文件体积逼近指定的 `targetRatio`。

## 三流解复用与固实压缩

无论在单轨 `.qaa` 的帧簇内，还是跨音轨的 `.qaab` 固实区块（`solid_chunk_budget = 512 KiB`，压缩窗 `1 MiB`）内，QuaAudio 都将结构化数据解复用为三条同质流与一条均匀尾比特流：

- `s0`（`meta` / `ctrl`）：簇/帧控制头、预测模式、活动掩码与量化步长；
- `s1`（`quot`）：Golomb-Rice 商流；
- `s2`（`micro`）：Base-3 五元组与 Base-5 三元组微打包流；
- `rem`：均匀分布的 Golomb-Rice 余数原始比特，独立存放而不经由 LZ77 与 rANS 上下文编码。

三条同质流分别送入 1 步前瞻 Lazy LZ77（带 `rep0`、`rep1`、`rep2` 三槽步长重复偏移 LRU）与 32 位多上下文 rANS（含 8 桶对数幅值上下文 `mag_ctx8`）。构建 `.qaab` 时，系统提取每条音轨的 32 频带 Bark 归一化声学指纹，在同一 `(mode, channels, sample_rate)` 分组内执行贪心最近邻 TSP 重排，并为有损音轨训练共享 256 项 LBG 频谱包络码本，使声线和音色相近的片段在 1 MiB 压缩窗口内相邻排列。
