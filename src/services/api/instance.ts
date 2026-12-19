/** 实例列表与实例级操作 */
import { invokeCommand } from '../invoke';
import type {
  CfManualFile,
  GameInstance,
  InstanceDeletionInfo,
  InstanceNameValidation,
  InstanceSettings,
  ModInfo,
} from '../../types/events';
import { dedupedInvoke, dedupedInvokeLong, invokeLong, withGameDirInfoInvalidation } from './internal';

export const instanceApi = {
  async getInstances(): Promise<GameInstance[]> {
    return dedupedInvokeLong<GameInstance[]>('get_instances');
  },

  async createInstance(
    newInstanceName: string,
    baseVersionId: string,
    loader?: { type: string; mc_version: string; loader_version: string },
  ): Promise<void> {
    return withGameDirInfoInvalidation(() => invokeLong('create_instance', { newInstanceName, baseVersionId, loader }));
  },

  /** 复查后保存并返回剩余待办。平台未提供文件名时，`fileNames` 按下载页 URL 指定本地文件名。 */
  async checkManualDownloads(instanceName: string, fileNames?: Record<string, string>): Promise<CfManualFile[]> {
    return invokeLong<CfManualFile[]>('check_manual_downloads', { instanceName, fileNames });
  },

  async getDeletionInfo(instanceName: string): Promise<InstanceDeletionInfo> {
    return invokeLong<InstanceDeletionInfo>('get_instance_deletion_info', { instanceName });
  },

  /** 仅删除确认过的实例目录。`target` 须来自本次 `getDeletionInfo` 返回的结果。 */
  async deleteInstance(instanceName: string, target: string): Promise<void> {
    return withGameDirInfoInvalidation(() => invokeLong('delete_instance', { instanceName, target }));
  },

  async renameInstance(oldName: string, newName: string): Promise<void> {
    return withGameDirInfoInvalidation(() => invokeLong('rename_instance', { oldName, newName }));
  },

  async openInstanceFolder(instanceName: string): Promise<void> {
    return invokeCommand('open_instance_folder', { instanceName });
  },

  /** mods 目录里的模组，含已禁用的；状态会变，不走缓存 */
  async getMods(instanceName: string): Promise<ModInfo[]> {
    return invokeLong<ModInfo[]>('get_instance_mods', { instanceName });
  },

  /** 启用/禁用模组（改名 *.jar <-> *.jar.disabled） */
  async setModEnabled(instanceName: string, fileName: string, enabled: boolean): Promise<void> {
    await invokeCommand('set_mod_enabled', { instanceName, fileName, enabled });
  },

  async deleteMod(instanceName: string, fileName: string): Promise<void> {
    await invokeCommand('delete_instance_mod', { instanceName, fileName });
  },

  /** 将诊断包写入用户选定的路径。后端对配置快照脱敏，日志文件按原样收录。 */
  async exportDiagnostics(instanceName: string, targetPath: string): Promise<void> {
    await invokeLong('export_diagnostic_bundle', { instanceName, targetPath });
  },

  /** 命令成功表示已创建游戏进程。运行状态和崩溃信息由后续事件报告。 */
  async launchInstance(instanceName: string, overrideJavaPath?: string, forceJavaMismatch?: boolean): Promise<void> {
    await invokeLong('launch_instance', { instanceName, overrideJavaPath, forceJavaMismatch });
  },

  async getInstanceSettings(instanceName: string): Promise<InstanceSettings> {
    return dedupedInvoke<InstanceSettings>('get_instance_settings', { instanceName });
  },

  /** 整体替换实例设置，调用方需串行提交同一实例的快照。 */
  async setInstanceSettings(instanceName: string, settings: InstanceSettings): Promise<void> {
    await invokeCommand('set_instance_settings', { instanceName, settings });
  },

  async validateInstanceName(name: string): Promise<InstanceNameValidation> {
    return dedupedInvoke<InstanceNameValidation>('validate_instance_name_cmd', { name });
  },

  async checkInstanceNameAvailable(name: string, vanillaBase?: string): Promise<InstanceNameValidation> {
    return dedupedInvoke<InstanceNameValidation>('check_instance_name_available', { name, vanillaBase });
  },
};
