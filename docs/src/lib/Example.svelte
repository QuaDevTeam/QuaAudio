<script lang="ts">
  import { Volume2 } from '@lucide/svelte';
  import type { SvedocsThemeContext } from 'svedocs/theme/types';
  import example from '../../.generated/examples.json';
  import previewScript from '../../.generated/preview.js?url&no-inline';

  let { context }: { context: SvedocsThemeContext } = $props();
  const baseId = $props.id();
  const langGroup = baseId + '-lang';
  const profileGroup = baseId + '-profile';
  const languages = ['ts', 'rust'] as const;
</script>

<svelte:head>
  <script type="module" src={previewScript}></script>
</svelte:head>

<quaaudio-example class="specimen">
  <fieldset class="source-pane">
    <legend class="sd-visually-hidden">{context.t('audio.sourceLanguage')}</legend>
    <input type="radio" name={langGroup} id={langGroup + '-ts'} value="ts" checked />
    <label for={langGroup + '-ts'}>TypeScript</label>
    <input type="radio" name={langGroup} id={langGroup + '-rust'} value="rust" />
    <label for={langGroup + '-rust'}>Rust</label>
    {#each languages as lang}
      <div class="source-code" data-language={lang}>
        <!-- Shiki highlights the checked-in source at build time. -->
        {@html example.sources[lang]}
      </div>
    {/each}
  </fieldset>
  <div class="preview-pane">
    <span class="preview-heading">{context.t('audio.wasmPreview')}</span>
    <div class="preview-center">
      <fieldset class="profile-switch">
        <legend class="sd-visually-hidden">{context.t('audio.profileLegend')}</legend>
        <input type="radio" name={profileGroup} id={profileGroup + '-lossless'} value="lossless" checked />
        <label for={profileGroup + '-lossless'}>{context.t('audio.profileLossless')}</label>
        <input type="radio" name={profileGroup} id={profileGroup + '-vbr'} value="vbr" />
        <label for={profileGroup + '-vbr'}>{context.t('audio.profileVbr')}</label>
        <input type="radio" name={profileGroup} id={profileGroup + '-bank'} value="bank" />
        <label for={profileGroup + '-bank'}>{context.t('audio.profileBank')}</label>
      </fieldset>

      <div class="waveform-box" aria-hidden="true">
        {#each example.peaks as peak}
          <span class="wave-bar" style:height={Math.round(peak * 100) + '%'}></span>
        {/each}
      </div>

      <div class="telemetry-row">
        <div class="telemetry-item" data-profile="lossless">
          <span>QAA1 · PCM {example.stats.rawBytes.toLocaleString()} B → <strong>{example.stats.lossless.encodedBytes.toLocaleString()} B</strong></span>
          <span class="ratio-pill">{example.stats.lossless.ratio} · Δ=0</span>
        </div>
        <div class="telemetry-item" data-profile="vbr">
          <span>QAA1 · PCM {example.stats.rawBytes.toLocaleString()} B → <strong>{example.stats.vbr.encodedBytes.toLocaleString()} B</strong></span>
          <span class="ratio-pill">{example.stats.vbr.ratio} · Spatial</span>
        </div>
        <div class="telemetry-item" data-profile="bank">
          <span>QAAB ({example.stats.bank.trackCount}×) · {example.stats.bank.rawBytes.toLocaleString()} B → <strong>{example.stats.bank.encodedBytes.toLocaleString()} B</strong></span>
          <span class="ratio-pill">{example.stats.bank.ratio} · +{example.stats.bank.pointerBytes}B stub</span>
        </div>
      </div>

      <div class="preview-stage">
        <button type="button" class="decode-button" disabled>
          <Volume2 size={17} aria-hidden="true" />
          <span>{context.t('audio.decodeAction')}</span>
        </button>
      </div>

      <output aria-live="polite" data-decoded={context.t('audio.decoded')}>
        <span class="preview-static">{context.t('audio.staticPreview')}</span>
        <span class="preview-hint">{context.t('audio.clickHint')}</span><span class="preview-result"></span>
      </output>
    </div>
  </div>
</quaaudio-example>
