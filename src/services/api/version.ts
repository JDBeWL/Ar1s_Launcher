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

  /** `owner` 决定取消操作的作用范围，`operationId` 用于从进度事件中识别本次下载。 */
  async downloadVersion(
    versionId: string,
    mirror?: string,
    owner: 'queue' | 'pack' | 'background' | 'creation' = 'queue',
    operationId = crypto.randomUUID(),
    javaPath?: string,
    expectedGameDir?: string,
  ): Promise<void> {
    return withGameDirInfoInvalidation(() =>
      invokeLong('download_version', { versionId, mirror, owner, operationId, javaPath, expectedGameDir }),
    );
  },

  async cancelDownload(owner: 'queue' | 'pack' | 'background' = 'queue'): Promise<void> {
    return invokeCommand('cancel_download', { owner });
  },

  /** 按指定 JVM 的架构校验所需文件。返回空数组表示无需修复。 */
  async validateVersionFiles(versionId: string, javaPath?: string, expectedGameDir?: string): Promise<string[]> {
    return dedupedInvokeLong<string[]>('validate_version_files', { versionId, javaPath, expectedGameDir });
  },
};
