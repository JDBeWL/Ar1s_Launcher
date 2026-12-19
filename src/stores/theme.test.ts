// @vitest-environment happy-dom
import { createPinia, setActivePinia } from 'pinia';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { configApi } from '../services';
import { buildTheme } from '../theme/md3';
import { useThemeStore } from './theme';

vi.mock('../services', () => ({
  configApi: { loadConfigKey: vi.fn(), saveConfigKey: vi.fn(), getSystemWallpaper: vi.fn() },
}));

beforeEach(() => {
  localStorage.clear();
  setActivePinia(createPinia());
});

afterEach(() => {
  useThemeStore().$dispose();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

it('先用首屏缓存，再读取旧配置中的预设和明暗模式', async () => {
  localStorage.setItem('themePalette', '#123456');
  localStorage.setItem('themeOptions', '{"saturation":0}');
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) => {
    if (key === 'themePalette') return 'ocean';
    if (key === 'themeMode') return 'light';
    return null;
  });
  const store = useThemeStore();
  expect(store.colors).toEqual(buildTheme('#123456', { saturation: 0 }));
  await store.load();
  expect(store.mode).toBe('light');
  expect(store.colors).toEqual(buildTheme('#0B57D0'));
  expect(localStorage.getItem('themePalette')).toBe('ocean');
  expect(configApi.saveConfigKey).not.toHaveBeenCalled();
});

it('配置只接受合法的种子色、配色参数和候选色', async () => {
  localStorage.setItem('themeOptions', 'invalid');
  const raw = JSON.stringify({
    scheme: '__proto__',
    contrast: 'max',
    saturation: 999,
    wallpaperColors: ['#FF0000', 'oops', '#FF0000', null],
  });
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) => (key === 'themeOptions' ? raw : 'bad'));
  const store = useThemeStore();
  expect(store.options.saturation).toBe(100);
  await store.load();
  expect(store.palette).toBe('indigo');
  expect(store.options).toEqual({
    scheme: 'tonal',
    saturation: 200,
    contrast: 'system',
    followSystemWallpaper: false,
    wallpaperColors: ['#FF0000'],
  });
  expect(store.colors).toEqual(buildTheme('#6951D1', { saturation: 200 }));
});

it('启动时尚未返回的旧配置不会覆盖用户刚选的主题色', async () => {
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) => (key === 'themePalette' ? 'ocean' : null));
  const store = useThemeStore();
  const loading = store.load();
  store.selectPalette('#23AABC');
  await store.updateOptions({ scheme: 'analogous' });
  await loading;
  expect(store.seed).toBe('#23AABC');
  expect(store.options.scheme).toBe('analogous');
  expect(localStorage.getItem('themePalette')).toBe('#23AABC');
});

it('自定义主题和候选色可重新加载，重置配色不切换明暗模式', async () => {
  const saved = new Map<string, string>();
  vi.mocked(configApi.saveConfigKey).mockImplementation(async (key, value) => {
    saved.set(key, value);
  });
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) => saved.get(key) ?? null);
  const store = useThemeStore();
  store.selectPalette('#EE2780');
  store.toggleMode();
  await store.updateOptions({ scheme: 'triadic', contrast: 'high', saturation: 150, wallpaperColors: ['#EE2780'] });
  const colors = store.colors;
  store.$dispose();
  setActivePinia(createPinia());
  localStorage.clear();
  const restored = useThemeStore();
  await restored.load();
  expect(restored.colors).toEqual(colors);
  expect(restored.options.wallpaperColors).toEqual(['#EE2780']);
  await restored.resetColors();
  expect(restored.mode).toBe('light');
  expect(restored.options.wallpaperColors).toEqual([]);
  expect(restored.colors).toEqual(buildTheme('#6951D1'));
});

it('系统偏好改变时实时重算，手动选择优先', async () => {
  const more = window.matchMedia('(prefers-contrast: more)');
  const less = window.matchMedia('(prefers-contrast: less)');
  vi.spyOn(window, 'matchMedia').mockImplementation((query) => (query.includes('more') ? more : less));
  const store = useThemeStore();
  Object.defineProperty(more, 'matches', { value: true, configurable: true });
  more.dispatchEvent(new Event('change'));
  expect(store.colors).toEqual(buildTheme(store.seed, { contrast: 'high' }));
  expect(configApi.saveConfigKey).not.toHaveBeenCalled();
  await store.updateOptions({ contrast: 'soft' });
  Object.defineProperty(more, 'matches', { value: false });
  more.dispatchEvent(new Event('change'));
  expect(store.contrast).toBe('soft');
  expect(store.systemContrast).toBe('standard');
});

it('只在配置确认跟随后读取桌面，轮询和窗口聚焦都检查更新，关闭时恢复手动颜色', async () => {
  vi.useFakeTimers();
  const follow = JSON.stringify({ followSystemWallpaper: true, scheme: 'vibrant', wallpaperColors: ['#ABABAB'] });
  localStorage.setItem('themeOptions', follow);
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) => {
    if (key === 'themeOptions') return follow;
    return key === 'themePalette' ? '#123456' : null;
  });
  const read = vi
    .mocked(configApi.getSystemWallpaper)
    .mockResolvedValueOnce({ status: 'updated', revision: 'a', pixels: [200, 0, 0, 255] })
    .mockResolvedValueOnce({ status: 'unchanged' })
    .mockResolvedValueOnce({ status: 'updated', revision: 'b', pixels: [0, 160, 0, 255] });
  const store = useThemeStore();
  expect(read).not.toHaveBeenCalled();
  await store.load();
  await vi.advanceTimersByTimeAsync(0);
  expect(read).toHaveBeenCalledWith(null);
  expect(store.colors).toEqual(buildTheme('#C80000', { scheme: 'vibrant' }));
  await vi.advanceTimersByTimeAsync(5000);
  expect(read).toHaveBeenLastCalledWith('a');
  expect(store.seed).toBe('#C80000');
  window.dispatchEvent(new Event('focus'));
  await vi.advanceTimersByTimeAsync(0);
  expect(store.seed).toBe('#00A000');
  expect(configApi.saveConfigKey).not.toHaveBeenCalled();
  expect(localStorage.getItem('themePalette')).toBe('#123456');
  await store.updateOptions({ followSystemWallpaper: false });
  expect(store.seed).toBe('#123456');
  expect(store.options.wallpaperColors).toEqual(['#ABABAB']);
  window.dispatchEvent(new Event('focus'));
  await vi.advanceTimersByTimeAsync(10000);
  expect(read).toHaveBeenCalledTimes(3);
});

it('壁纸暂时不可用时保留颜色，自动重试后恢复，销毁时停止检查', async () => {
  vi.useFakeTimers();
  const read = vi
    .mocked(configApi.getSystemWallpaper)
    .mockResolvedValueOnce({ status: 'unavailable' })
    .mockResolvedValueOnce({ status: 'updated', revision: 'a', pixels: [12, 34, 56, 255] })
    .mockRejectedValueOnce(new Error('read failed'))
    .mockResolvedValueOnce({ status: 'unchanged' });
  const store = useThemeStore();
  const original = store.seed;
  await store.updateOptions({ followSystemWallpaper: true });
  expect(store.wallpaperUnavailable).toBe(true);
  expect(store.seed).toBe(original);
  await vi.advanceTimersByTimeAsync(5000);
  expect(store.wallpaperUnavailable).toBe(false);
  expect(store.seed).toBe('#0C2238');
  await vi.advanceTimersByTimeAsync(5000);
  expect(store.wallpaperUnavailable).toBe(true);
  expect(store.seed).toBe('#0C2238');
  await vi.advanceTimersByTimeAsync(5000);
  expect(store.wallpaperUnavailable).toBe(false);
  expect(store.seed).toBe('#0C2238');
  store.$dispose();
  window.dispatchEvent(new Event('focus'));
  await vi.advanceTimersByTimeAsync(5000);
  expect(read).toHaveBeenCalledTimes(4);
});

it('读取中不重复发起请求，开关切换后忽略已过期的返回值', async () => {
  vi.useFakeTimers();
  const slow = Promise.withResolvers<Awaited<ReturnType<typeof configApi.getSystemWallpaper>>>();
  const read = vi
    .mocked(configApi.getSystemWallpaper)
    .mockReturnValueOnce(slow.promise)
    .mockResolvedValueOnce({ status: 'updated', revision: 'new', pixels: [0, 255, 0, 255] });
  const store = useThemeStore();
  await store.updateOptions({ followSystemWallpaper: true });
  window.dispatchEvent(new Event('focus'));
  await vi.advanceTimersByTimeAsync(5000);
  expect(read).toHaveBeenCalledTimes(1);
  await store.updateOptions({ followSystemWallpaper: false });
  await store.updateOptions({ followSystemWallpaper: true });
  slow.resolve({ status: 'updated', revision: 'old', pixels: [255, 0, 0, 255] });
  await vi.advanceTimersByTimeAsync(0);
  expect(store.seed).toBe('#00FF00');
  await store.resetColors();
  expect(store.options.followSystemWallpaper).toBe(false);
  expect(store.seed).toBe('#6951D1');
});

it('异步配置返回时保留正在拖动的饱和度', async () => {
  const store = useThemeStore();
  vi.mocked(configApi.loadConfigKey).mockImplementation(async (key) =>
    key === 'themeOptions' ? '{"saturation":120,"scheme":"vibrant"}' : null,
  );
  const loading = store.load();
  store.previewSaturation(42);
  await loading;
  expect(store.options.saturation).toBe(42);
  expect(store.options.scheme).toBe('vibrant');
  expect(localStorage.getItem('themeOptions')).toContain('"saturation":120');
  expect(configApi.saveConfigKey).not.toHaveBeenCalled();
});

it('写入失败回退界面选择，重试成功后才更新缓存', async () => {
  const store = useThemeStore();
  const write = vi.mocked(configApi.saveConfigKey).mockRejectedValueOnce(new Error('disk full'));
  const initial = store.seed;
  await store.selectPalette('#ABCDEF');
  expect(store.saveFailed).toBe(true);
  expect(store.seed).toBe(initial);
  expect(localStorage.getItem('themePalette')).toBeNull();
  await store.retrySave();
  expect(store.seed).toBe('#ABCDEF');
  expect(write).toHaveBeenCalledTimes(2);
  expect(write).toHaveBeenLastCalledWith('themePalette', '#ABCDEF');
  expect(store.saveFailed).toBe(false);
  expect(localStorage.getItem('themePalette')).toBe('#ABCDEF');
});

it('较新的选择成功后，重试不会写回旧值', async () => {
  const store = useThemeStore();
  const write = vi.mocked(configApi.saveConfigKey).mockRejectedValueOnce(new Error('busy'));
  const first = store.selectPalette('#111111');
  const second = store.selectPalette('#222222');
  await Promise.all([first, second]);
  await store.retrySave();
  expect(write).toHaveBeenCalledTimes(2);
  expect(store.saveFailed).toBe(false);
  expect(localStorage.getItem('themePalette')).toBe('#222222');
});

it('壁纸连续失败后退避，隐藏时暂停，重新可见后恢复正常间隔', async () => {
  vi.useFakeTimers();
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const read = vi.mocked(configApi.getSystemWallpaper).mockResolvedValue({ status: 'unavailable' });
  const store = useThemeStore();
  await store.updateOptions({ followSystemWallpaper: true });
  await vi.advanceTimersByTimeAsync(10000);
  expect(read).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(5000);
  expect(read).toHaveBeenCalledTimes(3);
  hidden.mockReturnValue(true);
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(120000);
  expect(read).toHaveBeenCalledTimes(3);
  read.mockResolvedValue({ status: 'unchanged' });
  hidden.mockReturnValue(false);
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(5000);
  expect(read).toHaveBeenCalledTimes(5);
  expect(store.wallpaperUnavailable).toBe(false);
});
