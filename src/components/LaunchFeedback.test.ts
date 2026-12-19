// @vitest-environment happy-dom
import { it, expect, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mountComponent, settle } from '../test/mount';
import GlobalLaunchStatus from './GlobalLaunchStatus.vue';
import HomeView from '../views/HomeView.vue';
import { useGameProcesses } from '../stores/gameProcesses';
import { useNotificationStore } from '../stores/notificationStore';

const api = vi.hoisted(() => ({
  getGameDir: async () => 'game',
  getInstances: vi
    .fn()
    .mockResolvedValue([{ id: 'A', name: 'A', version: '1.21', loaderType: 'None', lastPlayed: 1000 }]),
  getSavedUsername: vi.fn().mockResolvedValue('Steve'),
  getAuthStatus: vi.fn().mockResolvedValue({ authType: 'offline' }),
  getLastSelectedVersion: vi.fn().mockResolvedValue('A'),
  checkJavaCompatibility: vi.fn().mockResolvedValue({ compatible: true }),
  validateVersionFiles: vi.fn(),
  downloadVersion: vi.fn(),
  launchInstance: vi.fn(),
}));
vi.mock('../services', () => ({ configApi: api, userApi: api, instanceApi: api, javaApi: api, versionApi: api }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
it('首页同一实例出现两次时只在标题栏显示一个动画，修复时只显示进度条', async () => {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/instance/:name', name: 'instance-detail', component: HomeView },
      { path: '/:pathMatch(.*)*', component: HomeView },
    ],
  });
  const files = Promise.withResolvers<string[]>();
  const repair = Promise.withResolvers<void>();
  api.validateVersionFiles.mockReturnValueOnce(files.promise).mockResolvedValue([]);
  api.downloadVersion.mockReturnValueOnce(repair.promise);
  const wrapper = mountComponent(
    { components: { GlobalLaunchStatus, HomeView }, template: '<div><GlobalLaunchStatus/><HomeView/></div>' },
    {
      global: {
        plugins: [router],
        stubs: { PlayerHead: true, VTooltip: true, VDialog: { template: '<div><slot/></div>' } },
      },
    },
  );
  try {
    await settle();
    await wrapper.get('.hero-primary').trigger('click');
    await settle();
    expect(wrapper.get('.hero-primary').text()).toContain('启动中');
    expect(wrapper.get('.launch-status').text()).toContain('校验游戏文件');
    expect(wrapper.findAll('.v-progress-circular')).toHaveLength(1);
    expect(wrapper.get('.recent-item button').attributes('disabled')).toBeDefined();
    files.resolve(['missing.jar']);
    await settle();
    useNotificationStore().handleConfirm(true);
    await settle();
    expect(wrapper.findAll('.v-progress-circular')).toHaveLength(0);
    // Vuetify 卡片会挂载隐藏的进度条，只统计处于激活状态的组件。
    expect(wrapper.findAllComponents({ name: 'VProgressLinear' }).filter((bar) => bar.props('active'))).toHaveLength(1);
    repair.resolve();
    await settle();
    useGameProcesses().update({ pid: 5, instance: 'A', state: 'waiting' });
    await settle();
    expect(wrapper.get('.hero-primary').text()).toContain('等待游戏窗口');
    expect(wrapper.get('.hero-primary').attributes('disabled')).toBeDefined();
    expect(wrapper.get('.launch-status a').attributes('href')).toBe('/instance/A?tab=logs');
    expect(wrapper.get('.launch-status').text()).toContain('等待游戏窗口');
    expect(wrapper.findAll('.v-progress-circular')).toHaveLength(1);
    useGameProcesses().update({ pid: 5, instance: 'A', state: 'running' });
    await settle();
    expect(wrapper.findAll('.v-progress-circular')).toHaveLength(0);
    expect(wrapper.get('.launch-status').text()).toContain('游戏运行中');
    expect(wrapper.get('.hero-primary').text()).toContain('再次启动');
    expect(wrapper.get('.hero-primary').attributes('disabled')).toBeUndefined();
  } finally {
    wrapper.unmount();
  }
});
