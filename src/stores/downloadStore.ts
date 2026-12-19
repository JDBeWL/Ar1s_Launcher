/**
 * 版本下载队列
 * 串行执行版本下载，失败时保留当前任务，等待用户重试或跳过。
 */
import { defineStore } from 'pinia';
import { ref, computed } from 'vue';
import { emit, listen } from '@tauri-apps/api/event';
import type { DownloadProgress, DownloadStatus } from '../types/events';
import { api } from '../services/api';
import { translate } from '../i18n';
import { useNotificationStore } from './notificationStore';
import { getErrorMessage, getErrorCode } from '../utils/format';
import { logError, logInfo } from '../utils/logger';

export type StoreDownloadStatus = DownloadStatus | 'idle';

export interface DownloadState extends Omit<DownloadProgress, 'status'> {
  status: StoreDownloadStatus;
}

interface Job {
  version: string;
  source: string;
  gameDir: Promise<{ root: string } | { error: unknown }>;
}
function emptyProgress(status: StoreDownloadStatus): DownloadState {
  return { status, bytes_downloaded: 0, total_bytes: 0, speed: 0, percent: 0 };
}
export const useDownloadStore = defineStore('download', () => {
  const queue = ref<Job[]>([]);
  const current = ref<Job | null>(null);
  const selectedVersion = computed(() => current.value?.version ?? '');
  const downloadProgress = ref(emptyProgress('idle'));
  const isDownloading = computed(() => downloadProgress.value.status === 'downloading');
  const cancelling = ref(false);
  const downloadError = ref<string | null>(null);
  // 实例创建、整合包安装和修复也会写入游戏目录。外部任务全部结束后再启动下一项。
  const external = new Set<string>();
  let currentId = crypto.randomUUID();
  const percentage = computed(() => {
    const { total_bytes, bytes_downloaded } = downloadProgress.value;
    return total_bytes > 0 ? Math.min(100, (100 * bytes_downloaded) / total_bytes) : null;
  });
  let unlisten: (() => void) | undefined;
  async function init() {
    if (unlisten) return;
    try {
      const stopProgress = await listen<DownloadProgress>('download-progress', ({ payload }) => {
        if (!isDownloading.value || payload.owner !== 'queue' || payload.operation_id !== currentId) return;
        // 批量文件完成后后端还要写版本 JSON，整个命令返回才可以切换任务。
        if (payload.status === 'downloading') downloadProgress.value = payload;
      });
      unlisten = stopProgress;
      const stopActivity = await listen<{ owner: string; operation_id: string; active: boolean }>(
        'download-activity',
        ({ payload }) => {
          if (payload.owner === 'queue') return;
          if (payload.active) external.add(payload.operation_id);
          else {
            external.delete(payload.operation_id);
            void runNext();
          }
        },
      );
      unlisten = () => {
        stopActivity();
        stopProgress();
      };
      logInfo('Download store initialized', 'DownloadStore');
    } catch (err) {
      cleanup();
      logError('Failed to initialize download store', err, 'DownloadStore');
    }
  }
  function cleanup() {
    unlisten?.();
    unlisten = undefined;
    external.clear();
  }

  async function runNext() {
    if (current.value || external.size) return;
    const job = queue.value.shift();
    if (!job) return;
    current.value = job;
    downloadProgress.value = emptyProgress('downloading');
    const notices = useNotificationStore();
    try {
      currentId = crypto.randomUUID();
      const snapshot = await job.gameDir;
      if (cancelling.value) throw { code: 'cancelled' };
      if ('error' in snapshot) {
        // 没有取得初始目录，重试时也不能凭当前目录推断。允许重新入队，不阻塞后续任务。
        downloadProgress.value.status = 'error';
        notices.error(translate('downloadStatus.failed'), getErrorMessage(snapshot.error));
      } else {
        const { root } = snapshot;
        const activeRoot = await api.config.getGameDir();
        if (cancelling.value) throw { code: 'cancelled' };
        if (!root || root !== activeRoot) throw new Error(translate('downloadStatus.dirChanged'));
        if (external.size) {
          // 查询配置时另一个安装或修复任务可能刚刚开始。
          queue.value.unshift(job);
          downloadProgress.value = emptyProgress('idle');
        } else {
          await api.version.downloadVersion(job.version, job.source, 'queue', currentId, undefined, root);
          downloadProgress.value = { ...downloadProgress.value, status: 'completed', percent: 100, speed: 0 };
          notices.success(translate('downloadStatus.completed'), job.version);
        }
      }
    } catch (err) {
      if (getErrorCode(err) === 'cancelled') {
        downloadProgress.value.status = 'cancelled';
        notices.info(translate('downloadStatus.cancelled'), job.version);
      } else {
        logError('Download failed', err, 'DownloadStore');
        downloadError.value = getErrorMessage(err) || translate('downloadStatus.unknownError');
        downloadProgress.value.status = 'error';
        // 保留 current 阻止新的入队操作绕过失败任务。
        return;
      }
    } finally {
      cancelling.value = false;
    }
    current.value = null;
    await runNext();
  }
  async function startDownload(version: string, source = 'auto') {
    if (version === selectedVersion.value || queue.value.some((j) => j.version === version)) return;
    // 入队即读取目录，按点击顺序排队。等待、失败重试均沿用同一目标。
    const gameDir = api.config.getGameDir().then(
      (root) => ({ root }),
      (error: unknown) => ({ error }),
    );
    queue.value.push({ version, source, gameDir });
    await runNext();
  }
  function removeQueued(version: string) {
    queue.value = queue.value.filter((j) => j.version !== version);
  }
  function resolveFailure(retry: boolean) {
    if (!current.value || !downloadError.value) return;
    if (retry) queue.value.unshift(current.value);
    current.value = null;
    downloadError.value = null;
    downloadProgress.value = emptyProgress('idle');
    void runNext();
  }
  async function cancelDownload() {
    if (!isDownloading.value || cancelling.value) return;
    // 取消请求返回时队列可能已经推进，旧请求的失败不能触发对下一项的取消。
    const job = current.value;
    cancelling.value = true;
    try {
      await api.version.cancelDownload();
    } catch (err) {
      if (current.value !== job) return;
      logError('Failed to cancel download', err, 'DownloadStore');
      try {
        await emit('cancel-download');
      } catch (fallbackError) {
        if (current.value !== job) return;
        cancelling.value = false;
        useNotificationStore().error(translate('downloadStatus.cancelFailed'), getErrorMessage(fallbackError));
      }
    }
  }
  return {
    queue,
    selectedVersion,
    downloadProgress,
    isDownloading,
    downloadError,
    cancelling,
    percentage,
    init,
    cleanup,
    startDownload,
    cancelDownload,
    removeQueued,
    resolveFailure,
  };
});
