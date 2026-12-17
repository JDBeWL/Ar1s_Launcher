// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mountComponent, settle } from '../test/mount';
import InstanceManagerView from './InstanceManagerView.vue';
import CustomInstallForm from '../components/add-instance/CustomInstallForm.vue';

const mocks = vi.hoisted(() => ({
  getDeletionInfo: vi.fn(),
  deleteInstance: vi.fn(),
  validateInstanceName: vi.fn(),
  createInstance: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('../services', () => ({
  instanceApi: {
    getInstances: async () => ['A', 'B'].map((name) => ({ id: name, name, version: '1.20.1', path: name })),
    getDeletionInfo: mocks.getDeletionInfo,
    deleteInstance: mocks.deleteInstance,
  },
  api: {
    instance: { validateInstanceName: mocks.validateInstanceName, createInstance: mocks.createInstance },
    version: { getVersions: async () => ({ versions: [] }), validateVersionFiles: async () => [] },
    loader: { getAvailableLoaders: async () => ({}) },
  },
}));
vi.mock('../composables/useGameLaunch', () => ({ useGameLaunch: () => ({}) }));
vi.mock('../composables/useDiagnosticsExport', () => ({ useDiagnosticsExport: () => ({}) }));
vi.mock('../stores/settings', () => ({ useSettingsStore: () => ({}) }));
vi.mock('../utils/logger', () => ({ logError: vi.fn() }));

function mountPage(component: typeof InstanceManagerView | typeof CustomInstallForm) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  });
  const wrapper = mountComponent(component, {
    global: {
      plugins: [router],
      stubs: {
        VDialog: { props: ['modelValue'], template: '<section v-if="modelValue" class="dialog"><slot /></section>' },
        InstanceCard: true,
        ExportModpackDialog: true,
        VersionFilter: true,
        VSelect: true,
      },
    },
  });
  return { wrapper, router };
}

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.setItem('instanceViewMode', 'grid');
});

it('实例创建失败留在表单，重试成功才导航', async () => {
  const { wrapper, router } = mountPage(CustomInstallForm);
  try {
    await settle();
    const push = vi.spyOn(router, 'push');
    wrapper.getComponent({ name: 'VSelect' }).vm.$emit('update:modelValue', { id: '1.20.1', type: 'release' });
    await settle();
    const button = () => wrapper.get('.preview button');
    mocks.validateInstanceName.mockResolvedValue({ is_valid: true });
    mocks.createInstance.mockRejectedValueOnce(new Error('创建失败')).mockResolvedValueOnce(undefined);
    await button().trigger('click');
    await vi.waitFor(() => expect(mocks.createInstance).toHaveBeenCalledTimes(1));
    await vi.waitFor(() => expect(button().attributes('disabled')).toBeUndefined(), { timeout: 2500 });
    expect(push).not.toHaveBeenCalled();
    await button().trigger('click');
    await settle();
    expect(push).toHaveBeenCalledWith('/instance-manager');
  } finally {
    wrapper.unmount();
  }
});

it('删除时提示存档和备份风险，旧统计不能覆盖当前实例', async () => {
  const first = Promise.withResolvers<unknown>();
  mocks.getDeletionInfo
    .mockReturnValueOnce(first.promise)
    .mockResolvedValueOnce({ worlds: 2, backups: 3, bytes: 2048 });
  const { wrapper } = mountPage(InstanceManagerView);
  try {
    await settle();
    const cards = wrapper.findAllComponents({ name: 'InstanceCard' });
    for (const card of cards) {
      card.vm.$emit('delete', card.props('instance'));
      await settle();
    }
    first.resolve({ worlds: 99, backups: 99, bytes: 1024 });
    await settle();
    const dialog = wrapper.get('.dialog');
    expect(dialog.text()).toContain('永久删除');
    expect(dialog.text()).toContain('2 个存档、3 份备份');
    expect(dialog.text()).toContain('2 KB');
    const confirm = dialog.findAll('button').at(-1)!;
    expect(confirm.attributes('disabled')).toBeDefined();
    await dialog.get('input').setValue('B');
    await confirm.trigger('click');
    expect(mocks.deleteInstance).toHaveBeenCalledWith('B');
  } finally {
    wrapper.unmount();
  }
});

it('统计失败仍保留不可撤销提示，不把未知数量显示为零', async () => {
  mocks.getDeletionInfo.mockRejectedValueOnce(new Error('busy'));
  const { wrapper } = mountPage(InstanceManagerView);
  try {
    await settle();
    const card = wrapper.getComponent({ name: 'InstanceCard' });
    card.vm.$emit('delete', card.props('instance'));
    await settle();
    const text = wrapper.get('.dialog').text();
    expect(text).toContain('无法统计文件');
    expect(text).toContain('永久删除');
    expect(text).not.toContain('0 个存档');
  } finally {
    wrapper.unmount();
  }
});
