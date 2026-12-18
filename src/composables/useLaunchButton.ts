import { useGameProcesses } from '../stores/gameProcesses';
import { useI18n } from 'vue-i18n';

export function useLaunchButton() {
  const games = useGameProcesses();
  const { t } = useI18n();
  function buttonLabel(name: string, busy: boolean, normal = 'instanceManager.launch') {
    return t(busy ? 'launch.busy' : games.has(name) ? 'launch.again' : normal);
  }
  function buttonIcon(name: string, busy: boolean) {
    return busy ? 'mdi-timer-sand' : games.has(name) ? 'mdi-plus-box-multiple-outline' : 'mdi-play';
  }
  return { buttonLabel, buttonIcon };
}
