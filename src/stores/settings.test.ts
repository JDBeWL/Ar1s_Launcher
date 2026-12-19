import { beforeEach, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { useSettingsStore } from './settings';
import { useNotificationStore } from './notificationStore';

const mocks = vi.hoisted(() => ({ getConfig: vi.fn(), saveConfigKey: vi.fn() }));
vi.mock('../services', () => ({ configApi: mocks }));

beforeEach(() => {
  setActivePinia(createPinia());
  vi.resetAllMocks();
  mocks.getConfig.mockResolvedValue({
    max_memory: 2048,
    download_mirror: 'official',
    auto_match_java: false,
    auto_memory_enabled: true,
  });
});

it('保存失败恢复磁盘配置并提示，不触发额外写入', async () => {
  const settings = useSettingsStore();
  await settings.loadSettings();
  mocks.saveConfigKey.mockRejectedValue(new Error('disk full'));
  settings.maxMemory = 8192;
  settings.downloadMirror = 'mirror';
  settings.autoMatchJava = true;
  settings.autoMemoryEnabled = false;
  expect(
    await Promise.all([
      settings.saveMaxMemory(),
      settings.saveDownloadMirror(),
      settings.saveAutoMatchJava(),
      settings.saveAutoMemoryEnabled(),
    ]),
  ).toEqual([false, false, false, false]);
  expect(settings).toMatchObject({
    maxMemory: 2048,
    downloadMirror: 'official',
    autoMatchJava: false,
    autoMemoryEnabled: true,
  });
  expect(mocks.saveConfigKey).toHaveBeenCalledTimes(4);
  expect(useNotificationStore().notifications.at(-1)?.message).toBe('disk full');
});

it('写入过程中发起的旧读取晚于提交返回，不覆盖界面值或后续回退基准', async () => {
  const settings = useSettingsStore();
  await settings.loadSettings();
  const write = Promise.withResolvers<void>();
  const read = Promise.withResolvers<unknown>();
  mocks.saveConfigKey.mockReturnValueOnce(write.promise).mockRejectedValueOnce(new Error('disk full'));
  mocks.getConfig.mockReturnValueOnce(read.promise);
  settings.maxMemory = 3072;
  const saving = settings.saveMaxMemory();
  const loading = settings.loadSettings();
  write.resolve();
  await saving;
  read.resolve({ max_memory: 2048, auto_match_java: true });
  await loading;
  expect(settings.maxMemory).toBe(3072);
  expect(settings.autoMatchJava).toBe(true);
  settings.maxMemory = 8192;
  await settings.saveMaxMemory();
  expect(settings.maxMemory).toBe(3072);
});

it('连续提交按顺序落盘，只有末次失败才回退到最近成功值', async () => {
  const settings = useSettingsStore();
  const first = Promise.withResolvers<void>();
  mocks.saveConfigKey
    .mockReturnValueOnce(first.promise)
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce(new Error('disk full'));
  settings.maxMemory = 2048;
  const a = settings.saveMaxMemory();
  settings.maxMemory = 3072;
  const b = settings.saveMaxMemory();
  settings.maxMemory = 8192;
  const c = settings.saveMaxMemory();
  first.reject(new Error('busy'));
  expect(await a).toBe(false);
  expect(settings.maxMemory).toBe(8192);
  expect(await b).toBe(true);
  expect(await c).toBe(false);
  expect(settings.maxMemory).toBe(3072);
});
