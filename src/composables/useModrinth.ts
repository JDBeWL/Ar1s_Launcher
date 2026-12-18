/**
 * 整合包搜索
 * 搜索词按回车提交，版本、加载器、分类、排序切换时立即重查并回到第一页；
 * source 切换数据源：Modrinth 官方 API 或 CurseForge（麦块开放 API 中转），
 * 传 getter 保持响应式——平台切换后搜索与分类选项都要跟着换
 */
import { ref, computed, toValue, watch } from 'vue';
import type { MaybeRefOrGetter } from 'vue';
import { api } from '../services';
import { translate } from '../i18n';
import { logError } from '../utils/logger';
import { compareVersionDesc } from '../utils/format';
import type { ModrinthModpack } from '../types/events';

export type ModpackSource = 'modrinth' | 'curseforge';

/** 已知的 CF 分类给出中文，接口新出现的用上游英文名兜底 */
function cfCategoryTitle(slug: string, name: string): string {
  const key = `modpackBrowser.cfCategories.${slug}`;
  const translated = translate(key);
  return translated === key ? name : translated;
}

export function useModrinth(
  source: MaybeRefOrGetter<ModpackSource> = 'modrinth',
  initial: {
    q?: string;
    gameVersion?: string;
    loader?: string;
    category?: string;
    sort?: string;
    page?: number;
  } = {},
) {
  const sourceRef = computed(() => toValue(source));
  const modpackSearchQuery = ref(initial.q ?? '');
  const selectedGameVersion = ref<string | null>(initial.gameVersion || null);
  const selectedLoader = ref<string | null>(initial.loader || null);
  const selectedCategory = ref<string | null>(initial.category || null);
  const sortBy = ref(initial.sort || 'relevance');
  const searchFailed = ref(false);
  const gameVersionsFailed = ref(false);
  const categoriesFailed = ref(false);
  const modpacks = ref<ModrinthModpack[]>([]);
  const loadingModpacks = ref(false);
  const modpackCurrentPage = ref(
    initial.page && Number.isSafeInteger(initial.page) && initial.page > 0 ? initial.page : 1,
  );
  const modpackItemsPerPage = 12;
  const modpackTotalHits = ref(0);
  const modpackInitialLoad = ref(true);

  const modpackTotalPages = computed(() => Math.ceil(modpackTotalHits.value / modpackItemsPerPage));

  const gameVersions = ref<string[]>([]);
  const loaders = ['fabric', 'forge', 'quilt', 'neoforge'];
  // value 是 Modrinth 的英文分类 id，title 只用于界面展示
  // 只能用 project_type=modpack 的那一组分类，模组分类（decoration、worldgen 之类）拿去筛整合包查不出东西
  const modrinthCategoryOptions = computed(() => [
    { title: translate('modpackBrowser.categories.adventure'), value: 'adventure' },
    { title: translate('modpackBrowser.categories.challenging'), value: 'challenging' },
    { title: translate('modpackBrowser.categories.combat'), value: 'combat' },
    { title: translate('modpackBrowser.categories.kitchenSink'), value: 'kitchen-sink' },
    { title: translate('modpackBrowser.categories.lightweight'), value: 'lightweight' },
    { title: translate('modpackBrowser.categories.magic'), value: 'magic' },
    { title: translate('modpackBrowser.categories.multiplayer'), value: 'multiplayer' },
    { title: translate('modpackBrowser.categories.optimization'), value: 'optimization' },
    { title: translate('modpackBrowser.categories.quests'), value: 'quests' },
    { title: translate('modpackBrowser.categories.technology'), value: 'technology' },
  ]);

  // CF 与 Modrinth 的分类 slug 完全不同（Modrinth 的 technology 在 CF 叫 tech），
  // 选项列表按源切换；CF 的从麦块 API 的 categories 端点拉取，懒加载一次
  const cfCategoryOptions = ref<{ title: string; value: string }[]>([]);

  const categoryOptions = computed(() =>
    sourceRef.value === 'curseforge' ? cfCategoryOptions.value : modrinthCategoryOptions.value,
  );

  async function ensureCfCategories() {
    if (cfCategoryOptions.value.length > 0) return;
    categoriesFailed.value = false;
    try {
      const list = await api.curseforge.getModpackCategories();
      cfCategoryOptions.value = list.map((category) => ({
        title: cfCategoryTitle(category.slug, category.name),
        value: category.slug,
      }));
    } catch (error) {
      categoriesFailed.value = true;
      logError('Failed to fetch CurseForge categories', error, 'useModrinth');
    }
  }

  const modpackSortOptions = computed(() => {
    const base = [
      { title: translate('modpackBrowser.sort.relevance'), value: 'relevance' },
      { title: translate('modpackBrowser.sort.downloads'), value: 'downloads' },
      { title: translate('modpackBrowser.sort.newest'), value: 'newest' },
      { title: translate('modpackBrowser.sort.updated'), value: 'updated' },
    ];
    // CurseForge 不提供收藏数维度
    if (sourceRef.value === 'modrinth') {
      base.splice(2, 0, { title: translate('modpackBrowser.sort.follows'), value: 'follows' });
    }
    return base;
  });

  async function fetchGameVersions() {
    gameVersionsFailed.value = false;
    try {
      const manifest = await api.version.getVersions();
      gameVersions.value = manifest.versions
        .filter((v) => v.type === 'release')
        .map((v) => v.id)
        .sort(compareVersionDesc);
    } catch (error) {
      gameVersionsFailed.value = true;
      logError('Failed to fetch game versions for filter', error, 'useModrinth');
    }
  }

  // 筛选立即搜索与搜索词防抖搜索可并发，慢的旧响应后到会覆盖新结果
  let modpackSearchSeq = 0;
  const cfPartialResults = ref(false);

  // 麦块项目索引可能落后于文件列表。只查一页候选，逐个核实同一文件的游戏版本和加载器。
  async function verifyCfCandidates(
    params: Parameters<typeof api.curseforge.searchModpacks>[0],
    version: string,
    seq: number,
  ) {
    const older = gameVersions.value
      .filter((v) => compareVersionDesc(v, version) > 0 && /^\d+\.\d+$/.test(v))
      .slice(0, 3);
    let candidates: ModrinthModpack[] = [];
    for (const previous of params.query || !older.length ? [undefined] : older) {
      if (seq !== modpackSearchSeq) return [];
      const page = await api.curseforge.searchModpacks({ ...params, gameVersions: previous ? [previous] : undefined });
      candidates = page.hits;
      if (candidates.length) break;
    }
    const hits: ModrinthModpack[] = [];
    let failed = false;
    for (let i = 0; i < candidates.length; i += 4) {
      if (seq !== modpackSearchSeq) return [];
      const batch = candidates.slice(i, i + 4);
      const results = await Promise.allSettled(batch.map((pack) => api.curseforge.getModpackVersions(pack.slug)));
      results.forEach((result, index) => {
        if (result.status !== 'fulfilled') {
          failed = true;
          return;
        }
        const files = result.value.filter(
          (file) =>
            file.game_versions.includes(version) &&
            (!params.loaders?.length || file.loaders.some((loader) => params.loaders?.includes(loader))),
        );
        if (files.length)
          hits.push({
            ...batch[index],
            game_versions: [version],
            loaders: [...new Set(files.flatMap((file) => file.loaders))],
          });
      });
    }
    if (failed && !hits.length) throw new Error('Could not verify CurseForge candidates');
    return hits;
  }

  async function searchModpacksInternal() {
    const seq = ++modpackSearchSeq;
    cfPartialResults.value = false;
    loadingModpacks.value = true;
    searchFailed.value = false;

    if (sourceRef.value === 'curseforge') {
      // 分类选项懒加载：不阻塞搜索，拉回来后下拉框自然更新
      void ensureCfCategories();
    }

    try {
      const offset = (modpackCurrentPage.value - 1) * modpackItemsPerPage;

      const params = {
        query: modpackSearchQuery.value || undefined,
        gameVersions: selectedGameVersion.value ? [selectedGameVersion.value] : undefined,
        loaders: selectedLoader.value ? [selectedLoader.value] : undefined,
        categories: selectedCategory.value ? [selectedCategory.value] : undefined,
        limit: modpackItemsPerPage,
        offset: offset,
        sortBy: sortBy.value,
      };
      let result =
        sourceRef.value === 'curseforge'
          ? await api.curseforge.searchModpacks(params)
          : await api.modpack.searchModrinthModpacks(params);

      if (seq !== modpackSearchSeq) return;
      const version = params.gameVersions?.[0];
      if (
        sourceRef.value === 'curseforge' &&
        version &&
        offset === 0 &&
        result.total_hits === 0 &&
        !result.hits.length
      ) {
        const hits = await verifyCfCandidates(params, version, seq);
        if (seq !== modpackSearchSeq) return;
        cfPartialResults.value = true;
        result = { hits, total_hits: hits.length };
      }
      modpacks.value = result.hits || [];
      modpackTotalHits.value = result.total_hits || 0;
      modpackInitialLoad.value = false;
    } catch (error) {
      if (seq !== modpackSearchSeq) return;
      searchFailed.value = true;
      logError('Failed to search modpacks', error, 'useModrinth');
      modpacks.value = [];
      modpackTotalHits.value = 0;
      modpackInitialLoad.value = false;
    } finally {
      if (seq === modpackSearchSeq) {
        loadingModpacks.value = false;
      }
    }
  }

  async function searchModpacks() {
    await searchModpacksInternal();
  }

  function submitModpackSearch() {
    modpackCurrentPage.value = 1;
    return searchModpacks();
  }

  // 清空搜索词时直接回到完整列表，不必再按一次回车
  watch(modpackSearchQuery, (value) => {
    if (!value) submitModpackSearch();
  });

  watch(
    [selectedGameVersion, selectedLoader, selectedCategory, sortBy],
    () => {
      if (!modpackInitialLoad.value || loadingModpacks.value) {
        modpackCurrentPage.value = 1;
        searchModpacks();
      }
    },
    { flush: 'sync' },
  );

  async function onModpackPageChange(page: number) {
    modpackCurrentPage.value = page;
    await searchModpacks();
  }

  return {
    modpackSearchQuery,
    selectedGameVersion,
    selectedLoader,
    selectedCategory,
    sortBy,
    modpacks,
    loadingModpacks,
    searchFailed,
    gameVersionsFailed,
    categoriesFailed,
    ensureCfCategories,
    modpackCurrentPage,
    modpackTotalHits,
    cfPartialResults,
    modpackTotalPages,
    modpackInitialLoad,
    gameVersions,
    loaders,
    categoryOptions,
    modpackSortOptions,
    fetchGameVersions,
    searchModpacks,
    submitModpackSearch,
    onModpackPageChange,
  };
}
