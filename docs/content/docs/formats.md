---
title: "容器与二进制规范"
description: "QAA1、QAAB 与 QAAR 容器的字节偏移表、标志位定义、ClusterEntry 索引结构与注册 MIME 类型。"
image: "/brand/quaaudio.png"
order: 7
---

三种容器均使用小端序（Little-Endian）与 LEB128 变长整数编码，可在不加载 WASM 的纯脚本环境下解析头部与魔数。

## MIME 类型与魔数总览

| 格式 | 扩展名 | 4 字节魔数 | MIME 类型 | 用途 |
| --- | --- | --- | --- | --- |
| 单轨固实音频流 | `.qaa` | `QAA1`（`51 41 41 31`） | `audio/x-quaaudio` | 独立音轨，内置分簇跳转索引表 |
| 多音轨固实音频库 | `.qaab` | `QAAB`（`51 41 41 42`） | `application/x-quaaudio-bank` | 跨音轨 3 流固实包，含尾部 CRC-32 |
| 固实库逻辑引用桩 | — | `QAAR`（`51 41 41 52`） | `audio/x-quaaudio-ref` | 写回原逻辑路径的紧凑指针（指向 `.qaab` 内音轨） |

## `.qaa` 容器格式（`QAA1`）

### 固定 48 字节文件头（`QaaHeader`）

| 字节偏移 | 长度 | 类型 | 字段 | 说明 |
| --- | --- | --- | --- | --- |
| `0..4` | 4 B | `[u8; 4]` | `magic` | 固定 ASCII `"QAA1"` |
| `4` | 1 B | `u8` | `version` | 格式版本号：无损文件与 `Int32` 精度为 `2`，其余为 `1`；解码器同时接受 `1` 与 `2` |
| `5` | 1 B | `u8` | `flags` | `bit 0`: `1` 为 `LossyVbr`，`0` 为 `Lossless`；`bit 1`: `solid_clusters`；`bits 2..4`: 采样精度（`0=Int8, 1=Int16, 2=Int24, 3=Float32, 4=Int32`） |
| `6` | 1 B | `u8` | `channels` | 声道数（`1..=8`） |
| `7` | 1 B | `u8` | `reserved` | 保留字节（写 `0`） |
| `8..12` | 4 B | `u32 LE` | `sample_rate` | 采样率（`1..=768000` Hz） |
| `12..20` | 8 B | `u64 LE` | `total_samples` | 每声道总采样帧数（含首尾静音） |
| `20..28` | 8 B | `u64 LE` | `leading_silent_samples` | 头部被省略的纯零采样帧数 |
| `28..36` | 8 B | `u64 LE` | `trailing_silent_samples` | 尾部被省略的纯零采样帧数 |
| `36..40` | 4 B | `u32 LE` | `mode_param` | 无损模式为 `0`；VBR 模式为 `target_ratio * 100`（如 `1200` 表示 `12.00x`） |
| `40..42` | 2 B | `u16 LE` | `cluster_frames` | 每簇 MDCT 帧数（默认 `64` 帧 = `65,536` 采样） |
| `42..44` | 2 B | `u16 LE` | `reserved2` | 保留字节（写 `0`） |
| `44..48` | 4 B | `u32 LE` | `audio_crc32` | 原始交错 `i32` PCM 采样的 IEEE 802.3 CRC-32 校验和（版本 2 的 `Float32` 为 IEEE-754 位模式） |

### 簇定位表与载荷区

紧接 48 字节文件头之后：

1. `num_clusters`（`u32 LE`，4 字节）
2. `num_clusters` 个 `ClusterEntry` 定长记录（每条 20 字节）：
   - `sample_offset`（`u64 LE`）
   - `sample_count`（`u32 LE`）
   - `compressed_size`（`u32 LE`）
   - `flags`（`u32 LE`：全零簇 `0x01`、版本 1 的 M/S 立体声 `0x02`、时域无损簇 `0x04`）
3. 依次排列的各簇压缩载荷。

版本 1 的无损 `Float32` 文件把浮点输入存为 24-bit 整数；解码器在 CRC 校验后把它们转换为 IEEE-754 位模式，使所有无损 `Float32` 缓冲区含义一致。

### 时域无损帧簇载荷（`0x04`）

| 字段 | 编码 | 内容 |
| --- | --- | --- |
| `flags` | `u8` | `bits 0..1`：立体声模式（`0=L/R, 1=M/S, 2=L/S, 3=R/S`）；`bit 2`：含浮点层 |
| `pre_shift` | `u8` | 所有声道共有的全零低位数 |
| 浮点层 | `u8` 最大指数、`u8` 标志、varint 长度、字节 | 仅 `Float32`：转义的特殊值与原样存储的低位尾数 |
| 辅助信息 | varint 长度 + 比特流 | 声道类型（全零、常量、LPC）、每声道移位与初始上下文、上下文映射、rANS 码长，以及 LPC 块（块长、阶数、精度移位、Rice 编码系数、32 位标记） |
| rANS 字 | varint 长度 + `u16 LE` 字 | 每声道两个交错 rANS 状态编码的残差符号 |
| 原始比特 | 载荷剩余部分 | 残差低位，顺序读取 |

## `.qaab` 固实音频库（`QAAB`）

| 区域 | 编码方式 | 内容说明 |
| --- | --- | --- |
| 文件头（8 B） | 定长 | `QAAB`（4 B）+ `version`（1 B，包含无损或 `Int32` 音轨时为 `2`，否则为 `1`）+ `flags`（1 B，`bit 0 = 1` 表示内含 256 项 LBG 包络码本）+ `reserved`（2 B `0`） |
| LBG 码本（可选） | Varint 长度 + `solid_compress` | 平铺 `256 × 32` 字节的 32 频带谱包络码本 |
| 索引目录（`dir`） | Varint 长度 + `solid_compress` | 固实区块表（`comp_s0/s1/s2/raw_rem` 字节数）+ 按声学指纹 TSP 排好序的音轨元数据及每簇切片偏移 |
| 固实区块载荷 | 原生压缩分片序列 | 依次存储每个 Chunk 的 `comp_s0`（meta/ctrl）、`comp_s1`（quot）、`comp_s2`（micro）与原始 `raw_remainders` |
| 校验尾（4 B） | `u32 LE` | 对之前全部字节计算的 IEEE 802.3 CRC-32 |

## `QAAR` 固实引用桩（`24 + bank_len + key_len` 字节）

| 字节偏移 | 长度 | 类型 | 字段 | 说明 |
| --- | --- | --- | --- | --- |
| `0..4` | 4 B | `[u8; 4]` | `magic` | 固定 ASCII `"QAAR"` |
| `4` | 1 B | `u8` | `version` | `Int32` 精度为 `2`，其余为 `1` |
| `5` | 1 B | `u8` | `channels` | 声道数 |
| `6` | 1 B | `u8` | `precision` | 精度码（`0..4`，与 `.qaa` 头部一致） |
| `7` | 1 B | `u8` | `reserved` | 保留字节 `0` |
| `8..12` | 4 B | `u32 LE` | `sample_rate` | 采样率（Hz） |
| `12..20` | 8 B | `u64 LE` | `total_samples` | 每声道总采样数 |
| `20..22` | 2 B | `u16 LE` | `bank_len` | `bank_path` UTF-8 字节长度 |
| `22..24` | 2 B | `u16 LE` | `key_len` | `track_key` UTF-8 字节长度 |
| `24..` | `bank_len` + `key_len` | UTF-8 | `bank_path`, `track_key` | 如 `data/__quaaudio__/solid.qaab` 与 `default:audio/voice/001.ogg` |
