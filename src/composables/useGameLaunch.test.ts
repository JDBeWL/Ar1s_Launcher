import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useInstanceWrites } from '../stores/instanceWrites';
import { useGameProcesses } from '../stores/gameProcesses';
import { effectScope } from 'vue';
import { createPinia, setActivePinia } from 'pinia';

const mocks = vi.hoisted(() => ({
  getGameDir: vi.fn().mockResolvedValue('game'),
  isLoggedIn: true,
  init: vi.fn(),
  authType: 'offline',
  refresh: vi.fn(),
  saveAutoMatchJava: vi.fn(),
  cancelDownload: vi.fn(),
  catalog: vi.fn(),
  downloadJava: vi.fn(),
  listen: vi.fn(),
  downloadVersion: vi.fn(),
  validateVersionFiles: vi.fn(),
  launchInstance: vi.fn(),
  getInstanceSettings: vi.fn(),
  setInstanceSettings: vi.fn(),
  checkJavaCompatibility: vi.fn(),
  choice: vi.fn(),
  confirm: vi.fn(),
  error: vi.fn(),
  success: vi.fn(),
  info: vi.fn(),
  warning: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }));
vi.mock('../services', () => ({
  configApi: { getGameDir: mocks.getGameDir },
  versionApi: {
    downloadVersion: mocks.downloadVersion,
    cancelDownload: mocks.cancelDownload,
    validateVersionFiles: mocks.validateVersionFiles,
  },
  instanceApi: {
    launchInstance: mocks.launchInstance,
    getInstanceSettings: mocks.getInstanceSettings,
    setInstanceSettings: mocks.setInstanceSettings,
  },
  javaApi: {
    getJavaDownloadOptions: mocks.catalog,
    downloadJavaRuntime: mocks.downloadJava,
    checkJavaCompatibility: mocks.checkJavaCompatibility,
  },
}));
vi.mock('../i18n', () => ({ translate: (key: string) => key }));
vi.mock('../utils/logger', () => ({ logError: vi.fn() }));
vi.mock('../stores/notificationStore', () => ({
  useNotificationStore: () => ({
    choice: mocks.choice,
    confirm: mocks.confirm,
    error: mocks.error,
    success: mocks.success,
    info: mocks.info,
    warning: mocks.warning,
  }),
}));
vi.mock('../stores/settings', () => ({
  useSettingsStore: () => ({ downloadMirror: 'auto', saveAutoMatchJava: mocks.saveAutoMatchJava }),
}));
vi.mock('../stores/authStore', () => ({
  useAuthStore: () => ({
    get isLoggedIn() {
      return mocks.isLoggedIn;
    },
    init: mocks.init,
    loadAuthStatus: async () => true,
    waitForUsername: async () => true,
    get authType() {
      return mocks.authType;
    },
    tryRefreshMicrosoftToken: mocks.refresh,
  }),
}));

import { useGameLaunch } from './useGameLaunch';

function setup() {
  const scope = effectScope();
  const launch = scope.run(() => useGameLaunch())!;
  return { scope, ...launch };
}

describe('useGameLaunch 文件修复', () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    vi.clearAllMocks();
    mocks.authType = 'offline';
    mocks.isLoggedIn = true;
    mocks.init.mockResolvedValue(true);
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.downloadVersion.mockResolvedValue(undefined);
    mocks.checkJavaCompatibility.mockResolvedValue({ compatible: true });
    mocks.validateVersionFiles.mockResolvedValue(['missing.jar']);
    mocks.confirm.mockResolvedValue(true);
  });

  it('未登录也可以修复实例，补齐后复检，不启动游戏', async () => {
    mocks.isLoggedIn = false;
    mocks.validateVersionFiles.mockResolvedValueOnce(['client.jar']).mockResolvedValueOnce([]);
    const { checkAndRepair, loading, repairTarget } = setup();
    expect(await checkAndRepair('Sky')).toBe(true);
    expect(mocks.init).not.toHaveBeenCalled();
    expect(mocks.downloadVersion).toHaveBeenCalledWith(
      'Sky',
      'auto',
      'background',
      expect.any(String),
      undefined,
      'game',
    );
    expect(mocks.validateVersionFiles).toHaveBeenCalledTimes(2);
    expect(mocks.success).toHaveBeenCalledWith('launch.repairDone', 'launch.verified');
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(loading.value).toBe(false);
    expect(repairTarget.value).toBeNull();
  });

  it('文件完整、拒绝修复和复检失败分别处理', async () => {
    const { checkAndRepair } = setup();
    mocks.validateVersionFiles.mockResolvedValueOnce([]);
    expect(await checkAndRepair('A')).toBe(true);
    expect(mocks.confirm).not.toHaveBeenCalled();
    mocks.confirm.mockResolvedValueOnce(false);
    expect(await checkAndRepair('A')).toBe(false);
    expect(mocks.downloadVersion).not.toHaveBeenCalled();
    expect(await checkAndRepair('A')).toBe(false);
    expect(mocks.error).toHaveBeenCalledWith('launch.repairFailed', 'launch.stillMissing', true);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  });

  it('运行中的实例拒绝修复，独立修复期间禁止并发启动', async () => {
    const { checkAndRepair, launchInstance } = setup();
    useGameProcesses().update({ pid: 5, instance: 'A', state: 'running' });
    expect(await checkAndRepair('A')).toBe(false);
    expect(mocks.validateVersionFiles).not.toHaveBeenCalled();
    const pending = checkAndRepair('B');
    expect(await launchInstance('B')).toBe(false);
    expect(await checkAndRepair('C')).toBe(false);
    await pending;
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  });

  it('同名实例切换目录后启动不重试旧草稿，返回原目录仍可重试', async () => {
    const { launchInstance } = setup();
    const writes = useInstanceWrites();
    const draft = {
      target: 'A/Sky',
      memoryMb: 8192,
      javaPath: null,
      jvmExtraArgs: null,
      windowHeight: null,
      windowWidth: null,
    };
    writes.schedule('Sky', draft);
    mocks.getInstanceSettings.mockResolvedValue(draft);
    mocks.setInstanceSettings.mockRejectedValueOnce(new Error('disk full'));
    expect(await writes.flush('Sky')).toBe(false);
    mocks.getInstanceSettings.mockResolvedValue({ ...draft, target: 'B/Sky', memoryMb: 2048 });
    mocks.validateVersionFiles.mockResolvedValue([]);
    expect(await launchInstance('Sky')).toBe(true);
    expect(mocks.setInstanceSettings).toHaveBeenCalledTimes(1);
    mocks.getInstanceSettings.mockResolvedValue(draft);
    expect(await writes.flush('Sky')).toBe(true);
    expect(mocks.setInstanceSettings).toHaveBeenCalledTimes(2);
    expect(mocks.setInstanceSettings).toHaveBeenLastCalledWith('Sky', draft);
  });

  it('立即启动先等待最后一次设置落盘，写失败后可以再试', async () => {
    const { launchInstance } = setup();
    const writes = useInstanceWrites();
    mocks.getInstanceSettings.mockResolvedValue({ target: 'root-a' });
    const snapshot = {
      target: 'root-a',
      javaPath: 'jdk17',
      memoryMb: null,
      jvmExtraArgs: null,
      windowWidth: null,
      windowHeight: null,
    };
    writes.schedule('A', snapshot);
    writes.schedule('A', { ...snapshot, javaPath: 'jdk21' });
    const saving = Promise.withResolvers<void>();
    mocks.setInstanceSettings.mockReturnValueOnce(saving.promise);
    mocks.validateVersionFiles.mockResolvedValue([]);
    const pending = launchInstance('A');
    await vi.waitFor(() =>
      expect(mocks.setInstanceSettings).toHaveBeenCalledWith('A', { ...snapshot, javaPath: 'jdk21' }),
    );
    expect(mocks.checkJavaCompatibility).not.toHaveBeenCalled();
    saving.reject(new Error('disk full'));
    expect(await pending).toBe(false);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.setInstanceSettings).toHaveBeenCalledTimes(2);
  });

  it('文件校验后换目录时禁止在新目录启动同名实例', async () => {
    const { launchInstance } = setup();
    mocks.validateVersionFiles.mockImplementationOnce(async () => {
      mocks.getGameDir.mockResolvedValueOnce('other');
      return [];
    });
    expect(await launchInstance('Sky')).toBe(false);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  });

  it('自动匹配保存后继续启动，保存失败停止', async () => {
    mocks.checkJavaCompatibility.mockResolvedValue({
      compatible: false,
      recommendedJavaPath: 'jdk21',
      recommendedJavaVersion: 21,
    });
    mocks.choice.mockResolvedValue('auto');
    mocks.saveAutoMatchJava.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    mocks.validateVersionFiles.mockResolvedValue([]);
    const { launchInstance } = setup();
    expect(await launchInstance('A')).toBe(false);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.validateVersionFiles).toHaveBeenCalledWith('A', 'jdk21', 'game');
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', 'jdk21', undefined, 'game');
  });

  it('Java 确定不兼容时只突出推荐操作且不能固定当前路径', async () => {
    mocks.checkJavaCompatibility.mockResolvedValue({
      compatible: false,
      hardBlock: true,
      currentJavaVersion: 17,
      currentJavaPath: 'jdk17',
      recommendedJavaPath: 'jdk21',
      recommendedJavaVersion: 21,
    });
    mocks.choice.mockResolvedValue(null);
    await setup().launchInstance('A');
    const options = mocks.choice.mock.calls[0][2];
    expect(options.filter((o: { advanced: boolean }) => !o.advanced)).toEqual([
      expect.objectContaining({ id: 'temp' }),
    ]);
    expect(options).not.toContainEqual(expect.objectContaining({ id: 'fixed' }));
  });

  it('不支持自动安装的平台只提供手动选择 Java', async () => {
    mocks.checkJavaCompatibility.mockResolvedValue({ compatible: false, downloadSupported: false });
    mocks.validateVersionFiles.mockResolvedValue([]);
    mocks.choice.mockResolvedValue(null);
    await setup().launchInstance('A');
    const choices = mocks.choice.mock.calls[0][2].map((item: { id: string }) => item.id);
    expect(choices).toContain('manual');
    expect(choices).not.toContain('download');
    expect(mocks.catalog).not.toHaveBeenCalled();
  });

  it('没有兼容 Java 时按允许范围下载，复查文件后继续启动', async () => {
    mocks.checkJavaCompatibility.mockResolvedValue({
      compatible: false,
      requiredJavaVersion: 18,
      downloadSupported: true,
      recommendedMaxJavaVersion: 22,
    });
    mocks.validateVersionFiles.mockResolvedValue([]);
    mocks.choice.mockResolvedValue('download');
    mocks.catalog
      .mockResolvedValueOnce([17, 25, 21].map((feature) => ({ feature, state: 'notInstalled', size: 100 })))
      .mockResolvedValueOnce([{ feature: 21, state: 'installed', installedPath: 'jdk21' }]);
    expect(await setup().launchInstance('A')).toBe(true);
    expect(mocks.downloadJava).toHaveBeenCalledWith(21);
    expect(mocks.validateVersionFiles).toHaveBeenLastCalledWith('A', 'jdk21', 'game');
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', 'jdk21', undefined, 'game');
  });

  it('认证刷新失败时正常启动和崩溃重试都停止', async () => {
    mocks.authType = 'microsoft';
    mocks.refresh.mockResolvedValue(false);
    const launch = setup();
    expect(await launch.launchInstance('A')).toBe(false);
    expect(await launch.relaunchWithJava('A', 'jdk21')).toBe(false);
    expect(mocks.validateVersionFiles).not.toHaveBeenCalled();
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(launch.loading.value).toBe(false);
  });

  it('取消修复不会继续启动或误报修复失败', async () => {
    const repair = Promise.withResolvers<void>();
    mocks.downloadVersion.mockReturnValueOnce(repair.promise);
    const launch = setup();
    const pending = launch.launchInstance('A');
    await vi.waitFor(() => expect(mocks.downloadVersion).toHaveBeenCalledOnce());
    await launch.cancelRepair();
    expect(mocks.cancelDownload).toHaveBeenCalledWith('background');
    repair.reject(new Error('cancelled'));
    expect(await pending).toBe(false);
    expect(launch.isRepairing.value).toBe(false);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(mocks.error).not.toHaveBeenCalled();
  });

  it('按进程跟踪窗口与退出，多开同一实例需要确认', async () => {
    const games = useGameProcesses();
    const { launchInstance } = setup();
    mocks.validateVersionFiles.mockResolvedValue([]);
    games.update({ pid: 1, instance: 'A', state: 'waiting' });
    expect(games.waiting).toBe('A');
    mocks.confirm.mockResolvedValueOnce(false);
    expect(await launchInstance('A')).toBe(false);
    expect(await launchInstance('B')).toBe(true);
    expect(mocks.confirm).not.toHaveBeenCalled();
    games.update({ pid: 1, instance: 'A', state: 'running' });
    expect(games.waiting).toBeUndefined();
    expect(await launchInstance('A')).toBe(false);
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.confirm).toHaveBeenCalledTimes(2);
    games.update({ pid: 2, instance: 'A', state: 'running' });
    games.update({ pid: 1, instance: 'A', state: 'stopped' });
    expect(games.has('A')).toBe(true);
    games.update({ pid: 2, instance: 'A', state: 'stopped' });
    expect(games.has('A')).toBe(false);
  });

  it('第一次读取账户失败时保留当前页面，不误导到登录流程', async () => {
    mocks.isLoggedIn = false;
    mocks.init.mockResolvedValueOnce(false);
    const redirect = vi.fn();
    const launch = useGameLaunch(redirect);
    expect(await launch.launchInstance('A')).toBe(false);
    expect(redirect).not.toHaveBeenCalled();
    expect(mocks.error).toHaveBeenCalledWith('launch.launchFailed', 'launch.statusFailed', true);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  });

  it('未登录时引导账户设置并跳过启动预检', async () => {
    mocks.isLoggedIn = false;
    const redirect = vi.fn();
    const scope = effectScope();
    const launch = scope.run(() => useGameLaunch(redirect))!;
    expect(await launch.launchInstance('A')).toBe(false);
    expect(redirect).toHaveBeenCalledOnce();
    expect(launch.loading.value).toBe(false);
    expect(mocks.validateVersionFiles).not.toHaveBeenCalled();
    scope.stop();
  });

  it('直接从实例页启动时先恢复本地账户，已配置的玩家不跳转设置', async () => {
    mocks.isLoggedIn = false;
    mocks.init.mockImplementationOnce(() => {
      mocks.isLoggedIn = true;
      return true;
    });
    mocks.validateVersionFiles.mockResolvedValue([]);
    const redirect = vi.fn();
    const scope = effectScope();
    const launch = scope.run(() => useGameLaunch(redirect))!;
    expect(await launch.launchInstance('A')).toBe(true);
    expect(redirect).not.toHaveBeenCalled();
    expect(mocks.launchInstance).toHaveBeenCalledOnce();
    scope.stop();
  });
  it('修复后重新检查文件和 Java，自动启动一次', async () => {
    mocks.validateVersionFiles.mockResolvedValueOnce(['missing.jar']).mockResolvedValue([]);
    mocks.checkJavaCompatibility.mockResolvedValueOnce({ compatible: false });
    const { launchInstance } = setup();
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.choice).not.toHaveBeenCalled();
    expect(mocks.checkJavaCompatibility).toHaveBeenCalledTimes(2);
    expect(mocks.launchInstance).toHaveBeenCalledOnce();
  });

  it('先选择临时 Java 再检查依赖', async () => {
    const path = 'C:/java32/bin/java.exe';
    mocks.checkJavaCompatibility.mockResolvedValue({
      compatible: false,
      recommendedJavaPath: path,
      recommendedJavaVersion: 17,
    });
    mocks.choice.mockResolvedValueOnce('temp');
    mocks.validateVersionFiles.mockResolvedValue([]);
    const { launchInstance } = setup();
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.validateVersionFiles.mock.calls).toEqual([['A', path, 'game']]);
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', path, undefined, 'game');
  });

  it('更换 Java 重启时按临时 JVM 校验、修复并复查', async () => {
    mocks.validateVersionFiles.mockResolvedValueOnce(['native.jar']).mockResolvedValue([]);
    const { relaunchWithJava } = setup();
    const path = 'C:/java32/bin/java.exe';
    expect(await relaunchWithJava('A', path)).toBe(true);
    expect(mocks.validateVersionFiles.mock.calls).toEqual([
      ['A', path, 'game'],
      ['A', path, 'game'],
    ]);
    expect(mocks.downloadVersion).toHaveBeenCalledWith('A', 'auto', 'background', expect.any(String), path, 'game');
  });

  it('修复后仍有缺失时不循环修复也不启动', async () => {
    const { launchInstance } = setup();
    expect(await launchInstance('A')).toBe(false);
    expect(mocks.downloadVersion).toHaveBeenCalledOnce();
    expect(mocks.downloadVersion).toHaveBeenCalledWith(
      'A',
      'auto',
      'background',
      expect.any(String),
      undefined,
      'game',
    );
    expect(mocks.validateVersionFiles).toHaveBeenCalledTimes(2);
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(mocks.error).toHaveBeenCalledOnce();
  });

  it('启动失败后释放防重复点击状态', async () => {
    mocks.validateVersionFiles.mockResolvedValue([]);
    mocks.launchInstance.mockRejectedValueOnce(new Error('spawn failed'));
    const { launchInstance, loading } = setup();
    const pending = launchInstance('A');
    expect(await launchInstance('A')).toBe(false);
    expect(await pending).toBe(false);
    expect(loading.value).toBe(false);
    expect(await launchInstance('A')).toBe(true);
    expect(mocks.launchInstance).toHaveBeenCalledTimes(2);
  });

  it('切换页面时继续显示当前实例和启动阶段，进程派生后解除启动限制', async () => {
    const files = Promise.withResolvers<string[]>();
    const processStarted = Promise.withResolvers<void>();
    mocks.validateVersionFiles.mockReturnValueOnce(files.promise);
    mocks.launchInstance.mockReturnValueOnce(processStarted.promise);
    const home = setup();
    const pending = home.launchInstance('A');
    expect(home.phase.value).toBe('java');
    home.scope.stop();

    const manager = setup();
    await vi.waitFor(() => expect(manager.phase.value).toBe('files'));
    expect(manager.activeInstance.value).toBe('A');
    expect(await manager.launchInstance('B')).toBe(false);
    expect(await manager.relaunchWithJava('B', 'java')).toBe(false);
    files.resolve([]);
    await vi.waitFor(() => expect(manager.phase.value).toBe('starting'));
    processStarted.resolve();
    expect(await pending).toBe(true);
    expect(manager.activeInstance.value).toBeNull();
    expect(manager.loading.value).toBe(false);
    expect(mocks.launchInstance).toHaveBeenCalledOnce();
    manager.scope.stop();
  });

  it('跨页面修复进度只接收本次操作的下载事件', async () => {
    const repair = Promise.withResolvers<void>();
    mocks.downloadVersion.mockReturnValueOnce(repair.promise);
    mocks.validateVersionFiles.mockResolvedValueOnce(['missing.jar']).mockResolvedValue([]);
    const home = setup();
    const pending = home.launchInstance('A');
    await vi.waitFor(() => expect(mocks.downloadVersion).toHaveBeenCalledOnce());
    home.scope.stop();
    const manager = setup();
    const operation_id = mocks.downloadVersion.mock.calls[0][3];
    const handler = mocks.listen.mock.calls[0][1];
    handler({ payload: { owner: 'background', operation_id: 'other', percent: 25 } });
    handler({ payload: { owner: 'queue', operation_id, percent: 50 } });
    expect(manager.repairProgress.value?.percent).toBe(0);
    handler({ payload: { owner: 'background', operation_id, percent: 75 } });
    expect(manager.repairProgress.value?.percent).toBe(75);
    repair.resolve();
    expect(await pending).toBe(true);
    expect(manager.isRepairing.value).toBe(false);
    expect(manager.repairProgress.value).toBeNull();
    manager.scope.stop();
  });

  it('事件订阅失败时不留下修复中状态', async () => {
    mocks.listen.mockRejectedValue(new Error('listen failed'));

    const { isRepairing, repairProgress, launchInstance } = setup();
    const launched = await launchInstance('A');

    expect(launched).toBe(false);
    expect(mocks.downloadVersion).not.toHaveBeenCalled();
    expect(isRepairing.value).toBe(false);
    expect(repairProgress.value).toBeNull();
    expect(mocks.error).toHaveBeenCalledTimes(1);
  });

  it('选择固定当前 Java 后写入实例设置并立即启动', async () => {
    mocks.checkJavaCompatibility.mockResolvedValue({
      compatible: false,
      hardBlock: false,
      diagnostic: '要求 Java 21',
      currentJavaVersion: 17,
      currentJavaPath: 'C:/jdk17/bin/java.exe',
      requiredJavaVersion: 21,
      recommendedJavaPath: 'C:/jdk25/bin/java.exe',
      recommendedJavaVersion: 25,
      recommendedJavaOptimal: false,
      recommendedJavaWarning: null,
      autoMatchEnabled: false,
    });
    mocks.choice.mockResolvedValue('fixed');
    mocks.getInstanceSettings.mockResolvedValue({
      target: 'root-a',
      javaPath: null,
      memoryMb: null,
      jvmExtraArgs: null,
      windowWidth: null,
      windowHeight: null,
    });
    mocks.setInstanceSettings.mockResolvedValue(undefined);
    mocks.validateVersionFiles.mockResolvedValue([]);

    const { launchInstance } = setup();
    const launched = await launchInstance('A');

    expect(launched).toBe(true);
    expect(mocks.setInstanceSettings).toHaveBeenCalledWith(
      'A',
      expect.objectContaining({ javaPath: 'C:/jdk17/bin/java.exe' }),
    );
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', undefined, true, 'game');
  });

  it('写盘失败时复位状态并退订', async () => {
    const unlisten = vi.fn();
    mocks.listen.mockResolvedValue(unlisten);
    mocks.downloadVersion.mockRejectedValue(new Error('磁盘写入失败'));

    const { isRepairing, repairProgress, launchInstance } = setup();
    const launched = await launchInstance('A');

    expect(launched).toBe(false);
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(isRepairing.value).toBe(false);
    expect(repairProgress.value).toBeNull();
    expect(mocks.error).toHaveBeenCalledTimes(1);
  });
});
