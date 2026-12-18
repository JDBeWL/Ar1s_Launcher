/** 各加载器可安装版本查询 */
import { cache, CacheKeys, withCache } from '../cache';
import type { AvailableLoaders, ForgeVersion, LoaderVersionInfo } from '../../types/events';
import { dedupedInvoke } from './internal';

export const loaderApi = {
  async getAvailableLoaders(minecraftVersion: string): Promise<AvailableLoaders> {
    const key = `${CacheKeys.LOADERS}:${minecraftVersion}`;
    const result = await withCache(key, () =>
      dedupedInvoke<AvailableLoaders>('get_available_loaders', { minecraftVersion }),
    );
    if (Object.values(result).includes(null)) cache.delete(key);
    return result;
  },

  async getForgeVersions(minecraftVersion: string): Promise<ForgeVersion[]> {
    return withCache(`${CacheKeys.LOADERS}:forge:${minecraftVersion}`, () =>
      dedupedInvoke<ForgeVersion[]>('get_forge_versions', { minecraftVersion }),
    );
  },

  async getFabricVersions(minecraftVersion: string): Promise<LoaderVersionInfo[]> {
    return withCache(`${CacheKeys.LOADERS}:fabric:${minecraftVersion}`, () =>
      dedupedInvoke<LoaderVersionInfo[]>('get_fabric_versions', { minecraftVersion }),
    );
  },

  async getQuiltVersions(minecraftVersion: string): Promise<LoaderVersionInfo[]> {
    return withCache(`${CacheKeys.LOADERS}:quilt:${minecraftVersion}`, () =>
      dedupedInvoke<LoaderVersionInfo[]>('get_quilt_versions', { minecraftVersion }),
    );
  },

  async getNeoForgeVersions(minecraftVersion: string): Promise<LoaderVersionInfo[]> {
    return withCache(`${CacheKeys.LOADERS}:neoforge:${minecraftVersion}`, () =>
      dedupedInvoke<LoaderVersionInfo[]>('get_neoforge_versions', { minecraftVersion }),
    );
  },
};
