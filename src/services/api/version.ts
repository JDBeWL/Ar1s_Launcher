/** 原版版本清单与版本文件下载 */
import { cache, CacheKeys, withCache } from '../cache';
import { invokeCommand } from '../invoke';
import type { VersionManifest } from '../../types/events';
import { dedupedInvoke, dedupedInvokeLong, invokeLong, withGameDirInfoInvalidation } from './internal';

export const versionApi = {
  async getVersions(refresh = false): Promise<VersionManifest> {
    if (refresh) cache.delete(CacheKeys.VERSIONS);
    return withCache(CacheKeys.VERSIONS, () => dedupedInvoke<VersionManifest>('get_versions'));
  },

  async downloadVersion(
    versionId: string,
    mirror?: string,
    owner: 'queue' | 'pack' | 'background' | 'creation' = 'queue',
    operationId = crypto.randomUUID(),
    javaPath?: string,
  ): Promise<void> {
    // 下载不去重，每次都是新请求
    return withGameDirInfoInvalidation(() =>
      invokeLong('download_version', { versionId, mirror, owner, operationId, javaPath }),
    );
  },

  async cancelDownload(owner: 'queue' | 'pack' | 'background' = 'queue'): Promise<void> {
    return invokeCommand('cancel_download', { owner });
  },

  async validateVersionFiles(versionId: string, javaPath?: string): Promise<string[]> {
    return dedupedInvokeLong<string[]>('validate_version_files', { versionId, javaPath });
  },
};
