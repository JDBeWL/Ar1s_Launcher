import type { Ref } from 'vue';
import { translate } from '../i18n';
import { getErrorMessage } from '../utils/format';
import { useNotificationStore } from './notificationStore';

/** 每个设置独立串行保存。只有最后一次提交失败时才能回退界面，回退本身不再触发写入。 */
export function settingWriter<T>(initial: T, persist: (value: T) => Promise<void>, apply: (value: T) => void) {
  const notices = useNotificationStore();
  let saved = initial;
  let tail: Promise<boolean> | undefined;
  let revision = 0;

  // 保存期间发出的读取可能晚于提交返回，此时也不能应用旧快照。
  function load(value: T, start = revision) {
    if (tail || start !== revision) return;
    saved = value;
    apply(value);
  }

  function save(value: T, current = () => true) {
    const id = ++revision;
    async function commit() {
      try {
        await persist(value);
        saved = value;
        return true;
      } catch (error) {
        if (id === revision && current()) {
          apply(saved);
          notices.error(translate('settings.saveFailed'), getErrorMessage(error));
        }
        return false;
      }
    }
    const write = (tail ? tail.then(commit) : commit()).finally(() => {
      if (id === revision) tail = undefined;
    });
    tail = write;
    return write;
  }

  return {
    load,
    save,
    beginLoad: () => (tail ? -1 : revision),
    get revision() {
      return revision;
    },
  };
}

export function refSetting<T>(field: Ref<T>, persist: (value: T) => Promise<void>) {
  return settingWriter(field.value, persist, (value) => {
    field.value = value;
  });
}
