<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { open } from '@tauri-apps/plugin-dialog';
import { listen } from '@tauri-apps/api/event';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { refSetting } from '../../stores/settingWriter';
import { useSettingsStore } from '../../stores/settings';
import { useUiLanguageStore } from '../../stores/uiLanguage';
import { configApi } from '../../services';
import { logError } from '../../utils/logger';
import NetworkProxySettings from './NetworkProxySettings.vue';

const settingsStore = useSettingsStore();
const uiLanguageStore = useUiLanguageStore();
const { t } = useI18n();

const gameDir = ref('');
const versionIsolation = ref(true);
const downloadThreads = ref(16);
const downloadThreadsInput = ref('16');
const isInitialized = ref(false);
const threads = refSetting(downloadThreads, (value) => configApi.setDownloadThreads(value));
const isolation = refSetting(versionIsolation, (value) => configApi.saveConfigKey('versionIsolation', String(value)));
const directory = refSetting(gameDir, (path) => configApi.setGameDir(path));
const appVersion = __APP_VERSION__;

// 界面语言用 nativeName 展示，游戏内语言用各自语言的写法
const interfaceLanguages = uiLanguageStore.languages.map((item) => ({ title: item.nativeName, value: item.value }));

const downloadMirrorOptions = computed(() => [
  { title: t('settings.general.mirrorAuto'), value: 'auto' },
  { title: t('settings.general.mirrorOfficial'), value: 'official' },
  { title: t('settings.general.mirrorMirror'), value: 'mirror' },
]);

const gameLanguage = ref('keep');
const language = refSetting(gameLanguage, (value) => configApi.saveConfigKey('language', value));
const gameLanguages = computed(() => [
  { title: t('settings.general.keepLanguage'), value: 'keep' },
  { title: t('settings.general.followLanguage'), value: 'launcher' },
  { title: '简体中文', value: 'zh_cn' },
  { title: '繁體中文', value: 'zh_tw' },
  { title: 'English (US)', value: 'en_us' },
  { title: 'English (UK)', value: 'en_gb' },
  { title: '日本語', value: 'ja_jp' },
  { title: '한국어', value: 'ko_kr' },
  { title: 'Français', value: 'fr_fr' },
  { title: 'Deutsch', value: 'de_de' },
  { title: 'Español', value: 'es_es' },
  { title: 'Italiano', value: 'it_it' },
  { title: 'Português (BR)', value: 'pt_br' },
  { title: 'Русский', value: 'ru_ru' },
]);

let unlistenGameDirChanged: UnlistenFn | null = null;

async function loadGameDir() {
  try {
    const start = directory.beginLoad();
    directory.load(await configApi.getGameDir(), start);
  } catch (err) {
    logError('Failed to get game directory', err, 'GeneralSettings');
  }
}

async function selectGameDir() {
  try {
    const selected = await open({
      directory: true,
      multiple: false,
      title: t('settings.general.gameDirDialog'),
    });
    if (selected) {
      gameDir.value = selected;
      await directory.save(selected);
    }
  } catch (err) {
    logError('Failed to select directory', err, 'GeneralSettings');
  }
}

async function loadDownloadThreads() {
  try {
    const start = threads.beginLoad();
    threads.load(clampDownloadThreads(await configApi.getDownloadThreads()), start);
    downloadThreadsInput.value = String(downloadThreads.value);
  } catch (err) {
    logError('Failed to get download threads', err, 'GeneralSettings');
  }
}

function clampDownloadThreads(value: number): number {
  return Math.min(256, Math.max(1, Math.round(value)));
}

function saveDownloadThreads() {
  return threads.save(downloadThreads.value);
}

function commitDownloadThreads() {
  const raw = downloadThreadsInput.value.trim();
  const parsed = raw === '' ? Number.NaN : Number(raw);
  if (!Number.isFinite(parsed)) {
    downloadThreadsInput.value = String(downloadThreads.value);
    return;
  }

  const clamped = clampDownloadThreads(parsed);
  downloadThreads.value = clamped;
  downloadThreadsInput.value = String(clamped);
  void saveDownloadThreads();
}

async function loadVersionIsolation() {
  try {
    const start = isolation.beginLoad();
    const value = await configApi.loadConfigKey('versionIsolation');
    isolation.load(value !== 'false', start);
  } catch (err) {
    logError('Failed to load isolation settings', err, 'GeneralSettings');
  }
}

watch(downloadThreads, (value) => {
  downloadThreadsInput.value = String(value);
});

onMounted(async () => {
  await loadGameDir();
  await loadDownloadThreads();
  await loadVersionIsolation();
  await settingsStore.loadSettings();

  try {
    const start = language.beginLoad();
    const lang = await configApi.loadConfigKey('language');
    if (lang) language.load(lang, start);
  } catch (err) {
    logError('Failed to load language', err, 'GeneralSettings');
  }

  isInitialized.value = true;

  unlistenGameDirChanged = await listen('game-dir-changed', (event) => {
    directory.load(event.payload as string);
  });
});

onUnmounted(() => {
  if (unlistenGameDirChanged) {
    unlistenGameDirChanged();
    unlistenGameDirChanged = null;
  }
});
</script>

<template>
  <div class="settings-group">
    <v-card variant="flat" color="surface-container" class="mb-4">
      <v-card-text class="pa-4">
        <div class="d-flex align-center mb-3">
          <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-folder-outline</v-icon>
          <span class="text-title-medium">{{ t('settings.general.gameDirTitle') }}</span>
        </div>
        <v-text-field v-model="gameDir" :label="t('settings.general.gameDirLabel')" readonly hide-details>
          <template #append-inner>
            <v-btn
              icon
              variant="text"
              size="x-small"
              :aria-label="t('settings.general.gameDirAria')"
              @click="selectGameDir"
            >
              <v-icon size="18">mdi-folder-open-outline</v-icon>
            </v-btn>
          </template>
        </v-text-field>
      </v-card-text>
      <v-divider class="mx-4" />
      <v-card-text class="pa-4 pt-2">
        <div class="d-flex align-center justify-space-between mb-1">
          <div class="d-flex align-center">
            <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-folder-multiple-outline</v-icon>
            <span class="text-title-medium">{{ t('settings.general.isolationTitle') }}</span>
          </div>
          <v-switch
            v-model="versionIsolation"
            :disabled="!isInitialized"
            @update:model-value="isolation.save(versionIsolation)"
            :aria-label="t('settings.general.isolationTitle')"
            hide-details
            inset
            density="compact"
            color="primary"
          />
        </div>
        <p class="text-body-small text-on-surface-variant">
          {{ t('settings.general.isolationHint') }}
        </p>

        <v-alert v-if="!versionIsolation" type="warning" variant="tonal" density="compact" class="mt-3 text-body-small">
          {{ t('settings.general.isolationWarning') }}
        </v-alert>
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container" class="mb-4">
      <v-card-text class="pa-4">
        <div class="d-flex align-center mb-2">
          <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-download-outline</v-icon>
          <span class="text-title-medium">{{ t('settings.general.downloadTitle') }}</span>
        </div>

        <div class="mb-4">
          <div class="d-flex align-center justify-space-between mb-2">
            <span class="text-body-medium">{{ t('settings.general.downloadThreads') }}</span>
            <v-text-field
              v-model="downloadThreadsInput"
              :disabled="!isInitialized"
              type="number"
              density="compact"
              :aria-label="t('settings.general.downloadThreads')"
              :suffix="t('settings.general.downloadThreadsSuffix')"
              hide-details
              hide-spin-buttons
              class="download-threads-input"
              @blur="commitDownloadThreads"
              @keyup.enter="commitDownloadThreads"
            />
          </div>
          <v-slider
            v-model="downloadThreads"
            :disabled="!isInitialized"
            :min="1"
            :max="256"
            :step="1"
            hide-details
            thumb-label
            color="primary"
            @end="saveDownloadThreads"
          >
            <template #prepend>
              <span class="text-body-small text-on-surface-variant">1</span>
            </template>
            <template #append>
              <span class="text-body-small text-on-surface-variant">256</span>
            </template>
          </v-slider>
          <p class="text-body-small text-on-surface-variant mt-2 mb-0">
            {{ t('settings.general.downloadThreadsHint') }}
          </p>
        </div>

        <div>
          <div class="text-body-medium mb-3">{{ t('settings.general.mirrorTitle') }}</div>
          <v-select
            v-model="settingsStore.downloadMirror"
            :disabled="!isInitialized"
            @update:model-value="settingsStore.saveDownloadMirror()"
            :items="downloadMirrorOptions"
            :aria-label="t('settings.general.mirrorTitle')"
            variant="outlined"
            hide-details
          />
          <p class="text-body-small text-on-surface-variant mt-2 mb-0">
            {{ t('settings.general.mirrorHint') }}
          </p>
        </div>
      </v-card-text>
    </v-card>

    <NetworkProxySettings />

    <v-card variant="flat" color="surface-container" class="mb-4">
      <v-card-text class="pa-4">
        <div class="d-flex align-center mb-4">
          <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-translate</v-icon>
          <span class="text-title-medium">{{ t('settings.uiLanguage.title') }}</span>
        </div>
        <v-select
          :model-value="uiLanguageStore.current"
          :items="interfaceLanguages"
          item-title="title"
          item-value="value"
          :label="t('settings.uiLanguage.label')"
          hide-details
          @update:model-value="uiLanguageStore.setLanguage"
        />
        <div class="text-body-small text-on-surface-variant mt-2">{{ t('settings.uiLanguage.hint') }}</div>
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container" class="mb-4">
      <v-card-text class="pa-4">
        <div class="d-flex align-center mb-4">
          <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-translate</v-icon>
          <span class="text-title-medium">{{ t('settings.general.gameLanguageTitle') }}</span>
        </div>
        <v-select
          v-model="gameLanguage"
          :disabled="!isInitialized"
          @update:model-value="language.save(gameLanguage)"
          :items="gameLanguages"
          item-title="title"
          item-value="value"
          :label="t('settings.general.gameLanguageLabel')"
          hide-details
        />
        <div class="text-body-small text-on-surface-variant mt-2">
          {{ t('settings.general.gameLanguageHint') }}
        </div>
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container">
      <v-card-text class="pa-4">
        <div class="d-flex align-center mb-4">
          <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-information-outline</v-icon>
          <span class="text-title-medium">{{ t('settings.general.aboutTitle') }}</span>
        </div>
        <div class="d-flex align-center justify-space-between mb-2">
          <div class="text-body-medium text-on-surface-variant">{{ t('settings.general.appVersion') }}</div>
          <v-chip size="small" color="primary" variant="tonal">{{ appVersion }}</v-chip>
        </div>
        <div class="text-body-small text-on-surface-variant">
          {{ t('settings.general.shortcuts') }}
        </div>
      </v-card-text>
    </v-card>
  </div>
</template>

<style scoped>
.download-threads-input {
  max-width: 140px;
}
</style>
