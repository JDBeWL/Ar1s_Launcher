// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import { useNotificationStore } from '../../stores/notificationStore';
import SavesPanel from './SavesPanel.vue';

const api = vi.hoisted(() => ({
  getSaves: vi.fn(),
  getBackups: vi.fn(),
  restore: vi.fn(),
  deleteBackup: vi.fn(),
  backup: vi.fn(),
}));
vi.mock('../../services', () => ({ saveApi: api, configApi: { loadConfigKey: async () => 'true' } }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));

beforeEach(() => {
  vi.clearAllMocks();
  api.getSaves.mockResolvedValue([{ folder: 'World', displayName: 'Play', size: 70 }]);
  api.getBackups.mockResolvedValue([
    {
      target: 'original',
      world: 'World',
      fileName: 'same.zip',
      displayName: 'Old World',
      size: 300,
      createdAt: Date.now(),
      kind: 'manual',
      isolated: true,
    },
  ]);
});

it.each(['删除', '恢复'])('确认%s前切换实例会取消操作，并立即清除旧列表', async (label) => {
  const page = mountComponent(SavesPanel, { props: { instanceName: 'Sky' } });
  const next = Promise.withResolvers<unknown[]>();
  try {
    await settle();
    await page
      .findAll('button')
      .find((b) => b.text() === label)!
      .trigger('click');
    const notices = useNotificationStore();
    expect(notices.confirmVisible).toBe(true);
    api.getBackups.mockReturnValueOnce(next.promise);
    await page.setProps({ instanceName: 'Copy' });
    expect(page.text()).not.toContain('Old World');
    notices.handleConfirm(true);
    await settle();
    expect(api.deleteBackup).not.toHaveBeenCalled();
    expect(api.restore).not.toHaveBeenCalled();
  } finally {
    next.resolve([]);
    page.unmount();
  }
});

it.each([
  { label: '删除', action: api.deleteBackup, args: ['Sky', 'World', 'same.zip', 'original'] },
  { label: '恢复', action: api.restore, args: ['Sky', 'World', 'same.zip', true, false, 'original'] },
])('确认$label时提交列表返回的目录标识', async ({ label, action, args }) => {
  const page = mountComponent(SavesPanel, { props: { instanceName: 'Sky' } });
  try {
    await settle();
    await page
      .findAll('button')
      .find((b) => b.text() === label)!
      .trigger('click');
    useNotificationStore().handleConfirm(true);
    await settle();
    expect(action).toHaveBeenCalledWith(...args);
  } finally {
    page.unmount();
  }
});

it('旧实例备份中切换不会锁住新实例的操作按钮', async () => {
  const pending = Promise.withResolvers<void>();
  api.backup.mockReturnValueOnce(pending.promise);
  const page = mountComponent(SavesPanel, { props: { instanceName: 'Sky' } });
  try {
    await settle();
    const button = () => page.findAll('button').find((b) => b.text() === '备份')!;
    await button().trigger('click');
    expect(api.backup).toHaveBeenCalled();
    await page.setProps({ instanceName: 'Copy' });
    await settle();
    expect(button().attributes('disabled')).toBeUndefined();
    pending.resolve();
    await settle();
    expect(button().attributes('disabled')).toBeUndefined();
  } finally {
    page.unmount();
  }
});
