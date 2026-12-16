import { argbFromHex, Hct, hexFromArgb, TonalPalette } from '@material/material-color-utilities';

export type ThemeTokens = Record<string, string>;

export interface ThemePalette {
  light: ThemeTokens;
  dark: ThemeTokens;
}

export interface ThemePreset {
  /** 主题名后缀，与存储值一致：`light-${id}` / `dark-${id}` */
  id: string;
  /** 种子色：既决定色相，也决定整体饱和度（灰种子出灰配色） */
  seed: string;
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

/** 用 Monet 的 HCT 色调板生成深浅两套配色。Tonal Spot 的五种彩度按比例降低，保留岩灰和石墨的低彩度。 */
export function buildTheme(seed: string): ThemePalette {
  if (!/^#[0-9a-f]{6}$/i.test(seed)) throw new Error('Invalid theme seed: ' + seed);
  const { hue, chroma } = Hct.fromInt(argbFromHex(seed));
  const scale = Math.min(1, chroma / 36);
  function role(targetChroma: number, offset = 0) {
    const palette = TonalPalette.fromHueAndChroma((hue + offset) % 360, targetChroma * scale);
    return (tone: number) => hexFromArgb(palette.tone(tone)).toUpperCase();
  }
  const primary = role(36);
  const secondary = role(16);
  const tertiary = role(24, 60);
  const neutral = role(6);
  const neutralVariant = role(8);

  return {
    light: {
      primary: primary(40),
      'on-primary': primary(100),
      'primary-container': primary(90),
      'on-primary-container': primary(10),

      secondary: secondary(40),
      'on-secondary': secondary(100),
      'secondary-container': secondary(90),
      'on-secondary-container': secondary(10),

      tertiary: tertiary(40),
      'on-tertiary': tertiary(100),
      'tertiary-container': tertiary(90),
      'on-tertiary-container': tertiary(10),

      ...SHARED.light,

      background: neutral(98),
      'on-background': neutral(10),
      surface: neutral(98),
      'on-surface': neutral(10),
      'surface-variant': neutralVariant(90),
      'on-surface-variant': neutralVariant(30),
      'surface-container': neutral(94),
      'surface-container-high': neutral(92),
      'surface-container-highest': neutral(90),
      'surface-container-low': neutral(96),
      'surface-container-lowest': neutral(100),
      outline: neutralVariant(50),
      'outline-variant': neutralVariant(80),
    },
    dark: {
      primary: primary(80),
      'on-primary': primary(20),
      'primary-container': primary(30),
      'on-primary-container': primary(90),

      secondary: secondary(80),
      'on-secondary': secondary(20),
      'secondary-container': secondary(30),
      'on-secondary-container': secondary(90),

      tertiary: tertiary(80),
      'on-tertiary': tertiary(20),
      'tertiary-container': tertiary(30),
      'on-tertiary-container': tertiary(90),

      ...SHARED.dark,

      background: neutral(6),
      'on-background': neutral(90),
      surface: neutral(6),
      'on-surface': neutral(90),
      'surface-variant': neutralVariant(30),
      'on-surface-variant': neutralVariant(80),
      'surface-container': neutral(12),
      'surface-container-high': neutral(17),
      'surface-container-highest': neutral(22),
      'surface-container-low': neutral(10),
      'surface-container-lowest': neutral(4),
      outline: neutralVariant(60),
      'outline-variant': neutralVariant(30),
    },
  };
}
