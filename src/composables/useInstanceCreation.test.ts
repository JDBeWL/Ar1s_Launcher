import { beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, nextTick } from 'vue';

const mocks = vi.hoisted(() => ({
  listen: vi.fn(),
  validateInstanceName: vi.fn(),
  createInstance: vi.fn(),
  validateVersionFiles: vi.fn(),
  downloadVersion: vi.fn(),
  getAvailableLoaders: vi.fn(),
  error: vi.fn(),
  warning: vi.fn(),
  success: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }));
vi.mock('../services', () => ({
  api: {
    config: { getGameDir: vi.fn().mockResolvedValue('game') },
    instance: {
      checkInstanceNameAvailable: mocks.validateInstanceName,
      createInstance: mocks.createInstance,
    },
    version: {
      validateVersionFiles: mocks.validateVersionFiles,
      downloadVersion: mocks.downloadVersion,
      getVersions: vi.fn(),
    },
    loader: { getAvailableLoaders: mocks.getAvailableLoaders, getFabricVersions: vi.fn().mockResolvedValue([]) },
  },
}));
vi.mock('../i18n', () => ({ translate: (key: string) => key }));
vi.mock('../utils/logger', () => ({ logError: vi.fn() }));
vi.mock('../stores/notificationStore', () => ({
  useNotificationStore: () => ({
    error: mocks.error,
    warning: mocks.warning,
    success: mocks.success,
  }),
}));
vi.mock('../stores/settings', () => ({
  useSettingsStore: () => ({ downloadMirror: 'auto' }),
}));

import { api } from '../services';
import { useInstanceCreation } from './useInstanceCreation';

function setup() {
  const scope = effectScope();
  const creation = scope.run(() => useInstanceCreation())!;
  creation.selectedVersion.value = { id: '1.20.1', type: 'release', releaseTime: '' } as never;
  creation.instanceName.value = 'MyPack';
  return { scope, ...creation };
}

describe('useInstanceCreation 安装流程', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.validateInstanceName.mockResolvedValue({ is_valid: true });
    mocks.getAvailableLoaders.mockResolvedValue({
      forge: false,
      fabric: false,
      quilt: false,
      neoforge: false,
    });
  });

  it('版本与加载器失败可分别重试，部分失败保留已知可用项', async () => {
    mocks.getAvailableLoaders.mockRejectedValueOnce(new Error('offline'));
    const form = setup();
    await nextTick();
    await nextTick();
    expect(form.loadersFailed.value).toBe(true);
    mocks.getAvailableLoaders.mockResolvedValueOnce({ forge: null, fabric: true, quilt: false, neoforge: false });
    await form.fetchAvailableLoaders();
    expect(form.loadersFailed.value).toBe(false);
    expect(form.failedLoaderNames.value).toEqual(['Forge']);
    expect(form.modLoaderTypes.value.find((l) => l.value === 'Fabric')?.disabled).toBe(false);
    vi.mocked(api.loader.getFabricVersions).mockRejectedValueOnce(new Error('offline'));
    form.selectedModLoaderType.value = 'Fabric';
    await nextTick();
    await nextTick();
    expect(form.loaderVersionsFailed.value).toBe(true);
    await form.fetchModLoaderVersions();
    expect(form.loaderVersionsFailed.value).toBe(false);
    vi.mocked(api.version.getVersions)
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce({ versions: [] } as never);
    await form.fetchVersions();
    expect(form.versionsFailed.value).toBe(true);
    await form.fetchVersions();
    expect(form.versionsFailed.value).toBe(false);
    form.scope.stop();
  });

  it.each([true, false])('补全后重新检查文件，是否完整 %s', async (complete) => {
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    mocks.downloadVersion.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValueOnce(['missing']).mockResolvedValueOnce(complete ? [] : ['missing']);
    const form = setup();
    expect(await form.createInstance()).toBe(complete);
    expect(mocks.validateVersionFiles).toHaveBeenCalledTimes(2);
    expect(mocks.success).toHaveBeenCalledTimes(complete ? 1 : 0);
    expect(mocks.warning).toHaveBeenCalledTimes(complete ? 0 : 1);
    form.scope.stop();
  });

  it.each(['rename', 'clear', 'reject'])('提交时名称发生变化，静默取消旧提交 %s', async (action) => {
    const form = setup();
    const check = Promise.withResolvers<unknown>();
    mocks.validateInstanceName.mockReturnValueOnce(check.promise);
    const pending = form.createInstance();
    form.instanceName.value = action === 'clear' ? '' : 'MyPack2';
    if (action === 'reject') check.reject(new Error('old'));
    else check.resolve({ is_valid: true });
    expect(await pending).toBe(false);
    expect(form.installing.value).toBe(false);
    expect(form.instanceNameError.value).toBeNull();
    expect(mocks.warning).not.toHaveBeenCalled();
    expect(mocks.createInstance).not.toHaveBeenCalled();
    form.scope.stop();
  });

  it('创建后切换目录时不补全或打开新目录的同名实例', async () => {
    const form = setup();
    vi.mocked(api.config.getGameDir)
      .mockResolvedValueOnce('game')
      .mockResolvedValueOnce('other')
      .mockResolvedValueOnce('other');
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    expect(await form.createInstance()).toBe(false);
    expect(mocks.createInstance).toHaveBeenCalledWith('MyPack', '1.20.1', undefined, 'game');
    expect(mocks.validateVersionFiles).not.toHaveBeenCalled();
    expect(mocks.downloadVersion).not.toHaveBeenCalled();
    expect(form.createdName.value).toBe('');
    expect(mocks.warning).toHaveBeenCalledWith('downloadStatus.dirChanged');
    form.scope.stop();
  });

  it('补全后二次校验抛错时不跳转并复位状态', async () => {
    const form = setup();
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    mocks.downloadVersion.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValueOnce(['missing']).mockRejectedValueOnce(new Error('read'));
    expect(await form.createInstance()).toBe(false);
    expect(form.installing.value).toBe(false);
    expect(mocks.success).not.toHaveBeenCalled();
    expect(mocks.warning).toHaveBeenCalledOnce();
    form.scope.stop();
  });

  it('名称变更或清空后忽略迟到的校验结果', async () => {
    const form = setup();
    for (const next of ['New', '']) {
      const old = Promise.withResolvers<unknown>();
      mocks.validateInstanceName.mockReturnValueOnce(old.promise);
      const pending = form.validateInstanceName(form.instanceName.value);
      form.instanceName.value = next;
      if (next) await form.validateInstanceName(next);
      old.resolve({ is_valid: false, error_message: 'old' });
      await pending;
      expect(form.instanceNameError.value).toBeNull();
    }
    form.scope.stop();
  });

  it('事件订阅失败时不留下安装中状态', async () => {
    mocks.listen.mockRejectedValue(new Error('listen failed'));

    const { installing, showProgress, createInstance } = setup();
    expect(await createInstance()).toBe(false);

    expect(mocks.createInstance).not.toHaveBeenCalled();
    expect(installing.value).toBe(false);
    expect(showProgress.value).toBe(false);
    expect(mocks.error).toHaveBeenCalledTimes(1);
  });

  it('写盘失败时复位状态并退订', async () => {
    const unlisten = vi.fn();
    mocks.listen.mockResolvedValue(unlisten);
    mocks.createInstance.mockRejectedValue(new Error('磁盘写入失败'));

    const { installing, showProgress, createInstance } = setup();
    expect(await createInstance()).toBe(false);

    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(installing.value).toBe(false);
    expect(showProgress.value).toBe(false);
    expect(mocks.error).toHaveBeenCalledTimes(1);
  });
  it('创建成功后才允许跳转，原版默认实例名取基础版本号', async () => {
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValue([]);
    const form = setup();
    form.instanceName.value = '';
    expect(await form.createInstance()).toBe(true);
    expect(mocks.createInstance).toHaveBeenCalledWith('1.20.1', '1.20.1', undefined, 'game');
    form.scope.stop();
  });

  it('文件补全失败保留表单并提示实例已创建', async () => {
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValue(['client.jar']);
    mocks.downloadVersion.mockRejectedValueOnce(new Error('网络断开'));
    const form = setup();
    expect(await form.createInstance()).toBe(false);
    expect(mocks.downloadVersion).toHaveBeenCalledWith(
      expect.any(String),
      'auto',
      'creation',
      expect.any(String),
      undefined,
      'game',
    );
    expect(form.installing.value).toBe(false);
    expect(form.showProgress.value).toBe(false);
    expect(mocks.warning).toHaveBeenCalledWith(
      'customInstall.createdIncomplete',
      'customInstall.createdIncompleteHint',
    );
    expect(mocks.success).not.toHaveBeenCalled();
    form.scope.stop();
  });

  it('名称校验期间不重复提交或混用新选择的版本', async () => {
    const validation = Promise.withResolvers<{ is_valid: boolean }>();
    mocks.validateInstanceName.mockReturnValueOnce(validation.promise);
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.createInstance.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValue([]);
    const form = setup();
    const pending = form.createInstance();
    form.selectedVersion.value = { ...form.selectedVersion.value!, id: '1.21' };
    expect(await form.createInstance()).toBe(false);
    validation.resolve({ is_valid: true });
    expect(await pending).toBe(true);
    expect(mocks.createInstance).toHaveBeenCalledExactlyOnceWith('MyPack', '1.20.1', undefined, 'game');
    form.scope.stop();
  });

  it('名称校验失败保留用户选择', async () => {
    mocks.validateInstanceName.mockResolvedValue({ is_valid: false, error_message: '名称无效' });
    const form = setup();
    expect(await form.createInstance()).toBe(false);
    expect(form.instanceName.value).toBe('MyPack');
    expect(form.selectedVersion.value?.id).toBe('1.20.1');
    expect(mocks.createInstance).not.toHaveBeenCalled();
    form.scope.stop();
  });

  it.each(['success', 'failure'])('忽略切换版本后迟到的加载器响应 %s', async (outcome) => {
    const old = Promise.withResolvers<unknown>();
    const latest = Promise.withResolvers<unknown>();
    mocks.getAvailableLoaders.mockReturnValueOnce(old.promise).mockReturnValueOnce(latest.promise);
    const form = setup();
    await nextTick();
    form.selectedVersion.value = { ...form.selectedVersion.value!, id: '1.21' };
    await nextTick();
    const loaders = { forge: false, fabric: true, neoforge: true, quilt: false };
    latest.resolve(loaders);
    await nextTick();
    form.selectedModLoaderType.value = 'Fabric';
    if (outcome === 'success') old.resolve({ forge: true, fabric: false });
    else old.reject(new Error('old request'));
    await nextTick();
    expect(form.availableLoaders.value).toEqual(loaders);
    expect(form.selectedModLoaderType.value).toBe('Fabric');
    expect(form.loadingAvailableLoaders.value).toBe(false);
    form.scope.stop();
  });

  it('清空选择时作废请求并结束加载状态', async () => {
    const old = Promise.withResolvers<unknown>();
    mocks.getAvailableLoaders.mockReturnValueOnce(old.promise);
    const form = setup();
    await nextTick();
    expect(form.loadingAvailableLoaders.value).toBe(true);
    form.selectedVersion.value = null;
    await nextTick();
    old.resolve({ forge: true });
    await nextTick();
    expect(form.loadingAvailableLoaders.value).toBe(false);
    expect(form.availableLoaders.value).toBeNull();
    form.scope.stop();
  });
});
