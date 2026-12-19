// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mountComponent, settle } from '../test/mount';
import HomeView from './HomeView.vue';
import AuthSettings from '../components/settings/AuthSettings.vue';
import { useAuthStore } from '../stores/authStore';
import { useNotificationStore } from '../stores/notificationStore';
import { setInstanceListCache } from '../stores/instanceListCache';

const mocks = vi.hoisted(() => ({
  getInstances: vi.fn(),
  getLastSelectedVersion: vi.fn(),
  setLastSelectedVersion: vi.fn(),
  getAuthStatus: vi.fn(),
  getSavedUsername: vi.fn(),
  setSavedUsername: vi.fn(),
  refreshSkinUrl: vi.fn(),
  launchInstance: vi.fn(),
}));
vi.mock('../services', () => ({ configApi: mocks, instanceApi: mocks, userApi: mocks }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('../composables/useGameLaunch', async () => {
  const { ref } = await import('vue');
  return {
    useGameLaunch: () => ({ loading: ref(false), activeInstance: ref(null), launchInstance: mocks.launchInstance }),
  };
});
vi.mock('../utils/logger', () => ({ logError: vi.fn() }));

const instances = [
  { id: 'a', name: 'Valley', version: '1.21.1', loaderType: 'Fabric' },
  { id: 'b', name: 'Spring', version: '1.20.1', loaderType: 'None' },
];

async function mountHome() {
  const component = { template: '<div />' };
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/instance/:name', name: 'instance-detail', component },
      { path: '/:pathMatch(.*)*', component },
    ],
  });
  const wrapper = mountComponent(HomeView, {
    global: {
      plugins: [router],
      stubs: { VMenu: { template: '<div class="menu"><slot /></div>' }, VTooltip: true, PlayerHead: true },
    },
  });
  await settle();
  return { wrapper, router };
}

beforeEach(() => {
  vi.resetAllMocks();
  setInstanceListCache([]);
  mocks.getAuthStatus.mockResolvedValue({ authType: 'offline' });
  mocks.getSavedUsername.mockResolvedValue('Steve');
  mocks.getInstances.mockResolvedValue(instances);
  mocks.getLastSelectedVersion.mockResolvedValue('Spring');
});

it('空目录只提供可用的安装、导入和账户入口', async () => {
  mocks.getInstances.mockResolvedValue([]);
  const { wrapper } = await mountHome();
  try {
    expect(wrapper.find('.recent-panel').exists()).toBe(false);
    expect(wrapper.get('.hero-primary').attributes('href')).toBe('/add-instance');
    expect(wrapper.get('.hero-secondary').attributes('href')).toBe('/add-instance?tab=local');
    expect(wrapper.get('.account-row').attributes('href')).toBe('/settings?section=auth');
  } finally {
    wrapper.unmount();
  }
});

it('尚未游玩时显示已安装实例，恢复选择，点击名称进入详情且不触发启动', async () => {
  const { wrapper, router } = await mountHome();
  try {
    expect(wrapper.get('.game-title').text()).toContain('Spring');
    expect(wrapper.get('.recent-panel').text()).toContain('我的实例');
    await wrapper.get('.recent-item .instance-link').trigger('click');
    await settle();
    expect(router.currentRoute.value.fullPath).toBe('/instance/Valley?from=home');
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});

it('实例多时支持组合搜索，中文输入法确认候选词时不会切换实例', async () => {
  mocks.getInstances.mockResolvedValue([
    ...instances,
    ...['C', 'D', 'E', 'F'].map((name) => ({ name, id: name, version: '1.19' })),
  ]);
  const { wrapper } = await mountHome();
  try {
    const search = wrapper.get('.menu input');
    await search.setValue('  1.21   FABRIC ');
    expect(wrapper.findAll('.menu .v-list-item')).toHaveLength(1);
    await search.trigger('keydown', { key: 'Enter', isComposing: true });
    expect(mocks.setLastSelectedVersion).not.toHaveBeenCalled();
    await search.trigger('keydown', { key: 'Enter' });
    expect(mocks.setLastSelectedVersion).toHaveBeenCalledWith('Valley');
    expect(wrapper.get('.game-title').text()).toContain('Valley');
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});

it('保存的实例失效时优先显示最近游玩的实例，未登录快捷操作先记住选择', async () => {
  mocks.getSavedUsername.mockResolvedValue(null);
  mocks.getLastSelectedVersion.mockResolvedValue('deleted');
  mocks.getInstances.mockResolvedValue(instances.map((item, index) => ({ ...item, lastPlayed: 100 + index })));
  const { wrapper, router } = await mountHome();
  try {
    expect(wrapper.get('.game-title').text()).toContain('Spring');
    expect(mocks.setLastSelectedVersion).not.toHaveBeenCalled();
    await wrapper.get('.recent-item:last-child button').trigger('click');
    await settle();
    expect(mocks.setLastSelectedVersion).toHaveBeenCalledWith('Valley');
    expect(router.currentRoute.value.fullPath).toBe('/settings?section=auth&resume=Valley');
    expect(mocks.launchInstance).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});

it('首页快捷启动等待已有的账户查询，已登录时不跳转设置', async () => {
  mocks.getSavedUsername.mockResolvedValue(null);
  const { wrapper, router } = await mountHome();
  try {
    const read = Promise.withResolvers<unknown>();
    mocks.getAuthStatus.mockReturnValueOnce(read.promise);
    const focus = useAuthStore().loadAuthStatus();
    await wrapper.get('.hero-primary').trigger('click');
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    read.resolve({ authType: 'microsoft', username: 'Alex', loggedIn: true, uuid: 'player' });
    await focus;
    await settle();
    expect(mocks.getAuthStatus).toHaveBeenCalledTimes(2);
    expect(mocks.launchInstance).toHaveBeenCalledExactlyOnceWith('Spring');
    expect(router.currentRoute.value.path).not.toBe('/settings');
  } finally {
    wrapper.unmount();
  }
});

it('首页读取账户出错时不跳转登录页', async () => {
  mocks.getSavedUsername.mockResolvedValue(null);
  const { wrapper, router } = await mountHome();
  try {
    mocks.getAuthStatus.mockRejectedValueOnce(new Error('busy'));
    await wrapper.get('.hero-primary').trigger('click');
    await settle();
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    expect(router.currentRoute.value.path).not.toBe('/settings');
    expect(useNotificationStore().notifications.at(-1)?.type).toBe('error');
  } finally {
    wrapper.unmount();
  }
});

it('实例选择写入失败时保留当前选择并显示提示', async () => {
  mocks.setLastSelectedVersion.mockRejectedValue(new Error('write failed'));
  const { wrapper } = await mountHome();
  try {
    await wrapper.get('.menu .v-list-item').trigger('click');
    await settle();
    expect(wrapper.get('.game-title').text()).toContain('Valley');
    expect(useNotificationStore().notifications[0]?.title).toContain('未能保存');
    await wrapper.get('.hero-primary').trigger('click');
    expect(mocks.launchInstance).toHaveBeenCalledWith('Valley');
  } finally {
    wrapper.unmount();
  }
});

it('皮肤请求不阻塞启动页，切换账户后忽略旧请求结果', async () => {
  const skin = Promise.withResolvers<string>();
  mocks.getAuthStatus.mockResolvedValue({ authType: 'microsoft', loggedIn: true, uuid: 'one', username: 'Alex' });
  mocks.refreshSkinUrl.mockReturnValue(skin.promise);
  const { wrapper } = await mountHome();
  try {
    expect(wrapper.get('.account-row').text()).toContain('Alex');
    const auth = useAuthStore();
    auth.msUuid = 'two';
    skin.resolve('stale-skin');
    await settle();
    expect(auth.msSkinUrl).toBe('');
  } finally {
    wrapper.unmount();
  }
});

it('输入玩家名后立即离开，首页等写入结束再读，不会恢复旧名字', async () => {
  const save = Promise.withResolvers<void>();
  mocks.setSavedUsername.mockReturnValue(save.promise);
  const wrapper = mountComponent(AuthSettings);
  await settle();
  const auth = useAuthStore();
  expect(auth.username).toBe('Steve');
  expect(mocks.setSavedUsername).not.toHaveBeenCalled();
  await wrapper.get('input').setValue('Alex');
  wrapper.unmount();
  const loading = auth.init();
  await settle();
  expect(mocks.setSavedUsername).toHaveBeenCalledWith('Alex');
  expect(mocks.getSavedUsername).toHaveBeenCalledOnce();
  mocks.getSavedUsername.mockResolvedValue('Alex');
  save.resolve();
  await loading;
  expect(auth.username).toBe('Alex');
  expect(mocks.getSavedUsername).toHaveBeenCalledTimes(2);
});

it('设置离线名称后手动继续启动原实例，成功后打开其详情', async () => {
  const component = { template: '<div />' };
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/settings', component },
      { path: '/instance/:name', name: 'instance-detail', component },
    ],
  });
  await router.push('/settings?section=auth&resume=Valley');
  mocks.getSavedUsername.mockResolvedValue(null);
  mocks.launchInstance.mockResolvedValue(true);
  const wrapper = mountComponent(AuthSettings, { props: { resume: 'Valley' }, global: { plugins: [router] } });
  try {
    await settle();
    const button = () => wrapper.findAll('button').find((b) => b.text().includes('继续启动'))!;
    expect(button().attributes('disabled')).toBeDefined();
    await wrapper.get('input').setValue('Steve');
    await settle();
    expect(mocks.launchInstance).not.toHaveBeenCalled();
    await button().trigger('click');
    await settle();
    expect(mocks.setSavedUsername).toHaveBeenCalledWith('Steve');
    expect(mocks.launchInstance).toHaveBeenCalledExactlyOnceWith('Valley');
    expect(router.currentRoute.value.path).toBe('/instance/Valley');
  } finally {
    wrapper.unmount();
  }
});

it('聚焦刷新离线身份，同时保留尚未提交的输入', async () => {
  const wrapper = mountComponent(AuthSettings);
  await settle();
  const auth = useAuthStore();
  mocks.getAuthStatus.mockResolvedValue({ authType: 'offline', username: 'Alex' });
  await auth.loadAuthStatus();
  expect(auth.displayName).toBe('Alex');
  await wrapper.get('input').setValue('Draft');
  await auth.loadAuthStatus();
  expect(auth.username).toBe('Draft');
  wrapper.unmount();
});
