/**
 * 多语言入口
 * 界面语言与游戏语言独立。首屏使用本地缓存或系统语言，配置加载后由语言状态同步。
 */
import { createI18n } from 'vue-i18n';
import zhCN from './locales/zh-CN';
import enUS from './locales/en-US';

export const SUPPORTED_LOCALES = ['zh-CN', 'en-US'] as const;
export type UiLocale = (typeof SUPPORTED_LOCALES)[number];

export const DEFAULT_LOCALE: UiLocale = 'zh-CN';

/** localStorage 里的键名，只当首屏缓存用，配置文件才是持久化来源 */
export const UI_LOCALE_STORAGE_KEY = 'uiLanguage';

const SUPPORTED_SET: ReadonlySet<string> = new Set(SUPPORTED_LOCALES);

export function isSupportedLocale(value: unknown): value is UiLocale {
  return typeof value === 'string' && SUPPORTED_SET.has(value);
}

/** 将区域、文字变体及下划线形式的语言标记映射到受支持的界面语言。 */
export function normalizeLocale(value: string | null | undefined): UiLocale | null {
  if (!value) return null;
  const lower = value.trim().toLowerCase().replace(/_/g, '-');
  if (lower === 'zh' || lower === 'zh-cn' || lower === 'zh-hans' || lower.startsWith('zh-')) return 'zh-CN';
  if (lower === 'en' || lower === 'en-us' || lower.startsWith('en-')) return 'en-US';
  return isSupportedLocale(value) ? value : null;
}

function systemLocale(): UiLocale | null {
  if (typeof navigator === 'undefined') return null;
  const languages = navigator.languages ?? (navigator.language ? [navigator.language] : []);
  for (const language of languages) {
    const normalized = normalizeLocale(language);
    if (normalized) return normalized;
  }
  return null;
}

export function getStoredLocale(): UiLocale | null {
  if (typeof localStorage === 'undefined') return null;
  try {
    return normalizeLocale(localStorage.getItem(UI_LOCALE_STORAGE_KEY));
  } catch {
    return null;
  }
}

export function detectLocale(): UiLocale {
  return getStoredLocale() ?? systemLocale() ?? DEFAULT_LOCALE;
}

export const i18n = createI18n({
  legacy: false,
  globalInjection: true,
  // Vuetify 的翻译适配器需要 string 类型，支持的语言范围由 normalizeLocale 和 setLocale 约束。
  locale: detectLocale() as string,
  fallbackLocale: DEFAULT_LOCALE,
  messages: {
    'zh-CN': zhCN,
    'en-US': enUS,
  },
  missingWarn: import.meta.env.DEV,
  fallbackWarn: false,
});

export function currentLocale(): UiLocale {
  return normalizeLocale(i18n.global.locale.value) ?? DEFAULT_LOCALE;
}

/** 同步翻译、文档语言和首屏缓存。写入启动器配置由 `useUiLanguageStore` 负责。 */
export function setLocale(locale: UiLocale): void {
  i18n.global.locale.value = locale;
  if (typeof document !== 'undefined') {
    document.documentElement.lang = locale;
  }
  try {
    localStorage.setItem(UI_LOCALE_STORAGE_KEY, locale);
  } catch {
    // 隐私模式写不了 localStorage 时只影响首屏缓存，不影响本次运行
  }
}

interface ComposerLike {
  t: (key: string, named?: Record<string, unknown>, plural?: number) => string;
}

/** 供组件上下文之外的调用方使用，每次调用时读取全局翻译器的当前语言。 */
export function translate(key: string, named?: Record<string, unknown>, plural?: number): string {
  const composer = i18n.global as unknown as ComposerLike;
  if (plural !== undefined) {
    return named ? composer.t(key, named, plural) : composer.t(key, undefined, plural);
  }
  return named ? composer.t(key, named) : composer.t(key);
}

interface ListComposerLike {
  t: (key: string, list: readonly unknown[]) => string;
  te: (key: string) => boolean;
}

/** 按位置参数取翻译（`{0}`、`{1}`），用于后端错误码带的参数组 */
export function translateList(key: string, params: readonly (string | number)[]): string {
  const composer = i18n.global as unknown as ListComposerLike;
  return composer.t(key, params);
}

/** 词条是否存在；不存在时要回退到后端原文而不是显示原始 key */
export function hasTranslation(key: string): boolean {
  const composer = i18n.global as unknown as ListComposerLike;
  return composer.te(key);
}

/** 词条原文（不做插值），用于判断它需要几个位置参数 */
export function rawTranslation(key: string): string | null {
  const composer = i18n.global as unknown as { tm: (key: string) => unknown };
  const message = composer.tm(key);
  return typeof message === 'string' ? message : null;
}
