/**
 * 设置存储
 * 缓存内存、下载镜像与 Java 相关设置，经 configApi 读入并按 key 写回
 */
import { defineStore } from 'pinia';
import { ref } from 'vue';
import { configApi, javaApi } from '../services';
import { refSetting } from './settingWriter';
import { logError } from '../utils/logger';

export const useSettingsStore = defineStore('settings', () => {
  const maxMemory = ref(4096);
  const totalMemoryMB = ref(0);
  const usedMemoryMB = ref(0);
  const availableMemoryMB = ref(0);
  const memoryUsagePercent = ref(0);
  const downloadMirror = ref('auto');
  const javaInstallations = ref<string[]>([]);
  const hasFoundJavaInstallations = ref(false);
  const autoMatchJava = ref(true);
  const autoMemoryEnabled = ref(false);

  const memory = refSetting(maxMemory, (v) => configApi.saveConfigKey('maxMemory', String(v)));
  const mirror = refSetting(downloadMirror, (v) => configApi.saveConfigKey('downloadMirror', v));
  const java = refSetting(autoMatchJava, (v) => configApi.saveConfigKey('autoMatchJava', String(v)));
  const automatic = refSetting(autoMemoryEnabled, (v) => configApi.saveConfigKey('autoMemoryEnabled', String(v)));

  async function loadSystemMemory() {
    try {
      const stats = await configApi.getMemoryStats();
      if (stats.total_memory_mb > 0) totalMemoryMB.value = stats.total_memory_mb;
      usedMemoryMB.value = stats.used_memory_mb;
      availableMemoryMB.value = stats.available_memory_mb;
      memoryUsagePercent.value = stats.memory_usage_percent;
    } catch (err) {
      logError('Failed to get memory stats', err, 'SettingsStore');
    }
  }

  async function loadSettings() {
    try {
      const start = [memory.beginLoad(), mirror.beginLoad(), java.beginLoad(), automatic.beginLoad()];
      const config = await configApi.getConfig();
      memory.load(config.max_memory || 4096, start[0]);
      const source = config.download_mirror || 'auto';
      mirror.load(['auto', 'official', 'mirror'].includes(source) ? source : 'mirror', start[1]);
      java.load(config.auto_match_java, start[2]);
      automatic.load(config.auto_memory_enabled, start[3]);
    } catch (err) {
      logError('Failed to load settings', err, 'SettingsStore');
    }
  }

  async function findJavaInstallations(refresh = false) {
    try {
      const installations = refresh ? await javaApi.refreshJavaInstallations() : await javaApi.findJavaInstallations();
      javaInstallations.value = installations;
      hasFoundJavaInstallations.value = true;
      return javaInstallations.value;
    } catch (err) {
      logError('Failed to find Java installations', err, 'SettingsStore');
      return [];
    }
  }

  return {
    maxMemory,
    totalMemoryMB,
    usedMemoryMB,
    availableMemoryMB,
    memoryUsagePercent,
    downloadMirror,
    javaInstallations,
    hasFoundJavaInstallations,
    autoMatchJava,
    autoMemoryEnabled,
    loadSystemMemory,
    loadSettings,
    saveMaxMemory: () => memory.save(maxMemory.value),
    saveDownloadMirror: () => mirror.save(downloadMirror.value),
    findJavaInstallations,
    saveAutoMatchJava: () => java.save(autoMatchJava.value),
    saveAutoMemoryEnabled: () => automatic.save(autoMemoryEnabled.value),
  };
});
