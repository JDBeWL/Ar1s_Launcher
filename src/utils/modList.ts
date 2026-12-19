/** 模组列表状态与磁盘文件名的同步规则。 */
import type { ModInfo } from '../types/events';

/** 启停通过重命名实现，后续操作必须使用更新后的文件名。 */
export function setModEnabledInList(mods: ModInfo[], fileName: string, enabled: boolean): void {
  const target = mods.find((mod) => mod.fileName === fileName);
  if (!target) return;

  target.enabled = enabled;
  target.fileName = enabled ? fileName.replace(/\.disabled$/, '') : `${fileName}.disabled`;
}
