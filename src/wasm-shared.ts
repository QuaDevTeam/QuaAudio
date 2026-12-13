export interface QuaAudioDecoderExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory
  qaa_alloc: (len: number) => number
  qaa_dealloc: (ptr: number, cap: number) => void
  qaa_release_last_output: () => void
  qaa_decode_bytes_planar_f32: (ptr: number, len: number) => number
  qaa_decode_mounted_bank_track_planar_f32: (
    bankId: number,
    keyPtr: number,
    keyLen: number,
  ) => number
  qaa_stream_open: (ptr: number, len: number) => number
  qaa_stream_seek: (streamId: number, sampleLo: number, sampleHi: number) => number
  qaa_stream_read_planar_f32: (streamId: number, maxFrames: number) => number
  qaa_stream_close: (streamId: number) => void
  qaa_last_bytes_ptr: () => number
  qaa_last_bytes_len: () => number
  qaa_last_f32_ptr: () => number
  qaa_last_f32_len: () => number
  qaa_last_i32_ptr: () => number
  qaa_last_i32_len: () => number
  qaa_last_has_exact_i32: () => number
  qaa_last_sample_rate: () => number
  qaa_last_channels: () => number
  qaa_last_total_samples_lo: () => number
  qaa_last_total_samples_hi: () => number
  qaa_last_mode: () => number
  qaa_last_precision: () => number
  qaa_last_error_ptr: () => number
  qaa_last_error_len: () => number
  qaa_inspect_header: (ptr: number, len: number) => number
  qaa_decode_bytes: (ptr: number, len: number) => number
  qaa_decode_bank_track: (
    bankPtr: number,
    bankLen: number,
    keyPtr: number,
    keyLen: number,
  ) => number
  qaa_mount_bank: (bankPtr: number, bankLen: number) => number
  qaa_unmount_bank: (bankId: number) => void
  qaa_decode_mounted_bank_track: (
    bankId: number,
    keyPtr: number,
    keyLen: number,
  ) => number
}

export function decodeBase64Universal(b64: string, expectedLength: number): Uint8Array {
  const g = globalThis as { Buffer?: { from?: (s: string, enc: string) => Uint8Array } }
  if (g.Buffer && typeof g.Buffer.from === 'function') {
    const buf = g.Buffer.from(b64, 'base64')
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength)
  }
  const bin = atob(b64)
  const out = new Uint8Array(bin.length || expectedLength)
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i)
  }
  return out
}
