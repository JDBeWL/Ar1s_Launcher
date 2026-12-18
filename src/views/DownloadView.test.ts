// @vitest-environment happy-dom
import { expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../test/mount';
import DownloadView from './DownloadView.vue';

const getVersions = vi.hoisted(() => vi.fn());
vi.mock('@/services', () => ({ versionApi: { getVersions } }));
vi.mock('@/utils/logger', () => ({ logError: vi.fn() }));
vi.mock('vue-router', () => ({ useRouter: () => ({}) }));
vi.mock('@/stores/downloadStore', () => ({ useDownloadStore: () => ({ queue: [] }) }));
vi.mock('@/stores/settings', () => ({ useSettingsStore: () => ({ loadSettings: vi.fn() }) }));
vi.mock('@/composables/useGameLaunch', () => ({ useGameLaunch: () => ({}) }));
vi.mock('@/composables/useLaunchButton', () => ({ useLaunchButton: () => ({}) }));
vi.mock('@/composables/useVersionManager', () => ({
  useVersionManager: () => ({ installedVersions: { value: [] }, loadGameDir: vi.fn(), initListeners: vi.fn() }),
}));

it('首次请求失败后重新加载，滚动到底部仍可看到第二批版本', async () => {
  const versions = Array.from({ length: 30 }, (_, i) => ({
    id: '1.' + i,
    type: 'release',
    releaseTime: '2025-01-01T00:00:00Z',
  }));
  getVersions.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce({ versions });
  const observed = new Map<Element, () => void>();
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      private targets = new Set<Element>();
      constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
      observe(element: Element) {
        this.targets.add(element);
        observed.set(element, () => this.callback([{ isIntersecting: true }]));
      }
      unobserve(element: Element) {
        this.targets.delete(element);
        observed.delete(element);
      }
      disconnect() {
        this.targets.forEach((element) => this.unobserve(element));
      }
    },
  );
  const wrapper = mountComponent(DownloadView);
  try {
    await settle();
    expect(wrapper.find('.infinite-scroll-sentinel').exists()).toBe(false);
    await wrapper
      .findAll('button')
      .find((button) => button.text().includes('重新加载'))!
      .trigger('click');
    await settle();
    expect(getVersions).toHaveBeenLastCalledWith(true);
    expect(wrapper.findAll('.version-card')).toHaveLength(24);
    const sentinel = wrapper.get('.infinite-scroll-sentinel').element;
    observed.get(sentinel)?.();
    await settle();
    expect(wrapper.findAll('.version-card')).toHaveLength(30);
  } finally {
    wrapper.unmount();
    vi.unstubAllGlobals();
  }
});
