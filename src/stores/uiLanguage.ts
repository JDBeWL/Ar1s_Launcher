/**
 * 界面语言状态
 * 从启动器配置恢复界面语言，并保存用户的语言选择。
 */
import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import { configApi } from '../services';
import { DEFAULT_LOCALE, detectLocale, normalizeLocale, setLocale, type UiLocale } from '../i18n';
import { settingWriter } from './settingWriter';
import { logError } from '../utils/logger';

/** 配置里存界面语言的键名，与 Rust 的 ConfigKey 对应 */
export const UI_LANGUAGE_CONFIG_KEY = 'uiLanguage';

export interface UiLanguageOption {
  value: UiLocale;
  /** 使用语言自称，便于用户在切换语言后识别该选项。 */
  nativeName: string;
}

export const UI_LANGUAGES: ReadonlyArray<UiLanguageOption> = [
  { value: 'zh-CN', nativeName: '简体中文' },
  { value: 'en-US', nativeName: 'English' },
];

export const useUiLanguageStore = defineStore('uiLanguage', () => {
  const current = ref<UiLocale>(detectLocale());
  const languages = UI_LANGUAGES;
  const defaultLocale = DEFAULT_LOCALE;

  const isChinese = computed(() => current.value === 'zh-CN');

  function apply(next: UiLocale) {
    current.value = next;
    setLocale(next);
  }

  const writer = settingWriter(
    current.value,
    (locale) => configApi.saveConfigKey(UI_LANGUAGE_CONFIG_KEY, locale),
    apply,
  );

  async function load() {
    try {
      const start = writer.beginLoad();
      const stored = await configApi.loadConfigKey(UI_LANGUAGE_CONFIG_KEY);
      const normalized = normalizeLocale(stored);
      if (normalized) {
        writer.load(normalized, start);
        return;
      }
      // 配置缺失或无效时保存首屏选择，避免下次启动随系统语言改变。
      if (writer.revision === start) await writer.save(current.value);
    } catch (err) {
      logError('Failed to load UI language', err, 'UiLanguageStore');
    }
  }

  async function setLanguage(next: UiLocale) {
    if (next === current.value) return;
    apply(next);
    await writer.save(next);
  }

  return {
    current,
    languages,
    defaultLocale,
    isChinese,
    load,
    setLanguage,
  };
});
