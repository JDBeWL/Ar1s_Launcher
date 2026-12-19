<script setup lang="ts">
/**
 * 实例模组管理
 * 模组文件变更后通知父组件更新实例摘要。更新检查期间发生的文件操作需同步到检查结果。
 */
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { VVirtualScroll } from 'vuetify/components';
import ModBrowserDialog from './ModBrowserDialog.vue';
import { recordProjectUpdate } from '../../composables/useInstalledProjects';
import { useGameProcesses } from '../../stores/gameProcesses';
import { useInstanceScope } from '../../composables/useInstanceScope';
import { useNotificationStore } from '../../stores/notificationStore';
import { configApi, instanceApi, modApi } from '../../services';
import type { ModInfo, ModUpdate } from '../../types/events';
import { getErrorCode, getErrorMessage } from '../../utils/format';
import { setModEnabledInList } from '../../utils/modList';
import { logError } from '../../utils/logger';

const props = defineProps<{
  instanceName: string;
  gameVersion?: string | null;
  isModpack?: boolean;
  loader?: string | null;
}>();

const emit = defineEmits<{
  (e: 'changed'): void;
  (e: 'backup'): void;
}>();

const notificationStore = useNotificationStore();
const { t } = useI18n();
const scope = useInstanceScope(() => props.instanceName);
const games = useGameProcesses();
const running = computed(() => games.has(props.instanceName));

const supported = computed(() => ['forge', 'neoforge', 'fabric', 'quilt'].includes(props.loader?.toLowerCase() ?? ''));
const mods = ref<ModInfo[]>([]);
const loading = ref(false);
const error = ref('');
const busyFile = ref<string | null>(null);
const deleteDialog = ref(false);
const modToDelete = ref<ModInfo | null>(null);
const browser = ref(false);
watch(running, (active) => {
  if (active) {
    browser.value = false;
    deleteDialog.value = false;
  }
});
const updates = ref<ModUpdate[]>([]);
const checking = ref(false);
const updatingFile = ref<string | null>(null);
const updatingAll = ref(false);
const query = ref<string | null>('');
// 关闭版本隔离时模组在共享目录里，启停/删除会影响所有实例
const versionIsolation = ref(true);

let loadSeq = 0;

// 检查更新扫描的是磁盘，面板列表可能还在加载。只重放本轮检查期间已成功的操作。
interface FileChange {
  from: string;
  to?: string;
}
const changesDuringCheck: FileChange[] = [];

function applyFileChange(list: ModUpdate[], { from, to }: FileChange): ModUpdate[] {
  if (!to) return list.filter((item) => item.fileName !== from);
  return list.map((item) => (item.fileName === from ? { ...item, fileName: to } : item));
}

function syncUpdateFile(from: string, to?: string) {
  const change = { from, to };
  updates.value = applyFileChange(updates.value, change);
  if (checking.value) changesDuringCheck.push(change);
}

const updateMap = computed(() => {
  const map = new Map<string, ModUpdate>();
  for (const update of updates.value) {
    map.set(update.fileName, update);
  }
  return map;
});

const updatableCount = computed(() => updates.value.length);

function isModUpdating(fileName: string): boolean {
  return (
    updatingFile.value === fileName ||
    (updatingAll.value && updates.value.some((update) => update.fileName === fileName))
  );
}

// clearable 清空时 v-model 会变成 null
const searchTerm = computed(() => (query.value ?? '').trim().toLowerCase());

const filteredMods = computed(() => {
  const term = searchTerm.value;
  if (!term) return mods.value;
  return mods.value.filter(
    (mod) => mod.displayName.toLowerCase().includes(term) || mod.fileName.toLowerCase().includes(term),
  );
});

const MOD_ROW_HEIGHT = 56;
const MODS_VIEWPORT_MAX = 480;

const modListRef = ref<InstanceType<typeof VVirtualScroll> | null>(null);

const modsListHeight = computed(() => Math.min(filteredMods.value.length * MOD_ROW_HEIGHT, MODS_VIEWPORT_MAX));

// 过滤后列表变短，旧的滚动位置会停在末尾；回到顶部才看得到匹配项
watch(searchTerm, () => {
  modListRef.value?.scrollToIndex(0);
});

async function loadMods() {
  // 作用域标识用于识别实例切换，请求序号用于区分同一实例的多次刷新。
  const task = scope.begin();
  const seq = ++loadSeq;
  loading.value = true;
  error.value = '';
  try {
    const list = await instanceApi.getMods(task.instanceName);
    if (!scope.isCurrent(task) || seq !== loadSeq) return;
    mods.value = list;
  } catch (e) {
    if (!scope.isCurrent(task) || seq !== loadSeq) return;
    logError('Failed to load mods', e, 'ModsPanel');
    error.value = getErrorMessage(e);
  } finally {
    if (scope.isCurrent(task) && seq === loadSeq) {
      loading.value = false;
    }
  }
}

async function loadIsolationSetting() {
  try {
    const value = await configApi.loadConfigKey('versionIsolation');
    if (value !== null) versionIsolation.value = value === 'true';
  } catch (e) {
    logError('Failed to load isolation setting', e, 'ModsPanel');
  }
}

async function toggleMod(mod: ModInfo) {
  if (isModUpdating(mod.fileName)) return;
  const task = scope.begin();
  const enabled = !mod.enabled;
  const oldFileName = mod.fileName;
  busyFile.value = mod.fileName;
  try {
    await instanceApi.setModEnabled(task.instanceName, mod.fileName, enabled, mod.target);
    if (!scope.isCurrent(task)) return;
    setModEnabledInList(mods.value, mod.fileName, enabled);
    syncUpdateFile(oldFileName, mod.fileName);
    emit('changed');
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to toggle mod', e, 'ModsPanel');
    notificationStore.error(t('mods.toggleFailed'), getErrorMessage(e));
  } finally {
    if (scope.isCurrent(task)) {
      busyFile.value = null;
    }
  }
}

function askDeleteMod(mod: ModInfo) {
  modToDelete.value = mod;
  deleteDialog.value = true;
}

async function deleteMod() {
  if (!modToDelete.value) return;

  const task = scope.begin();
  const fileName = modToDelete.value.fileName;
  busyFile.value = fileName;
  try {
    await instanceApi.deleteMod(task.instanceName, fileName, modToDelete.value.target);
    if (!scope.isCurrent(task)) return;
    deleteDialog.value = false;
    modToDelete.value = null;
    mods.value = mods.value.filter((mod) => mod.fileName !== fileName);
    syncUpdateFile(fileName);
    await loadMods();
    emit('changed');
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to delete mod', e, 'ModsPanel');
    notificationStore.error(t('mods.deleteFailed'), getErrorMessage(e));
  } finally {
    if (scope.isCurrent(task)) {
      busyFile.value = null;
    }
  }
}

function openBrowser() {
  if (supported.value) browser.value = true;
}

async function onInstalled() {
  await loadMods();
  emit('changed');
}

async function checkUpdates() {
  if (checking.value || !supported.value) return;

  const task = scope.begin();
  changesDuringCheck.length = 0;
  checking.value = true;
  try {
    const { updates: found, total, matched } = await modApi.checkModUpdates(task.instanceName);
    if (!scope.isCurrent(task)) return;
    updates.value = changesDuringCheck.reduce(applyFileChange, found);
    // 用户可能直接向 mods 目录添加了文件，补齐列表后即可单独更新。
    if (!loading.value && updates.value.length > 0) {
      const installed = new Set(mods.value.map((mod) => mod.fileName));
      if (updates.value.some((update) => !installed.has(update.fileName))) void loadMods();
    }
    const removed = found.length - updates.value.length;
    notificationStore.info(
      t('launch.updateResults'),
      t('launch.updateStats', {
        total: total - removed,
        current: matched - found.length,
        available: updates.value.length,
        unknown: total - matched,
      }),
    );
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to check mod updates', e, 'ModsPanel');
    notificationStore.error(t('mods.checkFailed'), getErrorMessage(e), true);
  } finally {
    if (scope.isCurrent(task)) {
      checking.value = false;
      changesDuringCheck.length = 0;
    }
  }
}

async function updateMod(mod: ModInfo) {
  const update = updateMap.value.get(mod.fileName);
  if (!update || updatingFile.value || updatingAll.value || busyFile.value === mod.fileName) return;

  const task = scope.begin();
  updatingFile.value = mod.fileName;
  try {
    const result = await modApi.updateMod(
      task.instanceName,
      mod.fileName,
      update.versionId,
      update.expectedSha1,
      update.target,
    );
    recordProjectUpdate('mods', task.instanceName, mod.fileName, result.installed[0]?.fileName);
    if (!scope.isCurrent(task)) return;
    syncUpdateFile(update.fileName);
    await loadMods();
    emit('changed');
    notificationStore.success(
      t('mods.updateSuccess'),
      t('mods.updateSuccessHint', { name: mod.displayName, version: update.versionNumber }),
    );
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to update mod', e, 'ModsPanel');
    if (getErrorCode(e) === 'update_source_changed') {
      syncUpdateFile(update.fileName);
      await loadMods();
    }
    notificationStore.error(t('mods.updateFailed'), getErrorMessage(e), true);
  } finally {
    if (scope.isCurrent(task)) {
      updatingFile.value = null;
    }
  }
}

async function updateAll() {
  if (updatingAll.value || updatingFile.value || busyFile.value) return;

  const pending = [...updates.value];
  if (pending.length === 0) return;

  const task = scope.begin();
  updatingAll.value = true;
  let succeeded = 0;
  let failed = 0;
  try {
    if (props.isModpack) {
      const selected = await notificationStore.choice(
        t('mods.updateAll', { count: pending.length }),
        t('launch.updateRisk'),
        [
          { id: 'backup', label: t('launch.backup'), color: 'primary' },
          { id: 'update', label: t('launch.updateAnyway'), variant: 'text', color: 'warning' },
        ],
      );
      if (!scope.isCurrent(task)) return;
      if (selected === 'backup') emit('backup');
      if (selected !== 'update') return;
    }
    const batchId = crypto.randomUUID();
    for (const update of pending) {
      // 切换实例后停止派发剩余更新，已提交的请求仍针对原实例。
      if (!scope.isCurrent(task)) return;
      if (running.value) {
        notificationStore.warning(t('errors.backend.content_in_use'));
        break;
      }
      try {
        const result = await modApi.updateMod(
          task.instanceName,
          update.fileName,
          update.versionId,
          update.expectedSha1,
          update.target,
          batchId,
        );
        recordProjectUpdate('mods', task.instanceName, update.fileName, result.installed[0]?.fileName);
        if (!scope.isCurrent(task)) break;
        succeeded += 1;
        syncUpdateFile(update.fileName);
      } catch (e) {
        if (!scope.isCurrent(task)) break;
        if (getErrorCode(e) === 'target_changed' || getErrorCode(e) === 'content_in_use') {
          updates.value = [];
          notificationStore.error(t('mods.updateFailed'), getErrorMessage(e), true);
          return;
        }
        failed += 1;
        if (getErrorCode(e) === 'update_source_changed') syncUpdateFile(update.fileName);
        logError(`Failed to update ${update.fileName}`, e, 'ModsPanel');
      }
    }

    if (!scope.isCurrent(task)) return;

    await loadMods();
    if (!scope.isCurrent(task)) return;
    emit('changed');
    if (succeeded + failed < pending.length) return;

    if (failed === 0) {
      notificationStore.success(t('mods.updateDone'), t('mods.updateDoneHint', { count: succeeded }, succeeded));
    } else {
      notificationStore.warning(t('mods.updatePartlyFailed'), t('mods.updatePartlyFailedHint', { succeeded, failed }));
    }
  } finally {
    if (scope.isCurrent(task)) {
      updatingAll.value = false;
    }
  }
}

function formatModSize(bytes: number): string {
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

onMounted(() => {
  void loadMods();
  void loadIsolationSetting();
});

// 路由切换时会复用面板，需清除上一实例的操作状态和更新结果。
watch(
  () => props.instanceName,
  () => {
    mods.value = [];
    changesDuringCheck.length = 0;
    updates.value = [];
    checking.value = false;
    updatingFile.value = null;
    updatingAll.value = false;
    busyFile.value = null;
    deleteDialog.value = false;
    modToDelete.value = null;
    browser.value = false;
    query.value = '';
    error.value = '';
    void loadMods();
  },
);
</script>

<template>
  <div>
    <v-alert v-if="!supported" type="info" variant="tonal" class="mb-3">
      {{ t('launch.needLoader') }}
      <v-btn to="/add-instance?tab=custom" variant="text" size="small">{{ t('addInstance.customInstall') }}</v-btn>
    </v-alert>
    <div class="d-flex align-center ga-2 mb-3 flex-wrap">
      <v-btn
        color="primary"
        variant="tonal"
        size="small"
        prepend-icon="mdi-plus"
        :disabled="running || !supported"
        @click="openBrowser"
      >
        {{ t('mods.install') }}
      </v-btn>
      <v-btn
        variant="text"
        size="small"
        prepend-icon="mdi-update"
        :loading="checking"
        :disabled="!supported"
        @click="checkUpdates"
      >
        {{ t('mods.checkUpdates') }}
      </v-btn>

      <v-spacer />

      <v-btn
        v-if="updatableCount > 0"
        color="primary"
        variant="tonal"
        size="small"
        :loading="updatingAll"
        :disabled="running || busyFile !== null || updatingFile !== null"
        @click="updateAll"
      >
        {{ t('mods.updateAll', { count: updatableCount }) }}
      </v-btn>
      <v-text-field
        v-model="query"
        density="compact"
        hide-details
        clearable
        :placeholder="t('mods.searchPlaceholder')"
        prepend-inner-icon="mdi-magnify"
        style="max-width: 280px"
      />
      <v-btn icon size="small" variant="text" :aria-label="t('mods.refreshList')" :loading="loading" @click="loadMods">
        <v-icon size="20">mdi-refresh</v-icon
        ><v-tooltip activator="parent" location="bottom">{{ t('common.refresh') }}</v-tooltip>
      </v-btn>
    </div>

    <v-card variant="flat" color="surface-container">
      <div v-if="loading && mods.length === 0" class="d-flex align-center justify-center pa-10">
        <v-progress-circular indeterminate size="28" color="primary" />
      </div>

      <div v-else-if="error" class="text-center pa-8">
        <div class="text-body-medium text-error mb-3">{{ error }}</div>
        <v-btn size="small" variant="tonal" color="primary" @click="loadMods">{{ t('common.retry') }}</v-btn>
      </div>

      <div v-else-if="mods.length === 0" class="text-center pa-10 text-on-surface-variant">
        <v-icon size="40" class="mb-2" color="on-surface-variant">mdi-puzzle-outline</v-icon>
        <div class="text-body-medium">{{ t('mods.emptyTitle') }}</div>
        <div class="text-body-small mt-1">{{ t('mods.emptyHint') }}</div>
      </div>

      <div v-else-if="filteredMods.length === 0" class="text-center pa-10 text-on-surface-variant">
        <v-icon size="40" class="mb-2" color="on-surface-variant">mdi-magnify</v-icon>
        <div class="text-body-medium">{{ t('mods.noMatchTitle') }}</div>
        <div class="text-body-small mt-1">{{ t('mods.noMatchHint') }}</div>
        <v-btn class="mt-4" size="small" variant="tonal" color="primary" @click="query = ''">
          {{ t('mods.clearSearch') }}
        </v-btn>
      </div>

      <v-virtual-scroll
        v-else
        ref="modListRef"
        class="mods-scroll py-2"
        :items="filteredMods"
        item-key="fileName"
        :item-height="MOD_ROW_HEIGHT"
        :height="modsListHeight"
      >
        <template #default="{ item: mod }">
          <v-list-item lines="two" density="compact">
            <template #prepend>
              <v-icon size="20" color="on-surface-variant">mdi-puzzle-outline</v-icon>
            </template>
            <v-list-item-title class="text-body-medium" :class="{ 'text-on-surface-variant': !mod.enabled }">
              {{ mod.displayName }}
            </v-list-item-title>
            <v-list-item-subtitle class="text-body-small">
              <template v-if="mod.version">v{{ mod.version }} · </template>
              {{ formatModSize(mod.size) }} · {{ mod.fileName }}
            </v-list-item-subtitle>

            <template #append>
              <div class="d-flex align-center ga-1">
                <v-chip v-if="updateMap.get(mod.fileName)" size="x-small" color="warning" variant="tonal">
                  {{ updateMap.get(mod.fileName)?.versionNumber }}
                </v-chip>
                <v-btn
                  v-if="updateMap.get(mod.fileName)"
                  icon
                  size="small"
                  variant="text"
                  color="primary"
                  :loading="updatingFile === mod.fileName"
                  :disabled="running || updatingAll || busyFile === mod.fileName"
                  :aria-label="t('mods.updateAria', { name: mod.displayName })"
                  @click="updateMod(mod)"
                >
                  <v-icon size="18">mdi-update</v-icon>
                </v-btn>
                <v-switch
                  :model-value="mod.enabled"
                  :loading="busyFile === mod.fileName"
                  :disabled="running || busyFile === mod.fileName || isModUpdating(mod.fileName)"
                  :aria-label="
                    mod.enabled
                      ? t('mods.disableAria', { name: mod.displayName })
                      : t('mods.enableAria', { name: mod.displayName })
                  "
                  hide-details
                  inset
                  density="compact"
                  color="primary"
                  @update:model-value="toggleMod(mod)"
                />
                <v-btn
                  icon
                  size="small"
                  variant="text"
                  :aria-label="t('mods.deleteAria', { name: mod.displayName })"
                  :disabled="running || busyFile === mod.fileName || isModUpdating(mod.fileName)"
                  @click="askDeleteMod(mod)"
                >
                  <v-icon size="18">mdi-delete-outline</v-icon>
                </v-btn>
              </div>
            </template>
          </v-list-item>
        </template>
      </v-virtual-scroll>

      <v-divider v-if="mods.length > 0" />
      <div v-if="mods.length > 0" class="text-body-small text-on-surface-variant pa-3">
        <template v-if="searchTerm">
          {{ t('mods.matchCount', { matched: filteredMods.length, total: mods.length }) }}
          <span class="mx-1">·</span>
        </template>
        {{ versionIsolation ? t('mods.disableHint') : t('mods.sharedFolderHint') }}
      </div>
    </v-card>

    <ModBrowserDialog
      v-model="browser"
      :local-files="mods"
      :instance-name="instanceName"
      :game-version="gameVersion"
      :loader="loader"
      @installed="onInstalled"
    />

    <v-dialog v-model="deleteDialog" max-width="380">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-title-large font-weight-bold mb-2">{{ t('mods.deleteTitle') }}</div>
          <div class="text-body-medium text-on-surface-variant">
            {{ t('mods.deleteConfirmPrefix') }}
            <strong class="text-on-surface">{{ modToDelete?.displayName }}</strong>
            {{ t('mods.deleteConfirmMiddle') }} {{ modToDelete?.fileName }} {{ t('mods.deleteConfirmSuffix') }}
          </div>
          <div v-if="!versionIsolation" class="text-body-small text-error mt-3">
            {{ t('mods.deleteSharedWarning') }}
          </div>
        </v-card-text>
        <v-card-actions class="pa-4 pt-0">
          <v-spacer />
          <v-btn variant="text" @click="deleteDialog = false">{{ t('common.cancel') }}</v-btn>
          <v-btn
            color="error"
            :loading="busyFile === modToDelete?.fileName"
            :disabled="running || (modToDelete ? isModUpdating(modToDelete.fileName) : false)"
            @click="deleteMod"
          >
            {{ t('common.delete') }}
          </v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>
  </div>
</template>
