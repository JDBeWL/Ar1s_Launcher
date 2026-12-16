import { describe, it, expect, vi, beforeEach } from 'vitest';
import { setActivePinia, createPinia } from 'pinia';
import { listen } from '@tauri-apps/api/event';
import { useDownloadStore } from './downloadStore';
import * as api from '../services/api';
import type { DownloadProgress } from '../types/events';

vi.mock('../services/api', () => ({
  api: {
    version: {
      downloadVersion: vi.fn(),
      cancelDownload: vi.fn(),
    },
  },
}));

vi.mock('./notificationStore', () => ({
  useNotificationStore: () => ({
    error: vi.fn(),
    success: vi.fn(),
    info: vi.fn(),
  }),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
  emit: vi.fn(() => Promise.resolve()),
}));

function progress(overrides: Partial<DownloadProgress> = {}): DownloadProgress {
  return {
    bytes_downloaded: 0,
    total_bytes: 0,
    speed: 0,
    status: 'downloading',
    percent: 0,
    ...overrides,
  };
}

async function getDownloadHandler() {
  const store = useDownloadStore();
  await store.init();
  const handler = vi.mocked(listen).mock.calls[0]?.[1];
  if (!handler) throw new Error('download-progress listener not registered');
  return handler as (event: { payload: DownloadProgress }) => void;
}

describe('DownloadStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    vi.clearAllMocks();
  });

  const download = vi.mocked(api.api.version.downloadVersion);
  it('串行、去重、移除等待项，批次完成仍等命令返回', async () => {
    const store = useDownloadStore(),
      handler = await getDownloadHandler();
    const first = Promise.withResolvers<void>(),
      next = Promise.withResolvers<void>();
    download.mockReturnValueOnce(first.promise).mockReturnValueOnce(next.promise);
    const run = store.startDownload('A');
    await store.startDownload('A');
    await store.startDownload('B', 'mirror');
    await store.startDownload('B');
    await store.startDownload('C');
    store.removeQueued('C');
    handler({ payload: progress({ bytes_downloaded: 20, total_bytes: 100 }) });
    expect(store.percentage).toBe(20);
    handler({ payload: progress({ status: 'completed' }) });
    expect(download).toHaveBeenCalledTimes(1);
    expect(store.queue).toHaveLength(1);
    first.resolve();
    await vi.waitFor(() => expect(download).toHaveBeenLastCalledWith('B', 'mirror'));
    expect(store.percentage).toBeNull();
    next.resolve();
    await run;
    expect(store.isDownloading).toBe(false);
    expect(store.queue).toHaveLength(0);
  });
  it.each([true, false])('失败暂停，可重试或跳过 retry=%s', async (retry) => {
    const store = useDownloadStore();
    download.mockRejectedValueOnce(new Error('fail')).mockResolvedValue(undefined);
    const run = store.startDownload('A', 'mirror');
    void store.startDownload('B');
    await run;
    expect(store.downloadError).toBe('fail');
    expect(store.selectedVersion).toBe('A');
    store.resolveFailure(retry);
    await vi.waitFor(() => expect(store.selectedVersion).toBe(''));
    expect(download.mock.calls.map(([id]) => id)).toEqual(retry ? ['A', 'A', 'B'] : ['A', 'B']);
    expect(download.mock.calls[1][1]).toBe(retry ? 'mirror' : 'auto');
  });
  it('取消只作用于当前任务，随后继续', async () => {
    const store = useDownloadStore();
    const first = Promise.withResolvers<void>();
    download.mockReturnValueOnce(first.promise).mockResolvedValue(undefined);
    const run = store.startDownload('A');
    await store.startDownload('B');
    await store.cancelDownload();
    await store.cancelDownload();
    expect(api.api.version.cancelDownload).toHaveBeenCalledOnce();
    first.reject({ code: 'cancelled' });
    await run;
    expect(download).toHaveBeenLastCalledWith('B', 'auto');
    expect(store.downloadError).toBeNull();
  });
  it('外部下载期间只排队，不接管进度', async () => {
    const store = useDownloadStore(),
      handler = await getDownloadHandler();
    download.mockResolvedValue(undefined);
    handler({ payload: progress() });
    await store.startDownload('A');
    expect(store.isDownloading).toBe(false);
    expect(download).not.toHaveBeenCalled();
    handler({ payload: progress({ status: 'completed' }) });
    expect(download).toHaveBeenCalledOnce();
  });
});
