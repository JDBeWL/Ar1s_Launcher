/**
 * 界面主题状态
 * 从本地缓存恢复首屏配色，异步加载并保存偏好，按需跟随系统外观与壁纸。
 */
import { computed, onScopeDispose, ref, watch } from 'vue';
import { defineStore } from 'pinia';
import { configApi } from '../services';
import {
  buildTheme,
  CONTRAST_LEVELS,
  isHexColor,
  THEME_SCHEMES,
  type ContrastLevel,
  type ThemeScheme,
} from '../theme/md3';
import { DEFAULT_THEME_PRESET, THEME_PRESETS } from '../theme/presets';
import { MAX_WALLPAPER_COLORS, wallpaperColors as colorsFromPixels } from '../theme/wallpaper';
import { getTheme, getThemePalette, isValidThemePalette } from '../utils/storage';
import { logError } from '../utils/logger';

export interface ThemePreferences {
  scheme: ThemeScheme;
  saturation: number;
  contrast: 'system' | ContrastLevel;
  followSystemWallpaper: boolean;
  wallpaperColors: string[];
}

function readOptions(raw: string | null): ThemePreferences {
  let data: Partial<ThemePreferences> = {};
  try {
    data = JSON.parse(raw ?? '{}') ?? {};
  } catch {
    // 无法解析旧缓存时沿用默认配色。
  }
  const { scheme, saturation, contrast, wallpaperColors } = data;
  return {
    scheme: scheme && THEME_SCHEMES.includes(scheme) ? scheme : 'tonal',
    saturation:
      typeof saturation === 'number' && Number.isFinite(saturation)
        ? Math.max(0, Math.min(200, Math.round(saturation)))
        : 100,
    contrast: contrast && contrast !== 'system' && CONTRAST_LEVELS.includes(contrast) ? contrast : 'system',
    followSystemWallpaper: data.followSystemWallpaper === true,
    wallpaperColors: Array.isArray(wallpaperColors)
      ? [...new Set(wallpaperColors.filter(isHexColor).map((hex) => hex.toUpperCase()))].slice(0, MAX_WALLPAPER_COLORS)
      : [],
  };
}

function mediaMatches(query: string) {
  const media = window.matchMedia(query);
  const matches = ref(media.matches);
  const update = () => (matches.value = media.matches);
  media.addEventListener('change', update);
  onScopeDispose(() => media.removeEventListener('change', update));
  return matches;
}

export const useThemeStore = defineStore('theme', () => {
  const mode = ref(getTheme());
  const palette = ref(getThemePalette());
  // 首屏缓存可能属于旧配置，等配置文件确认开启后才访问系统壁纸。
  const options = ref({ ...readOptions(localStorage.getItem('themeOptions')), followSystemWallpaper: false });
  const systemSeed = ref<string | null>(null);
  const wallpaperUnavailable = ref(false);
  const more = mediaMatches('(prefers-contrast: more), (forced-colors: active)');
  const less = mediaMatches('(prefers-contrast: less)');
  const systemContrast = computed<ContrastLevel>(() => (more.value ? 'high' : less.value ? 'soft' : 'standard'));
  const contrast = computed(() =>
    options.value.contrast === 'system' ? systemContrast.value : options.value.contrast,
  );
  const manualSeed = computed(
    () => THEME_PRESETS.find((item) => item.id === palette.value)?.seed ?? palette.value.toUpperCase(),
  );
  const seed = computed(() => systemSeed.value ?? manualSeed.value);
  const colors = computed(() => buildTheme(seed.value, { ...options.value, contrast: contrast.value }));

  // 与应用同生命周期，切换页面时仍跟随桌面。系统取色只覆盖显示，不改写手选色。
  watch(
    () => options.value.followSystemWallpaper,
    (enabled, _, onCleanup) => {
      if (!enabled) return;
      let active = true;
      let busy = false;
      let revision: string | null = null;

      let failures = 0;
      let timer: number | undefined;
      async function refresh() {
        if (busy || document.hidden || !active) return;
        window.clearTimeout(timer);
        busy = true;
        try {
          const update = await configApi.getSystemWallpaper(revision);
          if (!active) return;
          if (update.status === 'updated') {
            const [primary] = colorsFromPixels(new Uint8ClampedArray(update.pixels));
            if (!primary) {
              wallpaperUnavailable.value = true;
              return;
            }
            systemSeed.value = primary;
            revision = update.revision;
          }
          wallpaperUnavailable.value = update.status === 'unavailable';
        } catch {
          if (active) wallpaperUnavailable.value = true;
        } finally {
          busy = false;
          if (active && !document.hidden) {
            failures = wallpaperUnavailable.value ? Math.min(failures + 1, 5) : 0;
            const delay = Math.min(60000, 5000 * 2 ** Math.max(0, failures - 1));
            timer = window.setTimeout(refresh, delay);
          }
        }
      }

      document.addEventListener('visibilitychange', refresh);
      window.addEventListener('focus', refresh);
      onCleanup(() => {
        active = false;
        window.clearTimeout(timer);
        document.removeEventListener('visibilitychange', refresh);
        window.removeEventListener('focus', refresh);
        systemSeed.value = null;
        wallpaperUnavailable.value = false;
      });
      void refresh();
    },
    { flush: 'sync' },
  );

  // 配置文件是持久化来源，首屏先使用缓存。异步加载期间用户的新选择优先。
  async function load() {
    const start = sequence;
    const initialOptions = options.value;
    // 配置读取必须排在此前的主题写入之后。
    await pending;
    try {
      const [storedMode, storedPalette, storedOptions] = await Promise.all(
        ['themeMode', 'themePalette', 'themeOptions'].map((key) => configApi.loadConfigKey(key)),
      );
      if ((latest.get('themeMode') ?? 0) <= start && (storedMode === 'light' || storedMode === 'dark'))
        mode.value = storedMode;
      if ((latest.get('themePalette') ?? 0) <= start && storedPalette && isValidThemePalette(storedPalette)) {
        palette.value = storedPalette;
      }
      // 旧版配置只有预设名，不能把其他配置的缓存参数套在这个预设上。
      if ((latest.get('themeOptions') ?? 0) <= start && (storedOptions !== null || storedPalette !== null)) {
        const stored = readOptions(storedOptions);
        // 拖动期间只预览饱和度，其他选项仍从磁盘加载。缓存只记录已持久化的值。
        options.value = options.value === initialOptions ? stored : { ...stored, saturation: options.value.saturation };
        saved.set('themeOptions', JSON.stringify(stored));
        localStorage.setItem('themeOptions', JSON.stringify(stored));
      }
      if ((latest.get('themeMode') ?? 0) <= start) saved.set('themeMode', mode.value);
      if ((latest.get('themePalette') ?? 0) <= start) saved.set('themePalette', palette.value);
      if ((latest.get('themeMode') ?? 0) <= start) localStorage.setItem('theme', mode.value);
      if ((latest.get('themePalette') ?? 0) <= start) localStorage.setItem('themePalette', palette.value);
    } catch (err) {
      logError('Failed to load theme settings', err, 'ThemeStore');
    }
  }

  // 串行写入，避免快速切换时较早的请求最后落盘。
  const saved = new Map([
    ['themeMode', mode.value],
    ['themePalette', palette.value],
    ['themeOptions', JSON.stringify(options.value)],
  ]);
  function apply(key: string, value: string) {
    if (key === 'themeMode' && (value === 'light' || value === 'dark')) mode.value = value;
    if (key === 'themePalette') palette.value = value;
    if (key === 'themeOptions') options.value = readOptions(value);
  }
  const failed = ref(new Map<string, string>());
  const saveFailed = computed(() => failed.value.size > 0);
  const latest = new Map<string, number>();
  let sequence = 0;
  let pending = Promise.resolve();
  function save(key: string, value: string) {
    const id = ++sequence;
    latest.set(key, id);
    failed.value.delete(key);
    pending = pending
      .then(() => configApi.saveConfigKey(key, value))
      .then(() => {
        saved.set(key, value);
        if (latest.get(key) === id) failed.value.delete(key);
        try {
          localStorage.setItem(key === 'themeMode' ? 'theme' : key, value);
        } catch (err) {
          logError('Failed to cache theme settings', err, 'ThemeStore');
        }
        return undefined;
      })
      .catch((err) => {
        if (latest.get(key) === id) {
          failed.value.set(key, value);
          apply(key, saved.get(key)!);
        }
        logError('Failed to save theme settings', err, 'ThemeStore');
      });
    return pending;
  }

  function retrySave() {
    for (const [key, value] of failed.value) {
      apply(key, value);
      save(key, value);
    }
    return pending;
  }

  function previewSaturation(saturation: number) {
    options.value = { ...options.value, saturation };
  }

  function toggleMode() {
    mode.value = mode.value === 'dark' ? 'light' : 'dark';
    return save('themeMode', mode.value);
  }

  function selectPalette(value: string) {
    if (!isValidThemePalette(value) || value === palette.value) return;
    palette.value = value;
    return save('themePalette', value);
  }

  function updateOptions(changes: Partial<ThemePreferences>) {
    options.value = { ...options.value, ...changes };
    return save('themeOptions', JSON.stringify(options.value));
  }

  function resetColors() {
    selectPalette(DEFAULT_THEME_PRESET);
    return updateOptions(readOptions(null));
  }

  return {
    mode,
    palette,
    seed,
    systemSeed,
    wallpaperUnavailable,
    options,
    systemContrast,
    contrast,
    colors,
    load,
    saveFailed,
    retrySave,
    previewSaturation,
    toggleMode,
    selectPalette,
    updateOptions,
    resetColors,
  };
});
