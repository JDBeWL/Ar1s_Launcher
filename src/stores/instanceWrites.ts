/**
 * 实例设置写入队列
 * 按实例合并尚未提交的编辑，已提交的快照按顺序写入。
 */
import { defineStore } from 'pinia';
import { instanceApi } from '../services';
import type { InstanceSettings } from '../types/events';
import { useNotificationStore } from './notificationStore';
import { translate } from '../i18n';
import { getErrorMessage } from '../utils/format';

export const useInstanceWrites = defineStore('instanceWrites', () => {
  const notifications = useNotificationStore();
  const pending = new Map<string, { snapshot: InstanceSettings; timer?: ReturnType<typeof setTimeout> }>();
  const writes = new Map<string, Promise<boolean>>();
  // 面板和启动弹窗共享草稿，卸载后释放引用，避免切换游戏目录后复用同名实例的设置。
  const drafts = new Map<string, Promise<InstanceSettings>>();
  function attach(name: string, draft: Promise<InstanceSettings>) {
    drafts.set(name, draft);
    return () => {
      if (drafts.get(name) === draft) drafts.delete(name);
    };
  }
  /** 先提交面板中的编辑，再基于最新草稿固定 Java，避免整份设置写回时丢失其他字段。 */
  async function pinJava(name: string, path: string) {
    if (!(await flush(name))) return false;
    const draft = await (drafts.get(name) ?? instanceApi.getInstanceSettings(name));
    draft.javaPath = path;
    schedule(name, draft);
    return flush(name);
  }
  function schedule(name: string, snapshot: InstanceSettings) {
    clearTimeout(pending.get(name)?.timer);
    pending.set(name, { snapshot: { ...snapshot }, timer: setTimeout(() => void flush(name), 500) });
  }
  /** 立即提交当前快照。没有待提交项时等待该实例上一次写入，返回 false 表示保存失败。 */
  function flush(name: string): Promise<boolean> {
    const item = pending.get(name);
    const previous = writes.get(name) ?? Promise.resolve(true);
    if (!item) return previous;
    clearTimeout(item.timer);
    pending.delete(name);
    const task = previous.then(async () => {
      try {
        await instanceApi.setInstanceSettings(name, item.snapshot);
        return true;
      } catch (error) {
        notifications.error(translate('instanceDetail.instanceSettings.saveFailed'), getErrorMessage(error));
        return false;
      }
    });
    writes.set(name, task);
    void task.then((ok) => {
      if (writes.get(name) === task) {
        writes.delete(name);
        // 仅保留未被新编辑取代的失败快照，等待下一次显式提交。
        if (!ok && !pending.has(name)) pending.set(name, { snapshot: item.snapshot });
      }
      return ok;
    });
    return task;
  }
  return { schedule, flush, attach, pinJava };
});
