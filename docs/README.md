# QuaAudio documentation

The Chinese and English site uses svedocs 0.4.0 and SvelteKit static output. Install the library and the independent docs workspace from the QuaAudio checkout using Node.js 20+ (tested on 26.12), pnpm 12.3.4, and a Rust toolchain with Cargo.

```sh
pnpm install --frozen-lockfile
pnpm --dir docs install --frozen-lockfile
pnpm --dir docs dev
```

`pnpm --dir docs check` runs `prepare-example.mjs` (validating TypeScript syntax, verifying bit-exact native Rust CLI vs. WASM byte parity, building `.qaab` and `.qaa` sample payloads, and bundling `preview.js`), then runs `svelte-check` and `svedocs check --translations --strict`. `pnpm --dir docs build` prerenders into `docs/build` and prepares `docs/build/404.html`. Keep paired Markdown files synchronized in `content/docs` and `content/docs/en`.

## Deployment

```sh
pnpm --dir docs run deploy
```

Wrangler publishes static assets to the `quaaudio-docs` Worker on the custom domain `audio.quaengine.com`. Only fingerprinted SvelteKit files under `/_app/immutable/*` receive immutable cache headers, and missing routes return `404.html` with HTTP 404.

Install test browsers with `pnpm --dir docs exec playwright install chromium webkit`. Run `DOCS_TEST_URL=https://audio.quaengine.com pnpm --dir docs test:smoke` to verify every prerendered page, delayed-script WebKit progressive upgrade, live WASM decoding across all three encoding modes, scoped search, locale switching, mobile drawer layout, and HTTP responses. For local testing, run `pnpm --dir docs exec wrangler dev --port 4377` and run `pnpm --dir docs test:smoke`.

## Brand

The transparent master is [quaaudio.png](static/brand/quaaudio.png). The site uses [a WebP hero](static/brand/furin.webp) and [a small PNG](static/brand/favicon.png). The GitHub README uses light and dark covers typeset with Nunito. Regenerate them after installing docs dependencies and Chromium with `node docs/scripts/readme-cover.mjs`.

The original mark was generated with the built-in ImageGen tool. [Design prompt](../assets/brand/prompt.txt)
