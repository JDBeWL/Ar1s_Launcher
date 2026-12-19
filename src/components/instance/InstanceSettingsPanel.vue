<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch, reactive } from 'vue';
import { open } from '@tauri-apps/plugin-dialog';
import { useI18n } from 'vue-i18n';
import { useGameProcesses } from '../../stores/gameProcesses';
import { useInstanceScope } from '../../composables/useInstanceScope';
import { useInstanceWrites } from '../../stores/instanceWrites';
import { watchDebounced } from '../../composables/useDebounce';
import { useNotificationStore } from '../../stores/notificationStore';
import { useSettingsStore } from '../../stores/settings';
import { configApi, instanceApi, javaApi } from '../../services';
import type { GameConfig, InstanceDraft } from '../../types/events';
import { getErrorMessage } from '../../utils/format';
import { logError } from '../../utils/logger';

import { useAuthStore } from '../../stores/authStore';
const auth = useAuthStore();
const props = withDefaults(defineProps<{ instanceName: string; autoMemoryMb?: number; active?: boolean }>(), {
  active: true,
});
const { t } = useI18n();
const notificationStore = useNotificationStore();
const settingsStore = useSettingsStore();
const scope = useInstanceScope(() => props.instanceName);
const games = useGameProcesses();
const running = computed(() => games.has(props.instanceName));

const loading = ref(true);
const loadFailed = ref(false);
let detach: (() => void) | undefined;
const writes = useInstanceWrites();
const settings = ref<InstanceDraft>(emptySettings());
const globalConfig = ref<GameConfig | null>(null);
const javaPaths = ref<string[]>([]);
const javaVersions = ref<Record<string, string>>({});
const memoryWarning = ref('');

const windowPresets = [
  { width: 854, height: 480, label: '854 × 480' },
  { width: 1280, height: 720, label: '1280 × 720' },
  { width: 1600, height: 900, label: '1600 × 900' },
  { width: 1920, height: 1080, label: '1920 × 1080' },
];

function emptySettings(): InstanceDraft {
  return { target: '', javaPath: null, memoryMb: null, jvmExtraArgs: null, windowWidth: null, windowHeight: null };
}

const followJava = computed({
  get: () => settings.value.javaPath === null,
  set: (value: boolean) => {
    settings.value.javaPath = value ? null : (globalConfig.value?.java_path ?? javaPaths.value[0] ?? '');
    scheduleSave();
  },
});

const followMemory = computed({
  get: () => settings.value.memoryMb === null,
  set: (value: boolean) => {
    settings.value.memoryMb = value ? null : (globalConfig.value?.max_memory ?? 4096);
    scheduleSave();
  },
});

// JVM 附加参数为空字符串时表示显式清空，只有 null 表示跟随全局。
const followJvm = computed({
  get: () => settings.value.jvmExtraArgs === null,
  set: (value: boolean) => {
    settings.value.jvmExtraArgs = value ? null : (globalConfig.value?.jvm_advanced?.extraArgs ?? '');
    scheduleSave();
  },
});

const followWindow = computed({
  get: () => settings.value.windowWidth === null && settings.value.windowHeight === null,
  set: (value: boolean) => {
    if (value) {
      settings.value.windowWidth = null;
      settings.value.windowHeight = null;
    } else {
      settings.value.windowWidth = globalConfig.value?.window_width ?? 1280;
      settings.value.windowHeight = globalConfig.value?.window_height ?? 720;
    }
    scheduleSave();
  },
});

const maxAllocatableMB = computed(() => Math.max(512, settingsStore.totalMemoryMB || 16384));

const globalMemoryLabel = computed(() => {
  const config = globalConfig.value;
  if (!config) return '—';
  if (config.auto_memory_enabled) return t('instanceDetail.instanceSettings.autoMemory');
  return `${config.max_memory ?? 4096} MB`;
});

const globalWindowLabel = computed(() => {
  const config = globalConfig.value;
  if (!config) return '—';
  if (!config.window_width || !config.window_height) {
    return t('instanceDetail.instanceSettings.windowDefault');
  }
  return `${config.window_width} × ${config.window_height}`;
});

const globalJavaLabel = computed(() => {
  const config = globalConfig.value;
  if (!config) return '—';
  if (config.auto_match_java) return t('instanceDetail.instanceSettings.javaAutoMatch');
  return config.java_path || '—';
});

const automaticJava = ref<[string, number] | null>(null);
watch(
  () => [props.instanceName, props.active, loading.value, followJava.value, globalConfig.value?.auto_match_java],
  async (_, __, onCleanup) => {
    automaticJava.value = null;
    if (loading.value || props.active === false || !followJava.value || !globalConfig.value?.auto_match_java) return;
    let current = true;
    onCleanup(() => {
      current = false;
    });
    try {
      const result = await javaApi.previewAutoJava(props.instanceName);
      if (current) automaticJava.value = result;
    } catch (error) {
      logError('Java preview failed', error, 'InstanceSettingsPanel');
    }
  },
  { immediate: true },
);
const preview = computed(() => {
  const config = globalConfig.value;
  const local = settings.value;
  const source = (global: boolean) =>
    t(global ? 'instanceDetail.instanceSettings.followGlobal' : 'instanceDetail.instanceSettings.local');
  const selected = followJava.value && config?.auto_match_java ? automaticJava.value : null;
  const java = selected?.[0] ?? (followJava.value ? globalJavaLabel.value : local.javaPath);
  const memory = followMemory.value
    ? globalMemoryLabel.value +
      (config?.auto_memory_enabled && props.autoMemoryMb ? ' ≈ ' + props.autoMemoryMb + ' MB' : '')
    : local.memoryMb + ' MB';
  const size = followWindow.value
    ? globalWindowLabel.value
    : [local.windowWidth ?? config?.window_width ?? '—', local.windowHeight ?? config?.window_height ?? '—'].join(
        ' × ',
      );
  return [
    [
      t('instanceDetail.instanceSettings.javaTitle'),
      javaVersions.value[java ?? ''] || (selected ? 'Java ' + selected[1] : java) || '—',
      selected ? t('instanceDetail.instanceSettings.javaAutoMatch') : source(followJava.value),
      java,
    ],
    [t('instanceDetail.instanceSettings.memoryTitle'), memory, source(followMemory.value)],
    [
      t('instanceDetail.instanceSettings.windowTitle'),
      config?.fullscreen ? t('instanceDetail.instanceSettings.fullscreenMode') : size,
      source(config?.fullscreen || followWindow.value),
    ],
    [
      t('instanceDetail.instanceSettings.account'),
      auth.displayName || t('home.notLoggedIn'),
      auth.authType === 'offline' ? t('settings.auth.offline') : 'Microsoft',
    ],
  ];
});
const globalJvmLabel = computed(() => {
  const extra = globalConfig.value?.jvm_advanced?.extraArgs?.trim();
  return extra || t('instanceDetail.instanceSettings.jvmEmpty');
});

function scheduleSave() {
  if (!loading.value) writes.schedule(props.instanceName, settings.value);
}

onBeforeUnmount(() => {
  detach?.();
  void writes.flush(props.instanceName);
});

async function load() {
  const task = scope.begin();
  loading.value = true;
  loadFailed.value = false;
  detach?.();
  javaPaths.value = [];
  javaVersions.value = {};
  try {
    // 切回刚编辑过的实例时，上一个面板可能仍在写入，先等待提交完成再读磁盘。
    if (!(await writes.flush(task.instanceName))) {
      if (scope.isCurrent(task)) loadFailed.value = true;
      return;
    }
    if (!scope.isCurrent(task)) return;
    // 将同一个响应式草稿交给启动弹窗，避免固定 Java 后被面板中的旧值覆盖。
    const draft = instanceApi.getInstanceSettings(task.instanceName).then((value) => {
      const stored = reactive(value);
      if (scope.isCurrent(task) && !loadFailed.value) detach = writes.attach(stored);
      return stored;
    });
    const [stored, config] = await Promise.all([draft, configApi.getConfig(), settingsStore.loadSystemMemory()]);
    if (!scope.isCurrent(task)) return;

    settings.value = stored;
    globalConfig.value = config;

    loading.value = false;
    const [custom, discovered] = await Promise.all([
      javaApi.getCustomJavaPaths().catch(() => []),
      javaApi.findJavaInstallations().catch(() => []),
    ]);
    if (!scope.isCurrent(task)) return;
    const paths = [...new Set([...discovered, ...custom])];
    if (stored.javaPath && !paths.includes(stored.javaPath)) {
      paths.unshift(stored.javaPath);
    }
    javaPaths.value = paths;

    const versions = await Promise.all(
      paths.map(async (path) => [path, await javaApi.getJavaVersion(path).catch(() => '')] as const),
    );
    if (!scope.isCurrent(task)) return;
    javaVersions.value = Object.fromEntries(versions);
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    detach?.();
    loadFailed.value = true;
    logError('Failed to load instance settings', e, 'InstanceSettingsPanel');
    notificationStore.error(t('instanceDetail.instanceSettings.loadFailed'), getErrorMessage(e));
  }
}

async function refreshMemoryWarning() {
  if (loading.value || settings.value.memoryMb === null) {
    memoryWarning.value = '';
    return;
  }
  try {
    memoryWarning.value = (await configApi.checkMemoryWarning(settings.value.memoryMb)) || '';
  } catch (e) {
    logError('Failed to check instance memory warning', e, 'InstanceSettingsPanel');
    memoryWarning.value = '';
  }
}

watchDebounced(
  () => settings.value.memoryMb,
  () => void refreshMemoryWarning(),
);

async function browseJava() {
  const name = props.instanceName;
  const selected = await open({
    multiple: false,
    title: t('instanceDetail.instanceSettings.javaBrowse'),
    filters: [{ name: 'Java', extensions: ['exe', ''] }],
  });
  if (name !== props.instanceName || !selected || Array.isArray(selected)) return;
  const valid = await javaApi.validateJavaPath(selected);
  if (name !== props.instanceName) return;
  if (!valid) {
    notificationStore.warning(t('instanceDetail.instanceSettings.javaInvalid'));
    return;
  }
  if (!javaPaths.value.includes(selected)) {
    javaPaths.value = [selected, ...javaPaths.value];
    const version = await javaApi.getJavaVersion(selected).catch(() => '');
    if (name !== props.instanceName) return;
    javaVersions.value[selected] = version;
  }
  settings.value.javaPath = selected;
  scheduleSave();
  await writes.flush(props.instanceName);
}

function selectJava(path: string) {
  settings.value.javaPath = path;
  scheduleSave();
}

function toggleFollowJava(value: boolean | null) {
  followJava.value = value === true;
}

function toggleFollowMemory(value: boolean | null) {
  followMemory.value = value === true;
}

function toggleFollowJvm(value: boolean | null) {
  followJvm.value = value === true;
}

function toggleFollowWindow(value: boolean | null) {
  followWindow.value = value === true;
}

function setMemoryValue(value: number | number[]) {
  const raw = Array.isArray(value) ? value[0] : value;
  const clamped = Math.min(Math.max(Math.round(raw) || 512, 512), maxAllocatableMB.value);
  settings.value.memoryMb = clamped;
  scheduleSave();
}

function onMemoryInput(event: Event) {
  setMemoryValue(Number((event.target as HTMLInputElement).value));
}

function setWindowValue(width: number, height: number) {
  settings.value.windowWidth = Math.min(Math.max(Math.round(width) || 854, 640), 7680);
  settings.value.windowHeight = Math.min(Math.max(Math.round(height) || 480, 480), 4320);
  scheduleSave();
}

function onWindowWidthInput(event: Event) {
  setWindowValue(Number((event.target as HTMLInputElement).value), settings.value.windowHeight ?? 720);
}

function onWindowHeightInput(event: Event) {
  setWindowValue(settings.value.windowWidth ?? 1280, Number((event.target as HTMLInputElement).value));
}

function onJvmInput(value: string) {
  settings.value.jvmExtraArgs = value;
  scheduleSave();
}

onMounted(load);
watch(
  () => props.instanceName,
  (_, previous) => {
    void writes.flush(previous);
    void load();
  },
);
</script>

<template>
  <v-btn v-if="loadFailed" variant="tonal" @click="load">{{ t('common.retry') }}</v-btn>
  <v-progress-linear v-else-if="loading" indeterminate />
  <div v-else class="settings-group mb-4" :inert="running">
    <v-card variant="tonal" color="primary" class="mb-3 pa-4">
      <div class="d-flex flex-wrap justify-space-between ga-2 mb-2">
        <strong>{{ t('instanceDetail.instanceSettings.preview') }}</strong>
        <span class="text-body-small">{{
          t(
            globalConfig?.version_isolation === false
              ? 'instanceDetail.instanceSettings.shared'
              : 'instanceDetail.instanceSettings.isolated',
          )
        }}</span>
      </div>
      <dl class="launch-preview">
        <div v-for="[label, value, source, hint] in preview" :key="label ?? ''" style="min-width: 0">
          <dt class="text-body-small">{{ label }} · {{ source }}</dt>
          <dd class="text-truncate font-weight-medium" :title="hint || value || undefined">{{ value }}</dd>
        </div>
      </dl>
    </v-card>
    <v-card variant="flat" color="surface-container" class="mb-3">
      <v-card-text class="pa-4">
        <div class="d-flex align-center justify-space-between ga-3 mb-2">
          <div class="d-flex align-center">
            <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-file-cog-outline</v-icon>
            <div>
              <div class="text-title-medium">{{ t('instanceDetail.instanceSettings.javaTitle') }}</div>
              <div class="text-body-small text-on-surface-variant">
                {{ t('instanceDetail.instanceSettings.javaHint') }}
              </div>
            </div>
          </div>
          <v-switch
            :model-value="followJava"
            @update:model-value="toggleFollowJava"
            :label="t('instanceDetail.instanceSettings.followGlobal')"
            :aria-label="
              t('instanceDetail.instanceSettings.javaTitle') + ' ' + t('instanceDetail.instanceSettings.followGlobal')
            "
            class="follow-switch"
            hide-details
            inset
            density="compact"
            color="primary"
          />
        </div>

        <div v-if="followJava" class="text-body-medium text-on-surface-variant">
          {{ t('instanceDetail.instanceSettings.followGlobal') }}：{{ globalJavaLabel }}
        </div>
        <div v-else>
          <div class="text-body-small text-on-surface-variant mb-2">
            {{ t('instanceDetail.instanceSettings.globalDefault') }}：{{ globalJavaLabel }}
          </div>
          <v-list
            v-if="javaPaths.length > 0"
            density="compact"
            lines="two"
            class="java-list"
            bg-color="surface-container-high"
          >
            <v-list-item
              v-for="path in javaPaths"
              :key="path"
              :active="settings.javaPath === path"
              @click="selectJava(path)"
            >
              <template #prepend>
                <v-icon :color="settings.javaPath === path ? 'primary' : 'on-surface-variant'">
                  {{ settings.javaPath === path ? 'mdi-radiobox-marked' : 'mdi-radiobox-blank' }}
                </v-icon>
              </template>
              <v-list-item-title class="text-body-medium path-text">{{ path }}</v-list-item-title>
              <v-list-item-subtitle v-if="javaVersions[path]" class="text-body-small">
                {{ javaVersions[path] }}
              </v-list-item-subtitle>
            </v-list-item>
          </v-list>
          <v-alert v-else type="warning" variant="tonal" density="compact" class="mb-2">
            <span class="text-on-warning-container">{{ t('instanceDetail.instanceSettings.javaNone') }}</span>
          </v-alert>
          <v-btn
            variant="tonal"
            color="primary"
            size="small"
            prepend-icon="mdi-folder-open-outline"
            @click="browseJava"
          >
            {{ t('instanceDetail.instanceSettings.javaBrowse') }}
          </v-btn>
        </div>
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container" class="mb-3">
      <v-card-text class="pa-4">
        <div class="d-flex align-center justify-space-between ga-3 mb-2">
          <div class="d-flex align-center">
            <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-memory</v-icon>
            <div>
              <div class="text-title-medium">{{ t('instanceDetail.instanceSettings.memoryTitle') }}</div>
              <div class="text-body-small text-on-surface-variant">
                {{ t('instanceDetail.instanceSettings.memoryHint') }}
              </div>
            </div>
          </div>
          <v-switch
            :model-value="followMemory"
            @update:model-value="toggleFollowMemory"
            :label="t('instanceDetail.instanceSettings.followGlobal')"
            :aria-label="
              t('instanceDetail.instanceSettings.memoryTitle') + ' ' + t('instanceDetail.instanceSettings.followGlobal')
            "
            class="follow-switch"
            hide-details
            inset
            density="compact"
            color="primary"
          />
        </div>

        <div v-if="followMemory" class="text-body-medium text-on-surface-variant">
          {{ t('instanceDetail.instanceSettings.followGlobal') }}：{{ globalMemoryLabel }}
        </div>
        <div v-else>
          <div class="d-flex align-center justify-space-between mb-2">
            <span class="text-body-small text-on-surface-variant">{{
              t('instanceDetail.instanceSettings.memoryPresetLabel')
            }}</span>
            <span class="text-body-medium num-mono">{{ settings.memoryMb ?? 4096 }} MB</span>
          </div>
          <div class="d-flex flex-wrap ga-2 mb-3">
            <v-chip
              v-for="preset in [2048, 4096, 6144, 8192]"
              :key="preset"
              :color="settings.memoryMb === preset ? 'primary' : 'secondary'"
              :variant="settings.memoryMb === preset ? 'flat' : 'tonal'"
              :disabled="preset > maxAllocatableMB"
              @click="setMemoryValue(preset)"
            >
              {{ preset / 1024 }} GB
            </v-chip>
          </div>
          <v-slider
            :model-value="settings.memoryMb ?? 4096"
            :min="512"
            :max="maxAllocatableMB"
            :step="128"
            hide-details
            color="primary"
            @update:model-value="setMemoryValue"
          />
          <v-text-field
            :model-value="settings.memoryMb ?? 4096"
            type="number"
            density="compact"
            :aria-label="t('instanceDetail.instanceSettings.memoryTitle')"
            suffix="MB"
            hide-details
            hide-spin-buttons
            class="mt-3"
            style="max-width: 180px"
            @change="onMemoryInput"
          />
          <v-alert v-if="memoryWarning" type="warning" variant="tonal" density="compact" class="mt-3">
            <span class="text-on-warning-container">{{ memoryWarning }}</span>
          </v-alert>
        </div>
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container" class="mb-3">
      <v-card-text class="pa-4">
        <div class="d-flex align-center justify-space-between ga-3 mb-2">
          <div class="d-flex align-center">
            <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-console-line</v-icon>
            <div>
              <div class="text-title-medium">{{ t('instanceDetail.instanceSettings.jvmTitle') }}</div>
              <div class="text-body-small text-on-surface-variant">
                {{ t('instanceDetail.instanceSettings.jvmHint') }}
              </div>
            </div>
          </div>
          <v-switch
            :model-value="followJvm"
            @update:model-value="toggleFollowJvm"
            :label="t('instanceDetail.instanceSettings.followGlobal')"
            :aria-label="
              t('instanceDetail.instanceSettings.jvmTitle') + ' ' + t('instanceDetail.instanceSettings.followGlobal')
            "
            class="follow-switch"
            hide-details
            inset
            density="compact"
            color="primary"
          />
        </div>

        <div v-if="followJvm" class="text-body-medium text-on-surface-variant">
          {{ t('instanceDetail.instanceSettings.followGlobal') }}：{{ globalJvmLabel }}
        </div>
        <v-textarea
          v-else
          :model-value="settings.jvmExtraArgs ?? ''"
          :label="t('instanceDetail.instanceSettings.jvmTitle')"
          :placeholder="t('instanceDetail.instanceSettings.jvmPlaceholder')"
          rows="3"
          density="compact"
          variant="outlined"
          hide-details
          class="path-text-input"
          @update:model-value="onJvmInput"
        />
      </v-card-text>
    </v-card>

    <v-card variant="flat" color="surface-container" class="mb-3">
      <v-card-text class="pa-4">
        <div class="d-flex align-center justify-space-between ga-3 mb-2">
          <div class="d-flex align-center">
            <v-icon size="20" class="mr-2" color="on-surface-variant">mdi-resize</v-icon>
            <div>
              <div class="text-title-medium">{{ t('instanceDetail.instanceSettings.windowTitle') }}</div>
              <div class="text-body-small text-on-surface-variant">
                {{ t('instanceDetail.instanceSettings.windowHint') }}
              </div>
            </div>
          </div>
          <v-switch
            :model-value="followWindow"
            @update:model-value="toggleFollowWindow"
            :label="t('instanceDetail.instanceSettings.followGlobal')"
            :aria-label="
              t('instanceDetail.instanceSettings.windowTitle') + ' ' + t('instanceDetail.instanceSettings.followGlobal')
            "
            class="follow-switch"
            hide-details
            inset
            density="compact"
            color="primary"
          />
        </div>

        <div v-if="followWindow" class="text-body-medium text-on-surface-variant">
          {{ t('instanceDetail.instanceSettings.followGlobal') }}：{{ globalWindowLabel }}
        </div>
        <div v-else>
          <div class="text-body-small text-on-surface-variant mb-2">
            {{ t('instanceDetail.instanceSettings.windowPresetLabel') }}
          </div>
          <div class="d-flex flex-wrap ga-2 mb-3">
            <v-chip
              v-for="preset in windowPresets"
              :key="preset.label"
              :color="
                settings.windowWidth === preset.width && settings.windowHeight === preset.height
                  ? 'primary'
                  : 'secondary'
              "
              :variant="
                settings.windowWidth === preset.width && settings.windowHeight === preset.height ? 'flat' : 'tonal'
              "
              @click="setWindowValue(preset.width, preset.height)"
            >
              {{ preset.label }}
            </v-chip>
          </div>
          <v-row density="compact">
            <v-col cols="6">
              <v-text-field
                :model-value="settings.windowWidth ?? 1280"
                type="number"
                density="compact"
                :label="t('instanceDetail.instanceSettings.windowWidth')"
                suffix="px"
                hide-details
                hide-spin-buttons
                @change="onWindowWidthInput"
              />
            </v-col>
            <v-col cols="6">
              <v-text-field
                :model-value="settings.windowHeight ?? 720"
                type="number"
                density="compact"
                :label="t('instanceDetail.instanceSettings.windowHeight')"
                suffix="px"
                hide-details
                hide-spin-buttons
                @change="onWindowHeightInput"
              />
            </v-col>
          </v-row>
        </div>
      </v-card-text>
    </v-card>

    <div class="d-flex align-center justify-space-between">
      <div class="text-body-small text-on-surface-variant">
        {{ t('instanceDetail.instanceSettings.effectiveNextLaunch') }}
      </div>
    </div>
  </div>
</template>

<style scoped>
.launch-preview {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 12px;
}
.follow-switch {
  flex: none;
}
.follow-switch :deep(.v-label) {
  font-size: var(--app-size-caption);
  white-space: nowrap;
}
.java-list {
  max-height: 220px;
  overflow-y: auto;
}

.path-text {
  font-size: var(--app-size-body);
}

.path-text-input :deep(input),
.path-text-input :deep(textarea) {
  font-size: var(--app-size-body);
}
</style>
