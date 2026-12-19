/**
 * 实例设置写入队列
 * 按实例合并尚未提交的编辑，已提交的快照按顺序写入。
 */
import { defineStore } from 'pinia';
import { instanceApi } from '../services';
import type { InstanceDraft } from '../types/events';
import { useNotificationStore } from './notificationStore';
import { translate } from '../i18n';
import { getErrorMessage } from '../utils/format';

export const useInstanceWrites = defineStore('instanceWrites', () => {
  const notifications = useNotificationStore();
  const pending = new Map<string, { snapshot: InstanceDraft; timer?: ReturnType<typeof setTimeout> }>();
  const writes = new Map<string, Promise<boolean>>();
  // 目录身份在读取设置时生成。切换游戏目录后，同名实例拥有独立的草稿和重试队列。
  const drafts = new Map<string, InstanceDraft>();
  const saved = new Map<string, InstanceDraft>();
  function attach(draft: InstanceDraft) {
    saved.set(draft.target, { ...draft });
    drafts.set(draft.target, draft);
    return () => {
      if (drafts.get(draft.target) === draft) {
        drafts.delete(draft.target);
        saved.delete(draft.target);
      }
    };
  }

  async function pinJava(name: string, path: string, gameDir: string) {
    if (!(await flush(name))) return false;
    const current = await instanceApi.getInstanceSettings(name, gameDir);
    const draft = drafts.get(current.target) ?? current;
    draft.javaPath = path;
    schedule(name, draft);
    return commit(name, draft.target);
  }

  function schedule(name: string, snapshot: InstanceDraft) {
    const { target } = snapshot;
    clearTimeout(pending.get(target)?.timer);
    pending.set(target, { snapshot: { ...snapshot }, timer: setTimeout(() => void commit(name, target), 500) });
  }
  /** 立即提交当前快照。没有待提交项时等待该实例上一次写入，返回 false 表示保存失败。 */
  async function flush(name: string): Promise<boolean> {
    if (!pending.size && !writes.size) return true;
    try {
      const { target } = await instanceApi.getInstanceSettings(name);
      return commit(name, target);
    } catch (error) {
      notifications.error(translate('instanceDetail.instanceSettings.saveFailed'), getErrorMessage(error));
      return false;
    }
  }

  function commit(name: string, target: string): Promise<boolean> {
    const item = pending.get(target);
    const previous = writes.get(target) ?? Promise.resolve(true);
    if (!item) return previous;
    clearTimeout(item.timer);
    pending.delete(target);
    const task = previous.then(async () => {
      try {
        await instanceApi.setInstanceSettings(name, item.snapshot);
        if (drafts.has(target)) saved.set(target, item.snapshot);
        return true;
      } catch (error) {
        notifications.error(translate('instanceDetail.instanceSettings.saveFailed'), getErrorMessage(error));
        return false;
      }
    });
    writes.set(target, task);
    void task.then((ok) => {
      if (writes.get(target) === task) {
        writes.delete(target);
        if (!ok && !pending.has(target)) {
          const draft = drafts.get(target);
          const committed = saved.get(target);
          // 面板还在时恢复最后成功的设置。离开面板的草稿仍可按原目录重试。
          if (draft && committed) Object.assign(draft, committed);
          else pending.set(target, { snapshot: item.snapshot });
        }
      }
      return ok;
    });
    return task;
  }
  return { schedule, flush, attach, pinJava };
});
