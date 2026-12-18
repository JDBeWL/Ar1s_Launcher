import { beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';

vi.mock('../services', () => ({
  api: {
    modpack: { searchModrinthModpacks: vi.fn() },
    curseforge: {
      searchModpacks: vi.fn(),
      getModpackCategories: vi.fn().mockResolvedValue([]),
      getModpackVersions: vi.fn(),
    },
    version: { getVersions: vi.fn() },
  },
}));
vi.mock('../i18n', () => ({ translate: (key: string) => key }));

import { api } from '../services';
import { useModrinth } from './useModrinth';

const search = vi.mocked(api.modpack.searchModrinthModpacks);

describe('useModrinth 搜索提交', () => {
  beforeEach(() => {
    search.mockReset();
    search.mockResolvedValue({ hits: [], total_hits: 0 } as never);
  });

  it.each(['26.3', '26.4'])('麦块索引缺少 %s 时核实同一文件的加载器和游戏版本', async (version) => {
    const browser = useModrinth('curseforge');
    browser.gameVersions.value = ['26.4', '26.3', '26.2'];
    browser.selectedGameVersion.value = version;
    browser.selectedLoader.value = 'fabric';
    vi.mocked(api.curseforge.searchModpacks).mockImplementation(async (params) => {
      const hits = params.gameVersions?.[0] === '26.2' ? [{ slug: 'fo' }, { slug: 'other' }, { slug: 'offline' }] : [];
      return { hits, total_hits: hits.length } as never;
    });
    vi.mocked(api.curseforge.getModpackVersions).mockImplementation(async (slug) => {
      if (slug === 'offline') throw new Error('offline');
      return [
        { game_versions: [version], loaders: [slug === 'fo' ? 'fabric' : 'forge'] },
        { game_versions: ['26.2'], loaders: ['fabric'] },
      ] as never;
    });
    await browser.searchModpacks();
    expect(browser.cfPartialResults.value).toBe(true);
    expect(browser.modpacks.value).toEqual([{ slug: 'fo', game_versions: [version], loaders: ['fabric'] }]);
  });

  it('恢复搜索条件，失败与空列表分开，重试保留原页码', async () => {
    const browser = useModrinth('modrinth', {
      q: 'test',
      page: 3,
      loader: 'fabric',
      gameVersion: '1.20.1',
      category: 'magic',
      sort: 'updated',
    });
    search.mockRejectedValueOnce(new Error('offline'));
    await browser.searchModpacks();
    expect(browser.searchFailed.value).toBe(true);
    await browser.searchModpacks();
    expect(browser.searchFailed.value).toBe(false);
    expect(search).toHaveBeenLastCalledWith({
      query: 'test',
      offset: 24,
      limit: 12,
      loaders: ['fabric'],
      gameVersions: ['1.20.1'],
      categories: ['magic'],
      sortBy: 'updated',
    });
  });

  it('输入搜索词不会自动发请求', async () => {
    const { modpackSearchQuery } = useModrinth();

    modpackSearchQuery.value = 'sodium';
    await nextTick();
    modpackSearchQuery.value = 'sodium 1.20';
    await nextTick();

    expect(search).not.toHaveBeenCalled();
  });

  it('回车提交时才搜索，并回到第一页', async () => {
    const { modpackSearchQuery, modpackCurrentPage, submitModpackSearch } = useModrinth();
    modpackSearchQuery.value = 'sodium';
    modpackCurrentPage.value = 3;

    await submitModpackSearch();

    expect(search).toHaveBeenCalledTimes(1);
    expect(search).toHaveBeenCalledWith(expect.objectContaining({ query: 'sodium', offset: 0 }));
  });

  it('清空搜索词会恢复完整列表', async () => {
    const { modpackSearchQuery } = useModrinth();
    modpackSearchQuery.value = 'sodium';
    await nextTick();

    modpackSearchQuery.value = '';
    await nextTick();

    expect(search).toHaveBeenCalledTimes(1);
    expect(search).toHaveBeenCalledWith(expect.objectContaining({ query: undefined, offset: 0 }));
  });

  it('慢的旧请求后到不能覆盖新搜索结果', async () => {
    const { searchModpacks, modpacks, modpackTotalHits, loadingModpacks } = useModrinth();

    let resolveOld!: (value: unknown) => void;
    search.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveOld = resolve;
        }) as never,
    );
    const oldRequest = searchModpacks();

    search.mockResolvedValueOnce({ hits: [{ slug: 'new' }], total_hits: 1 } as never);
    await searchModpacks();

    expect(modpacks.value).toEqual([{ slug: 'new' }]);
    expect(modpackTotalHits.value).toBe(1);
    expect(loadingModpacks.value).toBe(false);

    resolveOld({ hits: [{ slug: 'old' }], total_hits: 99 });
    await oldRequest;

    expect(modpacks.value).toEqual([{ slug: 'new' }]);
    expect(modpackTotalHits.value).toBe(1);
    expect(loadingModpacks.value).toBe(false);
  });
});
