// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mountComponent, settle } from '../test/mount';
import InstanceManagerView from './InstanceManagerView.vue';
import CustomInstallForm from '../components/add-instance/CustomInstallForm.vue';
import GlobalDownloadStatus from '../components/GlobalDownloadStatus.vue';
import { useInstanceCreationStore } from '../composables/useInstanceCreation';

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  getInstances: vi.fn(),
  getDeletionInfo: vi.fn(),
  deleteInstance: vi.fn(),
  validateInstanceName: vi.fn(),
  createInstance: vi.fn(),
  validateVersionFiles: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, callback: (event: { payload: unknown }) => void) => {
    mocks.listeners.set(name, callback);
    return () => mocks.listeners.delete(name);
  },
}));
vi.mock('../services', () => ({
  instanceApi: {
    getInstances: mocks.getInstances,
    getDeletionInfo: mocks.getDeletionInfo,
    deleteInstance: mocks.deleteInstance,
  },
  api: {
    config: { getGameDir: async () => 'game' },
    instance: { checkInstanceNameAvailable: mocks.validateInstanceName, createInstance: mocks.createInstance },
    version: { getVersions: async () => ({ versions: [] }), validateVersionFiles: mocks.validateVersionFiles },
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
    routes: [
      { path: '/instance/:name', name: 'instance-detail', component: { template: '<div />' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div />' } },
    ],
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
  mocks.listeners.clear();
  mocks.getInstances.mockResolvedValue(['A', 'B'].map((name) => ({ id: name, name, version: '1.20.1', path: name })));
  mocks.validateVersionFiles.mockResolvedValue([]);
  localStorage.setItem('instanceViewMode', 'grid');
});

it('下载发布新版本时，已经打开的空实例列表直接更新', async () => {
  mocks.getInstances.mockResolvedValueOnce([]);
  const { wrapper } = mountPage(InstanceManagerView);
  try {
    await settle();
    expect(wrapper.text()).toContain('没有实例');
    mocks.listeners.get('game-dir-changed')!({ payload: 'game' });
    await settle();
    expect(wrapper.findAllComponents({ name: 'InstanceCard' })).toHaveLength(2);
  } finally {
    wrapper.unmount();
  }
});

it('默认名称重复时不显示绿勾，改名后可创建', async () => {
  mocks.validateInstanceName
    .mockResolvedValueOnce({ is_valid: false, error_message: '同名实例已存在' })
    .mockResolvedValue({ is_valid: true });
  const { wrapper } = mountPage(CustomInstallForm);
  try {
    await settle();
    wrapper.getComponent({ name: 'VSelect' }).vm.$emit('update:modelValue', { id: '1.21.1', type: 'release' });
    await vi.waitFor(() => expect(wrapper.text()).toContain('同名实例已存在'));
    expect(mocks.validateInstanceName).toHaveBeenCalledWith('1.21.1', '1.21.1');
    expect(wrapper.find('.mdi-check-circle').exists()).toBe(false);
    expect(wrapper.get('.preview button').attributes('disabled')).toBeDefined();
    await wrapper.findAll('section').at(-1)!.get('input').setValue('生存');
    await vi.waitFor(() => expect(wrapper.find('.mdi-check-circle').exists()).toBe(true));
    expect(wrapper.get('.preview button').attributes('disabled')).toBeUndefined();
  } finally {
    wrapper.unmount();
  }
});

it('自定义安装离开页面仍显示底栏，返回保留进度且不重复提交', async () => {
  const pending = Promise.withResolvers<void>();
  mocks.validateInstanceName.mockResolvedValue({ is_valid: true });
  mocks.createInstance.mockReturnValue(pending.promise);
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/add-instance', component: CustomInstallForm },
      { path: '/', component: { template: '<div />' } },
      { path: '/instance/:name', name: 'instance-detail', component: { template: '<div />' } },
    ],
  });
  await router.push('/add-instance');
  const wrapper = mountComponent(
    {
      components: { GlobalDownloadStatus },
      template: '<v-app><router-view /><GlobalDownloadStatus :show-creation="$route.path === \'/\'" /></v-app>',
    },
    { global: { plugins: [router] } },
  );
  try {
    await settle();
    wrapper.getComponent({ name: 'VSelect' }).vm.$emit('update:modelValue', { id: '1.20.1', type: 'release' });
    await settle();
    await wrapper.get('.preview button').trigger('click');
    await settle();
    await router.push('/');
    await settle();
    mocks.listeners.get('instance-install-progress')!({
      payload: { progress: 40, message: '准备文件', indeterminate: false },
    });
    await settle();
    expect(wrapper.get('footer').text()).toContain('1.20.1');
    expect(wrapper.get('footer').text()).toContain('准备文件');
    await router.push('/add-instance');
    await settle();
    expect(wrapper.get('.install-progress').text()).toContain('20%');
    expect(await useInstanceCreationStore().createInstance()).toBe(false);
    pending.resolve();
    await settle();
    expect(mocks.createInstance).toHaveBeenCalledOnce();
    expect(mocks.validateVersionFiles).toHaveBeenCalledOnce();
    expect(router.currentRoute.value.fullPath).toBe('/instance/1.20.1');
    expect(wrapper.find('.install-progress').exists()).toBe(false);
    expect(wrapper.find('footer').exists()).toBe(false);
  } finally {
    pending.resolve();
    wrapper.unmount();
  }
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
    expect(push).toHaveBeenCalledWith({ name: 'instance-detail', params: { name: '1.20.1' } });
  } finally {
    wrapper.unmount();
  }
});

it('创建完成后校验失败，进入已创建实例的修复入口', async () => {
  const { wrapper, router } = mountPage(CustomInstallForm);
  try {
    await settle();
    wrapper.getComponent({ name: 'VSelect' }).vm.$emit('update:modelValue', { id: '1.20.1', type: 'release' });
    await settle();
    mocks.validateInstanceName.mockResolvedValue({ is_valid: true });
    mocks.validateVersionFiles.mockRejectedValue(new Error('offline'));
    await wrapper.get('.preview button').trigger('click');
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/instance/1.20.1?check=files');
  } finally {
    wrapper.unmount();
  }
});

it('删除时提示存档和备份风险，旧统计不能覆盖当前实例', async () => {
  const first = Promise.withResolvers<unknown>();
  mocks.getDeletionInfo
    .mockReturnValueOnce(first.promise)
    .mockResolvedValueOnce({ target: 'preview', worlds: 2, backups: 3, bytes: 2048 });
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
    expect(mocks.deleteInstance).toHaveBeenCalledWith('B', 'preview');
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
    await wrapper.get('.dialog input').setValue('A');
    expect(wrapper.get('.dialog').findAll('button').at(-1)!.attributes('disabled')).toBeDefined();
  } finally {
    wrapper.unmount();
  }
});
