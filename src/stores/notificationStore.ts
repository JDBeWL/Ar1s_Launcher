/**
 * 通知与对话框存储
 * 维护等待展示的 snackbar，计时由 Vuetify 负责，另提供返回 Promise 的 confirm 与 choice
 */
import { defineStore } from 'pinia';
import { ref } from 'vue';

export type NotificationType = 'success' | 'error' | 'warning' | 'info';

export interface Notification {
  id: number;
  type: NotificationType;
  title: string;
  message?: string;
  timeout: number;
}

export interface ChoiceOption {
  advanced?: boolean;
  id: string;
  label: string;
  description?: string;
  color?: string;
  variant?: 'elevated' | 'outlined' | 'text' | 'flat' | 'tonal' | 'plain';
}

let notificationId = 0;

export const useNotificationStore = defineStore('notification', () => {
  const notifications = ref<Notification[]>([]);

  const dialogVisible = ref(false);
  const dialogTitle = ref('');
  const dialogContent = ref('');
  const dialogType = ref<NotificationType>('info');

  const destructive = ref(false);
  const confirmVisible = ref(false);
  const confirmTitle = ref('');
  const confirmContent = ref('');
  const confirmType = ref<NotificationType>('warning');
  let confirmResolve: ((value: boolean) => void) | null = null;

  const choiceVisible = ref(false);
  const choiceTitle = ref('');
  const choiceContent = ref('');
  const choiceType = ref<NotificationType>('warning');
  const choiceOptions = ref<ChoiceOption[]>([]);
  let choiceResolve: ((value: string | null) => void) | null = null;

  function notify(type: NotificationType, title: string, message?: string, timeout = 4000) {
    const id = ++notificationId;
    notifications.value.push({ id, type, title, message, timeout });

    return id;
  }

  function success(title: string, message?: string) {
    return notify('success', title, message, 3000);
  }

  function error(title: string, message?: string, showDialog = false) {
    if (showDialog && message) {
      // 走详情对话框时不再叠加 snackbar
      showErrorDialog(title, message);
      return -1;
    }
    return notify('error', title, message, 6000);
  }

  function warning(title: string, message?: string) {
    return notify('warning', title, message, 5000);
  }

  function info(title: string, message?: string) {
    return notify('info', title, message);
  }

  function showErrorDialog(title: string, content: string) {
    dialogTitle.value = title;
    dialogContent.value = content;
    dialogType.value = 'error';
    dialogVisible.value = true;
  }

  function showInfoDialog(title: string, content: string) {
    dialogTitle.value = title;
    dialogContent.value = content;
    dialogType.value = 'info';
    dialogVisible.value = true;
  }

  function closeDialog() {
    dialogVisible.value = false;
  }

  /** 同一时间只展示一个确认框。新请求会让上一个尚未答复的请求以 `false` 结束。 */
  function confirm(
    title: string,
    content: string,
    type: NotificationType = 'warning',
    isDestructive = false,
  ): Promise<boolean> {
    confirmResolve?.(false);

    confirmTitle.value = title;
    confirmContent.value = content;
    confirmType.value = type;
    destructive.value = isDestructive;
    confirmVisible.value = true;

    const { promise, resolve } = Promise.withResolvers<boolean>();
    confirmResolve = resolve;
    return promise;
  }

  function handleConfirm(result: boolean) {
    confirmVisible.value = false;
    if (confirmResolve) {
      confirmResolve(result);
      confirmResolve = null;
    }
  }

  /** 返回选项 ID。用户取消或弹窗被下一次选择请求替换时返回 `null`。 */
  function choice(
    title: string,
    content: string,
    options: ChoiceOption[],
    type: NotificationType = 'warning',
  ): Promise<string | null> {
    choiceResolve?.(null);

    choiceTitle.value = title;
    choiceContent.value = content;
    choiceType.value = type;
    choiceOptions.value = options;
    choiceVisible.value = true;

    const { promise, resolve } = Promise.withResolvers<string | null>();
    choiceResolve = resolve;
    return promise;
  }

  function handleChoice(result: string | null) {
    choiceVisible.value = false;
    if (choiceResolve) {
      choiceResolve(result);
      choiceResolve = null;
    }
  }

  return {
    notifications,
    dialogVisible,
    dialogTitle,
    dialogContent,
    dialogType,
    destructive,
    confirmVisible,
    confirmTitle,
    confirmContent,
    confirmType,
    notify,
    success,
    error,
    warning,
    info,

    showErrorDialog,
    showInfoDialog,
    closeDialog,
    confirm,
    handleConfirm,
    choiceVisible,
    choiceTitle,
    choiceContent,
    choiceType,
    choiceOptions,
    choice,
    handleChoice,
  };
});
