import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { svedocsPreprocess, svedocsSvelteExtensions } from 'svedocs/svelte';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';
import { svedocs } from 'svedocs/vite';
import config from './svedocs.config.ts';

export default defineConfig({
  plugins: [
    svedocs({ config, theme: { components: { Footer: '#lib/Footer.svelte', SearchPopup: '#lib/SearchPopup.svelte' } } }),
    tailwindcss(),
    sveltekit({
      adapter: adapter(),
      extensions: svedocsSvelteExtensions,
      preprocess: [vitePreprocess(), svedocsPreprocess()],
      // Workers Assets can serve the same 404 at any depth.
      paths: { relative: false },
      prerender: { handleHttpError: 'fail' }
    })
  ]
});
