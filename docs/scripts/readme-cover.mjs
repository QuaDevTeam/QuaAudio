// Typeset the README cover with the same fūrin emblem, font and palette as the site.
import { readFile, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

const assets = new URL('../../assets/brand/', import.meta.url);
await mkdir(assets, { recursive: true });
const furin = await readFile(new URL('../static/brand/furin.webp', import.meta.url), 'base64');
const font = await readFile(new URL(import.meta.resolve('@fontsource-variable/nunito/files/nunito-latin-wght-normal.woff2')), 'base64');
const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1100, height: 310 }, deviceScaleFactor: 1.5 });
  await page.setContent(`<!doctype html><html><head><style>
    @font-face { font-family: Nunito; src: url(data:font/woff2;base64,${font}); font-weight: 200 1000; }
    * { box-sizing: border-box; }
    body { margin: 0; --paper: #f7fbfc; --ink: #1e2d36; --teal: #176678; --grid: #d7e5ea; --sheet: #f6ead9; --edge: #dcc3a1; }
    body.dark { --paper: #192229; --ink: #e8f3f7; --teal: #74d2e5; --grid: #2c3d49; --sheet: #353028; --edge: #584c3c; }
    main { height: 310px; overflow: hidden; position: relative; isolation: isolate; background-color: var(--paper);
      background-image: linear-gradient(90deg, var(--paper) 30%, transparent 72%),
      linear-gradient(var(--grid) 1px, transparent 1px), linear-gradient(90deg, var(--grid) 1px, transparent 1px);
      background-size: auto, 26px 26px, 26px 26px; padding: 56px 82px; color: var(--ink); font: 700 22px Nunito, sans-serif; }
    h1 { margin: 0; font-size: 112px; letter-spacing: -.075em; line-height: 1.07; font-weight: 900; }
    h1 span { color: var(--teal); } p { margin: 16px 0 0 6px; letter-spacing: .065em; }
    .sheet { position: absolute; width: 265px; height: 265px; right: 102px; top: 20px; transform: rotate(12deg);
      border-radius: 22px; background: var(--sheet); border: 1px solid var(--edge); }
    img { position: absolute; height: 274px; width: 274px; top: 16px; right: 98px; }
  </style></head><body><main><h1>Qua<span>Audio</span></h1><p>IntMDCT · Spatial VBR · Solid .qaab</p><div class="sheet"></div>
    <img alt="" src="data:image/webp;base64,${furin}"></main></body></html>`);
  await page.evaluate(async () => {
    await document.fonts.ready;
    await document.images[0].decode();
  });
  for (const mode of ['light', 'dark']) {
    await page.evaluate(mode => { document.body.className = mode; }, mode);
    await page.screenshot({ path: fileURLToPath(new URL(`readme-${mode}.png`, assets)) });
  }
} finally {
  await browser.close();
}
