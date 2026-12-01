// Pre-encode real QuaAudio payloads, verify native Rust <-> WASM parity, and bundle the live WebAudio decoder.
import { execFileSync } from 'node:child_process';
import { deepStrictEqual, strictEqual } from 'node:assert/strict';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import {
  buildSolidBankFromWavs,
  createQuaAudioPointer,
  decodeQuaAudio,
  decodeSolidBankTrack,
  encodeDecodedToWav,
  encodePcmToQuaAudio,
  encodeWavToQuaAudio,
  inspectQuaAudio,
} from '@quajs/quaaudio';
import ts from 'typescript';
import { codeToHtml } from 'shiki';
import { build } from 'vite';

const docs = new URL('../', import.meta.url);
const output = new URL('.generated/', docs);
await mkdir(output, { recursive: true });

// 1. Validate TypeScript snippet syntax via tsc transpile
const tsSource = await readFile(new URL('examples/encode-play.ts', docs), 'utf8');
const rustSource = await readFile(new URL('examples/encode-stream.rs', docs), 'utf8');
const transpiled = ts.transpileModule(tsSource, {
  compilerOptions: {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
  },
  fileName: 'encode-play.ts',
  reportDiagnostics: true,
});
if (transpiled.diagnostics?.length) {
  throw new Error(`TypeScript example diagnostics: ${transpiled.diagnostics.map(d => d.messageText).join('; ')}`);
}

// 2. Synthesize deterministic 1.2s 48 kHz stereo wind-chime waveform (with exact leading/trailing silence)
const sampleRate = 48_000;
const channels = 2;
const chimeSeconds = 1.2;
const totalSamples = Math.round(sampleRate * chimeSeconds);
const pcmI16 = new Int16Array(totalSamples * channels);
const pcmF32 = new Float32Array(totalSamples * channels);

function synthChimeSample(i, baseHz, panBias) {
  const t = i / sampleRate;
  const start = 0.15;
  const end = 0.95;
  if (t < start || t >= end) return [0, 0];
  const localT = t - start;
  const env = Math.min(1, localT / 0.008) * Math.exp(-localT * 4.4) * Math.min(1, (end - t) / 0.03);
  const bell = 0.44 * Math.sin(2 * Math.PI * baseHz * localT)
    + 0.24 * Math.sin(2 * Math.PI * baseHz * 2.002 * localT)
    + 0.14 * Math.sin(2 * Math.PI * baseHz * 3.01 * localT)
    + 0.07 * Math.sin(2 * Math.PI * 5280 * localT)
    + 0.03 * Math.sin(2 * Math.PI * 13_200 * localT);
  const airL = 0.022 * Math.sin(2 * Math.PI * 15_400 * localT + 0.4);
  const airR = 0.022 * Math.sin(2 * Math.PI * 15_400 * localT - 0.8);
  const l = Math.max(-0.95, Math.min(0.95, (0.85 + panBias) * bell * env + airL * env));
  const r = Math.max(-0.95, Math.min(0.95, (0.65 - panBias) * bell * env + airR * env));
  return [l, r];
}

for (let i = 0; i < totalSamples; i++) {
  const [l, r] = synthChimeSample(i, 880, 0.08);
  pcmF32[i * 2] = l;
  pcmF32[i * 2 + 1] = r;
  pcmI16[i * 2] = Math.round(l * 32767);
  pcmI16[i * 2 + 1] = Math.round(r * 32767);
}

function toWav(ints, len) {
  return encodeDecodedToWav({
    sampleRate,
    channels,
    totalSamples: len,
    durationSeconds: len / sampleRate,
    mode: 'lossless',
    precision: 'int16',
    interleavedF32: Float32Array.from(ints, v => v / 32768),
    channelData: [],
    exactPcmI32: Int32Array.from(ints),
  });
}

const mainWav = toWav(pcmI16, totalSamples);
const losslessQaa = await encodeWavToQuaAudio(mainWav, { mode: 'lossless' });
const vbrQaa = await encodePcmToQuaAudio(pcmF32, {
  sampleRate,
  channels,
  mode: 'lossy',
  targetRatio: 12,
  precision: 'int16',
});

// 3. Cross-check bit-exact lossless roundtrip & native Rust CLI <-> WASM byte parity
const decLossless = await decodeQuaAudio(losslessQaa);
deepStrictEqual(Array.from(decLossless.exactPcmI32), Array.from(pcmI16), 'WASM lossless decode must be bit-exact');

const tmpWav = new URL('specimen-check.wav', output);
const tmpQaa = new URL('specimen-check.qaa', output);
await writeFile(tmpWav, mainWav);
try {
  execFileSync('cargo', [
    'run', '--quiet', '--locked', '--manifest-path', '../native/Cargo.toml',
    '--bin', 'quaaudio', '--', 'encode', fileURLToPath(tmpWav), '-o', fileURLToPath(tmpQaa), '--lossless',
  ], { cwd: fileURLToPath(docs) });
  const rustQaa = new Uint8Array(await readFile(tmpQaa));
  deepStrictEqual(rustQaa, losslessQaa, 'Native Rust CLI and WASM lossless encoder must produce identical .qaa bytes');
} finally {
  await rm(tmpWav, { force: true });
  await rm(tmpQaa, { force: true });
}

// 4. Build 4-track Solid Audio Bank (.qaab) + 48B QAAR pointer for track 0
const bankTracks = [{ key: 'sfx/furin_01.wav', wavBytes: mainWav, mode: 'lossless' }];
let bankRawPcmBytes = pcmI16.byteLength;
let separateLosslessBytes = losslessQaa.byteLength;
for (const [idx, freq] of [[2, 882], [3, 878], [4, 884]]) {
  const clipI16 = new Int16Array(totalSamples * channels);
  for (let i = 0; i < totalSamples; i++) {
    const [l, r] = synthChimeSample(i, freq, 0.08);
    clipI16[i * 2] = Math.round(l * 32767);
    clipI16[i * 2 + 1] = Math.round(r * 32767);
  }
  const clipWav = toWav(clipI16, totalSamples);
  separateLosslessBytes += (await encodeWavToQuaAudio(clipWav, { mode: 'lossless' })).byteLength;
  bankRawPcmBytes += clipI16.byteLength;
  bankTracks.push({
    key: `sfx/furin_0${idx}.wav`,
    wavBytes: clipWav,
    mode: 'lossless',
  });
}

const bankBytes = await buildSolidBankFromWavs(bankTracks);
const pointerBytes = createQuaAudioPointer({
  bankPath: 'data/__quaaudio__/solid.qaab',
  trackKey: 'sfx/furin_01.wav',
  sampleRate,
  channels,
  precision: 'int16',
  totalSamples,
});
const decBankTrack = await decodeSolidBankTrack(bankBytes, 'sfx/furin_01.wav');
deepStrictEqual(Array.from(decBankTrack.exactPcmI32), Array.from(pcmI16), 'Solid bank track decode must be bit-exact');
strictEqual(inspectQuaAudio(losslessQaa).leadingSilentSamples > 0, true);

// 5. Compute 44 stereo peak bars for static SSR waveform rendering
const barCount = 44;
const peaks = [];
const stride = Math.floor(totalSamples / barCount);
for (let b = 0; b < barCount; b++) {
  let maxAmp = 0;
  const start = b * stride;
  for (let i = start; i < start + stride && i < totalSamples; i++) {
    const amp = Math.max(Math.abs(pcmF32[i * 2]), Math.abs(pcmF32[i * 2 + 1]));
    if (amp > maxAmp) maxAmp = amp;
  }
  peaks.push(Number(Math.max(0.06, Math.min(1, maxAmp / 0.85)).toFixed(3)));
}

// 6. Highlight code snippets at build time with Shiki
const sources = {
  ts: await codeToHtml(tsSource.trim(), {
    lang: 'ts',
    themes: { light: 'github-light', dark: 'github-dark' },
    defaultColor: false,
  }),
  rust: await codeToHtml(rustSource.trim(), {
    lang: 'rust',
    themes: { light: 'github-light', dark: 'github-dark' },
    defaultColor: false,
  }),
};

const rawBytes = pcmI16.byteLength;
const stats = {
  rawBytes,
  sampleRate,
  channels,
  totalSamples,
  lossless: {
    encodedBytes: losslessQaa.byteLength,
    ratio: (rawBytes / losslessQaa.byteLength).toFixed(2) + '×',
    maxAbsDiff: 0,
  },
  vbr: {
    encodedBytes: vbrQaa.byteLength,
    ratio: (rawBytes / vbrQaa.byteLength).toFixed(2) + '×',
  },
  bank: {
    encodedBytes: bankBytes.byteLength,
    separateBytes: separateLosslessBytes,
    pointerBytes: pointerBytes.byteLength,
    rawBytes: bankRawPcmBytes,
    ratio: (bankRawPcmBytes / bankBytes.byteLength).toFixed(2) + '×',
    trackCount: bankTracks.length,
  },
};

await writeFile(new URL('examples.json', output), JSON.stringify({ sources, peaks, stats }));
await writeFile(
  new URL('example-payloads.json', output),
  JSON.stringify({
    lossless: Buffer.from(losslessQaa).toString('base64'),
    vbr: Buffer.from(vbrQaa).toString('base64'),
    bank: Buffer.from(bankBytes).toString('base64'),
    pointer: Buffer.from(pointerBytes).toString('base64'),
  }),
);

// 7. Bundle self-contained browser WASM preview script
await build({
  configFile: false,
  publicDir: false,
  logLevel: 'warn',
  build: {
    outDir: fileURLToPath(output),
    emptyOutDir: false,
    lib: {
      entry: fileURLToPath(new URL('src/lib/example-preview.ts', docs)),
      formats: ['es'],
      fileName: () => 'preview.js',
    },
  },
});

console.log(
  `Prepared QuaAudio examples (Lossless ${stats.lossless.encodedBytes} B / ${stats.lossless.ratio}, VBR ${stats.vbr.encodedBytes} B / ${stats.vbr.ratio}, Solid Bank ${stats.bank.encodedBytes} B / ${stats.bank.ratio})`,
);
