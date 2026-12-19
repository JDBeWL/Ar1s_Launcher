/**
 * 创建实例流程
 * 版本列表的搜索过滤排序、按版本取可用加载器、防抖校验实例名与安装进度订阅
 */
import { ref, computed, watch } from 'vue';
import { defineStore } from 'pinia';
import { api } from '../services';
import { translate } from '../i18n';
import { useNotificationStore } from '../stores/notificationStore';
import { useSettingsStore } from '../stores/settings';
import { useDebounceFn } from './useDebounce';
import { useEventSubscription } from './useEventSubscription';
import { getErrorCode, getErrorMessage } from '../utils/format';
import { logError } from '../utils/logger';
import { sortVersionsByReleaseTime } from '../utils/format';
import type {
  DownloadProgress,
  MinecraftVersion,
  InstallProgressPayload,
  ForgeVersion,
  LoaderVersionInfo,
  AvailableLoaders,
  ModLoaderType,
  LoaderPayload,
} from '../types/events';

export function useInstanceCreation() {
  const settingsStore = useSettingsStore();
  const versions = ref<MinecraftVersion[]>([]);
  const loadingVersions = ref(false);
  const versionsFailed = ref(false);
  const loadersFailed = ref(false);
  const loaderVersionsFailed = ref(false);
  const selectedVersion = ref<MinecraftVersion | null>(null);
  const searchVersion = ref('');
  const versionTypeFilter = ref('release');
  const sortOrder = ref('newest');

  const instanceName = ref('');
  const instanceNameError = ref<string | null>(null);
  const installing = ref(false);
  const showProgress = ref(false);
  const createdName = ref('');
  const progressStep = ref(1);
  const progressValue = ref(0);
  const progressIndeterminate = ref(false);
  const progressText = ref('');

  const availableLoaders = ref<AvailableLoaders | null>(null);
  const loadingAvailableLoaders = ref(false);
  const selectedModLoaderType = ref<ModLoaderType>('None');
  const modLoaderVersions = ref<(ForgeVersion | LoaderVersionInfo)[]>([]);
  const loadingModLoaderVersions = ref(false);
  const selectedModLoaderVersion = ref<ForgeVersion | LoaderVersionInfo | null>(null);

  const modLoaderTypes = computed<{ title: string; value: ModLoaderType; disabled: boolean }[]>(() => {
    const loaders = availableLoaders.value;
    return [
      { title: translate('customInstall.loaderNone'), value: 'None' as ModLoaderType, disabled: false },
      { title: 'Forge', value: 'Forge' as ModLoaderType, disabled: !loaders?.forge },
      { title: 'Fabric', value: 'Fabric' as ModLoaderType, disabled: !loaders?.fabric },
      { title: 'Quilt', value: 'Quilt' as ModLoaderType, disabled: !loaders?.quilt },
      { title: 'NeoForge', value: 'NeoForge' as ModLoaderType, disabled: !loaders?.neoforge },
    ];
  });

  const failedLoaderNames = computed(() =>
    modLoaderTypes.value
      .filter(
        ({ value }) =>
          value !== 'None' && availableLoaders.value?.[value.toLowerCase() as keyof AvailableLoaders] === null,
      )
      .map(({ title }) => title),
  );

  // 单独缓存筛选结果，切换排序方式时无需重新筛选。
  const filteredVersionsUnsorted = computed(() => {
    return versions.value.filter((version) => {
      const typeMatch = versionTypeFilter.value === 'all' || version.type === versionTypeFilter.value;
      const searchMatch = !searchVersion.value || version.id.toLowerCase().includes(searchVersion.value.toLowerCase());
      return typeMatch && searchMatch;
    });
  });

  const filteredVersions = computed(() => {
    if (sortOrder.value === 'newest' || sortOrder.value === 'oldest') {
      return sortVersionsByReleaseTime(filteredVersionsUnsorted.value, sortOrder.value);
    }
    return filteredVersionsUnsorted.value;
  });

  const defaultInstanceName = computed(() => {
    if (selectedVersion.value) {
      if (selectedModLoaderType.value && selectedModLoaderType.value !== 'None') {
        return `${selectedVersion.value.id}-${selectedModLoaderType.value}`;
      }
      return selectedVersion.value.id;
    }
    return '';
  });

  async function fetchVersions() {
    if (loadingVersions.value) return;
    versionsFailed.value = false;
    loadingVersions.value = true;
    try {
      const manifest = await api.version.getVersions();
      // 保留原始 releaseTime (ISO 8601) 用于排序，显示时再格式化
      versions.value = manifest.versions;
    } catch (error) {
      versionsFailed.value = true;
      logError('Failed to fetch versions', error, 'useInstanceCreation');
    } finally {
      loadingVersions.value = false;
    }
  }

  let availableLoadersSeq = 0;

  async function fetchAvailableLoaders() {
    const seq = ++availableLoadersSeq;
    const version = selectedVersion.value;
    loadersFailed.value = false;
    if (!version) {
      availableLoaders.value = null;
      loadingAvailableLoaders.value = false;
      return;
    }

    loadingAvailableLoaders.value = true;
    try {
      const loaders = await api.loader.getAvailableLoaders(version.id);
      if (seq !== availableLoadersSeq) return;
      availableLoaders.value = loaders;

      if (selectedModLoaderType.value !== 'None') {
        const loaderKey = selectedModLoaderType.value.toLowerCase() as keyof AvailableLoaders;
        if (loaders[loaderKey] === false) {
          selectedModLoaderType.value = 'None';
        }
      }
    } catch (error) {
      if (seq !== availableLoadersSeq) return;
      logError('Failed to fetch available loaders', error, 'useInstanceCreation');
      loadersFailed.value = true;
    } finally {
      if (seq === availableLoadersSeq) loadingAvailableLoaders.value = false;
    }
  }

  // 只有最近一次查询可以更新候选列表和默认选项，避免提交与当前游戏版本不匹配的加载器。
  let modLoaderVersionsSeq = 0;

  async function fetchModLoaderVersions() {
    loaderVersionsFailed.value = false;
    if (!selectedVersion.value || !selectedModLoaderType.value || selectedModLoaderType.value === 'None') {
      // 切回原版也要使尚未返回的加载器请求失效。
      ++modLoaderVersionsSeq;
      loadingModLoaderVersions.value = false;
      modLoaderVersions.value = [];
      selectedModLoaderVersion.value = null;
      return;
    }

    const seq = ++modLoaderVersionsSeq;
    loadingModLoaderVersions.value = true;
    modLoaderVersions.value = [];
    selectedModLoaderVersion.value = null;

    try {
      const mcVersion = selectedVersion.value.id;
      const loaderType = selectedModLoaderType.value;
      let result: (ForgeVersion | LoaderVersionInfo)[] = [];

      switch (loaderType) {
        case 'Forge':
          result = await api.loader.getForgeVersions(mcVersion);
          break;
        case 'Fabric':
          result = await api.loader.getFabricVersions(mcVersion);
          break;
        case 'Quilt':
          result = await api.loader.getQuiltVersions(mcVersion);
          break;
        case 'NeoForge':
          result = await api.loader.getNeoForgeVersions(mcVersion);
          break;
      }

      if (seq !== modLoaderVersionsSeq) return;
      modLoaderVersions.value = result;

      if (result.length > 0) {
        selectedModLoaderVersion.value = result[0];
      }
    } catch (error) {
      if (seq !== modLoaderVersionsSeq) return;
      loaderVersionsFailed.value = true;
      logError(`Failed to fetch ${selectedModLoaderType.value} versions`, error, 'useInstanceCreation');
      modLoaderVersions.value = [];
    } finally {
      if (seq === modLoaderVersionsSeq) {
        loadingModLoaderVersions.value = false;
      }
    }
  }

  watch(selectedVersion, () => {
    availableLoaders.value = null;
    selectedModLoaderType.value = 'None';
    modLoaderVersions.value = [];
    selectedModLoaderVersion.value = null;
    fetchAvailableLoaders();
  });

  watch(selectedModLoaderType, () => {
    fetchModLoaderVersions();
  });

  const effectiveInstanceName = computed(() => instanceName.value.trim() || defaultInstanceName.value);
  const vanillaBase = computed(() =>
    selectedModLoaderType.value === 'None' && effectiveInstanceName.value === selectedVersion.value?.id
      ? selectedVersion.value.id
      : undefined,
  );
  const nameAvailable = ref(false);
  let nameSeq = 0;
  /** `undefined` 表示校验结果已过期，只有 `false` 需要提示校验失败。 */
  async function validateInstanceName(name: string): Promise<boolean | undefined> {
    const seq = ++nameSeq;
    if (!name) {
      instanceNameError.value = null;
      return true; // 空名称会使用默认名称
    }

    try {
      const result = await api.instance.checkInstanceNameAvailable(name, vanillaBase.value);
      if (seq !== nameSeq) return undefined;
      nameAvailable.value = result.is_valid;
      if (!result.is_valid) {
        instanceNameError.value = result.error_message;
        return false;
      }
      instanceNameError.value = null;
      return true;
    } catch (error) {
      if (seq !== nameSeq) return undefined;
      nameAvailable.value = false;
      logError('Failed to validate instance name', error, 'useInstanceCreation');
      instanceNameError.value = translate('customInstall.validateFailed');
      return false;
    }
  }

  const debouncedValidate = useDebounceFn((name: string) => {
    if (name === effectiveInstanceName.value) void validateInstanceName(name);
  }, 300);

  watch(
    [effectiveInstanceName, vanillaBase],
    ([newName]) => {
      ++nameSeq;
      nameAvailable.value = false;
      instanceNameError.value = null;
      if (newName) debouncedValidate.call(newName);
      else debouncedValidate.cancel();
    },
    { flush: 'sync' },
  );

  const installProgressSub = useEventSubscription<InstallProgressPayload>('instance-install-progress', (event) => {
    if (progressStep.value !== 1) return;
    const progressData = event.payload;
    progressValue.value = Math.min(50, Math.round(progressData.progress / 2));
    progressText.value =
      progressData.progress === 100 ? translate('customInstall.validatingFiles') : progressData.message;
    progressIndeterminate.value = progressData.indeterminate;
  });

  let operationId = crypto.randomUUID();
  const downloadProgressSub = useEventSubscription<DownloadProgress>('download-progress', (event) => {
    if (progressStep.value !== 2 || event.payload.owner !== 'creation' || event.payload.operation_id !== operationId)
      return;
    const data = event.payload;
    if (data.status === 'downloading') {
      progressValue.value = Math.max(progressValue.value, 50 + Math.round(data.percent * 0.49));
      progressIndeterminate.value = false;
      const speed = data.speed >= 1024 ? `${(data.speed / 1024).toFixed(1)} MB/s` : `${data.speed.toFixed(0)} KB/s`;
      progressText.value =
        data.speed > 0
          ? translate('customInstall.completingWithSpeed', { speed })
          : translate('customInstall.completingFiles');
    } else if (data.status === 'completed') {
      progressValue.value = 99;
      progressIndeterminate.value = false;
      progressText.value = translate('customInstall.completingDone');
    }
  });

  async function createInstance(): Promise<boolean> {
    if (installing.value) return false;
    createdName.value = '';
    const notificationStore = useNotificationStore();

    if (!selectedVersion.value) {
      notificationStore.warning(translate('customInstall.selectVersionFirstToast'));
      return false;
    }

    const finalInstanceName = effectiveInstanceName.value;
    if (!finalInstanceName) {
      notificationStore.warning(translate('customInstall.nameRequired'));
      return false;
    }

    // 名称校验与事件订阅都会等待异步结果，固定本次点击时的版本与加载器。
    const mcVersion = selectedVersion.value.id;
    const loaderType = selectedModLoaderType.value;
    const loaderVersion = selectedModLoaderVersion.value?.version;
    if (loaderType !== 'None' && !loaderVersion) return false;

    installing.value = true;
    debouncedValidate.cancel();
    let gameDir: string;
    let isValid: boolean | undefined;
    const validation = validateInstanceName(finalInstanceName);
    const submission = nameSeq;
    try {
      [gameDir, isValid] = await Promise.all([api.config.getGameDir(), validation]);
      if (submission !== nameSeq) isValid = undefined;
    } catch (error) {
      installing.value = false;
      notificationStore.error(translate('customInstall.createFailed'), getErrorMessage(error), true);
      return false;
    }
    if (!isValid) {
      installing.value = false;
      if (isValid === undefined) return false;
      notificationStore.warning(
        translate('customInstall.nameInvalid'),
        instanceNameError.value || translate('customInstall.nameInvalidHint'),
      );
      return false;
    }

    progressStep.value = 1;
    showProgress.value = true;
    progressValue.value = 0;
    progressIndeterminate.value = true;
    progressText.value = translate('customInstall.preparingInstall');

    try {
      // 将订阅纳入安装的异常处理，确保订阅失败时也能恢复表单状态。
      await installProgressSub.subscribe();
      if (submission !== nameSeq) return false;

      const loader: LoaderPayload | undefined =
        loaderType !== 'None' && loaderVersion
          ? {
              type: loaderType.toLowerCase() as LoaderPayload['type'],
              mc_version: mcVersion,
              loader_version: loaderVersion,
            }
          : undefined;
      await api.instance.createInstance(finalInstanceName, mcVersion, loader, gameDir);
      createdName.value = finalInstanceName;
      nameAvailable.value = false;

      progressStep.value = 2;
      progressValue.value = 50;
      progressText.value = translate('customInstall.validatingFiles');
      progressIndeterminate.value = true;

      let validationFailed = false;
      let missingFileCount = 0;
      try {
        if (gameDir !== (await api.config.getGameDir())) throw new Error(translate('downloadStatus.dirChanged'));
        const missing = await api.version.validateVersionFiles(finalInstanceName, undefined, gameDir);
        missingFileCount = missing.length;
      } catch (error) {
        validationFailed = true;
        logError('Failed to validate instance files', error, 'useInstanceCreation');
      }

      let completionFailed = false;
      if (missingFileCount > 0) {
        progressValue.value = 50;
        progressIndeterminate.value = true;
        progressText.value = translate('customInstall.completingFiles');
        try {
          await downloadProgressSub.subscribe();
          const mirror = settingsStore.downloadMirror || undefined;
          operationId = crypto.randomUUID();
          await api.version.downloadVersion(finalInstanceName, mirror, 'creation', operationId, undefined, gameDir);
          progressText.value = translate('customInstall.validatingFiles');
          progressStep.value = 3;
          progressIndeterminate.value = true;
          const remaining = await api.version.validateVersionFiles(finalInstanceName, undefined, gameDir);
          if (remaining.length) {
            completionFailed = true;
            notificationStore.warning(
              translate('customInstall.createdIncomplete'),
              translate('customInstall.createdIncompleteHint'),
            );
          }
        } catch (error) {
          completionFailed = true;
          logError('Failed to complete instance files', error, 'useInstanceCreation');
          notificationStore.warning(
            translate('customInstall.createdIncomplete'),
            translate('customInstall.createdIncompleteHint'),
          );
        } finally {
          downloadProgressSub.unsubscribe();
        }
      }

      if (gameDir !== (await api.config.getGameDir().catch(() => null))) {
        createdName.value = '';
        notificationStore.warning(translate('downloadStatus.dirChanged'));
        return false;
      }
      if (validationFailed) {
        notificationStore.warning(
          translate('customInstall.createdIncomplete'),
          translate('customInstall.createdUnvalidated', { name: finalInstanceName }),
        );
        return false;
      }
      if (completionFailed) return false;
      notificationStore.success(
        translate('customInstall.createSuccess'),
        translate('customInstall.createdValidated', { name: finalInstanceName }),
      );
      return true;
    } catch (error) {
      logError('Failed to create instance', error, 'useInstanceCreation');
      if (getErrorCode(error) === 'instance_exists') {
        nameAvailable.value = false;
        instanceNameError.value = getErrorMessage(error);
      }
      progressText.value = translate('customInstall.installFailedText');
      progressIndeterminate.value = false;
      await new Promise((resolve) => setTimeout(resolve, 1000));

      notificationStore.error(translate('customInstall.createFailed'), getErrorMessage(error), true);
      return false;
    } finally {
      showProgress.value = false;
      installing.value = false;
      installProgressSub.unsubscribe();
    }
  }

  return {
    versions,
    loadingVersions,
    versionsFailed,
    loadersFailed,
    loaderVersionsFailed,
    failedLoaderNames,
    selectedVersion,
    searchVersion,
    versionTypeFilter,
    sortOrder,
    filteredVersions,
    instanceName,
    instanceNameError,
    nameAvailable,
    effectiveInstanceName,
    defaultInstanceName,
    installing,
    showProgress,
    createdName,
    progressStep,
    progressValue,
    progressIndeterminate,
    progressText,
    availableLoaders,
    loadingAvailableLoaders,
    modLoaderTypes,
    selectedModLoaderType,
    modLoaderVersions,
    loadingModLoaderVersions,
    selectedModLoaderVersion,
    fetchVersions,
    fetchAvailableLoaders,
    fetchModLoaderVersions,
    validateInstanceName,
    createInstance,
  };
}

// 任务和进度订阅跟随启动器，切换页面不会取消安装。
export const useInstanceCreationStore = defineStore('instanceCreation', useInstanceCreation);
