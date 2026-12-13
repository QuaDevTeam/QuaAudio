import {
  decodeQuaAudio,
  decodeSolidBankTrack,
} from '@quajs/quaaudio/decoder';
import { parseQuaAudioPointer } from '@quajs/quaaudio/header';
import { createAudioBufferFromDecoded } from '@quajs/quaaudio/web-audio';
import payloads from '../../.generated/example-payloads.json';

function decodeBase64(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

class QuaAudioExample extends HTMLElement {
  private teardown?: () => void;
  private activations = 0;
  private audioCtx?: AudioContext;
  private activeSource?: AudioBufferSourceNode;
  private decodedPayloads?: {
    lossless: Uint8Array;
    vbr: Uint8Array;
    bank: Uint8Array;
    pointer: Uint8Array;
  };

  private getBytes() {
    if (!this.decodedPayloads) {
      this.decodedPayloads = {
        lossless: decodeBase64(payloads.lossless),
        vbr: decodeBase64(payloads.vbr),
        bank: decodeBase64(payloads.bank),
        pointer: decodeBase64(payloads.pointer),
      };
    }
    return this.decodedPayloads;
  }

  connectedCallback() {
    const button = this.querySelector<HTMLButtonElement>('.decode-button');
    const output = this.querySelector<HTMLOutputElement>('output');
    if (!button || !output) return;
    const hint = output.querySelector<HTMLElement>('.preview-hint');
    const result = output.querySelector<HTMLElement>('.preview-result');
    button.disabled = false;

    const onClick = async () => {
      button.disabled = true;
      try {
        const profile = this.querySelector<HTMLInputElement>('.profile-switch input:checked')?.value ?? 'lossless';
        const data = this.getBytes();
        const t0 = performance.now();
        let format = 'QAA1 Lossless';
        let decoded;
        if (profile === 'vbr') {
          format = 'QAA1 Spatial VBR';
          decoded = await decodeQuaAudio(data.vbr);
        } else if (profile === 'bank') {
          const ptr = parseQuaAudioPointer(data.pointer);
          format = `QAAB + QAAR (${ptr.trackKey})`;
          decoded = await decodeSolidBankTrack(data.bank, ptr.trackKey);
        } else {
          decoded = await decodeQuaAudio(data.lossless);
        }
        const elapsed = Math.max(0.1, performance.now() - t0).toFixed(1);
        if (hint) hint.hidden = true;
        if (result) {
          result.textContent = output.dataset.decoded!
            .replace('{format}', format)
            .replace('{samples}', String(decoded.totalSamples))
            .replace('{ms}', elapsed)
            .replace('{count}', String(++this.activations));
        }
        this.dataset.decoded = String(this.activations);

        const Ctor = window.AudioContext ?? (window as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
        if (Ctor) {
          try {
            this.audioCtx ??= new Ctor();
            if (this.audioCtx.state === 'suspended') {
              void this.audioCtx.resume().catch(() => {});
            }
            this.activeSource?.stop();
            const buffer = createAudioBufferFromDecoded(this.audioCtx, decoded);
            const src = this.audioCtx.createBufferSource();
            src.buffer = buffer;
            src.connect(this.audioCtx.destination);
            src.start();
            this.activeSource = src;
          } catch {
            // Audio playback is optional in headless environments.
          }
        }
      } finally {
        button.disabled = false;
      }
    };

    button.addEventListener('click', onClick);
    this.teardown = () => {
      button.removeEventListener('click', onClick);
      try {
        this.activeSource?.stop();
      } catch {
        // Ignore stopped buffer errors on unmount.
      }
    };
  }

  disconnectedCallback() {
    this.teardown?.();
  }
}

if (!customElements.get('quaaudio-example')) {
  customElements.define('quaaudio-example', QuaAudioExample);
}
