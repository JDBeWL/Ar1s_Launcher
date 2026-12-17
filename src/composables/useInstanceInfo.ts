import { useI18n } from 'vue-i18n';
import type { GameInstance } from '../types/events';
export function useInstanceInfo() {
  const { t } = useI18n();
  function versionLabel(instance: GameInstance) {
    const lt = instance.loaderType;
    const gv = instance.gameVersion || instance.version;
    const lv = instance.loaderVersion;

    if (!lt || lt === 'None') {
      return gv || t('loader.vanilla');
    }
    if (lt === 'Modded') {
      return lv ? `${gv} · ${t('loader.modpack')}` : `${gv} · ${t('loader.modded')}`;
    }
    if (lt === 'Unknown') {
      return gv || t('loader.unknownLoader');
    }

    if (lv) {
      return `${gv} · ${lt} ${lv}`;
    }
    return `${gv} · ${lt}`;
  }
  function instanceMeta(instance: GameInstance) {
    return [
      versionLabel(instance),
      instance.modCount ? t('home.modCount', { count: instance.modCount }, instance.modCount) : '',
      instance.autoMemoryMb ? t('home.autoMemory', { size: (instance.autoMemoryMb / 1024).toFixed(1) }) : '',
    ]
      .filter(Boolean)
      .join(' · ');
  }
  return { versionLabel, instanceMeta };
}
