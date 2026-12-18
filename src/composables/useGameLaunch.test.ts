import { beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope } from 'vue';

const mocks = vi.hoisted(() => ({
  isLoggedIn: true,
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
  versionApi: {
    downloadVersion: mocks.downloadVersion,
    validateVersionFiles: mocks.validateVersionFiles,
  },
  instanceApi: {
    launchInstance: mocks.launchInstance,
    getInstanceSettings: mocks.getInstanceSettings,
    setInstanceSettings: mocks.setInstanceSettings,
  },
  javaApi: { checkJavaCompatibility: mocks.checkJavaCompatibility },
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
  useSettingsStore: () => ({ downloadMirror: 'auto' }),
}));
vi.mock('../stores/authStore', () => ({
  useAuthStore: () => ({
    isLoggedIn: mocks.isLoggedIn,
    authType: 'offline',
    msLoggedIn: false,
    isTokenExpired: false,
    tryRefreshMicrosoftToken: vi.fn(),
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
    vi.clearAllMocks();
    mocks.isLoggedIn = true;
    mocks.listen.mockResolvedValue(vi.fn());
    mocks.downloadVersion.mockResolvedValue(undefined);
    mocks.checkJavaCompatibility.mockResolvedValue({ compatible: true });
    mocks.validateVersionFiles.mockResolvedValue(['missing.jar']);
    mocks.confirm.mockResolvedValue(true);
  });

  it('未登录时引导账户设置并跳过启动预检', async () => {
    mocks.isLoggedIn = false;
    const redirect = vi.fn();
    const scope = effectScope();
    const launch = scope.run(() => useGameLaunch(redirect))!;
    expect(await launch.launchInstance('A')).toBe(false);
    expect(redirect).toHaveBeenCalledOnce();
    expect(mocks.validateVersionFiles).not.toHaveBeenCalled();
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
    expect(mocks.validateVersionFiles.mock.calls).toEqual([['A', path]]);
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', path, undefined);
  });

  it('更换 Java 重启时按临时 JVM 校验、修复并复查', async () => {
    mocks.validateVersionFiles.mockResolvedValueOnce(['native.jar']).mockResolvedValue([]);
    const { relaunchWithJava } = setup();
    const path = 'C:/java32/bin/java.exe';
    expect(await relaunchWithJava('A', path)).toBe(true);
    expect(mocks.validateVersionFiles.mock.calls).toEqual([
      ['A', path],
      ['A', path],
    ]);
    expect(mocks.downloadVersion).toHaveBeenCalledWith('A', 'auto', 'background', expect.any(String), path);
  });

  it('修复后仍有缺失时不循环修复也不启动', async () => {
    const { launchInstance } = setup();
    expect(await launchInstance('A')).toBe(false);
    expect(mocks.downloadVersion).toHaveBeenCalledOnce();
    expect(mocks.downloadVersion).toHaveBeenCalledWith('A', 'auto', 'background', expect.any(String), undefined);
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
      hardBlock: true,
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
    expect(mocks.launchInstance).toHaveBeenCalledWith('A', undefined, true);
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
