<script setup lang="ts">
import { ref, onMounted, computed, onUnmounted, watch, nextTick } from 'vue';
import { useRouter } from 'vue-router';
import { useGameLaunch } from '../composables/useGameLaunch';
import { useLaunchButton } from '../composables/useLaunchButton';
import { useI18n } from 'vue-i18n';
import VersionFilter from '@/components/VersionFilter.vue';
import BlockIcon from '@/components/BlockIcon.vue';
import { useDownloadStore } from '@/stores/downloadStore';
import { useSettingsStore } from '@/stores/settings';
import { useNotificationStore } from '@/stores/notificationStore';
import { versionApi } from '@/services';
import type { MinecraftVersion } from '@/types/events';
import { useVersionManager } from '@/composables/useVersionManager';
import { logError } from '@/utils/logger';
import { sortVersionsByReleaseTime } from '@/utils/format';

const downloadStore = useDownloadStore();
const router = useRouter();
const {
  launchInstance,
  activeInstance,
  loading: launchBusy,
} = useGameLaunch((name) => void router.push({ path: '/settings', query: { section: 'auth', resume: name } }));
const { isWaiting, buttonLabel } = useLaunchButton();
const settingsStore = useSettingsStore();
const notificationStore = useNotificationStore();
const { installedVersions, loadGameDir, initListeners } = useVersionManager();
const { t } = useI18n();

const allVersions = ref<MinecraftVersion[]>([]);
const refreshing = ref(false);
const loading = ref(false);
const loadError = ref(false);
const searchQuery = ref<string | null>('');
const versionType = ref('release');
const sortOrder = ref('newest');
const batchSize = 24;
const displayedCount = ref(batchSize);
const sentinelRef = ref<HTMLElement | null>(null);
let observer: IntersectionObserver | null = null;

const formatDateTime = (value: string) => {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return t('download.unknownReleaseDate');
  return date.toLocaleDateString();
};

const getVersionTypeName = (type: string) => {
  switch (type) {
    case 'release':
      return t('download.typeRelease');
    case 'snapshot':
      return t('download.typeSnapshot');
    case 'old_alpha':
      return 'Alpha';
    case 'old_beta':
      return 'Beta';
    default:
      return t('common.unknown');
  }
};

const isDownloading = computed(() => downloadStore.isDownloading);
const positions = computed(() => new Map(downloadStore.queue.map((job, index) => [job.version, index + 1])));
const busy = computed(() => isDownloading.value || !!downloadStore.downloadError || positions.value.size > 0);
watch(
  () => downloadStore.selectedVersion,
  (_, previous) => {
    if (previous) void loadGameDir();
  },
);
const installedSet = computed(() => new Set(installedVersions.value));

function isInstalled(versionId: string) {
  return installedSet.value.has(versionId);
}

async function fetchVersions(refresh = false) {
  if (refreshing.value) return;
  refreshing.value = true;
  const isRefresh = allVersions.value.length > 0;
  try {
    if (!isRefresh) loading.value = true;
    const result = await versionApi.getVersions(refresh);
    if (result?.versions) {
      allVersions.value = result.versions;
    } else {
      allVersions.value = [];
    }
    loadError.value = false;
  } catch (err) {
    logError('Failed to fetch version list', err, 'DownloadView');
    notificationStore.error(t('download.fetchFailed'), t('download.fetchFailedHint'));
    loadError.value = true;
  } finally {
    loading.value = false;
    refreshing.value = false;
  }
}

async function startDownload(versionId: string) {
  await downloadStore.startDownload(versionId, settingsStore.downloadMirror);
}

const filteredVersions = computed(() => {
  const query = searchQuery.value?.trim().toLowerCase();
  const filtered = allVersions.value.filter((version) => {
    const matchesSearch = !query || version.id.toLowerCase().includes(query);
    const matchesType = versionType.value === 'all' || version.type === versionType.value;
    return matchesSearch && matchesType;
  });

  if (sortOrder.value === 'newest' || sortOrder.value === 'oldest') {
    return sortVersionsByReleaseTime(filtered, sortOrder.value);
  }

  return filtered;
});

const displayedVersions = computed(() => {
  return filteredVersions.value.slice(0, displayedCount.value);
});

const hasMore = computed(() => displayedCount.value < filteredVersions.value.length);

function loadMore() {
  if (hasMore.value) {
    displayedCount.value += batchSize;
  }
}

function setupObserver() {
  if (observer) observer.disconnect();
  observer = new IntersectionObserver(
    (entries) => {
      if (entries[0]?.isIntersecting && hasMore.value) {
        loadMore();
      }
    },
    { rootMargin: '200px' },
  );
  if (sentinelRef.value) {
    observer.observe(sentinelRef.value);
  }
}

watch([searchQuery, versionType, sortOrder], () => {
  displayedCount.value = batchSize;
  nextTick(() => setupObserver());
});

onMounted(async () => {
  await Promise.all([settingsStore.loadSettings(), fetchVersions(), loadGameDir(), initListeners()]);
  nextTick(() => setupObserver());
});

onUnmounted(() => {
  if (observer) {
    observer.disconnect();
    observer = null;
  }
});
</script>

<template>
  <div>
    <div class="version-toolbar">
      <v-text-field
        v-model="searchQuery"
        :placeholder="t('download.searchLabel')"
        :aria-label="t('download.searchLabel')"
        prepend-inner-icon="mdi-magnify"
        hide-details
        clearable
      />
      <VersionFilter v-model="versionType" />
      <v-select
        v-model="sortOrder"
        :aria-label="t('download.sortLabel')"
        :items="[
          { title: t('download.sortNewest'), value: 'newest' },
          { title: t('download.sortOldest'), value: 'oldest' },
        ]"
        prepend-inner-icon="mdi-sort"
        hide-details
      />
      <v-btn
        icon
        variant="text"
        class="toolbar-refresh"
        :aria-label="t('download.reloadList')"
        :loading="refreshing"
        @click="fetchVersions(true)"
        ><v-icon size="20">mdi-refresh</v-icon
        ><v-tooltip activator="parent" location="bottom">{{ t('download.reloadList') }}</v-tooltip></v-btn
      >
    </div>
    <div v-if="loading" class="catalog-grid versions">
      <v-skeleton-loader v-for="i in 12" :key="i" type="list-item-avatar-two-line" />
    </div>

    <div v-else-if="loadError" class="text-center py-12">
      <v-avatar size="80" color="surface-container-high" class="mb-4">
        <v-icon size="40" color="on-surface-variant">mdi-cloud-off-outline</v-icon>
      </v-avatar>
      <div class="text-body-large font-weight-medium">{{ t('download.fetchFailed') }}</div>
      <div class="text-body-medium text-on-surface-variant mb-4">{{ t('download.fetchFailedHint') }}</div>
      <v-btn variant="tonal" color="primary" prepend-icon="mdi-refresh" @click="fetchVersions(true)">
        {{ t('download.reload') }}
      </v-btn>
    </div>

    <div v-else-if="displayedVersions.length === 0" class="text-center py-12">
      <v-avatar size="80" color="surface-container-high" class="mb-4">
        <v-icon size="40" color="on-surface-variant">mdi-magnify-close</v-icon>
      </v-avatar>
      <div class="text-body-large font-weight-medium">{{ t('download.emptyTitle') }}</div>
      <div class="text-body-medium text-on-surface-variant">{{ t('download.emptyHint') }}</div>
    </div>

    <template v-else>
      <div class="catalog-grid versions">
        <v-card
          v-for="item in displayedVersions"
          :key="item.id"
          variant="flat"
          color="surface-container"
          class="version-card"
        >
          <BlockIcon :type="item.type" class="version-icon" />
          <div class="version-info">
            <div class="version-title">
              <strong>{{ item.id }}</strong>
              <span class="version-type">{{ getVersionTypeName(item.type) }}</span>
            </div>
            <time class="text-body-small" :datetime="item.releaseTime">{{ formatDateTime(item.releaseTime) }}</time>
          </div>
          <template v-if="downloadStore.selectedVersion === item.id">
            <span v-if="downloadStore.downloadError" class="text-error text-body-medium">{{
              t('downloadStatus.failed')
            }}</span>
            <template v-else>
              <span class="text-primary text-body-medium num-mono">{{
                downloadStore.percentage === null
                  ? t('downloadStatus.preparing')
                  : downloadStore.percentage.toFixed(1) + '%'
              }}</span>
              <v-btn
                icon="mdi-close"
                variant="text"
                size="small"
                :disabled="downloadStore.cancelling"
                :aria-label="t('downloadStatus.cancelDownload') + ' ' + item.id"
                @click="downloadStore.cancelDownload"
              />
              <v-progress-linear
                absolute
                location="bottom"
                color="primary"
                height="3"
                :model-value="downloadStore.percentage ?? 0"
                :indeterminate="downloadStore.percentage === null"
                aria-hidden="true"
              />
            </template>
          </template>
          <v-btn
            v-else-if="positions.has(item.id)"
            size="small"
            variant="text"
            append-icon="mdi-close"
            :aria-label="t('downloadStatus.removeQueued') + ' ' + item.id"
            @click="downloadStore.removeQueued(item.id)"
            >{{ t('downloadStatus.queued', { n: positions.get(item.id) }) }}</v-btn
          >
          <template v-else-if="isInstalled(item.id)">
            <v-btn
              size="small"
              variant="text"
              color="success"
              :to="{ name: 'instance-detail', params: { name: item.id } }"
            >
              <v-icon size="16">mdi-check-circle-outline</v-icon>
              {{ t('home.details') }}
            </v-btn>
            <v-btn
              color="primary"
              variant="tonal"
              size="small"
              :disabled="launchBusy || isWaiting(item.id)"
              @click="launchInstance(item.id)"
              >{{ buttonLabel(item.id, activeInstance === item.id, 'home.launch') }}</v-btn
            >
          </template>
          <v-btn
            v-else
            variant="tonal"
            color="primary"
            size="small"
            :prepend-icon="busy ? 'mdi-playlist-plus' : 'mdi-download-outline'"
            :aria-label="`${t(busy ? 'downloadStatus.enqueue' : 'download.download')} ${item.id}`"
            @click="startDownload(item.id)"
          >
            {{ t(busy ? 'downloadStatus.enqueue' : 'download.download') }}
          </v-btn>
        </v-card>
      </div>
      <div ref="sentinelRef" class="infinite-scroll-sentinel" />

      <div class="text-center text-body-small text-on-surface-variant mt-3">
        {{
          hasMore
            ? t('download.shownCount', { shown: displayedVersions.length, total: filteredVersions.length })
            : t('download.totalCount', { total: filteredVersions.length }, filteredVersions.length)
        }}
      </div>
    </template>
  </div>
</template>

<style scoped>
.version-toolbar {
  display: grid;
  grid-template-columns: minmax(0, 1fr) max-content 184px 40px;
  align-items: center;
  gap: 10px;
  position: sticky;
  inset-block-start: 0;
  z-index: 2;
  background: rgb(var(--v-theme-background));
  padding-block: 12px 16px;
  margin-block-start: -12px;
}

.versions {
  --item-width: 348px;
}

.version-card {
  display: flex;
  gap: 12px;
  align-items: center;
  padding: 15px 16px;
  flex-wrap: wrap;
}

.version-icon {
  width: 36px;
}

.version-info {
  flex: 1 1 90px;
  min-width: 0;
}

.version-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px 8px;
  overflow-wrap: anywhere;
  font-size: var(--app-size-title);
  line-height: 1.5rem;
}

.version-title strong {
  font-weight: 600;
}

.version-card .v-btn {
  min-height: 32px;
}

.version-type {
  flex: none;
  font-size: var(--app-size-caption);
  line-height: 1rem;
  font-weight: 500;
  padding: 2px 6px;
  color: rgb(var(--v-theme-on-surface-variant));
  background: rgb(var(--v-theme-surface-container-high));
  border-radius: 8px;
}

time {
  display: block;
  color: var(--app-muted);
}

.installed {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: var(--app-size-body);
  font-weight: 500;
  color: rgb(var(--v-theme-success));
}

@container workspace (width < 720px) {
  .version-toolbar {
    grid-template-columns: minmax(0, 1fr) 184px 40px;
  }

  .version-toolbar > :first-child {
    grid-column: 1 / -1;
  }
}

@container workspace (width < 520px) {
  .version-toolbar {
    grid-template-columns: minmax(0, 1fr) 154px 40px;
    gap: 6px;
  }

  .version-toolbar :deep(.v-field__prepend-inner:has(.mdi-sort)) {
    display: none;
  }

  .version-toolbar :deep(.segmented-control .v-btn) {
    padding-inline: 5px;
  }
}

@media (height < 410px) {
  .version-toolbar {
    position: static;
  }
}

.infinite-scroll-sentinel {
  height: 1px;
  width: 100%;
}
</style>
