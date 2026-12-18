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
    const operation_id = download.mock.calls[0][3];
    handler({ payload: progress({ owner: 'queue', operation_id, bytes_downloaded: 20, total_bytes: 100 }) });
    handler({ payload: progress({ owner: 'queue', operation_id: 'old', bytes_downloaded: 92, total_bytes: 100 }) });
    handler({ payload: progress({ owner: 'pack', bytes_downloaded: 98, total_bytes: 100 }) });
    expect(store.percentage).toBe(20);
    handler({ payload: progress({ status: 'completed' }) });
    expect(download).toHaveBeenCalledTimes(1);
    expect(store.queue).toHaveLength(1);
    first.resolve();
    await vi.waitFor(() => expect(download).toHaveBeenLastCalledWith('B', 'mirror', 'queue', expect.any(String)));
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
    expect(download).toHaveBeenLastCalledWith('B', 'auto', 'queue', expect.any(String));
    expect(store.downloadError).toBeNull();
  });
  it('两个同类任务均完成后才开始排队的下载', async () => {
    const store = useDownloadStore();
    await store.init();
    const handler = vi.mocked(listen).mock.calls.find((c) => c[0] === 'download-activity')![1];
    const activity = (operation_id: string, active: boolean) =>
      handler({ event: 'download-activity', id: 1, payload: { owner: 'background', operation_id, active } });
    download.mockResolvedValue(undefined);
    activity('a', true);
    activity('b', true);
    await store.startDownload('A');
    activity('a', false);
    expect(download).not.toHaveBeenCalled();
    activity('b', false);
    expect(download).toHaveBeenCalledOnce();
  });
});
