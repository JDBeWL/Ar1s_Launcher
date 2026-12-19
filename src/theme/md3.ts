/**
 * Material Design 3 主题色生成
 * 按种子色和配色方案推导明暗主题，在 sRGB 色域内调整彩度并保留目标色调。
 */
import { contrastWCAG21, HCT, Lab_D65, sRGB } from 'colorjs.io/fn';

export type ThemeTokens = Record<string, string>;

export interface ThemePalette {
  light: ThemeTokens;
  dark: ThemeTokens;
}

export interface ThemePreset {
  /** 存储在 themePalette 的预设名 */
  id: string;
  /** 用于推导色相和彩度的种子色。中性灰种子生成灰阶配色。 */
  seed: string;
}

// 每个角色由 [彩度, 相对于种子色的色相偏移] 定义。默认值保持 Tonal Spot。
const SCHEMES = {
  tonal: [
    [36, 0],
    [16, 0],
    [24, 60],
  ],
  vibrant: [
    [72, 0],
    [32, 18],
    [48, 55],
  ],
  analogous: [
    [44, 0],
    [32, -35],
    [36, 35],
  ],
  complementary: [
    [44, 0],
    [24, 0],
    [44, 180],
  ],
  triadic: [
    [44, 0],
    [32, 120],
    [40, 240],
  ],
} as const;
export type ThemeScheme = keyof typeof SCHEMES;
export const THEME_SCHEMES = Object.keys(SCHEMES) as ThemeScheme[];
export const CONTRAST_LEVELS = ['soft', 'standard', 'high'] as const;
export type ContrastLevel = (typeof CONTRAST_LEVELS)[number];
export interface ThemeOptions {
  scheme: ThemeScheme;
  saturation: number;
  contrast: ContrastLevel;
}

export function isHexColor(value: unknown): value is string {
  return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value);
}

function rgbColor(hex: string) {
  const channel = (start: number) => Number.parseInt(hex.slice(start, start + 2), 16) / 255;
  return { space: sRGB, coords: [channel(1), channel(3), channel(5)] as [number, number, number] };
}

export function contrastRatio(a: string, b: string) {
  return contrastWCAG21(rgbColor(a), rgbColor(b));
}

/** 深/浅色共用的语义色，与主题色无关 */
const SHARED = {
  light: {
    error: '#B3261E',
    'on-error': '#FFFFFF',
    'error-container': '#F9DEDC',
    'on-error-container': '#410E0B',
    info: '#006496',
    success: '#2E7D32',
    warning: '#904D00',
  },
  dark: {
    error: '#F2B8B5',
    'on-error': '#601410',
    'error-container': '#8C1D18',
    'on-error-container': '#F9DEDC',
    info: '#29B6F6',
    success: '#66BB6A',
    warning: '#FFA726',
  },
} as const;

// HCT 的部分色调超出 sRGB 色域。固定色相和明度，仅在越界时降低彩度。
function toneHex(hue: number, chroma: number, tone: number) {
  if (tone === 100) return '#FFFFFF';
  // CAM16 的零彩度略偏暖，完全去色时用同明度的中性灰。
  const rgbAt = (c: number) => (c === 0 ? sRGB.from(Lab_D65, [tone, 0, 0]) : sRGB.from(HCT, [hue, c, tone]));
  let rgb = rgbAt(chroma);
  if (!sRGB.inGamut(rgb, { epsilon: 0 })) {
    let low = 0,
      high = chroma;
    rgb = rgbAt(0);
    for (let step = 0; step < 12; step++) {
      const mid = (low + high) / 2;
      const candidate = rgbAt(mid);
      if (sRGB.inGamut(candidate, { epsilon: 0 })) {
        low = mid;
        rgb = candidate;
      } else high = mid;
    }
  }
  return (
    '#' +
    rgb
      .map((value) =>
        Math.round(Math.max(0, Math.min(1, value ?? 0)) * 255)
          .toString(16)
          .padStart(2, '0'),
      )
      .join('')
      .toUpperCase()
  );
}

// HCT 的 tone 是 L*，固定它即可在调整色相、彩度时保持相对亮度。
// 柔和档仍保证主色在 surface-container-highest 上达到 4.5:1，增强档达到 7:1。
const TONES = {
  soft: {
    light: { accent: 42, onAccent: 98, container: 93, text: 21, muted: 39, outline: 54, border: 84 },
    dark: { accent: 74, onAccent: 27, container: 26, text: 82, muted: 74, outline: 56, border: 26 },
  },
  standard: {
    light: { accent: 40, onAccent: 100, container: 90, text: 10, muted: 30, outline: 50, border: 80 },
    dark: { accent: 80, onAccent: 20, container: 30, text: 90, muted: 80, outline: 60, border: 30 },
  },
  high: {
    light: { accent: 28, onAccent: 100, container: 82, text: 0, muted: 15, outline: 34, border: 54 },
    dark: { accent: 92, onAccent: 5, container: 36, text: 100, muted: 94, outline: 78, border: 56 },
  },
};

function createRoles(
  seed: string,
  { scheme = 'tonal', saturation = 100, contrast = 'standard' }: Partial<ThemeOptions>,
) {
  if (!isHexColor(seed)) throw new Error('Invalid theme seed: ' + seed);
  const rgb = rgbColor(seed).coords;
  const [hue, chroma] = HCT.from(sRGB, rgb);
  const gray = rgb[0] === rgb[1] && rgb[1] === rgb[2];
  const intensity = Number.isFinite(saturation) ? Math.max(0, Math.min(200, saturation)) / 100 : 1;
  // 低彩度种子按比例减弱各角色的彩度，达到阈值后保留方案预设的比例。
  const scale = gray ? 0 : Math.min(1, (chroma ?? 0) / 36) * intensity;
  function role([targetChroma, offset]: readonly [number, number]) {
    return (tone: number) => toneHex(((hue ?? 0) + offset + 360) % 360, targetChroma * scale, tone);
  }
  return {
    accents: SCHEMES[scheme].map(role),
    neutral: role([6, 0]),
    neutralVariant: role([8, 0]),
    tones: TONES[contrast],
  };
}

export function previewAccents(seed: string, options: Partial<ThemeOptions>, mode: keyof ThemePalette) {
  const { accents, tones } = createRoles(seed, options);
  return accents.map((role) => role(tones[mode].accent));
}

export function buildTheme(seed: string, options: Partial<ThemeOptions> = {}): ThemePalette {
  const { accents, neutral, neutralVariant, tones } = createRoles(seed, options);
  function accentTokens(mode: keyof ThemePalette) {
    const tokens: ThemeTokens = {};
    const { accent, onAccent, container, text } = tones[mode];
    ['primary', 'secondary', 'tertiary'].forEach((name, index) => {
      const role = accents[index];
      tokens[name] = role(accent);
      tokens[`on-${name}`] = role(onAccent);
      tokens[`${name}-container`] = role(container);
      tokens[`on-${name}-container`] = role(text);
    });
    return tokens;
  }

  return {
    light: {
      ...accentTokens('light'),
      ...SHARED.light,

      background: neutral(98),
      'on-background': neutral(tones.light.text),
      surface: neutral(98),
      'on-surface': neutral(tones.light.text),
      'surface-variant': neutralVariant(90),
      'on-surface-variant': neutralVariant(tones.light.muted),
      'surface-container': neutral(94),
      'surface-container-high': neutral(92),
      'surface-container-highest': neutral(90),
      'surface-container-low': neutral(96),
      'surface-container-lowest': neutral(100),
      outline: neutralVariant(tones.light.outline),
      'outline-variant': neutralVariant(tones.light.border),
    },
    dark: {
      ...accentTokens('dark'),
      ...SHARED.dark,

      background: neutral(6),
      'on-background': neutral(tones.dark.text),
      surface: neutral(6),
      'on-surface': neutral(tones.dark.text),
      'surface-variant': neutralVariant(30),
      'on-surface-variant': neutralVariant(tones.dark.muted),
      'surface-container': neutral(12),
      'surface-container-high': neutral(17),
      'surface-container-highest': neutral(22),
      'surface-container-low': neutral(10),
      'surface-container-lowest': neutral(4),
      outline: neutralVariant(tones.dark.outline),
      'outline-variant': neutralVariant(tones.dark.border),
    },
  };
}
