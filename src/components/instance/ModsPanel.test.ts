// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent } from 'vue';

/**
 * 面板直接用 services 里的三个 API；这里整体替换掉，避免真的走 Tauri invoke。
 * vi.hoisted 保证 mock 工厂先于组件模块求值。
 */
const services = vi.hoisted(() => ({
  configApi: { loadConfigKey: vi.fn() },
  instanceApi: {
    getMods: vi.fn(),
    setModEnabled: vi.fn(),
    deleteMod: vi.fn(),
  },
  modApi: {
    checkModUpdates: vi.fn(),
    updateMod: vi.fn(),
    updateAllMods: vi.fn(),
  },
}));

vi.mock('../../services', () => services);
// 失败路径会写一条错误日志，测试里没必要连带打一屏堆栈
vi.mock('../../utils/logger', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../utils/logger')>();
  return { ...actual, logError: vi.fn(), logWarn: vi.fn() };
});

import ModsPanel from './ModsPanel.vue';
import { mountComponent, settle } from '../../test/mount';
import { useNotificationStore } from '../../stores/notificationStore';
import type { ModInfo } from '../../types/events';

/** v-virtual-scroll 依赖真实布局，测试里换成「全部渲染」的桩 */
const VirtualScrollStub = defineComponent({
  name: 'VVirtualScroll',
  props: {
    items: { type: Array, default: () => [] },
  },
  methods: {
    scrollToIndex() {},
  },
  template: `<div class="virtual-scroll-stub">
    <template v-for="item in items" :key="item.fileName">
      <slot :item="item" />
    </template>
  </div>`,
});

const MODS: ModInfo[] = [
  { fileName: 'sodium.jar', displayName: 'Sodium', version: '0.5.8', enabled: true, size: 1024 },
  { fileName: 'iris.jar', displayName: 'Iris Shaders', version: null, enabled: false, size: 2048 },
];

const SODIUM_REPORT = {
  total: 2,
  matched: 1,
  updates: [
    {
      fileName: 'sodium.jar',
      versionId: 'sodium-new',
      expectedSha1: 'source-hash',
      projectId: 'sodium',
      versionNumber: '0.6.0',
    },
  ],
};

function mountPanel() {
  return mountComponent(ModsPanel, {
    props: { instanceName: 'Test Instance', gameVersion: '1.20.1', loader: 'fabric' },
    global: {
      stubs: {
        'v-virtual-scroll': VirtualScrollStub,
        'v-dialog': {
          props: ['modelValue'],
          template: '<section v-if="modelValue" class="dialog"><slot /></section>',
        },
      },
    },
  });
}

describe('ModsPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    services.configApi.loadConfigKey.mockResolvedValue('true');
    services.instanceApi.getMods.mockResolvedValue(MODS.map((mod) => ({ ...mod })));
    services.instanceApi.setModEnabled.mockResolvedValue(undefined);
    services.modApi.checkModUpdates.mockResolvedValue({ total: 2, matched: 0, updates: [] });
    services.modApi.updateMod.mockResolvedValue({
      installed: [
        {
          versionId: 'sodium-new',
          projectId: 'sodium',
          name: 'Sodium',
          versionNumber: '0.6.0',
          fileName: 'sodium-0.6.0.jar',
        },
      ],
    });
  });

  it('挂载后加载并渲染模组列表', async () => {
    const wrapper = mountPanel();
    await settle();

    expect(services.instanceApi.getMods).toHaveBeenCalledWith('Test Instance');
    expect(wrapper.text()).toContain('Sodium');
    expect(wrapper.text()).toContain('Iris Shaders');
  });

  it('打开或切换实例只读取本地模组，检查更新也不会自动安装', async () => {
    const wrapper = mountPanel();
    await settle();
    await wrapper.setProps({ instanceName: 'Custom Pack' });
    await settle();
    expect(services.instanceApi.getMods).toHaveBeenCalledWith('Custom Pack');
    expect(services.modApi.checkModUpdates).not.toHaveBeenCalled();
    services.modApi.checkModUpdates.mockResolvedValue({
      total: 2,
      matched: 1,
      updates: [{ fileName: 'sodium.jar', versionId: 'new', projectId: 'sodium', versionNumber: '0.6.0' }],
    });
    await wrapper
      .findAll('button')
      .find((button) => button.text().includes('检查更新'))!
      .trigger('click');
    await settle();
    expect(services.modApi.checkModUpdates).toHaveBeenCalledOnce();
    expect(services.modApi.updateMod).not.toHaveBeenCalled();
    expect(services.instanceApi.setModEnabled).not.toHaveBeenCalled();
  });

  it('切换开关时按相反状态写回并通知父级刷新', async () => {
    const wrapper = mountPanel();
    await settle();

    const switches = wrapper.findAll('input[type="checkbox"]');
    expect(switches.length).toBe(2);

    // 第二个是禁用状态的 Iris，点一下应当启用
    await switches[1].setValue(true);
    await settle();

    expect(services.instanceApi.setModEnabled).toHaveBeenCalledWith('Test Instance', 'iris.jar', true);
    expect(wrapper.emitted('changed')).toHaveLength(1);
  });

  it('写回失败时提示错误且不改动列表状态', async () => {
    services.instanceApi.setModEnabled.mockRejectedValue(new Error('磁盘只读'));
    const wrapper = mountPanel();
    await settle();

    const store = useNotificationStore();
    const errorSpy = vi.spyOn(store, 'error');

    const switches = wrapper.findAll('input[type="checkbox"]');
    await switches[1].setValue(true);
    await settle();

    expect(errorSpy).toHaveBeenCalled();
    expect(wrapper.emitted('changed')).toBeUndefined();
  });

  it('检查结果先于初始列表返回时，加载完成后仍可更新', async () => {
    const loading = Promise.withResolvers<ModInfo[]>();
    services.instanceApi.getMods.mockReturnValueOnce(loading.promise);
    services.modApi.checkModUpdates.mockResolvedValue(SODIUM_REPORT);
    const wrapper = mountPanel();
    await settle();
    await wrapper
      .findAll('button')
      .find((button) => button.text().includes('检查更新'))!
      .trigger('click');
    await settle();
    loading.resolve(MODS.map((mod) => ({ ...mod })));
    await settle();
    expect(services.instanceApi.getMods).toHaveBeenCalledOnce();
    expect(wrapper.text()).toContain('全部更新');
    expect(wrapper.find('button[aria-label="更新 Sodium"]').exists()).toBe(true);
    wrapper.unmount();
  });

  it('手动添加文件后检查更新会刷新列表并保留新模组的更新', async () => {
    services.instanceApi.getMods.mockResolvedValueOnce([MODS[1]]);
    services.modApi.checkModUpdates.mockResolvedValue(SODIUM_REPORT);
    const wrapper = mountPanel();
    await settle();
    expect(wrapper.text()).not.toContain('Sodium');
    await wrapper
      .findAll('button')
      .find((button) => button.text().includes('检查更新'))!
      .trigger('click');
    await settle();
    expect(services.instanceApi.getMods).toHaveBeenCalledTimes(2);
    await wrapper.get('button[aria-label="更新 Sodium"]').trigger('click');
    await settle();
    expect(services.modApi.updateMod).toHaveBeenCalledWith('Test Instance', 'sodium.jar', 'sodium-new', 'source-hash');
    wrapper.unmount();
  });

  it.each(['检查中', '检查后'])('%s启停仍保留更新标记，全部更新使用改名后的文件', async (timing) => {
    const check = Promise.withResolvers<typeof SODIUM_REPORT>();
    services.modApi.checkModUpdates.mockReturnValueOnce(check.promise);
    const wrapper = mountPanel();
    await settle();

    const checkButton = wrapper.findAll('button').find((button) => button.text().includes('检查更新'))!;
    await checkButton.trigger('click');
    if (timing === '检查后') check.resolve(SODIUM_REPORT);
    await settle();

    let sodiumRow = wrapper.findAll('.v-list-item').find((row) => row.text().includes('Sodium'))!;
    await sodiumRow.find('input[type="checkbox"]').setValue(false);
    await settle();
    if (timing === '检查中') check.resolve(SODIUM_REPORT);
    await settle();

    sodiumRow = wrapper.findAll('.v-list-item').find((row) => row.text().includes('Sodium'))!;
    expect(sodiumRow.text()).toContain('0.6.0');

    const updateAllButton = wrapper.findAll('button').find((button) => button.text().includes('全部更新'))!;
    await updateAllButton.trigger('click');
    await settle();

    expect(services.modApi.updateMod).toHaveBeenCalledWith(
      'Test Instance',
      'sodium.jar.disabled',
      'sodium-new',
      'source-hash',
      expect.any(String),
    );
    wrapper.unmount();
  });

  it('同一轮全部更新共享备份标识，再次点击使用新的标识', async () => {
    services.modApi.checkModUpdates.mockResolvedValue({
      total: 2,
      matched: 2,
      updates: MODS.map(({ fileName }) => ({ fileName, versionId: 'new', expectedSha1: 'old', versionNumber: '2' })),
    });
    const wrapper = mountPanel();
    await settle();
    for (let round = 0; round < 2; round++) {
      for (const label of ['检查更新', '全部更新']) {
        await wrapper
          .findAll('button')
          .find((button) => button.text().includes(label))!
          .trigger('click');
        await settle();
      }
    }
    const ids = services.modApi.updateMod.mock.calls.map((call) => call[4]);
    expect(ids).toEqual([expect.any(String), ids[0], expect.any(String), ids[2]]);
    expect(ids[0]).not.toBe(ids[2]);
    wrapper.unmount();
  });

  it('删除最后一个待更新的模组后移除全部更新按钮', async () => {
    const report = {
      total: 2,
      matched: 1,
      updates: [{ fileName: 'sodium.jar', versionId: 'new', versionNumber: '2' }],
    };
    services.modApi.checkModUpdates.mockResolvedValue(report);
    const wrapper = mountPanel();
    await settle();
    const check = wrapper.findAll('button').find((button) => button.text().includes('检查更新'))!;
    await check.trigger('click');
    await settle();
    expect(wrapper.text()).toContain('全部更新');

    // 再次检查的旧结果在删除成功后、列表刷新前返回。
    const checking = Promise.withResolvers<typeof report>();
    const refreshing = Promise.withResolvers<ModInfo[]>();
    services.modApi.checkModUpdates.mockReturnValueOnce(checking.promise);
    await check.trigger('click');
    await wrapper.get('button[aria-label="删除 Sodium"]').trigger('click');
    services.instanceApi.getMods.mockReturnValueOnce(refreshing.promise);
    await wrapper
      .findAll('.dialog button')
      .find((button) => button.text().includes('删除'))!
      .trigger('click');
    await settle();
    expect(services.instanceApi.deleteMod).toHaveBeenCalledWith('Test Instance', 'sodium.jar');
    expect(wrapper.text()).not.toContain('全部更新');
    checking.resolve(report);
    await settle();
    refreshing.resolve([MODS[1]]);
    await settle();
    expect(wrapper.text()).not.toContain('全部更新');
    expect(wrapper.text()).toContain('Iris Shaders');
    expect(useNotificationStore().notifications.at(-1)?.message).toContain('可更新 0 个');
    wrapper.unmount();
  });

  it('更新单个模组期间禁用该模组的启停和删除', async () => {
    services.modApi.checkModUpdates.mockResolvedValue({
      total: 2,
      matched: 1,
      updates: [
        {
          fileName: 'sodium.jar',
          versionId: 'sodium-new',
          expectedSha1: 'source-hash',
          projectId: 'sodium',
          versionNumber: '0.6.0',
        },
      ],
    });
    let finishUpdate!: () => void;
    services.modApi.updateMod.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finishUpdate = () =>
            resolve({
              installed: [
                {
                  versionId: 'sodium-new',
                  projectId: 'sodium',
                  name: 'Sodium',
                  versionNumber: '0.6.0',
                  fileName: 'sodium-0.6.0.jar',
                },
              ],
            });
        }),
    );
    const wrapper = mountPanel();
    await settle();

    const checkButton = wrapper.findAll('button').find((button) => button.text().includes('检查更新'))!;
    await checkButton.trigger('click');
    await settle();

    const sodiumRow = wrapper.findAll('.v-list-item').find((row) => row.text().includes('Sodium'))!;
    await sodiumRow.find('button[aria-label="更新 Sodium"]').trigger('click');
    await settle();

    const updatingRow = wrapper.findAll('.v-list-item').find((row) => row.text().includes('Sodium'))!;
    expect(updatingRow.find('input[type="checkbox"]').attributes('disabled')).toBeDefined();
    expect(updatingRow.find('button[aria-label="删除 Sodium"]').attributes('disabled')).toBeDefined();

    finishUpdate();
    await settle();
  });

  it('网络错误允许重试，文件变更则移除过期结果并刷新', async () => {
    services.modApi.checkModUpdates.mockResolvedValue({
      total: 2,
      matched: 1,
      updates: [
        { fileName: 'sodium.jar', expectedSha1: 'old', versionId: 'new', projectId: 'sodium', versionNumber: '0.6.0' },
      ],
    });
    services.modApi.updateMod
      .mockRejectedValueOnce({ code: 'http' })
      .mockRejectedValueOnce({ code: 'update_source_changed' });
    const wrapper = mountPanel();
    try {
      await settle();
      await wrapper
        .findAll('button')
        .find((button) => button.text().includes('检查更新'))!
        .trigger('click');
      await settle();
      const selector = 'button[aria-label="更新 Sodium"]';
      await wrapper.get(selector).trigger('click');
      await settle();
      await wrapper.get(selector).trigger('click');
      await settle();
      expect(wrapper.find(selector).exists()).toBe(false);
      expect(services.instanceApi.getMods).toHaveBeenCalledTimes(2);
    } finally {
      wrapper.unmount();
    }
  });

  it('原版保留本地模组列表，提前禁用不支持的在线操作', async () => {
    const wrapper = mountPanel();
    await wrapper.setProps({ loader: 'None' });
    await settle();
    expect(wrapper.text()).toContain('未检测到受支持的模组加载器');
    expect(wrapper.text()).toContain('Sodium');
    for (const icon of ['mdi-plus', 'mdi-update']) {
      expect(wrapper.get('.' + icon).element.closest('button')?.disabled).toBe(true);
    }
    wrapper.unmount();
  });
  it('搜索框按名称过滤列表', async () => {
    const wrapper = mountPanel();
    await settle();

    const search = wrapper.find('input[type="text"]');
    await search.setValue('sod');
    await settle();

    expect(wrapper.text()).toContain('Sodium');
    expect(wrapper.text()).not.toContain('Iris Shaders');
  });
});
