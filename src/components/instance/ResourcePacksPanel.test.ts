// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from 'vitest';

const services = vi.hoisted(() => ({
  configApi: { loadConfigKey: vi.fn() },
  resourcePackApi: {
    getResourcePacks: vi.fn(),
    setResourcePackEnabled: vi.fn(),
    deleteResourcePack: vi.fn(),
    importResourcePacks: vi.fn(),
    openFolder: vi.fn(),
    checkUpdates: vi.fn(),
    updateResourcePack: vi.fn(),
  },
}));

vi.mock('../../services', () => services);
vi.mock('../../utils/logger', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../utils/logger')>();
  return { ...actual, logError: vi.fn(), logWarn: vi.fn() };
});

import ResourcePacksPanel from './ResourcePacksPanel.vue';
import { mountComponent, settle } from '../../test/mount';
import { useNotificationStore } from '../../stores/notificationStore';
import type { ResourcePackInfo } from '../../types/events';

const PACKS: ResourcePackInfo[] = [
  {
    fileName: 'alpha.zip',
    displayName: 'Alpha',
    description: null,
    minFormat: 15,
    maxFormat: 15,
    compatibility: 'compatible',
    enabled: true,
    size: 1024,
    isDirectory: false,
    iconDataUrl: null,
  },
  {
    fileName: 'beta.zip',
    displayName: 'Beta',
    description: null,
    minFormat: 15,
    maxFormat: 15,
    compatibility: 'compatible',
    enabled: false,
    size: 2048,
    isDirectory: false,
    iconDataUrl: null,
  },
  {
    fileName: 'charlie.zip',
    displayName: 'Charlie',
    description: null,
    minFormat: 15,
    maxFormat: 15,
    compatibility: 'compatible',
    enabled: false,
    size: 4096,
    isDirectory: false,
    iconDataUrl: null,
  },
];

function mountPanel() {
  return mountComponent(ResourcePacksPanel, {
    props: { instanceName: 'Test Instance', gameVersion: '1.20.1' },
    global: { stubs: { ResourcePackBrowserDialog: true } },
  });
}

function packRow(wrapper: ReturnType<typeof mountPanel>, name: string) {
  return wrapper.findAll('.v-list-item').find((row) => row.text().includes(name))!;
}

describe('ResourcePacksPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    services.configApi.loadConfigKey.mockResolvedValue('true');
    services.resourcePackApi.getResourcePacks.mockResolvedValue(PACKS.map((pack) => ({ ...pack })));
    services.resourcePackApi.setResourcePackEnabled.mockResolvedValue(undefined);
  });

  it('启停成功后局部更新状态并重排，不重新读取资源包列表', async () => {
    const wrapper = mountPanel();
    await settle();

    const charlieRow = packRow(wrapper, 'Charlie');
    await charlieRow.find('input[type="checkbox"]').setValue(true);
    await settle();

    expect(services.resourcePackApi.setResourcePackEnabled).toHaveBeenCalledWith('Test Instance', 'charlie.zip', true);
    expect(services.resourcePackApi.getResourcePacks).toHaveBeenCalledTimes(1);
    expect(wrapper.findAll('.v-list-item-title').map((title) => title.text())).toEqual(['Alpha', 'Charlie', 'Beta']);
    const updatedRow = packRow(wrapper, 'Charlie');
    expect((updatedRow.find('input[type="checkbox"]').element as HTMLInputElement).checked).toBe(true);
    expect(wrapper.emitted('changed')).toHaveLength(1);
  });

  it('启停失败时保留原状态且不刷新列表', async () => {
    services.resourcePackApi.setResourcePackEnabled.mockRejectedValue(new Error('磁盘只读'));
    const wrapper = mountPanel();
    await settle();
    const errorSpy = vi.spyOn(useNotificationStore(), 'error');

    const charlieRow = packRow(wrapper, 'Charlie');
    await charlieRow.find('input[type="checkbox"]').setValue(true);
    await settle();

    expect(errorSpy).toHaveBeenCalled();
    expect(services.resourcePackApi.getResourcePacks).toHaveBeenCalledTimes(1);
    expect(wrapper.findAll('.v-list-item-title').map((title) => title.text())).toEqual(['Alpha', 'Beta', 'Charlie']);
    const unchangedRow = packRow(wrapper, 'Charlie');
    expect((unchangedRow.find('input[type="checkbox"]').element as HTMLInputElement).checked).toBe(false);
    expect(wrapper.emitted('changed')).toBeUndefined();
  });
});
