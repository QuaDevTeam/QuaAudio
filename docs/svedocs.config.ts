import { defineConfig } from 'svedocs/config';
import { en, zh } from './src/lib/messages.ts';

export default defineConfig({
  site: {
    name: 'QuaAudio',
    title: 'QuaAudio',
    description: '面向 QuaEngine 的 Cleanroom 频谱无损与双耳空间感知 VBR 音频编解码器及双层固实音频包系统。',
    url: 'https://audio.quaengine.com',
  },
  content: { root: 'content' },
  build: { mode: 'static' },
  theme: {
    defaultMode: 'system',
    pageTransition: true,
    palette: { accent: '#176678', neutral: '#526773' },
    fonts: {
      sans: '"Nunito Variable", "PingFang SC", "Microsoft YaHei", sans-serif',
      display: '"Nunito Variable", "PingFang SC", sans-serif',
      mono: 'ui-monospace, "SFMono-Regular", Consolas, monospace',
    },
    radius: '14px',
    brand: { label: 'QuaAudio', href: '/', logo: '/brand/favicon.png', mark: false },
    nav: [
      { label: '文档', labelKey: 'nav.docs', href: '/docs' },
      { label: 'TypeScript', href: '/docs/typescript' },
      { label: 'Rust', href: '/docs/rust' },
      { label: 'Quack', labelKey: 'nav.quack', href: '/docs/quack' },
      { label: 'API 参考', labelKey: 'nav.api', href: '/docs/api' },
      { label: 'QuaEngine', href: 'https://quaengine.com', external: true },
    ],
    social: [{ label: 'GitHub', href: 'https://github.com/QuaDevTeam/QuaAudio', external: true }],
    footer: {
      text: 'QuaDevTeam · Apache-2.0',
      links: [
        { label: zh['audio.overview'], labelKey: 'audio.overview', href: '/docs' },
        { label: zh['audio.codec'], labelKey: 'audio.codec', href: '/docs/codec' },
        { label: zh['audio.formats'], labelKey: 'audio.formats', href: '/docs/formats' },
      ],
    },
    codeTheme: { light: 'github-light', dark: 'github-dark' },
    code: { copyButton: true, lineNumbers: false, wrap: false },
  },
  i18n: {
    defaultLocale: 'zh',
    locales: [
      { code: 'zh', label: '简体中文', hreflang: 'zh-CN', ogLocale: 'zh_CN' },
      { code: 'en', label: 'English', hreflang: 'en', ogLocale: 'en_US' },
    ],
    messages: { zh, en },
  },
  search: { enabled: true, provider: 'local', scope: 'current' },
  ai: false,
  seo: { ogImage: false, sitemap: true, robots: true, defaultAuthor: 'QuaDevTeam', defaultAuthorType: 'Organization' },
  checks: { assets: true, translations: true, externalLinks: false },
});
