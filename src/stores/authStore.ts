/**
 * 账号认证状态存储
 * 保存离线昵称与 Microsoft 登录态，负责登录流程、token 刷新与登出
 */
import { defineStore } from 'pinia';
import { ref, computed } from 'vue';
import { userApi } from '../services';
import { logError } from '../utils/logger';
import type { AuthStatus } from '../types/events';

export const useAuthStore = defineStore('auth', () => {
  const authType = ref<'offline' | 'microsoft'>('offline');
  const username = ref('');
  const msLoggedIn = ref(false);
  const msUsername = ref('');
  const msUuid = ref('');
  const msSkinUrl = ref('');
  const msExpiresAt = ref<number | null>(null);

  const isLoggedIn = computed(() => {
    if (authType.value === 'microsoft') return msLoggedIn.value;
    return !!(username.value && username.value.trim());
  });

  const displayName = computed(() => {
    if (authType.value === 'microsoft' && msLoggedIn.value) return msUsername.value;
    if (authType.value === 'offline' && username.value) return username.value;
    return '';
  });

  let dirty = false;
  let statusRequest = 0;
  function editUsername(value: string) {
    dirty = true;
    username.value = value;
  }
  async function loadAuthStatus() {
    const request = ++statusRequest;
    const pending = usernameSave;
    const canSyncName = !dirty;
    try {
      const status: AuthStatus = await userApi.getAuthStatus();
      if (request !== statusRequest) return false;
      if (
        status.authType === 'offline' &&
        status.username !== undefined &&
        canSyncName &&
        !dirty &&
        pending === usernameSave
      )
        username.value = status.username ?? '';
      authType.value = status.authType;
      // 后端已经按认证类型过滤过，离线模式下拿到的一定是 null
      msSkinUrl.value = status.skinUrl || '';
      if (status.authType === 'microsoft' && status.loggedIn) {
        msLoggedIn.value = true;
        msUsername.value = status.username || '';
        msUuid.value = status.uuid || '';
        msExpiresAt.value = status.expiresAt || null;
      } else {
        // 另一实例登出或 token 失效时后端会报告未登录，本地状态要跟着回滚，
        // 否则界面继续显示已登录，启动时才在令牌上失败
        msLoggedIn.value = false;
        msUsername.value = '';
        msUuid.value = '';
        msExpiresAt.value = null;
      }
      return true;
    } catch (err) {
      logError('Failed to load auth status', err, 'AuthStore');
      return false;
    }
  }

  async function tryRefreshMicrosoftToken() {
    try {
      const result = await userApi.refreshMicrosoftAuth();
      if (authType.value !== 'microsoft') return false;
      msUsername.value = result.username;
      msUuid.value = result.uuid;
      msSkinUrl.value = result.skinUrl || '';
      msExpiresAt.value = result.expiresAt;
      msLoggedIn.value = true;
      return true;
    } catch {
      return false;
    }
  }

  // 快速离开账户页时，首页应读取最后一次输入保存后的值。
  let usernameSave = Promise.resolve(true);
  function waitForUsername() {
    return usernameSave.then((ok) => ok && !dirty);
  }
  async function loadUsername() {
    const pending = usernameSave;
    const previous = username.value;
    try {
      if (!(await pending) || dirty) return;
      const savedUsername = await userApi.getSavedUsername();
      if (!dirty && pending === usernameSave && previous === username.value) {
        username.value = savedUsername ?? '';
        usernameSave = Promise.resolve(true);
      }
    } catch (err) {
      logError('Failed to load username', err, 'AuthStore');
    }
  }

  function saveUsername(newName: string) {
    dirty = true;
    const saving: Promise<boolean> = usernameSave
      .then(async () => {
        await userApi.setSavedUsername(newName);
        if (saving === usernameSave && username.value === newName) dirty = false;
        return true;
      })
      .catch((err) => {
        logError('Failed to save username', err, 'AuthStore');
        return false;
      });
    usernameSave = saving;
    return usernameSave;
  }

  async function switchAuthType(type: 'offline' | 'microsoft') {
    try {
      await usernameSave;
      await userApi.setAuthType(type);
      authType.value = type;
      await loadAuthStatus();
    } catch (err) {
      logError('Failed to set auth type', err, 'AuthStore');
    }
  }

  async function requestDeviceCode() {
    const display = await userApi.startMicrosoftLogin();
    return display;
  }

  async function completeMicrosoftLogin() {
    const result = await userApi.completeMicrosoftLogin();
    msLoggedIn.value = true;
    msUsername.value = result.username;
    msUuid.value = result.uuid;
    msSkinUrl.value = result.skinUrl || '';
    msExpiresAt.value = result.expiresAt;
    return result;
  }

  async function startAuthCodeLogin() {
    const authUrl = await userApi.startMicrosoftAuthCodeLogin();
    return authUrl;
  }

  async function completeAuthCodeLogin() {
    const result = await userApi.completeMicrosoftAuthCodeLogin();
    msLoggedIn.value = true;
    msUsername.value = result.username;
    msUuid.value = result.uuid;
    msSkinUrl.value = result.skinUrl || '';
    msExpiresAt.value = result.expiresAt;
    return result;
  }

  async function cancelMicrosoftLogin() {
    await userApi.cancelMicrosoftLogin();
  }

  async function logoutMicrosoft() {
    try {
      await userApi.logoutMicrosoft();
      authType.value = 'offline';
      msLoggedIn.value = false;
      msUsername.value = '';
      msUuid.value = '';
      msSkinUrl.value = '';
      msExpiresAt.value = null;
    } catch (err) {
      logError('Microsoft logout failed', err, 'AuthStore');
    }
  }

  async function refreshSkinUrl() {
    if (authType.value !== 'microsoft' || !msLoggedIn.value) return;
    const uuid = msUuid.value;
    try {
      const url = await userApi.refreshSkinUrl();
      if (url && msLoggedIn.value && authType.value === 'microsoft' && msUuid.value === uuid) msSkinUrl.value = url;
    } catch (err) {
      logError('Failed to refresh skin URL', err, 'AuthStore');
    }
  }

  async function init() {
    await Promise.all([loadAuthStatus(), loadUsername()]);
    // 先显示本地账户信息，联网刷新皮肤不阻塞启动页。
    void refreshSkinUrl();
  }

  return {
    authType,
    username,
    msLoggedIn,
    msUsername,
    msUuid,
    msSkinUrl,
    msExpiresAt,
    isLoggedIn,
    displayName,
    loadAuthStatus,
    tryRefreshMicrosoftToken,
    loadUsername,
    editUsername,
    saveUsername,
    waitForUsername,
    switchAuthType,
    requestDeviceCode,
    completeMicrosoftLogin,
    startAuthCodeLogin,
    completeAuthCodeLogin,
    cancelMicrosoftLogin,
    logoutMicrosoft,
    init,
  };
});
