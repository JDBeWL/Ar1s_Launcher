/** 启动按钮根据当前任务和实例已有进程区分等待、首次启动与再次启动。 */
import { useGameProcesses } from '../stores/gameProcesses';
import { useI18n } from 'vue-i18n';

export function useLaunchButton() {
  const games = useGameProcesses();
  const { t } = useI18n();
  function buttonLabel(name: string, busy: boolean, normal = 'instanceManager.launch') {
    if (games.isWaiting(name)) return t('launch.waiting');
    return t(busy ? 'launch.busy' : games.has(name) ? 'launch.again' : normal);
  }
  function buttonIcon(name: string, busy: boolean) {
    return busy || games.isWaiting(name)
      ? 'mdi-timer-sand'
      : games.has(name)
        ? 'mdi-plus-box-multiple-outline'
        : 'mdi-play';
  }
  return { buttonLabel, buttonIcon, isWaiting: games.isWaiting };
}
