/** 模组：Modrinth 搜索、安装与更新检查 */
import type { UpdateReport } from '../../types/events';
import type { ModInstallResult, ModUpdate, ModrinthSearchResult, ModrinthVersion } from '../../types/events';
import { dedupedInvoke, invokeLong } from './internal';

export const modApi = {
  /** 只按实例自身的 MC 版本与加载器搜索，避免装上不兼容的模组 */
  async searchModrinthMods(
    instanceName: string,
    params: { query?: string; limit?: number; offset?: number; sortBy?: string },
  ): Promise<ModrinthSearchResult> {
    return dedupedInvoke<ModrinthSearchResult>('search_modrinth_mods', {
      instanceName,
      query: params.query,
      limit: params.limit,
      offset: params.offset,
      sortBy: params.sortBy,
    });
  },

  async getModrinthModVersions(instanceName: string, projectId: string): Promise<ModrinthVersion[]> {
    return dedupedInvoke<ModrinthVersion[]>('get_modrinth_mod_versions', {
      instanceName,
      projectId,
    });
  },

  /** 默认补齐必需依赖，主模组和依赖的安装结果由同一列表返回。 */
  async installModrinthMod(
    instanceName: string,
    projectId: string,
    versionId?: string,
    installDependencies = true,
  ): Promise<ModInstallResult> {
    return invokeLong<ModInstallResult>('install_modrinth_mod', {
      instanceName,
      projectId,
      versionId,
      installDependencies,
    });
  },

  /** 按文件摘要查询兼容版本。`matched` 包含已是最新的文件，`updates` 仅列出可更新项。 */
  async checkModUpdates(instanceName: string): Promise<UpdateReport<ModUpdate>> {
    return dedupedInvoke<UpdateReport<ModUpdate>>('check_modrinth_mod_updates', { instanceName });
  },

  /**
   * `expectedSha1` 来自更新检查，用于避免覆盖检查后发生的本地修改。
   * 同一批次传入相同的 `batchId`，以便连续更新复用更新前的存档备份。
   */
  async updateMod(
    instanceName: string,
    fileName: string,
    versionId: string,
    expectedSha1: string,
    target: string,
    batchId?: string,
  ): Promise<ModInstallResult> {
    return invokeLong<ModInstallResult>('update_modrinth_mod', {
      instanceName,
      fileName,
      versionId,
      expectedSha1,
      target,
      batchId,
    });
  },
};
