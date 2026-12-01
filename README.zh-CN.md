# QuaAudio (`@quajs/quaaudio` / `quaaudio`)

[English](./README.md) | [Cleanroom 与知识产权说明](./CLEANROOM.md)

**QuaAudio** 是面向 **QuaEngine** 从零构建的 Cleanroom 音频编解码器与双层固实（Solid）音频包系统，原生集成 `@quajs/quack` 资产打包管线、WebAudio 渲染器与 Rust 原生回放运行时。

## 核心特性

- **默认频谱无损压缩（`mode: 'lossless'`）**：
  - 基于三步整数剪切旋转（3-Shear Givens Lifting）与确定性 `Q24` 整数多项式三角函数实现完全可逆的整数重叠余弦变换（**IntMDCT**），在 `x86_64`、`aarch64` 与 `wasm32` 跨平台实现 100% 逐比特无损还原。
  - **多级无用空白与冗余省略**：自动剥离首尾静音采样（仅占头部计数）、跳过曲中静音帧与静音簇、可逆 Mid/Side 整数变换自动以 1 bit 省略单声道伪立体声空白侧声道、剥离无效低位零比特平面，并通过 32 频带活动掩码直接省略空白频带；逐声道按真实压缩后字节数在直通 `IntMDCT`、二阶可逆预加重 `IntMDCT` 与 Levinson-Durbin 八阶整数 `LPC` 之间择优，结合纯整数后向自适应 `AR(2)` / 前向 `AR(2)` 正弦预测、音高追踪移位 `Lag-2`、零残差频带省略与 Base-3 五元组/Base-5 三元组微打包。
- **听感与双耳空间感知 VBR 有损压缩（`mode: 'lossy'`，支持指定目标压缩率 `targetRatio`）**：
  - 全频带自适应 Princen-Bradley MDCT（`2048` 长窗 + `8×256` 瞬态短窗与无混叠桥接窗），彻底摒弃 MP3 式的 16 kHz 硬低通截断。
  - 解析式 Bark/Terhardt 同时掩蔽 + 10 kHz 以下时域后掩蔽心理声学模型配合 `10–22 kHz` 高频空气感保护权重与**能量守恒相干高频微结构重建**，在高压缩率下消除 MP3/Vorbis 的金属水波纹噪声（Birdies）并保留通透高频泛音。
  - **双耳空间立体声编码（`QAA-Spatial`）**：`2.6 kHz` 以下锁定精确 Mid/Side 相位（保留双耳时间差 ITD 定位），`2.6 kHz` 以上帧间差分编码 Gram-Schmidt 正交投影声像角度（`alpha`，保留双耳声级差 ILD）与正交扩散侧声道能量（`ortho_rms`，保留双耳相干度 IC），杜绝高压缩比下声场塌缩为单声道。
  - 全局双遍率失真二分求解器，精准逼近指定的目标压缩率（如 `targetRatio: 8`、`12`、`16`、`24`）。
- **双层固实化架构（`.qaa` + `.qaab`）**：
  - **单文件 `.qaa`**：内部按可随机定位的帧簇将控制头（`meta`/`ctrl`）、Golomb-Rice 商流（`quot`）与 Base-3/Base-5 微元组（`micro`）分流解复用，分别送入 Lazy LZ77（三槽步长重复偏移 LRU）+ 多上下文 32 位 rANS（含 8 桶对数幅值上下文 `mag_ctx8`）固实压缩，同时保持均匀余数比特流不受污染。
  - **多音轨 `.qaab` 固实音频库**：提取每条音轨的 32 频带归一化声学指纹并在同模式/声道/采样率分组内执行贪心最近邻 TSP 重排（让音色相近的同一角色台词在词典中紧邻），跨多音轨训练共享 256 项 LBG 频谱包络码本并以 1 MiB 滑动窗口分流固实压缩；在 Quack QPK 打包时于原路径写入 48 字节确定性 `QAAR` 引用桩，无需改动任何 QuaScript（`.qs`）或业务音频路径即可透明回放。

## 基准测试亮点（V2，48 kHz 立体声）

- **Galgame 角色语音无损压缩（4 秒，768,044 B WAV）**：**48,003 B（`16.00x`，`maxAbsDiff = 0`）** — **比 FLAC-8（`52,583 B` / `14.61x`）再小 8.7%**。
- **12 条跨场景交错角色语音 `.qaab` 固实包（2,304,528 B WAV）**：独立 `.qaa` 合计 `155,028 B`（`14.87x`）→ **固实 `.qaab` 仅 `75,969 B`（`30.34x`，额外再省 `-51.0%`）**。
- **听感空间 VBR 对比 MP3 / Vorbis / Opus（48 kHz 立体声母带）**：
  - `12:1`（~128 kbps）：**`12.03x`（`47,899 B`）**，12–21.5 kHz 能量保持 `+0.10 dB`，**高频谱失真 HF LSD `10.20 dB`**，**ILD 误差 `0.10 dB`**（对比 MP3 `58.61 dB`、Vorbis `42.64 dB`、Opus `14.96 dB`）。
  - `16:1`（~95 kbps）：**`16.21x`（`35,528 B`）**，能量保持 `-0.10 dB`，**HF LSD `11.08 dB`**，**ILD 误差 `0.12 dB`**（对比 MP3 `64.48 dB`）。
  - `24:1`（~66 kbps）：**`23.43x`（`24,588 B`）**，能量保持 `+0.17 dB`，**HF LSD `12.24 dB`**（对比 MP3 `-91.61 dB` 高频切光 / `83.20 dB` LSD）。

## 在 Quack / QuaEngine 中使用

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // 默认启用频谱无损 + 跨音轨 .qaab 固实音频包：
  solidAudio: true,
  // 或启用指定目标压缩率的听感空间 VBR 固实打包：
  // solidAudio: { mode: 'lossy', targetRatio: 12 },
})
```

## 开发与验证

```bash
pnpm run build:wasm
pnpm test
pnpm run bench
cargo test --manifest-path native/Cargo.toml
```

## 开源许可

Apache-2.0
