import { defineStore } from 'pinia';
import { instanceApi } from '../services';
import type { InstanceSettings } from '../types/events';
import { useNotificationStore } from './notificationStore';
import { translate } from '../i18n';
import { getErrorMessage } from '../utils/format';

// 每个实例只合并还未提交的编辑，已经发出的写请求按顺序完成。
export const useInstanceWrites = defineStore('instanceWrites', () => {
  const notifications = useNotificationStore();
  const pending = new Map<string, { snapshot: InstanceSettings; timer?: ReturnType<typeof setTimeout> }>();
  const writes = new Map<string, Promise<boolean>>();
  // 已打开的面板与启动弹窗共享草稿。面板卸载后不缓存，避免跨游戏目录复用。
  const drafts = new Map<string, Promise<InstanceSettings>>();
  function attach(name: string, draft: Promise<InstanceSettings>) {
    drafts.set(name, draft);
    return () => {
      if (drafts.get(name) === draft) drafts.delete(name);
    };
  }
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
        // 写入失败时保留最后一份修改，下一次启动重试，不覆盖之后的编辑。
        if (!ok && !pending.has(name)) pending.set(name, { snapshot: item.snapshot });
      }
      return ok;
    });
    return task;
  }
  return { schedule, flush, attach, pinJava };
});
