/**
 * 游戏启动流程
 * 唯一启动入口：登录态与 Java 兼容性前置校验，文件缺失可触发修复，最终交给 launch_instance
 */
import { open } from '@tauri-apps/plugin-dialog';
import { useInstanceWrites } from '../stores/instanceWrites';
import { useGameProcesses } from '../stores/gameProcesses';
import { computed, ref } from 'vue';
import { defineStore, storeToRefs } from 'pinia';
import { useEventSubscription } from './useEventSubscription';
import { versionApi, instanceApi, javaApi } from '../services';
import { translate } from '../i18n';
import { useSettingsStore } from '../stores/settings';
import { useNotificationStore } from '../stores/notificationStore';
import { useAuthStore } from '../stores/authStore';
import { getErrorMessage, formatFileSize } from '../utils/format';
import { logError } from '../utils/logger';
import type { DownloadProgress, JavaDownloadProgress, JavaCompatibilityResult } from '../types/events';

interface JavaResolveResult {
  shouldLaunch: boolean;
  overrideJavaPath?: string;
  forceJavaMismatch?: boolean;
}

// 预检、修复和派生进程可以跨页面，进度订阅随应用保留，登录跳转仍由本次入口决定。
const useLaunchStore = defineStore('gameLaunch', () => {
  const activeInstance = ref<string | null>(null);
  const repairTarget = ref<string | null>(null);
  const loading = computed(() => activeInstance.value !== null || repairTarget.value !== null);
  const phase = ref<'account' | 'java' | 'files' | 'starting'>('account');
  const repairProgress = ref<DownloadProgress | null>(null);
  const isRepairing = computed(() => repairProgress.value !== null);
  const settingsStore = useSettingsStore();
  const notificationStore = useNotificationStore();
  const authStore = useAuthStore();
  const games = useGameProcesses();
  const writes = useInstanceWrites();
  const cancelling = ref(false);
  const javaFeature = ref<number | null>(null);
  const javaDownloadSub = useEventSubscription<JavaDownloadProgress>('java-download-progress', ({ payload: p }) => {
    if (javaFeature.value !== p.feature || !repairProgress.value) return;
    repairProgress.value = {
      bytes_downloaded: p.bytesDownloaded,
      total_bytes: p.totalBytes,
      speed: p.speed,
      percent: p.percent,
      status: p.phase === 'downloading' ? 'downloading' : 'completed',
    };
  });
  async function cancelRepair() {
    if (!isRepairing.value || cancelling.value) return;
    cancelling.value = true;
    const id = operationId;
    try {
      if (javaFeature.value) await javaApi.cancelJavaDownload();
      else await versionApi.cancelDownload('background');
    } catch (error) {
      if (id === operationId && isRepairing.value) {
        cancelling.value = false;
        notificationStore.error(translate('launch.cancelFailed'), getErrorMessage(error));
      }
    }
  }

  async function installJava(result: JavaCompatibilityResult): Promise<JavaResolveResult> {
    phase.value = 'java';
    const options = (await javaApi.getJavaDownloadOptions())
      .filter(
        (item) =>
          item.feature >= result.requiredJavaVersion &&
          item.feature <= result.recommendedMaxJavaVersion &&
          item.state === 'notInstalled',
      )
      .sort((a, b) => a.feature - b.feature);
    const item = options[0];
    if (!item) throw new Error(translate('launch.noJavaDownload'));
    if (
      !(await notificationStore.confirm(
        translate('launch.installJava'),
        translate('launch.installConfirm', { version: item.feature, size: formatFileSize(item.size) }),
        'info',
      ))
    )
      return { shouldLaunch: false };
    operationId = crypto.randomUUID();
    javaFeature.value = item.feature;
    repairProgress.value = { bytes_downloaded: 0, total_bytes: item.size, speed: 0, status: 'downloading', percent: 0 };
    try {
      await javaDownloadSub.subscribe();
      if (cancelling.value) return { shouldLaunch: false };
      await javaApi.downloadJavaRuntime(item.feature);
      if (cancelling.value) return { shouldLaunch: false };
      const installed = (await javaApi.getJavaDownloadOptions()).find(
        (o) => o.feature === item.feature && o.state === 'installed',
      );
      if (!installed?.installedPath) throw new Error(translate('launch.noJavaDownload'));
      return { shouldLaunch: !cancelling.value, overrideJavaPath: installed.installedPath };
    } catch (error) {
      if (cancelling.value) return { shouldLaunch: false };
      throw error;
    } finally {
      javaDownloadSub.unsubscribe();
      repairProgress.value = null;
      javaFeature.value = null;
      cancelling.value = false;
    }
  }

  let operationId = crypto.randomUUID();
  const repairEventSub = useEventSubscription<DownloadProgress>('download-progress', (event) => {
    if (isRepairing.value && event.payload.owner === 'background' && event.payload.operation_id === operationId) {
      repairProgress.value = event.payload;
    }
  });

  async function resolveJava(instanceName: string, result: JavaCompatibilityResult | null): Promise<JavaResolveResult> {
    if (!result) return { shouldLaunch: true };

    // 能自动换到兼容 Java 的话交给后端换，不用打扰用户；换不到就必须让人确认
    if (result.compatible || (result.autoMatchEnabled && result.recommendedJavaPath)) {
      return { shouldLaunch: true };
    }

    const currentVer =
      result.currentJavaVersion != null ? `Java ${result.currentJavaVersion}` : translate('launch.javaUnknown');
    const requiredVer = `Java ${result.requiredJavaVersion}`;

    // 推荐项也是退而求其次时，把原因一起说清楚，用户才知道该不该去补一份
    const note = result.recommendedJavaWarning ? `\n\n${result.recommendedJavaWarning}` : '';

    const content = result.hardBlock
      ? translate('launch.javaHardBlock', { diagnostic: result.diagnostic })
      : translate('launch.javaMismatch', {
          current: currentVer,
          instance: instanceName,
          required: requiredVer,
          note,
        });

    const options: Array<{
      id: string;
      label: string;
      color?: string;
      variant?: 'elevated' | 'outlined' | 'text' | 'flat' | 'tonal' | 'plain';
    }> = [];

    if (result.recommendedJavaPath) {
      options.push({
        id: 'temp',
        label: translate('launch.useTempJava', { version: result.recommendedJavaVersion }),
        color: 'primary',
        variant: 'elevated',
      });
    }

    if (!result.recommendedJavaPath) {
      if (result.downloadSupported)
        options.push({ id: 'download', label: translate('launch.installJava'), color: 'primary', variant: 'flat' });
    } else if (!result.instanceJavaFixed)
      options.push({
        id: 'auto',
        label: translate('launch.enableAutoMatch'),
        color: 'success',
        variant: 'tonal',
      });

    options.push({
      id: 'manual',
      label: translate('launch.chooseManualJava'),
      color: 'warning',
      variant: 'outlined',
    });

    // 用户已经确认这份 Java 能跑时，一次写进实例设置，后续不再反复弹窗
    if (!result.hardBlock && result.currentJavaPath && result.currentJavaVersion != null) {
      options.push({
        id: 'fixed',
        label: translate('launch.fixCurrentJava', { version: result.currentJavaVersion }),
        color: 'info',
        variant: 'tonal',
      });
    }

    // 能走到这个弹窗就说明当前 Java 不满足判据，选“继续”必须把 force 传下去：
    // 否则后端会自己挑一份更合适的，用户的选择等于没生效
    if (result.currentJavaVersion != null)
      options.push({
        id: 'continue',
        label:
          result.hardBlock || !result.recommendedJavaPath
            ? translate('launch.continueAnyway')
            : translate('launch.continueLaunch'),
        color: result.hardBlock ? 'error' : result.recommendedJavaPath ? 'info' : 'error',
        variant: 'text',
      });

    const selected = await notificationStore.choice(
      translate('launch.javaTitle'),
      content,
      options.map((option, index) => ({ ...option, advanced: index > 0 })),
      'warning',
    );

    if (selected === 'continue') {
      return { shouldLaunch: true, forceJavaMismatch: true };
    }

    if (selected === 'temp' && result.recommendedJavaPath) {
      return { shouldLaunch: true, overrideJavaPath: result.recommendedJavaPath };
    }

    if (selected === 'fixed' && !result.hardBlock && result.currentJavaPath) {
      try {
        if (!(await writes.pinJava(instanceName, result.currentJavaPath))) return { shouldLaunch: false };
        notificationStore.success(
          translate('launch.javaFixedTitle'),
          translate('launch.javaFixedHint', { name: instanceName }),
        );
        // 实例设置已保存，后续启动不会再被闸门替换；本次仍带上 force 确保立即生效
        return { shouldLaunch: true, forceJavaMismatch: true };
      } catch (err) {
        logError('Failed to fix Java for instance', err, 'useGameLaunch');
        notificationStore.error(translate('launch.javaFixedFailed'), getErrorMessage(err), true);
        return { shouldLaunch: false };
      }
    }

    if (selected === 'download') return installJava(result);
    if (selected === 'auto' && result.recommendedJavaPath) {
      settingsStore.autoMatchJava = true;
      if (!(await settingsStore.saveAutoMatchJava())) {
        settingsStore.autoMatchJava = false;
        throw new Error(translate('launch.autoSaveFailed'));
      }
      return { shouldLaunch: true, overrideJavaPath: result.recommendedJavaPath };
    }
    if (selected === 'manual') {
      const path = await open({ multiple: false, title: translate('launch.chooseManualJava') });
      if (!path) return { shouldLaunch: false };
      if (!(await javaApi.validateJavaPath(path))) throw new Error(translate('settings.java.pathInvalid'));
      const checked = await javaApi.checkJavaCompatibility(instanceName, path);
      if (
        !checked.compatible &&
        !(await notificationStore.confirm(
          translate('launch.javaTitle'),
          checked.diagnostic || translate('settings.java.pathInvalid'),
          'warning',
        ))
      )
        return { shouldLaunch: false };
      return { shouldLaunch: true, overrideJavaPath: path };
    }
    return { shouldLaunch: false };
  }

  async function repairInstance(instanceName: string, javaPath?: string) {
    operationId = crypto.randomUUID();
    repairProgress.value = {
      bytes_downloaded: 0,
      total_bytes: 0,
      speed: 0,
      status: 'downloading',
      percent: 0,
    };

    try {
      // 订阅失败也要走 finally，否则 isRepairing 会一直卡在任务中
      await repairEventSub.subscribe();
      if (cancelling.value) return false;
      const mirror = settingsStore.downloadMirror || undefined;

      await versionApi.downloadVersion(instanceName, mirror, 'background', operationId, javaPath);
      return !cancelling.value;
    } catch (err) {
      if (cancelling.value) return false;
      logError('Repair failed', err, 'useGameLaunch');
      notificationStore.error(translate('launch.repairFailed'), getErrorMessage(err), true);
      return false;
    } finally {
      repairEventSub.unsubscribe();
      cancelling.value = false;
      repairProgress.value = null;
    }
  }

  function checkJava(instanceName: string) {
    phase.value = 'java';
    return javaApi.checkJavaCompatibility(instanceName);
  }

  function checkFiles(instanceName: string, javaPath?: string) {
    phase.value = 'files';
    return versionApi.validateVersionFiles(instanceName, javaPath);
  }

  async function ensureFiles(instanceName: string, missingFiles: string[], javaPath?: string) {
    if (missingFiles.length > 0) {
      const shouldRepair = await notificationStore.confirm(
        translate('launch.missingFilesTitle'),
        translate(
          repairTarget.value ? 'launch.repairConfirm' : 'launch.missingFilesContent',
          { count: missingFiles.length, name: instanceName },
          missingFiles.length,
        ),
        'warning',
      );

      if (!shouldRepair || !(await repairInstance(instanceName, javaPath))) return false;
      missingFiles = await checkFiles(instanceName, javaPath);
      if (missingFiles.length > 0) {
        notificationStore.error(
          translate('launch.repairFailed'),
          translate('launch.stillMissing', { count: missingFiles.length }),
          true,
        );
        return false;
      }
      notificationStore.success(
        translate('launch.repairDone'),
        translate(repairTarget.value ? 'launch.verified' : 'launch.repairDoneHint', { name: instanceName }),
      );
    }
    return true;
  }

  async function checkAndRepair(name: string) {
    if (loading.value || !name) return false;
    if (games.has(name)) {
      notificationStore.warning(translate('launch.closeBeforeRepair', { name }));
      return false;
    }
    repairTarget.value = name;
    phase.value = 'files';
    try {
      if (!(await writes.flush(name))) return false;
      const missing = await checkFiles(name);
      if (missing.length) return await ensureFiles(name, missing);
      notificationStore.success(translate('launch.verified', { name }));
      return true;
    } catch (error) {
      notificationStore.error(translate('launch.repairFailed'), getErrorMessage(error), true);
      return false;
    } finally {
      repairTarget.value = null;
    }
  }

  async function prepare(name: string) {
    if (games.isWaiting(name)) {
      notificationStore.warning(translate('launch.waiting'), name);
      return false;
    }
    if (
      games.has(name) &&
      !(await notificationStore.confirm(translate('launch.again'), translate('launch.confirmAgain', { name })))
    )
      return false;
    if (!(await writes.flush(name))) return false;
    if (authStore.authType === 'offline' && !(await authStore.waitForUsername()))
      throw new Error(translate('launch.nameSaveFailed'));
    if (!(await authStore.loadAuthStatus()) || !authStore.isLoggedIn) throw new Error(translate('launch.loginFirst'));
    if (authStore.authType === 'microsoft') {
      phase.value = 'account';
      if (
        (!authStore.msExpiresAt || authStore.msExpiresAt <= Date.now() / 1000 + 60 || !authStore.msUuid) &&
        !(await authStore.tryRefreshMicrosoftToken())
      )
        throw new Error(translate('launch.authFailed'));
    }
    return true;
  }

  async function launchInstance(instanceName: string, onLoginRequired?: (name: string) => void): Promise<boolean> {
    if (loading.value) return false;
    if (!instanceName) {
      notificationStore.warning(translate('launch.selectInstanceFirst'));
      return false;
    }

    try {
      activeInstance.value = instanceName;
      phase.value = 'java';
      // 直接进入实例列表或详情时，首页可能还没有读过本地账户。
      if (!authStore.isLoggedIn) {
        phase.value = 'account';
        await authStore.init();
        if (!authStore.isLoggedIn) {
          if (onLoginRequired) onLoginRequired(instanceName);
          else notificationStore.warning(translate('launch.loginFirst'));
          return false;
        }
      }

      if (!(await prepare(instanceName))) return false;
      const compatibility = await checkJava(instanceName);
      // 有可选 JVM 时先确定本次选择，避免要求用户修复不会使用的架构。
      let javaResolve = compatibility?.recommendedJavaPath ? await resolveJava(instanceName, compatibility) : undefined;
      if (javaResolve && !javaResolve.shouldLaunch) return false;
      const path = javaResolve?.overrideJavaPath;
      const missingFiles = await checkFiles(instanceName, path);
      if (!(await ensureFiles(instanceName, missingFiles, path))) return false;
      if (!javaResolve) {
        const current = missingFiles.length ? await checkJava(instanceName) : compatibility;
        javaResolve = await resolveJava(instanceName, current);
        if (!javaResolve.shouldLaunch) return false;
        const selected = javaResolve.overrideJavaPath;
        if (selected && !(await ensureFiles(instanceName, await checkFiles(instanceName, selected), selected)))
          return false;
      }

      phase.value = 'starting';
      await instanceApi.launchInstance(instanceName, javaResolve.overrideJavaPath, javaResolve.forceJavaMismatch);
      return true;
    } catch (err) {
      logError('Failed to launch instance', err, 'useGameLaunch');
      notificationStore.error(translate('launch.launchFailed'), getErrorMessage(err), true);
      return false;
    } finally {
      activeInstance.value = null;
    }
  }

  /**
   * 崩溃诊断里换过 Java 之后的重启入口：跳过兼容性前置校验，
   * 用户刚在诊断弹窗里看过原因并做了选择，再弹一次是重复
   */
  async function relaunchWithJava(instanceName: string, javaPath: string): Promise<boolean> {
    if (loading.value) return false;
    try {
      activeInstance.value = instanceName;
      phase.value = 'account';
      if (!authStore.isLoggedIn) await authStore.init();
      if (!authStore.isLoggedIn) throw new Error(translate('launch.loginFirst'));
      if (!(await prepare(instanceName))) return false;
      if (!(await ensureFiles(instanceName, await checkFiles(instanceName, javaPath), javaPath))) return false;
      phase.value = 'starting';
      await instanceApi.launchInstance(instanceName, javaPath, false);
      return true;
    } catch (err) {
      logError('Failed to relaunch with another Java', err, 'useGameLaunch');
      notificationStore.error(translate('launch.launchFailed'), getErrorMessage(err), true);
      return false;
    } finally {
      activeInstance.value = null;
    }
  }

  return {
    loading,
    activeInstance,
    repairTarget,
    checkAndRepair,
    phase,
    isRepairing,
    javaFeature,
    cancelling,
    cancelRepair,
    repairProgress,
    launchInstance,
    relaunchWithJava,
  };
});

export function useGameLaunch(onLoginRequired?: (name: string) => void) {
  const store = useLaunchStore();
  return {
    ...storeToRefs(store),
    launchInstance: (name: string) => store.launchInstance(name, onLoginRequired),
    checkAndRepair: store.checkAndRepair,
    cancelRepair: store.cancelRepair,
    relaunchWithJava: store.relaunchWithJava,
  };
}
