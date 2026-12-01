---
title: "声学原理与 Cleanroom"
description: "深入理解 QuaAudio 的 IntMDCT 三步整数剪切旋转、多级静音与冗余省略、QAA-Spatial 双耳空间编码、3 流固实压缩与 Cleanroom 知识产权依据。"
image: "/brand/quaaudio.png"
order: 5
---

QuaAudio（`@quajs/quaaudio` / `quaaudio`）是一套从第一性原理数学与古典公开学术文献推导实现的 **Cleanroom 原创编解码器**，不包含任何第三方编解码库、专有码表或受专利约束的算法构造（完整依据见仓库 [CLEANROOM.md](https://github.com/QuaDevTeam/QuaAudio/blob/main/CLEANROOM.md)）。

## 1. 确定性可逆整数 `IntMDCT`（频谱无损）

传统无损音频编码（如 FLAC）在时域运行整数 LPC，在谐波稀疏或带有连续背景铺底声的音频上仍存在大量跨频带能量分散。QuaAudio 在 `mode: 'lossless'` 下默认采用 **纯整数可逆重叠余弦变换（IntMDCT）**：

- **三步整数剪切旋转（3-Shear Givens Lifting）**：将每个 $2 \times 2$ 正交旋转 $R(\theta) \in SO(2)$ 在象限归一化至 $[-\pi/2, \pi/2]$（保证乘子 $|s| \le 1$）后分解为三步可逆整数三角剪切，从代数上保证 $\text{IntMDCT}^{-1}(\text{IntMDCT}(x)) \equiv x$。
- **确定性 `Q24` 定点三角函数**：旋转因子全部采用基于 `i64` 的 `Q24` 整数多项式近似计算，彻底消除不同 CPU / 编译器的 `libm` 浮点舍入差异，实现 `x86_64`、`aarch64` 与 `wasm32` 跨平台 100% 逐比特无损还原。

### 多级空白与冗余省略管线

在进入熵编码前，无损管线对每个帧簇依次执行冗余剔除并按真实压缩后字节数择优：

1. **首尾数字静音计数字段**：直接记录 `leading_silent_samples` 与 `trailing_silent_samples`（仅占头部 `u64` 计数），曲中全零簇标注 `CLUSTER_FLAG_ALL_ZERO` 跳过。
2. **可逆 Mid/Side 整数提升**：对立体声执行 $S = L - R$、$M = R + \lfloor S/2 \rfloor$，如果角色语音实质为单声道居中录音（$S = 0$），直接以 **1 bit** 省略整段 Side 声道。
3. **有效 LSB 位平面剥离 & 32 频带活动掩码**：剥离未使用的低位全零比特平面，并在 32 频带掩码中直接跳过能量全零的空白频段。
4. **声道编码器竞选**：逐声道按真实 3 流压缩成本在直通 `IntMDCT`（`CH_MODE_SPECTRAL`）、二阶可逆预加重 `IntMDCT`（`CH_MODE_PREEMPH_SPECTRAL`）与 Levinson-Durbin 八阶整数 `LPC`（`CH_MODE_WAVE_DELTA`）之间择优。
5. **频域预测与微元组紧凑打包**：结合纯整数后向自适应 `AR(2)`、前向 `AR(2)` 正弦预测与音高追踪移位 `Lag-2`，跳过全零残差频带，并用 **Base-3 五元组 / Base-5 三元组** 打包低幅值残差。

## 2. 全频带心理声学与 `QAA-Spatial`（空间 VBR）

当配置 `mode: 'lossy'` 与 `targetRatio` 时，QuaAudio 切换至自研全频带感知编码器：

- **自适应 Princen-Bradley TDAC 窗切换**：采用 `2048` 采样长窗（`FRAME_SAMPLES = 1024` 步长）与 `8 × 256` 瞬态短窗（`SHORT_SAMPLES = 128` 步长）搭配无混叠桥接窗（满足 $\sin^2\theta + \cos^2\theta = 1$ 解析构造）。
- **无 16 kHz 硬截断的空气感重建**：基于解析式 Zwicker/Terhardt Bark 临界频带同时掩蔽与 10 kHz 以下时域后掩蔽模型分配比特，保护 `10–24 kHz` 泛音与空气感，并通过基于基带折叠的**能量守恒相干高频微结构重建**消除 MP3/Vorbis 常见的金属水波纹噪声（Birdies）。
- **双耳空间立体声（`QAA-Spatial`）**：
  - `2.6 kHz` 以下锁定精确 Mid/Side 相位，保留**双耳时间差（ITD）**；
  - `2.6 kHz` 以上帧间差分编码 Gram-Schmidt 正交投影声像系数 `alpha` 与正交扩散侧声道能量 `ortho_rms`，同时保留**双耳声级差（ILD）**与**双耳相干度（IC）**，避免高压缩率下混响与声场塌缩为单声道。
- **全局双遍率失真二分求解器**：自动求解全局 `q_db`，使最终文件体积准确逼近指定的 `targetRatio`。

## 3. 3 流解复用、`Lazy LZ77 + rANS` 与 `.qaab` 固实包

无论在单轨 `.qaa` 的帧簇内，还是跨音轨的 `.qaab` 固实区块（`solid_chunk_budget = 512 KiB`，压缩窗 `1 MiB`）内，QuaAudio 都将结构化数据解复用为三条同质流与一条均匀尾比特流：

- **`s0`（`meta` / `ctrl`）**：簇/帧控制头、预测模式、活动掩码与量化步长；
- **`s1`（`quot`）**：Golomb-Rice 商流；
- **`s2`（`micro`）**：Base-3 五元组与 Base-5 三元组微打包流；
- **`rem`**：均匀分布的 Golomb-Rice 余数原始比特（独立存放，防止随机热噪声污染 LZ77 与 rANS 上下文概率）。

三条同质流分别送入 **1-步前瞻 Lazy LZ77（带 `rep0`、`rep1`、`rep2` 三槽步长重复偏移 LRU）+ 32 位多上下文 rANS**（含 8 桶对数幅值上下文 `mag_ctx8`）。在构建 `.qaab` 时，系统还会提取每条音轨的 **32 频带 Bark 归一化声学指纹**，在同一 `(mode, channels, sample_rate)` 分组内执行**贪心最近邻 TSP 重排**，并为有损音轨训练共享 **256 项 LBG 频谱包络码本**，让相似角色声线与配器紧密相邻以最大化 LZ77 跨音轨词典复用。
