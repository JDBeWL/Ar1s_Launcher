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
  // 避免重复注册窗口监听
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
    // 订阅失败只记日志：让调用方 onMounted 正常走完，别把页面卡在骨架屏
    try {
      await eventSub.subscribe();
    } catch (err) {
      logError('Failed to subscribe game-dir-changed', err, 'useVersionManager');
    }
    // 另一个实例可能刚创建/删除了版本；切回窗口时重新扫一遍目录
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

  // 卸载时必须移除监听：在首页与下载页之间来回切会不断叠加 focus 监听，每次切回窗口触发多次 IPC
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
