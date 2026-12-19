/**
 * CurseForge 接口将搜索结果和版本信息映射为前端共用的 Modrinth 类型。
 */
import { CacheKeys, withCache } from '../cache';
import type {
  CfCategory,
  CfManualFile,
  CfProjectRef,
  ModInstallResult,
  ModrinthSearchResult,
  ModrinthVersion,
} from '../../types/events';
import { dedupedInvoke, invokeLong, withGameDirInfoInvalidation } from './internal';

export const curseforgeApi = {
  /** 只按实例自身的 MC 版本与加载器搜索 */
  async searchMods(
    instanceName: string,
    params: { query?: string; limit?: number; offset?: number; sortBy?: string },
  ): Promise<ModrinthSearchResult> {
    return dedupedInvoke<ModrinthSearchResult>('search_curseforge_mods', {
      instanceName,
      query: params.query,
      limit: params.limit,
      offset: params.offset,
      sortBy: params.sortBy,
    });
  },

  async getModVersions(instanceName: string, projectId: string): Promise<ModrinthVersion[]> {
    return dedupedInvoke<ModrinthVersion[]>('get_curseforge_mod_versions', {
      instanceName,
      projectId,
    });
  },

  /** 省略 `fileId` 时按实例选择兼容文件。此接口不自动安装依赖。 */
  async installMod(instanceName: string, projectId: string, fileId?: string): Promise<ModInstallResult> {
    return invokeLong<ModInstallResult>('install_curseforge_mod', {
      instanceName,
      projectId,
      fileId,
    });
  },

  async searchModpacks(params: {
    query?: string;
    gameVersions?: string[];
    loaders?: string[];
    categories?: string[];
    limit?: number;
    offset?: number;
    sortBy?: string;
  }): Promise<ModrinthSearchResult> {
    return dedupedInvoke<ModrinthSearchResult>('search_curseforge_modpacks', {
      query: params.query,
      gameVersions: params.gameVersions,
      loaders: params.loaders,
      categories: params.categories,
      limit: params.limit,
      offset: params.offset,
      sortBy: params.sortBy,
    });
  },

  async getModpackVersions(projectId: string): Promise<ModrinthVersion[]> {
    return dedupedInvoke<ModrinthVersion[]>('get_curseforge_modpack_versions', { projectId });
  },

  /** CF 整合包的分类标签；slug 与 Modrinth 的 taxonomy 不通用 */
  async getModpackCategories(): Promise<CfCategory[]> {
    return withCache(
      `${CacheKeys.CONFIG}:cf_modpack_categories`,
      () => dedupedInvoke<CfCategory[]>('get_curseforge_modpack_categories'),
      10 * 60 * 1000,
    );
  },

  /** 支持链接、项目别名和数字 ID，供未被搜索索引收录的项目直接进入版本选择。 */
  async resolveModpackRef(input: string): Promise<CfProjectRef> {
    return dedupedInvoke<CfProjectRef>('resolve_curseforge_modpack', { input });
  },

  /** 安装成功后返回仍需手动下载的文件。空数组表示没有待办，安装失败会拒绝 Promise。 */
  async installModpack(
    options: {
      modpack_id: string;
      version_id: string;
      instance_name: string;
      install_path: string;
    },
    operationId = crypto.randomUUID(),
  ): Promise<CfManualFile[]> {
    return withGameDirInfoInvalidation(() =>
      invokeLong<CfManualFile[]>('install_curseforge_modpack', { options, operationId }),
    );
  },
};
