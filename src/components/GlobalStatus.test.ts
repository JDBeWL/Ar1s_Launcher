// @vitest-environment happy-dom
import { it, expect, vi } from 'vitest';
import { h } from 'vue';
import { VApp } from 'vuetify/components';
import { mountComponent, settle } from '../test/mount';
import { useNotificationStore } from '../stores/notificationStore';
import { useDownloadStore } from '../stores/downloadStore';
import { configApi, versionApi } from '../services/api';
import GlobalNotification from './GlobalNotification.vue';
import GlobalDownloadStatus from './GlobalDownloadStatus.vue';

it('关闭第一条通知后显示下一条', async () => {
  vi.stubGlobal('visualViewport', window);
  const wrapper = mountComponent(GlobalNotification, { global: { stubs: { transition: false } } });
  try {
    const store = useNotificationStore();
    store.error('first');
    store.success('second', '1.21.10');
    await settle();
    expect(document.body.querySelector('.v-snackbar__content')?.textContent).toContain('first');
    expect(store.notifications.map((n) => n.title)).toEqual(['second']);
    expect(document.body.querySelector('.app-notice.notice-error')).toBeTruthy();
    document.body.querySelector<HTMLButtonElement>('.v-snackbar button[aria-label="关闭"]')!.click();
    await vi.waitFor(() =>
      expect(document.body.querySelector('.v-snackbar__content')?.textContent).toContain('second'),
    );
    expect(document.body.querySelector('.notice-success .notice-detail')?.textContent).toBe('1.21.10');
  } finally {
    wrapper.unmount();
    vi.unstubAllGlobals();
  }
});
it('底栏显示任务、进度和等待数量，完成后收起', async () => {
  const done = Promise.withResolvers<void>();
  const directory = vi.spyOn(configApi, 'getGameDir').mockResolvedValue('root');
  const download = vi.spyOn(versionApi, 'downloadVersion').mockReturnValue(done.promise);
  const wrapper = mountComponent({ render: () => h(VApp, null, () => h(GlobalDownloadStatus)) });
  try {
    const store = useDownloadStore();
    const run = store.startDownload('26.3');
    await store.startDownload('26.2');
    await settle();
    expect(wrapper.get('footer').text()).toContain('准备中');
    store.downloadProgress.total_bytes = 200;
    store.downloadProgress.bytes_downloaded = 173;
    await settle();
    expect(wrapper.get('footer').text()).toContain('86.5%');
    expect(wrapper.find('[aria-label="等待下载 (1)"]').exists()).toBe(true);
    done.resolve();
    await run;
    await settle();
    expect(wrapper.find('footer').exists()).toBe(false);
  } finally {
    wrapper.unmount();
    download.mockRestore();
    directory.mockRestore();
  }
});
