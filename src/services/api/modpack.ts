/** 整合包：Modrinth 搜索安装、本地包预览与导出 */
import { invokeCommand } from '../invoke';
import type {
  CfManualFile,
  LocalModpackPreview,
  ModpackExportOptions,
  ModpackExportResult,
  ModrinthSearchResult,
  ModrinthVersion,
} from '../../types/events';
import { dedupedInvoke, invokeLong, withGameDirInfoInvalidation } from './internal';

export const modpackApi = {
  async searchModrinthModpacks(params: {
    query?: string;
    gameVersions?: string[];
    loaders?: string[];
    categories?: string[];
    limit?: number;
    offset?: number;
    sortBy?: string;
  }): Promise<ModrinthSearchResult> {
    return dedupedInvoke<ModrinthSearchResult>('search_modrinth_modpacks', {
      query: params.query,
      gameVersions: params.gameVersions,
      loaders: params.loaders,
      categories: params.categories,
      limit: params.limit,
      offset: params.offset,
      sortBy: params.sortBy,
    });
  },

  async getModrinthModpackVersions(
    projectId: string,
    gameVersions?: string[],
    loaders?: string[],
  ): Promise<ModrinthVersion[]> {
    return dedupedInvoke<ModrinthVersion[]>('get_modrinth_modpack_versions', {
      projectId,
      gameVersions,
      loaders,
    });
  },

  async installModrinthModpack(
    options: {
      modpack_id: string;
      version_id: string;
      instance_name: string;
      install_path: string;
    },
    operationId = crypto.randomUUID(),
  ): Promise<void> {
    return withGameDirInfoInvalidation(() => invokeLong('install_modrinth_modpack', { options, operationId }));
  },

  /** 从本地 `.mrpack` 或 CurseForge ZIP 读取清单并生成安装预览。 */
  async previewLocalModpack(filePath: string): Promise<LocalModpackPreview> {
    return invokeLong<LocalModpackPreview>('preview_local_modpack', { filePath });
  },

  /** 保留源压缩包，返回仍需手动下载的文件。Modrinth 格式返回空数组。 */
  async installLocalModpack(
    options: { filePath: string; instanceName: string; expectedGameDir: string },
    operationId = crypto.randomUUID(),
  ): Promise<CfManualFile[]> {
    return withGameDirInfoInvalidation(() =>
      invokeLong<CfManualFile[]>('install_local_modpack', {
        operationId,
        options: {
          file_path: options.filePath,
          instance_name: options.instanceName,
          expected_game_dir: options.expectedGameDir,
        },
      }),
    );
  },

  /** 把实例打包成 Modrinth 格式的 .mrpack；目标路径由原生保存对话框选定 */
  async exportModpack(instanceName: string, options: ModpackExportOptions): Promise<ModpackExportResult> {
    // 嵌套的 `options` 字段由 Rust 结构体的 Serde 命名规则决定。
    return invokeLong<ModpackExportResult>('export_modpack', { instanceName, options });
  },

  async cancelModpackInstall(): Promise<void> {
    return invokeCommand('cancel_modpack_install');
  },
};
