/** 存档列表、备份与导入 */
import { invokeCommand } from '../invoke';
import type { SaveBackupInfo, SaveImportSummary, SaveInfo } from '../../types/events';
import { invokeLong } from './internal';

export type ListedBackup = SaveBackupInfo & { readonly target: string };

export const saveApi = {
  async getSaves(instanceName: string): Promise<SaveInfo[]> {
    return invokeLong<SaveInfo[]>('get_instance_saves', { instanceName });
  },

  async getBackups(instanceName: string): Promise<ListedBackup[]> {
    return invokeLong<ListedBackup[]>('get_save_backups', { instanceName });
  },

  async backup(instanceName: string, world: string): Promise<SaveBackupInfo> {
    return invokeLong<SaveBackupInfo>('backup_save', { instanceName, world });
  },

  /**
   * 将备份恢复到同名世界。`expectedIsolation` 是用户确认时的目标隔离模式。
   * `allowTransfer` 允许来源未知或跨隔离模式恢复，目标模式发生变化时仍需重新确认。
   */
  async restore(
    instanceName: string,
    world: string,
    fileName: string,
    expectedIsolation: boolean,
    allowTransfer: boolean,
    target: string,
  ): Promise<void> {
    await invokeLong('restore_save_backup', {
      expectedIsolation,
      allowTransfer,
      instanceName,
      world,
      fileName,
      target,
    });
  },

  async deleteBackup(instanceName: string, world: string, fileName: string, target: string): Promise<void> {
    await invokeLong('delete_save_backup', { instanceName, world, fileName, target });
  },

  /** 支持部分成功。`imported` 为实际导入的目录名，`skipped` 为未导入的来源路径。 */
  async importSaves(instanceName: string, sourcePaths: string[]): Promise<SaveImportSummary> {
    return invokeLong<SaveImportSummary>('import_saves', { instanceName, sourcePaths });
  },

  async openSavesFolder(instanceName: string): Promise<void> {
    await invokeCommand('open_saves_folder', { instanceName });
  },
};
