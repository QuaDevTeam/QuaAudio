<script lang="ts">
  import { ArrowRight, ArrowUpRight } from '@lucide/svelte';
  import { resolveLocalizedHref } from 'svedocs/theme/headless';
  import type { SvedocsThemeContext } from 'svedocs/theme/types';
  import Example from './Example.svelte';

  let { context }: { context: SvedocsThemeContext } = $props();
  const href = (path: string) => resolveLocalizedHref(path, context);
</script>

<div class="landing">
  <section class="hero" aria-labelledby="product">
    <div class="hero-copy">
      <h1 id="product">Qua<span>Audio</span></h1>
      <p class="headline">{context.t('audio.headline')}</p>
      <p class="intro">{context.t('audio.intro')}</p>
      <div class="actions">
        <a class="primary-action" href={href('/docs/typescript')}>{context.t('audio.tsStart')} <ArrowRight size={17} /></a>
        <a class="secondary-action" href={href('/docs/rust')}>{context.t('audio.rustStart')} <ArrowUpRight size={16} /></a>
      </div>
    </div>
    <div class="artboard">
      <div class="fold fold-back" aria-hidden="true"></div><div class="fold fold-front" aria-hidden="true"></div>
      <img src="/brand/furin.webp" width="736" height="736" alt={context.t('audio.furinAlt')} fetchpriority="high" />
    </div>
  </section>

  <section class="example-section" aria-labelledby="example-title">
    <h2 id="example-title">{context.t('audio.example')}</h2>
    <p>{context.t('audio.exampleIntro')}</p>
    <Example {context} />
  </section>
</div>
