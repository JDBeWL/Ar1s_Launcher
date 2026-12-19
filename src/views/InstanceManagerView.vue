<script setup lang="ts">
import { useLaunchButton } from '../composables/useLaunchButton';
import { ref, computed, onMounted, onUnmounted, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import InstanceMenu from '../components/instance/InstanceMenu.vue';
import InstanceCard from '../components/instance/InstanceCard.vue';
import BlockIcon from '../components/BlockIcon.vue';
import InstanceLink from '../components/instance/InstanceLink.vue';
import ExportModpackDialog from '../components/instance/ExportModpackDialog.vue';
import { useNotificationStore } from '../stores/notificationStore';
import { getInstanceListCache, setInstanceListCache } from '../stores/instanceListCache';
import { instanceApi } from '../services';
import { useInstanceInfo } from '../composables/useInstanceInfo';
import { useEventSubscription } from '../composables/useEventSubscription';
import { useGameLaunch } from '../composables/useGameLaunch';
import { useDiagnosticsExport } from '../composables/useDiagnosticsExport';
import type { GameInstance, InstanceDeletionInfo } from '../types/events';
import { formatFileSize, formatLastPlayed, getErrorMessage } from '../utils/format';
import { logError } from '../utils/logger';
import { getInstanceViewMode, getInstanceSortBy } from '../utils/storage';

const route = useRoute();
const router = useRouter();
const notificationStore = useNotificationStore();
const {
  activeInstance,
  loading: launchBusy,
  launchInstance: startInstance,
} = useGameLaunch((name) => void router.push({ path: '/settings', query: { section: 'auth', resume: name } }));
const { exportDiagnostics } = useDiagnosticsExport();
const { t } = useI18n();
const { buttonLabel, buttonIcon, isWaiting } = useLaunchButton();
const { instanceMeta, filterInstances } = useInstanceInfo();

const loadFailed = ref(false);
const instances = ref<GameInstance[]>(getInstanceListCache());
const loading = ref(false);
const refreshing = ref(false);
let lastLoadedAt = 0;
const searchQuery = ref<string | null>(typeof route.query.search === 'string' ? route.query.search : '');
const detailQuery = computed(() => (searchQuery.value?.trim() ? { search: searchQuery.value.trim() } : {}));
const searchField = ref<{ focus: () => void }>();

function clearSearch() {
  searchQuery.value = '';
  searchField.value?.focus();
}
const viewMode = ref<'grid' | 'list'>(getInstanceViewMode());

const renameDialog = ref(false);
const renameInstanceName = ref('');
const currentInstance = ref<GameInstance | null>(null);
const deleteDialog = ref(false);
const deleteConfirmName = ref('');
const deletionInfo = ref<InstanceDeletionInfo | null>(null);
const loadingDeletionInfo = ref(false);
let deletionRequest = 0;
const sortBy = ref(getInstanceSortBy());
const exportDialog = ref(false);
const exportInstance = ref<GameInstance | null>(null);

const sortOptions = computed(() => [
  { title: t('instanceManager.sortLastPlayed'), value: 'lastPlayed' },
  { title: t('instanceManager.sortName'), value: 'name' },
  { title: t('instanceManager.sortVersion'), value: 'version' },
]);

const filteredInstances = computed(() => {
  return filterInstances(instances.value, searchQuery.value).toSorted((a, b) => {
    switch (sortBy.value) {
      case 'name':
        return a.name.localeCompare(b.name);
      case 'version':
        return (a.gameVersion || a.version).localeCompare(b.gameVersion || b.version, undefined, { numeric: true });
      case 'lastPlayed':
      default:
        return (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0);
    }
  });
});

const manualRefresh = ref(false);
let refreshPending = false;
const dirChanged = useEventSubscription('game-dir-changed', () => {
  if (refreshing.value) refreshPending = true;
  else void loadInstances();
});
async function refreshList() {
  if (refreshing.value) return;
  manualRefresh.value = true;
  try {
    await loadInstances();
  } finally {
    manualRefresh.value = false;
  }
}
async function loadInstances() {
  if (refreshing.value) return;

  refreshing.value = true;
  // 存在缓存时保留可见列表，避免后台刷新重置页面的加载状态。
  if (instances.value.length === 0) {
    loading.value = true;
  }
  try {
    instances.value = await instanceApi.getInstances();
    setInstanceListCache(instances.value);
    loadFailed.value = false;
    lastLoadedAt = Date.now();
  } catch (error) {
    loadFailed.value = true;
    logError('Failed to load instances', error, 'InstanceManagerView');
  } finally {
    loading.value = false;
    refreshing.value = false;
    if (refreshPending) {
      refreshPending = false;
      void loadInstances();
    }
  }
}

async function launchInstance(instance: GameInstance) {
  if (await startInstance(instance.name)) await loadInstances();
}

async function openInstanceFolder(instance: GameInstance) {
  try {
    await instanceApi.openInstanceFolder(instance.name);
  } catch (error) {
    logError('Failed to open folder', error, 'InstanceManagerView');
    notificationStore.error(t('instanceDetail.openFolderFailed'), t('instanceDetail.openFolderFailedHint'));
  }
}

function openRenameDialog(instance: GameInstance) {
  currentInstance.value = instance;
  renameInstanceName.value = instance.name;
  renameDialog.value = true;
}

async function renameInstance() {
  if (!currentInstance.value || !renameInstanceName.value) return;

  try {
    await instanceApi.renameInstance(currentInstance.value.name, renameInstanceName.value);
    renameDialog.value = false;
    notificationStore.success(t('instanceManager.renameSuccess'));
    await loadInstances();
  } catch (error) {
    logError('Failed to rename instance', error, 'InstanceManagerView');
    notificationStore.error(t('instanceManager.renameFailed'), getErrorMessage(error));
  }
}

async function openDeleteDialog(instance: GameInstance) {
  const request = ++deletionRequest;
  currentInstance.value = instance;
  deleteConfirmName.value = '';
  deletionInfo.value = null;
  loadingDeletionInfo.value = true;
  deleteDialog.value = true;
  try {
    const info = await instanceApi.getDeletionInfo(instance.name);
    if (request === deletionRequest) deletionInfo.value = info;
  } catch (error) {
    logError('Failed to inspect instance before deletion', error, 'InstanceManagerView');
  } finally {
    if (request === deletionRequest) loadingDeletionInfo.value = false;
  }
}

const deleteConfirmed = computed(() => {
  return (
    !!deletionInfo.value?.target &&
    !loadingDeletionInfo.value &&
    deleteConfirmName.value === currentInstance.value?.name
  );
});

async function deleteInstance() {
  if (!currentInstance.value || !deletionInfo.value || !deleteConfirmed.value) return;

  try {
    await instanceApi.deleteInstance(currentInstance.value.name, deletionInfo.value.target);
    deleteDialog.value = false;
    notificationStore.success(t('instanceManager.deleteSuccess'));
    await loadInstances();
  } catch (error) {
    logError('Failed to delete instance', error, 'InstanceManagerView');
    deleteDialog.value = false;
    await loadInstances();
    notificationStore.error(t('instanceManager.deleteFailed'), getErrorMessage(error));
  }
}

function openInstanceDetail(instance: GameInstance) {
  router.push({ name: 'instance-detail', params: { name: instance.name }, query: detailQuery.value });
}

function openExportDialog(instance: GameInstance) {
  exportInstance.value = instance;
  exportDialog.value = true;
}

watch(viewMode, (v) => localStorage.setItem('instanceViewMode', v));
watch(sortBy, (v) => localStorage.setItem('instanceSortBy', v));

function handleWindowFocus() {
  // 文件选择器等短暂的焦点切换可能连续触发刷新，复用刚加载的结果。
  if (Date.now() - lastLoadedAt < 2000) return;
  void loadInstances();
}

onMounted(() => {
  void dirChanged
    .subscribe()
    .catch((error) => logError('Failed to listen for game directory changes', error, 'InstanceManagerView'));
  loadInstances();
  window.addEventListener('focus', handleWindowFocus);
});

onUnmounted(() => {
  window.removeEventListener('focus', handleWindowFocus);
});
</script>

<template>
  <v-container fluid class="page-container">
    <v-alert v-if="loadFailed && instances.length" type="warning">{{ t('instanceManager.loadFailed') }}</v-alert>
    <div v-if="instances.length || loading" role="search" class="instance-toolbar">
      <v-text-field
        ref="searchField"
        v-model="searchQuery"
        :placeholder="t('instanceManager.searchHint')"
        :aria-label="t('instanceManager.searchLabel')"
        prepend-inner-icon="mdi-magnify"
        hide-details
        clearable
      />

      <v-select
        v-model="sortBy"
        :aria-label="t('instanceManager.sortLabel')"
        :items="sortOptions"
        hide-details
        prepend-inner-icon="mdi-sort"
      />

      <v-btn-toggle v-model="viewMode" mandatory variant="text" color="primary" class="segmented-control">
        <v-btn value="grid" icon :aria-label="t('instanceManager.gridView')" :aria-pressed="viewMode === 'grid'">
          <v-icon size="18">mdi-view-grid</v-icon>
          <v-tooltip activator="parent" location="bottom">{{ t('instanceManager.gridView') }}</v-tooltip>
        </v-btn>
        <v-btn value="list" icon :aria-label="t('instanceManager.listView')" :aria-pressed="viewMode === 'list'">
          <v-icon size="18">mdi-view-list</v-icon>
          <v-tooltip activator="parent" location="bottom">{{ t('instanceManager.listView') }}</v-tooltip>
        </v-btn>
      </v-btn-toggle>
      <v-btn
        icon
        variant="text"
        class="toolbar-refresh"
        :aria-label="t('instanceManager.refreshList')"
        :loading="manualRefresh"
        :disabled="launchBusy || refreshing"
        @click="refreshList"
      >
        <v-icon size="20">mdi-refresh</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('instanceManager.refreshList') }}</v-tooltip>
      </v-btn>
      <v-btn color="primary" height="40" to="/add-instance">
        <v-icon start size="18">mdi-plus</v-icon>
        {{ t('nav.addInstance') }}
      </v-btn>
    </div>

    <div v-if="loading" class="catalog-grid instances">
      <v-skeleton-loader v-for="i in 6" :key="i" type="heading, list-item-two-line, button" />
    </div>

    <div v-else-if="loadFailed && !instances.length" class="text-center py-12">
      <v-icon size="40" color="error" class="mb-3">mdi-alert-circle-outline</v-icon>
      <div class="text-body-large mb-3">{{ t('instanceManager.loadFailed') }}</div>
      <v-btn color="primary" variant="tonal" prepend-icon="mdi-refresh" :loading="refreshing" @click="loadInstances">{{
        t('common.retry')
      }}</v-btn>
    </div>
    <div v-else-if="instances.length === 0" class="text-center py-12">
      <BlockIcon type="release" class="mx-auto mb-4" width="64" />
      <div class="text-title-large font-weight-medium mb-2">{{ t('instanceManager.emptyTitle') }}</div>
      <div class="text-body-medium text-on-surface-variant mb-4">{{ t('instanceManager.emptyHint') }}</div>
      <div class="d-flex justify-center flex-wrap ga-2">
        <v-btn color="primary" prepend-icon="mdi-plus" to="/add-instance">{{ t('nav.addInstance') }}</v-btn>
        <v-btn variant="tonal" prepend-icon="mdi-file-import-outline" to="/add-instance?tab=local">{{
          t('home.importModpack')
        }}</v-btn>
        <v-btn variant="text" prepend-icon="mdi-refresh" :loading="refreshing" @click="loadInstances">{{
          t('common.refresh')
        }}</v-btn>
      </div>
    </div>

    <div v-else-if="filteredInstances.length === 0" class="text-center py-12">
      <v-avatar size="64" color="surface-container-high" class="mb-3">
        <v-icon size="32" color="on-surface-variant">mdi-magnify-close</v-icon>
      </v-avatar>
      <div class="text-body-large font-weight-medium">{{ t('instanceManager.noMatchTitle') }}</div>
      <div class="text-body-medium text-on-surface-variant">{{ t('instanceManager.noMatchHint') }}</div>
      <v-btn variant="tonal" color="primary" class="mt-4" @click="clearSearch">{{
        t('instanceManager.clearSearch')
      }}</v-btn>
    </div>

    <div v-else-if="viewMode === 'grid'" class="catalog-grid instances">
      <InstanceCard
        v-for="instance in filteredInstances"
        :key="instance.name"
        :instance="instance"
        :query="detailQuery"
        :launching="activeInstance === instance.name"
        :launch-disabled="launchBusy && activeInstance !== instance.name"
        @launch="launchInstance"
        @open-folder="openInstanceFolder"
        @open="openInstanceDetail"
        @export-diagnostics="exportDiagnostics"
        @export-modpack="openExportDialog"
        @rename="openRenameDialog"
        @delete="openDeleteDialog"
      />
    </div>

    <v-card v-else color="surface-container" variant="flat">
      <ul class="instance-list">
        <li v-for="instance in filteredInstances" :key="instance.name" class="instance-row">
          <InstanceLink :instance="instance" :size="40" :query="detailQuery">
            {{ instanceMeta(instance) }}
            <span class="ml-2 d-inline-flex align-center">
              <v-icon size="12" class="mr-1">mdi-clock-outline</v-icon>
              {{ formatLastPlayed(instance.lastPlayed) }}
            </span>
          </InstanceLink>

          <v-btn
            variant="tonal"
            color="primary"
            size="small"
            :disabled="launchBusy || isWaiting(instance.name)"
            :aria-label="`${buttonLabel(instance.name, activeInstance === instance.name)} ${instance.name}`"
            @click="launchInstance(instance)"
          >
            <v-icon start size="16">{{ buttonIcon(instance.name, activeInstance === instance.name) }}</v-icon>
            {{ buttonLabel(instance.name, activeInstance === instance.name) }}
          </v-btn>
          <InstanceMenu
            :instance="instance"
            @open-folder="openInstanceFolder"
            @open="openInstanceDetail"
            @export-diagnostics="exportDiagnostics"
            @export-modpack="openExportDialog"
            @rename="openRenameDialog"
            @delete="openDeleteDialog"
          />
        </li>
      </ul>
    </v-card>

    <div v-if="instances.length > 0" role="status" class="text-center text-body-small text-on-surface-variant mt-4">
      {{
        filteredInstances.length === instances.length
          ? t('instanceManager.totalInstances', { count: instances.length }, instances.length)
          : t('instanceManager.filteredInstances', { count: filteredInstances.length, total: instances.length })
      }}
    </div>

    <v-dialog v-model="renameDialog" max-width="360">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-title-large font-weight-bold mb-4">{{ t('instanceManager.renameTitle') }}</div>
          <v-text-field
            v-model="renameInstanceName"
            :label="t('instanceManager.newName')"
            autofocus
            density="comfortable"
            variant="outlined"
            hide-details
          />
        </v-card-text>
        <v-card-actions class="pa-4 pt-0">
          <v-spacer />
          <v-btn variant="text" @click="renameDialog = false">{{ t('common.cancel') }}</v-btn>
          <v-btn color="primary" @click="renameInstance">{{ t('common.confirm') }}</v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>

    <v-dialog v-model="deleteDialog" max-width="380">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-title-large font-weight-bold mb-2">{{ t('instanceManager.deleteTitle') }}</div>
          <div class="text-body-medium text-on-surface-variant mb-4">
            {{ t('instanceManager.deleteConfirmPrefix') }}
            <strong class="text-on-surface">{{ currentInstance?.name }}</strong>
            {{ t('instanceManager.deleteConfirmSuffix') }}
          </div>
          <div class="text-body-medium text-error mb-2">{{ t('instanceManager.deleteWarning') }}</div>
          <div class="text-body-medium mb-4" role="status">
            <v-progress-linear v-if="loadingDeletionInfo" indeterminate />
            <template v-else-if="deletionInfo">
              {{
                t('instanceManager.deleteSummary', {
                  worlds: deletionInfo.worlds,
                  backups: deletionInfo.backups,
                  size: formatFileSize(deletionInfo.bytes),
                })
              }}
            </template>
            <template v-else>{{ t('instanceManager.deleteSummaryFailed') }}</template>
          </div>
          <v-text-field
            v-model="deleteConfirmName"
            :label="t('instanceManager.deleteNameLabel')"
            :placeholder="t('instanceManager.deleteNamePlaceholder')"
            density="comfortable"
            variant="outlined"
            hide-details
            autofocus
          />
        </v-card-text>
        <v-card-actions class="pa-4 pt-0">
          <v-spacer />
          <v-btn variant="text" @click="deleteDialog = false">{{ t('common.cancel') }}</v-btn>
          <v-btn color="error" :disabled="!deleteConfirmed" @click="deleteInstance">
            {{ t('instanceManager.delete') }}
          </v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>

    <ExportModpackDialog v-model="exportDialog" :instance="exportInstance" />
  </v-container>
</template>

<style scoped>
.instance-toolbar {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 190px 88px 40px auto;
  gap: 10px;
  margin-block-end: 16px;
  align-items: center;
}

.instances {
  --item-width: 280px;
}

.instance-list {
  margin: 0;
  padding: 4px 16px;
  list-style: none;
}
.instance-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-block: 12px;
}
.instance-row + .instance-row {
  border-block-start: 1px solid var(--app-line);
}

@container workspace (width < 720px) {
  .instance-toolbar {
    grid-template-columns: minmax(0, 1fr) 88px 40px auto;
  }

  .instance-toolbar > :first-child {
    grid-column: 1 / -1;
  }
}

@container workspace (width < 540px) {
  .instance-toolbar {
    gap: 8px;
  }
  .instance-toolbar :deep(.v-select .v-field__prepend-inner) {
    display: none;
  }
}
</style>
