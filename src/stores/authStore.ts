/**
 * 账号认证状态存储
 * 保存离线昵称与 Microsoft 登录态，负责登录流程、token 刷新与登出
 */
import { defineStore } from 'pinia';
import { ref, computed } from 'vue';
import { userApi } from '../services';
import { logError } from '../utils/logger';
import type { AuthStatus, MicrosoftLoginResult } from '../types/events';

const SKIN_REFRESH_INTERVAL = 24 * 60 * 60 * 1000;

export const useAuthStore = defineStore('auth', () => {
  const authType = ref<'offline' | 'microsoft'>('offline');
  const username = ref('');
  const msLoggedIn = ref(false);
  const msUsername = ref('');
  const msUuid = ref('');
  const msSkinUrl = ref('');
  const msExpiresAt = ref<number | null>(null);
  const skinChecks = new Map<string, number>();

  // 每个账号只记录检查时间，重启后继续沿用配置中的头像。
  function recordSkinCheck(uuid: string) {
    const now = Date.now();
    skinChecks.set(uuid, now);
    try {
      localStorage.setItem(`skinCheckedAt:${uuid}`, String(now));
    } catch {
      // 本地存储不可用时仍在本次运行中限频。
    }
  }

  function skinCheckDue(uuid: string) {
    let last = skinChecks.get(uuid);
    try {
      last = Number(localStorage.getItem(`skinCheckedAt:${uuid}`)) || last;
    } catch {
      // 使用内存记录。
    }
    return !last || Date.now() - last >= SKIN_REFRESH_INTERVAL;
  }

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
  let revision = 0;
  let statusRead: Promise<boolean> | undefined;
  let tokenRefresh: Promise<boolean> | undefined;
  let savedName = '';
  let statusIncludesName = false;
  function invalidateAuth() {
    revision++;
    statusIncludesName = false;
    statusRead = undefined;
    tokenRefresh = undefined;
  }
  function editUsername(value: string) {
    dirty = true;
    username.value = value;
  }
  // 焦点刷新、页面初始化和启动检查共享同一次读取及其结果。
  function loadAuthStatus(): Promise<boolean> {
    if (statusRead) return statusRead;
    const read = readStatus(revision).finally(() => {
      if (statusRead === read) statusRead = undefined;
    });
    statusRead = read;
    return read;
  }

  async function readStatus(request: number): Promise<boolean> {
    const pending = usernameSave;
    const canSyncName = !dirty;
    try {
      const status: AuthStatus = await userApi.getAuthStatus();
      if (request !== revision) return statusRead ?? true;
      statusIncludesName = status.authType === 'offline' && status.username !== undefined;
      // 查询期间可能发生完整的一轮编辑和保存，需同时核对保存任务和未提交标记。
      if (
        status.authType === 'offline' &&
        status.username !== undefined &&
        canSyncName &&
        !dirty &&
        pending === usernameSave
      )
        savedName = username.value = status.username ?? '';
      authType.value = status.authType;
      msSkinUrl.value = status.skinUrl || '';
      if (status.authType === 'microsoft' && status.loggedIn) {
        msLoggedIn.value = true;
        msUsername.value = status.username || '';
        msUuid.value = status.uuid || '';
        msExpiresAt.value = status.expiresAt || null;
      } else {
        // 另一启动器进程可能已登出，此处同步清除本地的 Microsoft 身份。
        msLoggedIn.value = false;
        msUsername.value = '';
        msUuid.value = '';
        msExpiresAt.value = null;
      }
      return true;
    } catch (err) {
      if (request !== revision) return statusRead ?? true;
      logError('Failed to load auth status', err, 'AuthStore');
      return false;
    }
  }

  function applyMicrosoftLogin(result: MicrosoftLoginResult) {
    invalidateAuth();
    authType.value = 'microsoft';
    // 登录和实际换发令牌时已经获取过玩家资料。
    if (!msLoggedIn.value || result.uuid !== msUuid.value || result.expiresAt !== msExpiresAt.value) {
      recordSkinCheck(result.uuid);
    }
    msLoggedIn.value = true;
    msUsername.value = result.username;
    msUuid.value = result.uuid;
    msSkinUrl.value = result.skinUrl || '';
    msExpiresAt.value = result.expiresAt;
    return result;
  }

  function tryRefreshMicrosoftToken() {
    if (tokenRefresh) return tokenRefresh;
    const refresh = refreshToken(revision, msUuid.value).finally(() => {
      if (tokenRefresh === refresh) tokenRefresh = undefined;
    });
    tokenRefresh = refresh;
    return refresh;
  }

  async function refreshToken(request: number, uuid: string) {
    try {
      const result = await userApi.refreshMicrosoftAuth();
      if (authType.value !== 'microsoft' || !msLoggedIn.value || request !== revision || uuid !== msUuid.value)
        return false;
      applyMicrosoftLogin(result);
      return true;
    } catch {
      return false;
    }
  }

  // 离线昵称按输入顺序保存，切换页面或启动游戏时可以等待最后一次写入。
  let usernameSave = Promise.resolve(true);
  /** 保存失败或仍有未提交的编辑时返回 false，防止使用旧昵称启动。 */
  function waitForUsername() {
    return usernameSave.then((ok) => ok && !dirty);
  }
  async function loadUsername() {
    const request = revision;
    const pending = usernameSave;
    const previous = username.value;
    try {
      if (!(await pending) || dirty) return;
      const savedUsername = await userApi.getSavedUsername();
      if (request === revision && !dirty && pending === usernameSave && previous === username.value) {
        savedName = username.value = savedUsername ?? '';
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
        savedName = newName;
        if (saving === usernameSave && username.value === newName) dirty = false;
        return true;
      })
      .catch((err) => {
        if (saving === usernameSave && username.value === newName) {
          username.value = savedName;
          dirty = false;
          usernameSave = Promise.resolve(true);
        }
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
      invalidateAuth();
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
    return applyMicrosoftLogin(await userApi.completeMicrosoftLogin());
  }

  async function startAuthCodeLogin() {
    const authUrl = await userApi.startMicrosoftAuthCodeLogin();
    return authUrl;
  }

  async function completeAuthCodeLogin() {
    return applyMicrosoftLogin(await userApi.completeMicrosoftAuthCodeLogin());
  }

  async function cancelMicrosoftLogin() {
    await userApi.cancelMicrosoftLogin();
  }

  async function logoutMicrosoft() {
    try {
      await userApi.logoutMicrosoft();
      invalidateAuth();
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

  async function refreshSkinUrl(manual = false) {
    if (authType.value !== 'microsoft' || !msLoggedIn.value) return false;
    const uuid = msUuid.value;
    if (!uuid) return false;
    if (!manual && !skinCheckDue(uuid)) return true;
    // 请求前记录，避免限流或断网时每次切页都重试。
    recordSkinCheck(uuid);
    try {
      const url = await userApi.refreshSkinUrl();
      if (msLoggedIn.value && authType.value === 'microsoft' && msUuid.value === uuid) msSkinUrl.value = url ?? '';
      return true;
    } catch (err) {
      logError('Failed to refresh skin URL', err, 'AuthStore');
      return false;
    }
  }

  async function init() {
    const ok = await loadAuthStatus();
    // 离线名称与认证状态来自同一份配置，避免另一次较早的昵称查询清空已登录状态。
    if (ok && !statusIncludesName) await loadUsername();
    // 先显示本地账户信息，联网刷新皮肤不阻塞启动页。
    if (ok && msExpiresAt.value && msExpiresAt.value > Date.now() / 1000 + 60) void refreshSkinUrl();
    return ok;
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
    refreshSkinUrl,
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
