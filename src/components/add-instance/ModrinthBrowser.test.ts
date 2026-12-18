// @vitest-environment happy-dom
import { it, expect, vi } from 'vitest';
import { createMemoryHistory, createRouter, RouterView } from 'vue-router';
import { mountComponent, settle } from '../../test/mount';
import ModrinthBrowser from './ModrinthBrowser.vue';

const search = vi.hoisted(() => vi.fn());
vi.mock('../../services', () => ({
  api: {
    version: { getVersions: async () => ({ versions: [{ id: '1.20.1', type: 'release' }] }) },
    modpack: { searchModrinthModpacks: search },
    curseforge: { searchModpacks: search, getModpackCategories: async () => [] },
  },
  curseforgeApi: {},
}));

it.each(['modrinth', 'curseforge'])('从 %s 普通搜索结果进入安装并返回，保留筛选和页码', async (source) => {
  search.mockReset().mockResolvedValue({ hits: [{ slug: 'pack-id', title: 'Test Pack' }], total_hits: 30 });
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/add-instance', component: ModrinthBrowser, props: (route) => ({ source: route.query.source }) },
      { path: '/install-modpack', component: { template: '<div>Install</div>' } },
    ],
  });
  const filters = { source, gameVersion: '1.20.1', loader: 'fabric' };
  const query = { tab: 'online', ...filters, category: 'magic', sort: 'updated', page: '2', q: 'test' };
  await router.push({ path: '/add-instance', query });
  const w = mountComponent(RouterView, {
    global: {
      plugins: [router],
      stubs: {
        ModpackCard: {
          props: ['modpack'],
          template: '<button id="pack" @click="$emit(\'select\',modpack)">pack</button>',
        },
        CatalogSearch: true,
      },
    },
  });
  try {
    await settle();
    await w.get('#pack').trigger('click');
    await settle();
    expect(router.currentRoute.value.query).toEqual({ ...filters, projectId: 'pack-id', title: 'Test Pack' });
    router.back();
    await settle();
    expect(router.currentRoute.value.query).toEqual(query);
    expect(search).toHaveBeenCalledTimes(2);
    expect(search).toHaveBeenLastCalledWith(
      expect.objectContaining({
        query: 'test',
        offset: 12,
        gameVersions: ['1.20.1'],
        loaders: ['fabric'],
        categories: ['magic'],
        sortBy: 'updated',
      }),
    );
  } finally {
    w.unmount();
  }
});
