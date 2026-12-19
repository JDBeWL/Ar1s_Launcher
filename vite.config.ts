import { defineConfig } from 'vite';
import type { Plugin } from 'vite';
import vue from '@vitejs/plugin-vue';
import vuetify from 'vite-plugin-vuetify';
import * as path from 'path';
import { existsSync, readFileSync, readdirSync, mkdirSync, writeFileSync } from 'fs';
import subsetFont from 'subset-font';

const host = process.env.TAURI_DEV_HOST;

const pkgVersion = JSON.parse(readFileSync(path.resolve(import.meta.dirname, 'package.json'), 'utf-8')).version;

/**
 * 根据项目和 Vuetify 实际引用的图标生成 MDI 样式和字体子集。
 * 组件的默认图标可能仅出现在依赖包中，因此也需扫描 Vuetify 别名和组件源码。
 */
function mdiUsedIconsOnly(): Plugin {
  let allowed: Set<string> | null = null;

  /** 合并图标集中的别名与组件内直接引用的图标名。 */
  function collectVuetifyIcons(): Set<string> {
    const names = new Set<string>();
    const libRoot = path.resolve(import.meta.dirname, 'node_modules/vuetify/lib');
    if (!existsSync(libRoot)) return names;

    const iconset = path.join(libRoot, 'iconsets/mdi.js');
    if (existsSync(iconset)) {
      const source = readFileSync(iconset, 'utf-8');
      for (const match of source.matchAll(/'mdi-[a-z0-9-]+'/g)) {
        names.add(match[0].slice(1, -1));
      }
    }

    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (entry.name !== 'iconsets') walk(full);
        } else if (entry.name.endsWith('.js')) {
          const source = readFileSync(full, 'utf-8');
          for (const match of source.matchAll(/'mdi-[a-z0-9-]+'/g)) {
            names.add(match[0].slice(1, -1));
          }
        }
      }
    };
    walk(libRoot);

    return names;
  }

  function collectProjectIcons(): Set<string> {
    const names = new Set<string>();
    const srcRoot = path.resolve(import.meta.dirname, 'src');
    if (!existsSync(srcRoot)) return names;

    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          walk(full);
        } else if (/\.(vue|ts|css|html)$/.test(entry.name)) {
          const source = readFileSync(full, 'utf-8');
          for (const match of source.matchAll(/\bmdi-[a-z0-9-]+\b/g)) {
            names.add(match[0]);
          }
        }
      }
    };
    walk(srcRoot);

    return names;
  }

  return {
    name: 'mdi-used-icons-only',
    apply: 'build',
    enforce: 'pre',
    async transform(code, id) {
      if (!id.includes('materialdesignicons.css')) return null;
      // 仅处理同时包含字体声明和图标规则的样式表。
      if (!code.includes('@font-face') || !code.includes('::before')) return null;

      if (allowed === null) {
        allowed = new Set([...collectVuetifyIcons(), ...collectProjectIcons()]);
        // mdi-set 是类名而非图标，字体定义本身也可能被别处引用
        allowed.add('mdi-set');
      }

      const kept = code.replace(/\.mdi-([a-z0-9-]+)::before\s*\{\s*content\s*:[^}]*\}/g, (rule, name: string) =>
        allowed!.has(`mdi-${name}`) ? rule : '',
      );

      const before = (code.match(/\.mdi-[a-z0-9-]+::before\s*\{\s*content/g) ?? []).length;
      const after = (kept.match(/\.mdi-[a-z0-9-]+::before\s*\{\s*content/g) ?? []).length;

      // 未找到可裁剪规则时保留原始 CSS，便于检查上游样式格式是否发生变化。
      if (before > 0 && after === before) {
        this.warn('MDI 图标规则未匹配到任何可裁剪项，保持原样');
        return null;
      }

      // 每条保留的图标规则都应能解析出对应码点，缺失时回退到完整字体。
      const glyphs = Array.from(kept.matchAll(/content\s*:\s*["']\\([0-9a-f]{1,6})["']/gi), (match) =>
        String.fromCodePoint(parseInt(match[1], 16)),
      );
      if (!after || glyphs.length !== after) {
        this.warn('MDI 字体码点与图标规则数量不符，保留完整字体');
        return null;
      }

      const original = readFileSync(path.resolve(path.dirname(id), '../fonts/materialdesignicons-webfont.ttf'));
      const font = await subsetFont(original, glyphs.join(''), { targetFormat: 'woff2' });

      // 让 Vite 接管文件哈希和资源路径，不改动依赖包中的原始字体。
      const cache = path.resolve(import.meta.dirname, 'node_modules/.tmp');
      mkdirSync(cache, { recursive: true });
      writeFileSync(path.join(cache, 'materialdesignicons-subset.woff2'), font);
      return kept.replace(
        /@font-face\s*\{[^}]*\}/,
        `@font-face {
        font-family: "Material Design Icons";
        src: url("/node_modules/.tmp/materialdesignicons-subset.woff2") format("woff2");
        font-weight: normal;
        font-style: normal;
      }`,
      );
    },
  };
}

export default defineConfig(async () => ({
  plugins: [mdiUsedIconsOnly(), vue(), vuetify({ autoImport: true })],
  define: {
    __APP_VERSION__: JSON.stringify(pkgVersion),
  },
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, './src'),
    },
  },

  test: {
    globals: true,
    environment: 'node',
    include: ['src/**/*.{test,spec}.{ts,tsx}', 'scripts/**/*.test.mjs'],
    setupFiles: ['./src/test/setup.ts'],
    // Vuetify 组件入口导入了 CSS，需要由 Vite 转换后再交给测试环境加载。
    server: {
      deps: {
        inline: ['vuetify'],
      },
    },
  },

  build: {
    target: 'es2024',
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            { name: 'vuetify', test: /node_modules[\\/]vuetify[\\/]/ },
            { name: 'vue-runtime', test: /node_modules[\\/](?:@vue|vue|vue-router|pinia)[\\/]/ },
          ],
        },
      },
    },
  },
  clearScreen: false,
  // Tauri 要求固定端口，端口被占用时必须直接失败
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // Rust 源码由 Tauri 构建，排除其变更以避免前端重复刷新。
      ignored: ['**/src-tauri/**'],
    },
  },
}));
