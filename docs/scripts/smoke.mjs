// Exercise the prerendered site through Workers Assets, locally or on its custom domain.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';

const origin = new URL(process.env.DOCS_TEST_URL ?? 'http://127.0.0.1:4377');
const production = 'https://audio.quaengine.com';
const captures = new URL('../.generated/qa/', import.meta.url);
await mkdir(captures, { recursive: true });
const browser = await chromium.launch();
const errors = [];
const capture = (page, name) => page.screenshot({ path: fileURLToPath(new URL(name + '.png', captures)) });
const visit = async (page, pathname) => {
  const response = await page.goto(new URL(pathname, origin).href, { waitUntil: 'networkidle' });
  assert.equal(response.status(), 200, pathname);
  await page.locator('h1').waitFor();
};

async function checkSource(page, langLabel) {
  const code = page.locator('.source-code:visible');
  assert.equal(await page.getByRole('radio', { name: langLabel, exact: true }).isChecked(), true);
  assert.equal(await code.count(), 1);
  assert.ok((await code.innerText()).includes(langLabel === 'TypeScript' ? 'encodePcmToQuaAudio' : 'QaaStreamDecoder::new'));
}

async function checkWebKitPreview() {
  const wk = await webkit.launch();
  try {
    for (const [path, mobile] of [['/', false], ['/en/', true]]) {
      const page = await wk.newPage({
        viewport: { width: mobile ? 390 : 1280, height: 844 },
        isMobile: mobile, hasTouch: mobile, colorScheme: mobile ? 'dark' : 'light',
      });
      page.on('pageerror', error => errors.push(error.message));
      const site = Promise.withResolvers();
      const preview = Promise.withResolvers();
      await page.route('**/_app/immutable/entry/*.js', async route => { await site.promise; await route.continue(); });
      await page.route('**/assets/preview.*.js', async route => { await preview.promise; await route.continue(); });
      const press = locator => mobile ? locator.tap() : locator.click();
      try {
        await page.goto(new URL(path, origin).href, { waitUntil: 'commit' });
        const button = page.locator('.preview-stage button');
        await button.waitFor();
        await page.locator('.source-code[data-language="rust"]').waitFor({ state: 'hidden' });
        assert.equal(await button.isDisabled(), true);
        assert.ok(await page.locator('.preview-static').isVisible());
        await checkSource(page, 'TypeScript');
        await press(page.getByRole('radio', { name: 'Rust', exact: true }));
        await checkSource(page, 'Rust');

        preview.resolve();
        await page.waitForFunction(() => {
          const btn = document.querySelector('.preview-stage button');
          return btn instanceof HTMLButtonElement && !btn.disabled;
        });
        await press(button);
        const output = page.locator('.preview-result');
        await page.waitForFunction(() => {
          const text = document.querySelector('.preview-result')?.textContent ?? '';
          return text.includes('#1');
        });
        assert.ok((await output.innerText()).includes('QAA1 Lossless'), await output.innerText());
        assert.equal(await page.locator('html[data-svedocs-route]').count(), 0);

        site.resolve();
        await page.locator('html[data-svedocs-route]').waitFor({ state: 'attached' });
        await checkSource(page, 'Rust');
        assert.ok((await output.innerText()).includes('#1'));

        await press(page.locator('.profile-switch label').nth(1));
        await press(button);
        await page.waitForFunction(() => {
          const text = document.querySelector('.preview-result')?.textContent ?? '';
          return text.includes('#2');
        });
        assert.ok((await output.innerText()).includes('QAA1 Spatial VBR'), await output.innerText());

        // Enter via a docs page, then return via brand link and verify custom element re-arms.
        await visit(page, mobile ? '/docs/en/rust/' : '/docs/rust/');
        await page.locator('.sd-topbar .sd-brand').click();
        await page.locator('.preview-stage button').waitFor();
        await page.waitForFunction(() => {
          const btn = document.querySelector('.preview-stage button');
          return btn instanceof HTMLButtonElement && !btn.disabled;
        });
        await press(page.locator('.profile-switch label').nth(2));
        await press(button);
        await page.waitForFunction(() => {
          const text = document.querySelector('.preview-result')?.textContent ?? '';
          return text.includes('#1');
        });
        assert.ok((await output.innerText()).includes('QAAB + QAAR'), await output.innerText());
      } finally {
        preview.resolve();
        site.resolve();
        await page.close();
      }
    }
  } finally {
    await wk.close();
  }
}

async function checkHomeFooter(page, lang) {
  const docs = lang === 'en' ? '/docs/en' : '/docs';
  const footer = page.getByRole('contentinfo');
  const links = footer.getByRole('navigation').getByRole('link');
  assert.deepEqual(
    await links.evaluateAll(items => items.map(a => a.pathname.replace(/\/$/, ''))),
    [docs, docs + '/codec', docs + '/formats'],
  );
  const contentBox = await page.locator('.specimen').boundingBox();
  const footerBox = await footer.boundingBox();
  assert.ok(Math.abs(footerBox.x - contentBox.x) < 1, 'Footer left edge matches specimen');
  assert.ok(Math.abs(footerBox.width - contentBox.width) < 1, 'Footer width matches specimen');
}

async function checkPageLayout(page, path, navbarByWidth) {
  const edges = selector => page.locator(selector).evaluate(el => {
    const { left, right } = el.getBoundingClientRect();
    return { left, right };
  });
  for (const width of [320, 768, 980, 981, 1440, 1920]) {
    await page.setViewportSize({ width, height: 900 });
    const label = `${path} at ${width}px`;
    const navbar = await edges('.sd-topbar');
    if (path === '/') navbarByWidth.set(width, navbar);
    assert.deepEqual(navbar, navbarByWidth.get(width), `Navbar moved on ${label}`);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), `Horizontal overflow on ${label}`);

    const docRegions = width <= 980
      ? [['.sd-mobile-toc'], ['.sd-doc-header'], ['.sd-prose'], ['.sd-doc-footer']]
      : [['.sd-sidebar', '.sd-toc']];
    const regions = path.startsWith('/docs/') ? docRegions : [['.hero'], ['.specimen'], ['.site-footer']];
    for (const [first, last = first] of regions) {
      const start = await edges(first);
      const end = first === last ? start : await edges(last);
      assert.ok(Math.abs(start.left - navbar.left) < 1, `${first} left edge on ${label}`);
      assert.ok(Math.abs(end.right - navbar.right) < 1, `${last} right edge on ${label}`);
    }
  }
}

try {
  await checkWebKitPreview();

  const api = await browser.newContext({ javaScriptEnabled: false });
  const staticPage = await api.newPage();
  const navbarByWidth = new Map();
  const docSlugs = ['', '/typescript', '/rust', '/quack', '/cli', '/codec', '/benchmarks', '/formats', '/api', '/api/typescript', '/api/rust'];
  for (const lang of ['zh', 'en']) {
    const prefix = lang === 'zh' ? '' : '/en';
    for (const path of [prefix + '/', ...docSlugs.map(p => '/docs' + prefix + p + '/')]) {
      await visit(staticPage, path);
      await checkPageLayout(staticPage, path, navbarByWidth);
      assert.equal(await staticPage.locator('html').getAttribute('lang'), lang === 'zh' ? 'zh-CN' : 'en');
      const canonical = await staticPage.locator('link[rel="canonical"]').getAttribute('href');
      assert.equal(canonical.replace(/\/$/, ''), production + path.replace(/\/$/, ''));
      assert.ok(await staticPage.locator('link[hreflang="en"]').count());
      assert.ok(await staticPage.locator('link[hreflang="zh-CN"]').count());
    }
  }
  for (const [path, status, content] of [
    ['/docs/rust/index.md', 200, 'QaaStreamDecoder'],
    ['/llms.txt', 200, 'QuaAudio'],
    ['/llms-full.txt', 200, 'SolidBankArchive'],
    ['/sitemap.xml', 200, production],
    ['/robots.txt', 200, 'Sitemap'],
    ['/does-not-exist/', 404, '404'],
  ]) {
    const response = await api.request.get(new URL(path, origin).href);
    assert.equal(response.status(), status, path);
    assert.ok((await response.text()).includes(content), path);
  }
  await api.close();

  for (const lang of ['zh', 'en']) {
    for (const mode of ['light', 'dark']) {
      const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 }, colorScheme: mode });
      const page = await ctx.newPage();
      page.on('pageerror', error => errors.push(error.message));
      await visit(page, lang === 'zh' ? '/' : '/en/');
      const previewBtn = page.locator('.preview-stage button');
      await previewBtn.waitFor();
      await page.waitForFunction(() => {
        const btn = document.querySelector('.preview-stage button');
        return btn instanceof HTMLButtonElement && !btn.disabled;
      });
      assert.equal(await page.locator('html').getAttribute('data-theme'), mode);
      assert.ok(await page.locator('.artboard img').evaluate(img => img.complete && img.naturalWidth > 0));
      await capture(page, `home-${lang}-${mode}`);
      await checkHomeFooter(page, lang);
      await page.getByRole('contentinfo').scrollIntoViewIfNeeded();
      await capture(page, `example-footer-${lang}-${mode}`);

      let activations = 0;
      const waitDecoded = async expectedFmt => {
        const target = `#${++activations}`;
        await page.waitForFunction(
          ({ t, fmt }) => {
            const text = document.querySelector('.preview-result')?.textContent ?? '';
            return text.includes(t) && text.includes(fmt);
          },
          { t: target, fmt: expectedFmt },
        );
      };

      for (const author of ['TypeScript', 'Rust']) {
        await page.getByRole('radio', { name: author, exact: true }).check();
        await checkSource(page, author);
      }

      // Exercise all three WASM codecs via pointer & keyboard
      await page.locator('.profile-switch label').nth(0).click();
      await previewBtn.click();
      await waitDecoded('QAA1 Lossless');

      await page.locator('.profile-switch label').nth(1).click();
      await previewBtn.focus();
      await page.keyboard.press('Enter');
      await waitDecoded('QAA1 Spatial VBR');

      await page.locator('.profile-switch label').nth(2).click();
      await previewBtn.focus();
      await page.keyboard.press('Space');
      await waitDecoded('QAAB + QAAR');

      await page.locator('.primary-action').click();
      await page.locator('.sd-prose').waitFor();
      await capture(page, `docs-${lang}-${mode}`);
      const anchor = page.locator('.sd-toc a[href*="#"]').last();
      await anchor.click();
      assert.ok(new URL(page.url()).hash);
      await page.locator('.sd-theme-toggle').click();
      await page.waitForFunction(expected => document.documentElement.dataset.theme === expected, mode === 'dark' ? 'light' : 'dark');
      await page.locator('.sd-scope-trigger').click();
      const scopeMenu = page.locator('.sd-scope-options');
      await scopeMenu.waitFor();
      assert.ok(await scopeMenu.evaluate(el => parseFloat(getComputedStyle(el).borderTopLeftRadius) >= 12));
      await page.getByRole('menuitemradio', { name: lang === 'zh' ? 'English' : '简体中文' }).click();
      await page.waitForURL(url => url.pathname.replace(/\/$/, '') === (lang === 'zh' ? '/docs/en/typescript' : '/docs/typescript'));
      await page.locator('.sd-search-trigger').click();
      await page.getByRole('combobox').fill('QaaStreamDecoder');
      const result = page.getByRole('option').first();
      await result.waitFor();
      const searchDialog = page.getByRole('dialog');
      await page.locator('.site-search-footer').waitFor();
      assert.ok(await searchDialog.evaluate(el => parseFloat(getComputedStyle(el).borderTopLeftRadius) >= 16));
      const mismatchedColors = await searchDialog.evaluate(dialog => {
        const search = getComputedStyle(dialog);
        const nav = getComputedStyle(document.querySelector('.sd-topbar'));
        return ['--sd-accent', '--sd-panel'].filter(token => search.getPropertyValue(token) !== nav.getPropertyValue(token));
      });
      assert.deepEqual(mismatchedColors, [], 'Search dialog uses the same palette as the navigation');
      const links = await searchDialog.getByRole('option').evaluateAll(options => options.map(option => option.getAttribute('href')));
      assert.ok(links.length > 0);
      for (const href of links) {
        assert.ok(href, 'Search result must link to a page');
        const target = new URL(href, origin);
        assert.equal(target.origin, origin.origin);
        // The translated index may link directly to /docs/en#section.
        assert.equal(/^\/(?:docs\/)?en(?:\/|$)/.test(target.pathname), lang === 'zh', `Unexpected search locale for ${href}`);
      }
      await result.click();
      await searchDialog.waitFor({ state: 'hidden' });
      await ctx.close();
    }
  }

  const mobile = await browser.newContext({ viewport: { width: 360, height: 800 }, isMobile: true, hasTouch: true, colorScheme: 'dark' });
  const page = await mobile.newPage();
  page.on('pageerror', error => errors.push(error.message));
  for (const path of ['/', '/en/', '/docs/typescript/', '/docs/en/rust/']) {
    await visit(page, path);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), path);
    await capture(page, 'mobile-' + (path.replaceAll('/', '-') || 'home'));
    if (path === '/' || path === '/en/') {
      const lang = path === '/' ? 'zh' : 'en';
      await checkHomeFooter(page, lang);
      await page.getByRole('contentinfo').scrollIntoViewIfNeeded();
      await capture(page, `mobile-example-footer-${lang}`);
    }
    const menu = page.locator('.sd-menu-button');
    await menu.click();
    await page.locator('.sd-topbar-menu.sd-open').waitFor();
    await menu.click();
    await page.locator('.sd-topbar-menu.sd-open').waitFor({ state: 'hidden' });
    await page.locator('.sd-topbar-menu[data-state="closed"]').waitFor({ state: 'attached' });
    if (path.startsWith('/docs/')) {
      const tocSummary = page.locator('.sd-mobile-toc summary');
      await tocSummary.click();
      await page.locator('.sd-mobile-toc[data-state="open"]').waitFor();
      await tocSummary.click();
      await page.locator('.sd-mobile-toc[data-state="closed"]').waitFor({ state: 'attached' });
      assert.equal(await page.locator('.sd-mobile-toc').evaluate(el => el.open), false);
    }
  }
  await mobile.close();
  assert.deepEqual(errors, []);
  console.log(`Verified WebKit progressive WASM startup, 24 prerendered pages at 6 viewport widths, all 3 WASM decoding profiles, light/dark themes, locales, scoped search, mobile navigation, Markdown, sitemap, and HTTP 404 on ${origin.origin}`);
} finally {
  await browser.close();
}
