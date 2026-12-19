/**
 * 已安装版本管理
 * 为下载页读取游戏目录里的已安装版本
 */
import { ref, onScopeDispose } from 'vue';
import { useEventSubscription } from './useEventSubscription';
import { configApi } from '../services';
import { logError } from '../utils/logger';

export function useVersionManager() {
  const installedVersions = ref<string[]>([]);
  const loading = ref(false);
  const gameDir = ref('');
  let focusListening = false;

  const eventSub = useEventSubscription<string>('game-dir-changed', (event) => {
    gameDir.value = event.payload;
    loadInstalledVersions();
  });

  async function loadGameDir() {
    try {
      gameDir.value = await configApi.getGameDir();
      await loadInstalledVersions();
    } catch (err) {
      logError('Failed to get game directory', err, 'useVersionManager');
    }
  }

  async function loadInstalledVersions() {
    try {
      loading.value = true;
      const dirInfo = await configApi.getGameDirInfo();
      if (dirInfo?.versions) {
        installedVersions.value = dirInfo.versions;
      }
    } catch (err) {
      logError('Failed to get installed versions', err, 'useVersionManager');
    } finally {
      loading.value = false;
    }
  }

  async function initListeners() {
    // 订阅失败不影响初次加载和窗口聚焦时的刷新。
    try {
      await eventSub.subscribe();
    } catch (err) {
      logError('Failed to subscribe game-dir-changed', err, 'useVersionManager');
    }
    // 其他启动器进程可能修改版本目录，窗口重新获得焦点后更新列表。
    if (!focusListening) {
      window.addEventListener('focus', loadGameDir);
      focusListening = true;
    }
  }

  function cleanup() {
    eventSub.unsubscribe();
    if (focusListening) {
      window.removeEventListener('focus', loadGameDir);
      focusListening = false;
    }
  }

  // 窗口监听独立于组件生命周期，卸载时移除可避免重复触发 IPC。
  onScopeDispose(cleanup);

  return {
    installedVersions,
    loading,
    gameDir,
    loadGameDir,
    loadInstalledVersions,
    initListeners,
    cleanup,
  };
}
