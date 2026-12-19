<script setup lang="ts">
/** 资源包启用状态由 `options.txt` 的 `resourcePacks` 列表决定，切换时保留磁盘文件名。 */
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { open } from '@tauri-apps/plugin-dialog';
import ResourcePackBrowserDialog from './ResourcePackBrowserDialog.vue';
import { recordProjectUpdate } from '../../composables/useInstalledProjects';
import { useGameProcesses } from '../../stores/gameProcesses';
import { useInstanceScope } from '../../composables/useInstanceScope';
import { useNotificationStore } from '../../stores/notificationStore';
import { configApi, resourcePackApi } from '../../services';
import type { ResourcePackInfo, ResourcePackUpdate } from '../../types/events';
import { formatFileSize, getErrorCode, getErrorMessage } from '../../utils/format';
import { logError } from '../../utils/logger';

const props = defineProps<{
  instanceName: string;
  gameVersion?: string | null;
}>();

const emit = defineEmits<{
  (e: 'changed'): void;
}>();

const notificationStore = useNotificationStore();
const { t } = useI18n();
const scope = useInstanceScope(() => props.instanceName);
const games = useGameProcesses();
const running = computed(() => games.has(props.instanceName));

const packs = ref<ResourcePackInfo[]>([]);
const loading = ref(false);
const error = ref('');
const busyFile = ref<string | null>(null);
const importing = ref(false);
const deleteDialog = ref(false);
const packToDelete = ref<ResourcePackInfo | null>(null);
const browser = ref(false);
watch(running, (active) => {
  if (active) {
    browser.value = false;
    deleteDialog.value = false;
  }
});
const updates = ref<ResourcePackUpdate[]>([]);
const checking = ref(false);
const updatingFile = ref<string | null>(null);
const updatingAll = ref(false);
// 关闭版本隔离时资源包放在共享目录，启停会影响所有实例
const versionIsolation = ref(true);

let loadSeq = 0;

const updateMap = computed(() => {
  const map = new Map<string, ResourcePackUpdate>();
  for (const update of updates.value) {
    map.set(update.fileName, update);
  }
  return map;
});

const updatableCount = computed(() => updates.value.length);

const enabledCount = computed(() => packs.value.filter((pack) => pack.enabled).length);

/** pack.mcmeta 里声明的格式区间，读不到就不显示 */
function formatRange(pack: ResourcePackInfo): string {
  if (pack.minFormat === null && pack.maxFormat === null) return '';
  if (pack.minFormat === null) return t('resourcePacks.formatSingle', { format: pack.maxFormat });
  if (pack.maxFormat === null || pack.minFormat === pack.maxFormat) {
    return t('resourcePacks.formatSingle', { format: pack.minFormat });
  }
  return t('resourcePacks.formatRange', { range: `${pack.minFormat}–${pack.maxFormat}` });
}

function compatibilityHint(pack: ResourcePackInfo): { text: string; color: string } | null {
  switch (pack.compatibility) {
    case 'outdated':
      return { text: t('resourcePacks.outdated'), color: 'warning' };
    case 'tooNew':
      return { text: t('resourcePacks.tooNew'), color: 'error' };
    default:
      return null;
  }
}

async function loadPacks() {
  // 作用域标识用于识别实例切换，请求序号用于区分同一实例的多次刷新。
  const task = scope.begin();
  const seq = ++loadSeq;
  loading.value = true;
  error.value = '';
  try {
    const list = await resourcePackApi.getResourcePacks(task.instanceName);
    if (!scope.isCurrent(task) || seq !== loadSeq) return;
    packs.value = list;
  } catch (e) {
    if (!scope.isCurrent(task) || seq !== loadSeq) return;
    logError('Failed to load resource packs', e, 'ResourcePacksPanel');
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
    logError('Failed to load isolation setting', e, 'ResourcePacksPanel');
  }
}

function sortPacksByEnabledAndName() {
  packs.value.sort((a, b) => {
    if (a.enabled !== b.enabled) return a.enabled ? -1 : 1;
    const left = a.displayName.toLowerCase();
    const right = b.displayName.toLowerCase();
    return left < right ? -1 : left > right ? 1 : 0;
  });
}

async function togglePack(pack: ResourcePackInfo) {
  const task = scope.begin();
  const enabled = !pack.enabled;
  busyFile.value = pack.fileName;
  pack.enabled = enabled;
  sortPacksByEnabledAndName();
  try {
    await resourcePackApi.setResourcePackEnabled(task.instanceName, pack.fileName, enabled);
    if (!scope.isCurrent(task)) return;
    emit('changed');
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    pack.enabled = !enabled;
    sortPacksByEnabledAndName();
    logError('Failed to toggle resource pack', e, 'ResourcePacksPanel');
    notificationStore.error(t('resourcePacks.toggleFailed'), getErrorMessage(e));
  } finally {
    if (scope.isCurrent(task)) {
      busyFile.value = null;
    }
  }
}

function askDeletePack(pack: ResourcePackInfo) {
  packToDelete.value = pack;
  deleteDialog.value = true;
}

async function deletePack() {
  if (!packToDelete.value) return;

  const task = scope.begin();
  const fileName = packToDelete.value.fileName;
  busyFile.value = fileName;
  try {
    await resourcePackApi.deleteResourcePack(task.instanceName, fileName);
    if (!scope.isCurrent(task)) return;
    deleteDialog.value = false;
    packToDelete.value = null;
    updates.value = updates.value.filter((item) => item.fileName !== fileName);
    await loadPacks();
    emit('changed');
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to delete resource pack', e, 'ResourcePacksPanel');
    notificationStore.error(t('resourcePacks.deleteFailed'), getErrorMessage(e));
  } finally {
    if (scope.isCurrent(task)) {
      busyFile.value = null;
    }
  }
}

async function importPacks() {
  if (importing.value) return;

  const task = scope.begin();
  try {
    const selected = await open({
      multiple: true,
      title: t('resourcePacks.pickTitle'),
      filters: [{ name: t('resourcePacks.pickFilter'), extensions: ['zip'] }],
    });
    if (!selected) return;
    if (!scope.isCurrent(task)) return;

    const paths = Array.isArray(selected) ? selected : [selected];
    if (paths.length === 0) return;

    importing.value = true;
    const summary = await resourcePackApi.importResourcePacks(task.instanceName, paths);
    if (!scope.isCurrent(task)) return;
    await loadPacks();
    emit('changed');

    if (summary.imported.length === 0) {
      notificationStore.warning(
        t('resourcePacks.nothingImported'),
        summary.skipped.length > 0
          ? t('resourcePacks.nothingImportedSkipped', { names: summary.skipped.join(', ') })
          : t('resourcePacks.nothingImportedInvalid'),
      );
    } else if (summary.skipped.length > 0) {
      notificationStore.warning(
        t('resourcePacks.importedSome', { count: summary.imported.length }, summary.imported.length),
        t('resourcePacks.importedSkipped', { names: summary.skipped.join(', ') }),
      );
    } else {
      notificationStore.success(
        t('resourcePacks.importDone'),
        t('resourcePacks.importDoneHint', { count: summary.imported.length }, summary.imported.length),
      );
    }
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to import resource packs', e, 'ResourcePacksPanel');
    notificationStore.error(t('resourcePacks.importFailed'), getErrorMessage(e), true);
  } finally {
    if (scope.isCurrent(task)) {
      importing.value = false;
    }
  }
}

async function openFolder() {
  const task = scope.begin();
  try {
    await resourcePackApi.openFolder(task.instanceName);
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to open resourcepacks folder', e, 'ResourcePacksPanel');
    notificationStore.error(t('resourcePacks.openFolderFailed'), getErrorMessage(e));
  }
}

function openBrowser() {
  browser.value = true;
}

async function onInstalled() {
  await loadPacks();
  emit('changed');
}

async function checkUpdates() {
  if (checking.value) return;

  const task = scope.begin();
  checking.value = true;
  try {
    const { updates: found, total, matched } = await resourcePackApi.checkUpdates(task.instanceName);
    if (!scope.isCurrent(task)) return;
    updates.value = found;
    notificationStore.info(
      t('launch.updateResults'),
      t('launch.updateStats', {
        total,
        current: matched - found.length,
        available: found.length,
        unknown: total - matched,
      }),
    );
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to check resource pack updates', e, 'ResourcePacksPanel');
    notificationStore.error(t('resourcePacks.checkFailed'), getErrorMessage(e), true);
  } finally {
    if (scope.isCurrent(task)) {
      checking.value = false;
    }
  }
}

async function updatePack(pack: ResourcePackInfo) {
  const update = updateMap.value.get(pack.fileName);
  if (!update || updatingFile.value) return;

  const task = scope.begin();
  updatingFile.value = pack.fileName;
  try {
    const installed = await resourcePackApi.updateResourcePack(
      task.instanceName,
      pack.fileName,
      update.versionId,
      update.expectedSha1,
      update.target,
    );
    recordProjectUpdate('resourcepacks', task.instanceName, pack.fileName, installed.fileName);
    if (!scope.isCurrent(task)) return;
    updates.value = updates.value.filter((item) => item.fileName !== pack.fileName);
    await loadPacks();
    emit('changed');
    notificationStore.success(
      t('resourcePacks.updateSuccess'),
      t('resourcePacks.updateSuccessHint', { name: pack.displayName, version: installed.versionNumber }),
    );
  } catch (e) {
    if (!scope.isCurrent(task)) return;
    logError('Failed to update resource pack', e, 'ResourcePacksPanel');
    if (getErrorCode(e) === 'update_source_changed') {
      updates.value = updates.value.filter((item) => item.fileName !== update.fileName);
      await loadPacks();
    }
    notificationStore.error(t('resourcePacks.updateFailed'), getErrorMessage(e), true);
  } finally {
    if (scope.isCurrent(task)) {
      updatingFile.value = null;
    }
  }
}

async function updateAll() {
  if (updatingAll.value) return;

  const pending = [...updates.value];
  if (pending.length === 0) return;

  const task = scope.begin();
  updatingAll.value = true;
  let succeeded = 0;
  let failed = 0;
  try {
    for (const update of pending) {
      // 实例切换后停止派发后续更新，已提交的操作仍由后端完成。
      if (!scope.isCurrent(task)) return;
      if (running.value) {
        notificationStore.warning(t('errors.backend.content_in_use'));
        break;
      }
      try {
        const installed = await resourcePackApi.updateResourcePack(
          task.instanceName,
          update.fileName,
          update.versionId,
          update.expectedSha1,
          update.target,
        );
        recordProjectUpdate('resourcepacks', task.instanceName, update.fileName, installed.fileName);
        if (!scope.isCurrent(task)) break;
        succeeded += 1;
        updates.value = updates.value.filter((item) => item.fileName !== update.fileName);
      } catch (e) {
        if (!scope.isCurrent(task)) break;
        if (getErrorCode(e) === 'target_changed' || getErrorCode(e) === 'content_in_use') {
          updates.value = [];
          notificationStore.error(t('resourcePacks.updateFailed'), getErrorMessage(e), true);
          return;
        }
        failed += 1;
        if (getErrorCode(e) === 'update_source_changed')
          updates.value = updates.value.filter((item) => item.fileName !== update.fileName);
        logError(`Failed to update ${update.fileName}`, e, 'ResourcePacksPanel');
      }
    }

    if (!scope.isCurrent(task)) return;

    await loadPacks();
    if (!scope.isCurrent(task)) return;
    emit('changed');
    if (succeeded + failed < pending.length) return;

    if (failed === 0) {
      notificationStore.success(
        t('resourcePacks.updateDone'),
        t('resourcePacks.updateDoneHint', { count: succeeded }, succeeded),
      );
    } else {
      notificationStore.warning(
        t('resourcePacks.updatePartlyFailed'),
        t('resourcePacks.updatePartlyFailedHint', { succeeded, failed }),
      );
    }
  } finally {
    if (scope.isCurrent(task)) {
      updatingAll.value = false;
    }
  }
}

onMounted(() => {
  void loadPacks();
  void loadIsolationSetting();
});

// 路由切换时会复用面板，需清除上一实例的操作状态和更新结果。
watch(
  () => props.instanceName,
  () => {
    updates.value = [];
    checking.value = false;
    updatingFile.value = null;
    updatingAll.value = false;
    busyFile.value = null;
    importing.value = false;
    deleteDialog.value = false;
    packToDelete.value = null;
    browser.value = false;
    error.value = '';
    void loadPacks();
  },
);
</script>

<template>
  <div>
    <div class="d-flex align-center ga-2 mb-3 flex-wrap">
      <v-btn
        color="primary"
        variant="tonal"
        size="small"
        prepend-icon="mdi-plus"
        :disabled="running"
        @click="openBrowser"
      >
        {{ t('resourcePacks.install') }}
      </v-btn>
      <v-btn
        variant="text"
        size="small"
        prepend-icon="mdi-folder-open-outline"
        :loading="importing"
        :disabled="running"
        @click="importPacks"
      >
        {{ t('resourcePacks.importFromFile') }}
      </v-btn>
      <v-btn variant="text" size="small" prepend-icon="mdi-update" :loading="checking" @click="checkUpdates">
        {{ t('resourcePacks.checkUpdates') }}
      </v-btn>

      <v-spacer />

      <v-btn
        v-if="updatableCount > 0"
        color="primary"
        variant="tonal"
        size="small"
        :loading="updatingAll"
        :disabled="running"
        @click="updateAll"
      >
        {{ t('resourcePacks.updateAll', { count: updatableCount }) }}
      </v-btn>
      <v-btn
        icon
        size="small"
        variant="text"
        :aria-label="t('resourcePacks.refreshList')"
        :loading="loading"
        @click="loadPacks"
      >
        <v-icon size="20">mdi-refresh</v-icon
        ><v-tooltip activator="parent" location="bottom">{{ t('common.refresh') }}</v-tooltip>
      </v-btn>
    </div>

    <v-card variant="flat" color="surface-container">
      <div v-if="loading && packs.length === 0" class="d-flex align-center justify-center pa-10">
        <v-progress-circular indeterminate size="28" color="primary" />
      </div>

      <div v-else-if="error" class="text-center pa-8">
        <div class="text-body-medium text-error mb-3">{{ error }}</div>
        <v-btn size="small" variant="tonal" color="primary" @click="loadPacks">{{ t('common.retry') }}</v-btn>
      </div>

      <div v-else-if="packs.length === 0" class="text-center pa-10 text-on-surface-variant">
        <v-icon size="40" class="mb-2" color="on-surface-variant">mdi-texture-box</v-icon>
        <div class="text-body-medium">{{ t('resourcePacks.emptyTitle') }}</div>
        <div class="text-body-small mt-1">{{ t('resourcePacks.emptyHint') }}</div>
      </div>

      <v-list v-else lines="two" density="compact" bg-color="transparent">
        <v-list-item v-for="pack in packs" :key="pack.fileName">
          <template #prepend>
            <v-avatar size="40" rounded="lg" class="mr-3" color="surface-container-high">
              <v-img v-if="pack.iconDataUrl" :src="pack.iconDataUrl" cover>
                <template #error>
                  <v-icon size="20" color="on-surface-variant">mdi-texture-box</v-icon>
                </template>
              </v-img>
              <v-icon v-else size="20" color="on-surface-variant">mdi-texture-box</v-icon>
            </v-avatar>
          </template>

          <v-list-item-title class="text-body-medium" :class="{ 'text-on-surface-variant': !pack.enabled }">
            {{ pack.displayName }}
          </v-list-item-title>
          <v-list-item-subtitle class="text-body-small">
            <template v-if="formatRange(pack)">{{ formatRange(pack) }} · </template>
            {{ formatFileSize(pack.size) }} · {{ pack.fileName }}
            <template v-if="pack.isDirectory"> · {{ t('resourcePacks.folderSuffix') }}</template>
          </v-list-item-subtitle>

          <template #append>
            <div class="d-flex align-center ga-1">
              <v-chip
                v-if="compatibilityHint(pack)"
                size="x-small"
                :color="compatibilityHint(pack)?.color"
                variant="tonal"
              >
                {{ compatibilityHint(pack)?.text }}
              </v-chip>
              <v-chip v-if="updateMap.get(pack.fileName)" size="x-small" color="warning" variant="tonal">
                {{ updateMap.get(pack.fileName)?.versionNumber }}
              </v-chip>
              <v-btn
                v-if="updateMap.get(pack.fileName)"
                icon
                size="small"
                variant="text"
                color="primary"
                :loading="updatingFile === pack.fileName"
                :disabled="running || updatingAll"
                :aria-label="t('resourcePacks.updateAria', { name: pack.displayName })"
                @click="updatePack(pack)"
              >
                <v-icon size="18">mdi-update</v-icon>
              </v-btn>
              <v-switch
                :model-value="pack.enabled"
                :loading="busyFile === pack.fileName"
                :disabled="running || busyFile === pack.fileName"
                :aria-label="
                  pack.enabled
                    ? t('resourcePacks.disableAria', { name: pack.displayName })
                    : t('resourcePacks.enableAria', { name: pack.displayName })
                "
                hide-details
                inset
                density="compact"
                color="primary"
                @update:model-value="togglePack(pack)"
              />
              <v-btn
                icon
                size="small"
                variant="text"
                :aria-label="t('resourcePacks.deleteAria', { name: pack.displayName })"
                :disabled="running || busyFile === pack.fileName"
                @click="askDeletePack(pack)"
              >
                <v-icon size="18">mdi-delete-outline</v-icon>
              </v-btn>
            </div>
          </template>
        </v-list-item>
      </v-list>

      <v-divider v-if="packs.length > 0" />
      <div
        v-if="packs.length > 0"
        class="d-flex align-center flex-wrap ga-2 text-body-small text-on-surface-variant pa-3"
      >
        <span>{{ t('resourcePacks.enabledCount', { enabled: enabledCount, total: packs.length }) }}</span>
        <span>·</span>
        <span>{{ t('resourcePacks.enabledHint') }}</span>
        <v-spacer />
        <v-btn size="x-small" variant="text" prepend-icon="mdi-folder-open-outline" @click="openFolder">
          {{ t('common.openFolder') }}
        </v-btn>
      </div>

      <v-divider v-if="!versionIsolation" />
      <div v-if="!versionIsolation" class="text-body-small text-error pa-3">
        {{ t('resourcePacks.sharedFolderWarning') }}
      </div>
    </v-card>

    <ResourcePackBrowserDialog
      v-model="browser"
      :local-files="packs"
      :instance-name="instanceName"
      :game-version="gameVersion"
      @installed="onInstalled"
    />

    <v-dialog v-model="deleteDialog" max-width="380">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-title-large font-weight-bold mb-2">{{ t('resourcePacks.deleteTitle') }}</div>
          <div class="text-body-medium text-on-surface-variant">
            {{ t('resourcePacks.deleteConfirmPrefix') }}
            <strong class="text-on-surface">{{ packToDelete?.displayName }}</strong>
            {{ t('resourcePacks.deleteConfirmMiddle') }} {{ packToDelete?.fileName }}
            {{ t('resourcePacks.deleteConfirmSuffix') }}
          </div>
          <div v-if="!versionIsolation" class="text-body-small text-error mt-3">
            {{ t('resourcePacks.deleteSharedWarning') }}
          </div>
        </v-card-text>
        <v-card-actions class="pa-4 pt-0">
          <v-spacer />
          <v-btn variant="text" @click="deleteDialog = false">{{ t('common.cancel') }}</v-btn>
          <v-btn color="error" :loading="busyFile === packToDelete?.fileName" :disabled="running" @click="deletePack">
            {{ t('common.delete') }}
          </v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>
  </div>
</template>
