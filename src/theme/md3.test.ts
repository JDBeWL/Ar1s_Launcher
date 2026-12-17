/** MD3 取色测试 / 校验 tone 推导、令牌集合完整性和配色对比度 */
import { describe, expect, it } from 'vitest';
import { argbFromHex, Hct, hexFromArgb, SchemeTonalSpot } from '@material/material-color-utilities';
import { buildTheme, CONTRAST_LEVELS, contrastRatio, previewAccents, THEME_SCHEMES } from './md3';
import { DEFAULT_THEME_PRESET, THEME_PRESET_IDS, THEME_PRESETS } from './presets';

/** 全部令牌：新增配色必须一次给全，缺一个 Vuetify 就会静默回退成默认色 */
const EXPECTED_TOKENS = [
  'primary',
  'on-primary',
  'primary-container',
  'on-primary-container',
  'secondary',
  'on-secondary',
  'secondary-container',
  'on-secondary-container',
  'tertiary',
  'on-tertiary',
  'tertiary-container',
  'on-tertiary-container',
  'error',
  'on-error',
  'error-container',
  'on-error-container',
  'background',
  'on-background',
  'surface',
  'on-surface',
  'surface-variant',
  'on-surface-variant',
  'surface-container',
  'surface-container-high',
  'surface-container-highest',
  'surface-container-low',
  'surface-container-lowest',
  'outline',
  'outline-variant',
  'info',
  'success',
  'warning',
].sort();

function channels(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.slice(1), 16);
  return [(value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff];
}

function luminance(hex: string): number {
  const [r, g, b] = channels(hex).map((channel) => {
    const v = channel / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

function channelDistance(a: string, b: string): number {
  const [ar, ag, ab] = channels(a);
  const [br, bg, bb] = channels(b);
  return Math.max(Math.abs(ar - br), Math.abs(ag - bg), Math.abs(ab - bb));
}

describe('MD3 配色推导', () => {
  it('预设 id 唯一，默认值在白名单里', () => {
    expect(THEME_PRESET_IDS.size).toBe(THEME_PRESETS.length);
    expect(THEME_PRESET_IDS.has(DEFAULT_THEME_PRESET)).toBe(true);
    expect(THEME_PRESET_IDS.size).toBeGreaterThanOrEqual(10);
  });

  it('每套配色都给全了令牌，且都是合法的十六进制', () => {
    for (const preset of THEME_PRESETS) {
      const palette = buildTheme(preset.seed);
      for (const mode of ['light', 'dark'] as const) {
        expect(Object.keys(palette[mode]).sort(), `${preset.id}/${mode}`).toEqual(EXPECTED_TOKENS);
        for (const [token, value] of Object.entries(palette[mode])) {
          expect(value, `${preset.id}/${mode}/${token}`).toMatch(/^#[0-9A-F]{6}$/);
        }
      }
    }
  });

  it('彩色种子与 Tonal Spot 的主色、次色和第三色一致', () => {
    for (const seed of ['#6951D1', '#0B57D0', '#9A4050']) {
      const palette = buildTheme(seed);
      for (const mode of ['light', 'dark'] as const) {
        const scheme = new SchemeTonalSpot(Hct.fromInt(argbFromHex(seed)), mode === 'dark', 0);
        for (const role of ['primary', 'secondary', 'tertiary', 'surface'] as const)
          expect(palette[mode][role]).toBe(hexFromArgb(scheme[role]).toUpperCase());
      }
    }
  });

  it('主色容器与手工调校值同量级', () => {
    // 浅色容器是手调过的，取色规则改动不该把它们带偏
    expect(channelDistance(buildTheme('#6750A4').light['primary-container'], '#EADDFF')).toBeLessThanOrEqual(6);
    expect(channelDistance(buildTheme('#9A4050').light['primary-container'], '#FFD9DE')).toBeLessThanOrEqual(6);
  });

  it('所有预设、深浅两套都满足对比度', () => {
    for (const preset of THEME_PRESETS) {
      const palette = buildTheme(preset.seed);

      for (const mode of ['light', 'dark'] as const) {
        const c = palette[mode];
        const pairs: [string, string, string, number][] = [
          ['on-primary', c['on-primary'], c.primary, 4.5],
          ['on-primary-container', c['on-primary-container'], c['primary-container'], 4.5],
          ['on-secondary', c['on-secondary'], c.secondary, 4.5],
          ['on-secondary-container', c['on-secondary-container'], c['secondary-container'], 4.5],
          ['on-tertiary', c['on-tertiary'], c.tertiary, 4.5],
          ['on-tertiary-container', c['on-tertiary-container'], c['tertiary-container'], 4.5],
          ['on-surface', c['on-surface'], c.surface, 7],
          ['on-surface-variant', c['on-surface-variant'], c['surface-container'], 4.5],
          ['on-surface-variant-high', c['on-surface-variant'], c['surface-container-high'], 4.5],
          ['on-surface-highest', c['on-surface'], c['surface-container-highest'], 7],
          ['primary-on-container', c.primary, c['surface-container'], 4.5],
          ['outline', c.outline, c.surface, 3],
          ['primary-on-surface', c.primary, c.surface, 4.5],
        ];

        for (const [name, fg, bg, min] of pairs) {
          expect(contrast(fg, bg), `${preset.id}/${mode}/${name}`).toBeGreaterThanOrEqual(min);
        }
      }
    }
  });

  it('浅色模式的表面比主色浅，深色模式反过来', () => {
    for (const preset of THEME_PRESETS) {
      const { light, dark } = buildTheme(preset.seed);
      expect(luminance(light.surface)).toBeGreaterThan(luminance(light.primary));
      expect(luminance(dark.surface)).toBeLessThan(luminance(dark.primary));
    }
  });

  it('降低高彩度种子的彩度，同时保留石墨的灰调', () => {
    const chroma = (seed: string) => Hct.fromInt(argbFromHex(buildTheme(seed).light.primary)).chroma;
    expect(chroma('#44464F')).toBeLessThan(12);
    expect(chroma('#0B57D0')).toBeGreaterThan(34);
    expect(chroma('#0B57D0')).toBeLessThan(38);
  });

  it('容器层级在深浅模式下按相反的亮度顺序排列', () => {
    for (const { seed } of THEME_PRESETS) {
      const { light, dark } = buildTheme(seed);
      const levels = [
        'surface-container-lowest',
        'surface',
        'surface-container-low',
        'surface-container',
        'surface-container-high',
        'surface-container-highest',
      ];
      for (let i = 1; i < levels.length; i++) {
        expect(luminance(light[levels[i]])).toBeLessThan(luminance(light[levels[i - 1]]));
        expect(luminance(dark[levels[i]])).toBeGreaterThan(luminance(dark[levels[i - 1]]));
      }
    }
  });

  it('同一种子结果稳定，不同种子主色不同', () => {
    expect(buildTheme('#0B57D0')).toEqual(buildTheme('#0B57D0'));
    const primaries = new Set(THEME_PRESETS.map((preset) => buildTheme(preset.seed).light.primary));
    expect(primaries.size).toBe(THEME_PRESETS.length);
  });

  it.each(['#000000', '#FFFFFF', '#FFFF00', '#00FF00', '#0000FF'])(
    '无色相和高彩度种子 %s 生成有效的 sRGB 颜色',
    (seed) => {
      const { light, dark } = buildTheme(seed);
      for (const palette of [light, dark]) {
        for (const color of Object.values(palette)) expect(color).toMatch(/^#[0-9A-F]{6}$/);
        expect(contrast(palette['on-primary'], palette.primary)).toBeGreaterThanOrEqual(4.5);
      }
    },
  );
  it('拒绝格式错误的种子色', () => {
    expect(() => buildTheme('#fff')).toThrow('Invalid theme seed');
    expect(() => buildTheme('#ZZ1234')).toThrow('Invalid theme seed');
  });

  it('饱和度为零及无色种子都生成中性灰，不改变告警色', () => {
    const base = buildTheme('#6951D1');
    const muted = buildTheme('#6951D1', { saturation: 0 });
    expect(muted).toEqual(buildTheme('#777777', { scheme: 'vibrant', saturation: 200 }));
    for (const mode of ['dark', 'light'] as const) {
      for (const token of ['primary', 'secondary', 'tertiary-container', 'surface', 'outline']) {
        expect(new Set(channels(muted[mode][token])).size).toBe(1);
      }
      expect(muted[mode].warning).toBe(base[mode].warning);
      expect(muted[mode].error).toBe(base[mode].error);
    }
    const chroma = (saturation: number) =>
      Hct.fromInt(argbFromHex(buildTheme('#6951D1', { saturation }).light.primary)).chroma;
    expect(chroma(50)).toBeLessThan(chroma(100));
    expect(chroma(100)).toBeLessThan(chroma(150));
  });

  it('风格预览等于实际主题的三种强调色', () => {
    const previews = THEME_SCHEMES.map((scheme) => {
      const options = { scheme, saturation: 115, contrast: 'high' } as const;
      const { dark } = buildTheme('#0B57D0', options);
      const accents = previewAccents('#0B57D0', options, 'dark');
      expect(accents).toEqual([dark.primary, dark.secondary, dark.tertiary]);
      return accents.join();
    });
    expect(new Set(previews).size).toBe(THEME_SCHEMES.length);
  });

  it.each(THEME_SCHEMES)('%s 在不同彩度、对比度和明暗模式下保留文字对比度', (scheme) => {
    for (const seed of ['#FF0000', '#FFFF00', '#00FF00', '#0000FF', '#00FFFF', '#FA10C0', '#000000', '#FFFFFF']) {
      for (const saturation of [0, 100, 200]) {
        const palettes = CONTRAST_LEVELS.map((level) => buildTheme(seed, { scheme, saturation, contrast: level }));
        for (const mode of ['light', 'dark'] as const) {
          let previous = 0;
          palettes.forEach((palette, i) => {
            const c = palette[mode];
            const min = CONTRAST_LEVELS[i] === 'high' ? 7 : 4.5;
            const ratio = contrastRatio(c.primary, c.surface);
            expect(ratio).toBeGreaterThan(previous);
            previous = ratio;
            for (const name of ['primary', 'secondary', 'tertiary']) {
              expect(contrast(c[name], c['surface-container-highest'])).toBeGreaterThanOrEqual(min);
              expect(contrast(c[name], c[`on-${name}`])).toBeGreaterThanOrEqual(min);
              expect(contrast(c[`${name}-container`], c[`on-${name}-container`])).toBeGreaterThanOrEqual(min);
            }
            expect(contrast(c['on-surface'], c['surface-container-highest'])).toBeGreaterThanOrEqual(7);
            expect(contrast(c['on-surface-variant'], c['surface-variant'])).toBeGreaterThanOrEqual(min);
            expect(contrast(c.outline, c.surface)).toBeGreaterThanOrEqual(3);
          });
        }
      }
    }
  });
});
