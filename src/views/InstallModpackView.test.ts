// @vitest-environment happy-dom
import { listen } from '@tauri-apps/api/event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const route = vi.hoisted(() => ({ query: {} as Record<string, string | undefined> }));
const router = vi.hoisted(() => ({ back: vi.fn(), push: vi.fn() }));

vi.mock('vue-router', () => ({
  useRoute: () => route,
  useRouter: () => router,
  onBeforeRouteLeave: () => {},
}));

const services = vi.hoisted(() => ({
  configApi: { getGameDir: async () => 'game' },
  modpackApi: {
    getModrinthModpackVersions: vi.fn(),
    previewLocalModpack: vi.fn(),
    installModrinthModpack: vi.fn(),
    installLocalModpack: vi.fn(),
    cancelModpackInstall: vi.fn(),
  },
  instanceApi: { checkInstanceNameAvailable: vi.fn(), checkManualDownloads: vi.fn() },
  logApi: { openContent: vi.fn() },
  versionApi: {
    validateVersionFiles: vi.fn(),
    downloadVersion: vi.fn(),
    cancelDownload: vi.fn(),
  },
  curseforgeApi: { getModpackVersions: vi.fn(), installModpack: vi.fn() },
}));

vi.mock('../services', () => services);
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
// 失败路径会写一条错误日志，测试里没必要连带打一屏堆栈
vi.mock('../utils/logger', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../utils/logger')>();
  return { ...actual, logError: vi.fn(), logWarn: vi.fn() };
});

import InstallModpackView from './InstallModpackView.vue';
import { mountComponent, settle } from '../test/mount';
import { useNotificationStore } from '../stores/notificationStore';
import type { ModrinthVersion } from '../types/events';

function makeVersion(overrides: Partial<ModrinthVersion>): ModrinthVersion {
  return {
    id: 'version-id',
    name: 'Integrated Pack',
    version_number: '1.0.0',
    game_versions: ['1.20.1'],
    loaders: ['fabric'],
    featured: false,
    date_published: '2026-01-01T00:00:00Z',
    downloads: 100,
    files: [],
    dependencies: [],
    ...overrides,
  };
}

const VERSIONS: ModrinthVersion[] = [
  makeVersion({ id: 'forge-1', version_number: '1.0.0', game_versions: ['1.19.2'], loaders: ['forge'] }),
  makeVersion({ id: 'fabric-2', version_number: '2.0.0', game_versions: ['1.20.1'], loaders: ['fabric'] }),
];

const PREVIEW = {
  path: 'D:/packs/demo.mrpack',
  name: 'Demo Pack',
  versionId: 'demo-1.0.0',
  summary: null,
  minecraft: '1.20.1',
  loader: 'fabric',
  loaderVersion: '0.15.0',
  fileCount: 12,
  totalSize: 1024 * 1024,
  suggestedInstanceName: 'Demo Pack',
};

describe('InstallModpackView', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    route.query = {};
    services.instanceApi.checkInstanceNameAvailable.mockResolvedValue({
      is_valid: true,
      error_message: null,
    });
    services.versionApi.validateVersionFiles.mockResolvedValue([]);
    services.modpackApi.installModrinthModpack.mockResolvedValue(undefined);
    services.versionApi.downloadVersion.mockResolvedValue(undefined);
  });

  it('在线安装：加载版本、默认选中第一个加载器并完成安装', async () => {
    route.query = { projectId: 'proj-1', title: 'Integrated Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);

    const wrapper = mountComponent(InstallModpackView);
    await settle();

    expect(services.modpackApi.getModrinthModpackVersions).toHaveBeenCalledWith('proj-1');
    // 加载器优先级 forge > fabric，所以默认选中 1.19.2 的 forge 版本
    expect(wrapper.find('.install-btn').attributes('disabled')).toBeUndefined();

    await wrapper.find('.install-btn').trigger('click');
    await settle();

    expect(services.modpackApi.installModrinthModpack).toHaveBeenCalledWith(
      {
        modpack_id: 'proj-1',
        version_id: 'forge-1',
        instance_name: 'Integrated Pack',
        install_path: 'game',
      },
      expect.any(String),
    );
    expect(services.versionApi.validateVersionFiles).toHaveBeenCalledWith('Integrated Pack', undefined, 'game');
    expect(router.push).toHaveBeenCalledWith({ name: 'instance-detail', params: { name: 'Integrated Pack' } });
  });

  it.each([{ loader: 'fabric' }, { gameVersion: '1.20.1' }, { loader: 'Fabric', gameVersion: '1.20.1' }])(
    '优先选择与筛选条件匹配的单个文件 %o',
    async (filters) => {
      route.query = { projectId: 'proj', title: 'Sky', ...filters };
      services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
      const w = mountComponent(InstallModpackView);
      await settle();
      await w.get('.install-btn').trigger('click');
      await settle();
      expect(services.modpackApi.installModrinthModpack).toHaveBeenCalledWith(
        expect.objectContaining({ version_id: 'fabric-2' }),
        expect.any(String),
      );
      w.unmount();
    },
  );

  it('未标注加载器的整合包按清单安装', async () => {
    route.query = { projectId: 'proj', title: 'Sky', gameVersion: '1.7.10' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue([
      makeVersion({ loaders: [], game_versions: ['1.7.10'] }),
    ]);
    const w = mountComponent(InstallModpackView);
    await settle();
    expect(w.get('.install-btn').attributes('disabled')).toBeUndefined();
    await w.get('.install-btn').trigger('click');
    await settle();
    expect(services.modpackApi.installModrinthModpack).toHaveBeenCalledWith(
      expect.objectContaining({ version_id: 'version-id' }),
      expect.any(String),
    );
    w.unmount();
  });

  it('两个条件各有匹配但没有共同文件时不默认安装其他版本', async () => {
    route.query = { projectId: 'proj', title: 'Sky', loader: 'fabric', gameVersion: '1.19.2', source: 'curseforge' };
    services.curseforgeApi.getModpackVersions.mockResolvedValue(VERSIONS);
    const w = mountComponent(InstallModpackView);
    await settle();
    expect(w.get('[data-testid="filter-mismatch"]').text()).toContain('1.19.2 · fabric');
    expect(w.get('.install-btn').attributes('disabled')).toBeDefined();
    expect(services.curseforgeApi.installModpack).not.toHaveBeenCalled();
    w.unmount();
  });

  it('获取整合包版本失败时展示重试，重试成功后可以安装', async () => {
    route.query = { projectId: 'proj', title: 'Sky' };
    services.modpackApi.getModrinthModpackVersions
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(VERSIONS);
    const w = mountComponent(InstallModpackView);
    await settle();
    expect(w.text()).not.toContain('无可用版本');
    await w
      .findAll('button')
      .find((b) => b.text().includes('重试'))!
      .trigger('click');
    await settle();
    expect(w.get('.install-btn').attributes('disabled')).toBeUndefined();
    w.unmount();
  });

  it('手动下载文件复查通过后才进入游戏文件校验', async () => {
    route.query = { projectId: 'proj', title: 'Sky', source: 'curseforge' };
    const pending = [{ name: 'demo.jar', url: 'https://www.curseforge.com/projects/1/files/2' }];
    services.curseforgeApi.getModpackVersions.mockResolvedValue(VERSIONS);
    services.curseforgeApi.installModpack.mockResolvedValue(pending);
    services.instanceApi.checkManualDownloads.mockResolvedValueOnce(pending).mockResolvedValueOnce([]);
    const w = mountComponent(InstallModpackView);
    await settle();
    await w.get('.install-btn').trigger('click');
    await settle();
    expect(w.text()).not.toContain('100%');
    await w
      .findAll('button')
      .find((b) => b.text().includes('打开 mods'))!
      .trigger('click');
    expect(services.logApi.openContent).toHaveBeenCalledWith('Sky', 'modsFolder');
    const check = () =>
      w
        .findAll('button')
        .find((b) => b.text().includes('重新检查文件'))!
        .trigger('click');
    await check();
    await settle();
    expect(services.instanceApi.checkManualDownloads).toHaveBeenCalledWith('Sky', {}, 'game');
    expect(services.versionApi.validateVersionFiles).not.toHaveBeenCalled();
    expect(w.text()).toContain('demo.jar');
    expect(router.push).not.toHaveBeenCalled();
    await check();
    await settle();
    expect(services.versionApi.validateVersionFiles).toHaveBeenCalledWith('Sky', undefined, 'game');
    expect(router.push).toHaveBeenCalledWith({ name: 'instance-detail', params: { name: 'Sky' } });
    w.unmount();
  });

  it('整合包补全使用独立的取消通道', async () => {
    route.query = { projectId: 'proj-1', title: 'Integrated Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.versionApi.validateVersionFiles.mockResolvedValueOnce(['client.jar']);
    const wrapper = mountComponent(InstallModpackView);
    await settle();
    await wrapper.find('.install-btn').trigger('click');
    await settle();
    expect(services.versionApi.downloadVersion.mock.calls[0]?.[2]).toBe('pack');
  });

  it('补齐后仍有缺失文件时停留在当前页并允许重试', async () => {
    route.query = { projectId: 'proj', title: 'Sky' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.versionApi.validateVersionFiles
      .mockResolvedValueOnce(['client.jar'])
      .mockResolvedValueOnce(['client.jar']);
    const w = mountComponent(InstallModpackView);
    await settle();
    await w.get('.install-btn').trigger('click');
    await settle();
    expect(router.push).not.toHaveBeenCalled();
    expect(w.text()).toContain('自动补齐未完成');
    await w
      .findAll('button')
      .find((b) => b.text().includes('重试补齐'))!
      .trigger('click');
    await settle();
    expect(router.push).toHaveBeenCalledWith({ name: 'instance-detail', params: { name: 'Sky' } });
    w.unmount();
  });

  it('安装失败时提示错误，停留在当前页面', async () => {
    route.query = { projectId: 'proj-1', title: 'Integrated Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.modpackApi.installModrinthModpack.mockRejectedValue(new Error('磁盘空间不足：需要约 2.0 GB'));

    const wrapper = mountComponent(InstallModpackView);
    await settle();

    const store = useNotificationStore();
    const errorSpy = vi.spyOn(store, 'error');

    await wrapper.find('.install-btn').trigger('click');
    await settle();

    expect(errorSpy).toHaveBeenCalledWith(expect.any(String), expect.stringContaining('磁盘空间不足'), true);
    expect(router.push).not.toHaveBeenCalled();
  });

  it('取消安装走 info 提示，不当成失败', async () => {
    route.query = { projectId: 'proj-1', title: 'Integrated Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.modpackApi.installModrinthModpack.mockRejectedValue({
      code: 'cancelled',
      message: '操作已取消',
    });

    const wrapper = mountComponent(InstallModpackView);
    await settle();

    const store = useNotificationStore();
    const infoSpy = vi.spyOn(store, 'info');
    const errorSpy = vi.spyOn(store, 'error');

    await wrapper.find('.install-btn').trigger('click');
    await settle();

    expect(infoSpy).toHaveBeenCalled();
    expect(errorSpy).not.toHaveBeenCalled();
  });

  it('本地整合包：读取预览后按建议实例名安装', async () => {
    route.query = { file: 'D:/packs/demo.mrpack' };
    services.modpackApi.previewLocalModpack.mockResolvedValue(PREVIEW);
    services.modpackApi.installLocalModpack.mockResolvedValue([]);

    const wrapper = mountComponent(InstallModpackView);
    await settle();

    expect(services.modpackApi.previewLocalModpack).toHaveBeenCalledWith('D:/packs/demo.mrpack');
    expect(wrapper.text()).toContain('待下载文件');
    expect(wrapper.text()).toContain('1.20.1');

    await wrapper.find('.install-btn').trigger('click');
    await settle();

    expect(services.modpackApi.installLocalModpack).toHaveBeenCalledWith(
      {
        filePath: 'D:/packs/demo.mrpack',
        instanceName: 'Demo Pack',
        expectedGameDir: 'game',
      },
      expect.any(String),
    );
  });

  it('实例名被占用时禁用安装按钮', async () => {
    route.query = { projectId: 'proj-1', title: 'Integrated Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.instanceApi.checkInstanceNameAvailable.mockResolvedValue({
      is_valid: false,
      error_message: '实例名称已存在',
    });

    const wrapper = mountComponent(InstallModpackView);
    await settle();

    expect(wrapper.text()).toContain('实例名称已存在');
    expect(wrapper.find('.install-btn').attributes('disabled')).toBeDefined();
  });

  it('补齐文件时按 KB/s 换算网速，忽略其他任务进度', async () => {
    route.query = { projectId: 'proj-1', title: 'Demo Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.versionApi.validateVersionFiles.mockResolvedValueOnce(['client.jar']);
    services.versionApi.downloadVersion.mockImplementationOnce(() => new Promise(() => {}));
    const w = mountComponent(InstallModpackView);
    await settle();
    await w.find('.install-btn').trigger('click');
    await settle();
    const cb = vi.mocked(listen).mock.calls.find((c) => c[0] === 'download-progress')![1] as unknown as (event: {
      payload: unknown;
    }) => void;
    cb({
      payload: {
        owner: 'pack',
        operation_id: services.versionApi.downloadVersion.mock.calls[0][3],
        speed: 1024,
        status: 'downloading',
        percent: 50,
        bytes_downloaded: 1024,
        total_bytes: 2048,
      },
    });
    await settle();
    expect(w.text()).toContain('1.00 MB/s');
    cb({ payload: { owner: 'pack', operation_id: 'stale', speed: 2048, percent: 12, status: 'downloading' } });
    await settle();
    expect(w.text()).toContain('1.00 MB/s');
  });
  it('等待手动下载时可以稍后启动，无需取消已完成的任务', async () => {
    route.query = { file: 'D:/packs/demo.mrpack' };
    services.modpackApi.previewLocalModpack.mockResolvedValue(PREVIEW);
    services.modpackApi.installLocalModpack.mockResolvedValue([{ name: 'demo.jar', url: '' }]);
    services.modpackApi.cancelModpackInstall.mockResolvedValue(undefined);
    const w = mountComponent(InstallModpackView);
    await settle();
    await w.find('.install-btn').trigger('click');
    await settle();
    expect(w.text()).toContain('demo.jar');
    const cancel = w.findAll('button').find((b) => b.text().trim() === '稍后启动')!;
    await cancel.trigger('click');
    await settle();
    expect(services.modpackApi.cancelModpackInstall).not.toHaveBeenCalled();
    expect(router.push).toHaveBeenCalledWith('/instance-manager');
    expect(w.text()).not.toContain('继续完成安装');
  });
  it('取消请求失败后可以再次取消', async () => {
    route.query = { projectId: 'proj-1', title: 'Demo Pack' };
    services.modpackApi.getModrinthModpackVersions.mockResolvedValue(VERSIONS);
    services.modpackApi.installModrinthModpack.mockImplementationOnce(() => new Promise(() => {}));
    services.modpackApi.cancelModpackInstall.mockRejectedValueOnce(new Error('ipc'));
    const w = mountComponent(InstallModpackView);
    await settle();
    await w.find('.install-btn').trigger('click');
    await settle();
    const btn = w.findAll('button').find((b) => b.text().trim() === '取消')!;
    await btn.trigger('click');
    await settle();
    expect(services.modpackApi.cancelModpackInstall).toHaveBeenCalled();
    expect(btn.attributes('disabled')).toBeUndefined();
    await btn.trigger('click');
    expect(services.modpackApi.cancelModpackInstall).toHaveBeenCalledTimes(2);
  });
});
