import { beforeEach, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { useAuthStore } from './authStore';
import { userApi } from '../services';
import type { AuthStatus, MicrosoftLoginResult } from '../types/events';

vi.mock('../services', () => ({
  userApi: {
    getAuthStatus: vi.fn(),
    getSavedUsername: vi.fn(),
    completeMicrosoftLogin: vi.fn(),
    refreshMicrosoftAuth: vi.fn(),
    logoutMicrosoft: vi.fn(),
    setSavedUsername: vi.fn(),
  },
}));

const offline: AuthStatus = {
  authType: 'offline',
  loggedIn: false,
  username: null,
  uuid: null,
  skinUrl: null,
  expiresAt: null,
};
const login = { username: 'Alex', uuid: 'player', expiresAt: 100, skinUrl: null };
beforeEach(() => {
  setActivePinia(createPinia());
  vi.resetAllMocks();
});

it('窗口聚焦与启动并发查询共享成功结果，完成后仍会重新读盘', async () => {
  const auth = useAuthStore();
  const status = Promise.withResolvers<AuthStatus>();
  vi.mocked(userApi.getAuthStatus).mockReturnValueOnce(status.promise).mockResolvedValueOnce(offline);
  const launch = auth.loadAuthStatus();
  const focus = auth.loadAuthStatus();
  status.resolve({ ...login, authType: 'microsoft', loggedIn: true });
  expect(await Promise.all([launch, focus])).toEqual([true, true]);
  expect(userApi.getAuthStatus).toHaveBeenCalledOnce();
  expect(auth.displayName).toBe('Alex');
  await auth.loadAuthStatus();
  expect(auth.isLoggedIn).toBe(false);
});

it('登录前的旧查询不能覆盖登录结果，登出前的并发刷新不能恢复登录', async () => {
  const auth = useAuthStore();
  const status = Promise.withResolvers<AuthStatus>();
  vi.mocked(userApi.getAuthStatus).mockReturnValueOnce(status.promise);
  vi.mocked(userApi.completeMicrosoftLogin).mockResolvedValue(login);
  const pending = auth.loadAuthStatus();
  await auth.completeMicrosoftLogin();
  status.resolve(offline);
  expect(await pending).toBe(true);
  expect(auth.displayName).toBe('Alex');
  const refresh = Promise.withResolvers<MicrosoftLoginResult>();
  vi.mocked(userApi.refreshMicrosoftAuth).mockReturnValueOnce(refresh.promise);
  const requests = [auth.tryRefreshMicrosoftToken(), auth.tryRefreshMicrosoftToken()];
  expect(userApi.refreshMicrosoftAuth).toHaveBeenCalledOnce();
  await auth.logoutMicrosoft();
  refresh.resolve(login);
  expect(await Promise.all(requests)).toEqual([false, false]);
  expect(auth.msLoggedIn).toBe(false);
});

it('启动和窗口聚焦只应用一次完整的离线账户快照', async () => {
  vi.mocked(userApi.getAuthStatus).mockResolvedValue({ ...offline, username: 'Alex', loggedIn: true });
  vi.mocked(userApi.getSavedUsername).mockResolvedValue(null);
  const auth = useAuthStore();
  expect(await Promise.all([auth.init(), auth.loadAuthStatus()])).toEqual([true, true]);
  expect(auth.displayName).toBe('Alex');
  expect(userApi.getSavedUsername).not.toHaveBeenCalled();
});

it('另一窗口切换玩家后，旧令牌刷新结果不覆盖当前账户', async () => {
  const auth = useAuthStore();
  vi.mocked(userApi.completeMicrosoftLogin).mockResolvedValue(login);
  await auth.completeMicrosoftLogin();
  const refresh = Promise.withResolvers<MicrosoftLoginResult>();
  vi.mocked(userApi.refreshMicrosoftAuth).mockReturnValueOnce(refresh.promise);
  const pending = auth.tryRefreshMicrosoftToken();
  vi.mocked(userApi.getAuthStatus).mockResolvedValue({
    ...login,
    authType: 'microsoft',
    loggedIn: true,
    uuid: 'new',
    username: 'Steve',
  });
  await auth.loadAuthStatus();
  refresh.resolve(login);
  expect(await pending).toBe(false);
  expect(auth.displayName).toBe('Steve');
});

it('离线昵称保存失败时恢复已保存的值', async () => {
  const auth = useAuthStore();
  vi.mocked(userApi.getAuthStatus).mockResolvedValue({ ...offline, loggedIn: true, username: 'Alex' });
  await auth.loadAuthStatus();
  vi.mocked(userApi.setSavedUsername).mockRejectedValueOnce(new Error('disk full'));
  auth.editUsername('Test');
  expect(await auth.saveUsername('Test')).toBe(false);
  expect(auth.username).toBe('Alex');
});
