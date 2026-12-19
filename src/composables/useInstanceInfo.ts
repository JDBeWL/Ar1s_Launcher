/**
 * 实例摘要与搜索
 * 列表展示和搜索共用本地化版本标签，多个关键词须全部匹配。
 */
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
      instance.requiredBy?.length ? t('launch.baseVersion', { count: instance.requiredBy.length }) : '',
      instance.modCount ? t('home.modCount', { count: instance.modCount }, instance.modCount) : '',
      instance.autoMemoryMb ? t('home.autoMemory', { size: (instance.autoMemoryMb / 1024).toFixed(1) }) : '',
    ]
      .filter(Boolean)
      .join(' · ');
  }

  function filterInstances(instances: GameInstance[], query: string | null) {
    const terms = query?.trim().toLowerCase().split(/\s+/);
    if (!terms?.[0]) return instances;

    return instances.filter((instance) => {
      const loader = instance.loaderType;
      const searchText = [
        instance.name,
        instance.gameVersion || instance.version,
        !loader || loader === 'None' ? t('loader.vanilla') : loader,
        instance.loaderVersion,
        versionLabel(instance),
      ]
        .join(' ')
        .toLowerCase();
      return terms.every((term) => searchText.includes(term));
    });
  }

  return { versionLabel, instanceMeta, filterInstances };
}
