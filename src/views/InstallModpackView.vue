<template>
  <v-container fluid class="page-container pa-4">
    <v-card variant="flat" color="surface-container">
      <v-card-title class="d-flex align-center pa-4">
        <v-btn variant="text" icon="mdi-arrow-left" :disabled="installing" @click="goBack" class="mr-2" />
        <div class="flex-grow-1">
          <div class="d-flex align-center">
            <span class="text-title-large">{{ title }}</span>
            <v-chip v-if="manualDownloads.length" color="warning" variant="tonal" size="small" class="ml-2">{{
              t('installModpack.pending')
            }}</v-chip>
            <v-chip v-else-if="installing" color="primary" variant="tonal" size="small" class="ml-2">
              {{ t('installModpack.installing') }}
            </v-chip>
          </div>
          <div class="text-body-small text-on-surface-variant">
            <template v-if="isLocal">{{ t('localModpack.title') }}</template>
            <template v-else>{{ sourceLabel }} · {{ projectId }}</template>
          </div>
        </div>
      </v-card-title>

      <v-divider />

      <v-card-text class="pa-4">
        <v-expand-transition>
          <v-card v-if="installing" color="surface-container-high" class="mb-4" variant="flat">
            <v-card-text class="pa-4">
              <div class="d-flex align-center justify-space-between mb-2">
                <div class="d-flex align-center flex-grow-1 overflow-hidden">
                  <v-progress-circular
                    v-if="installProgress.indeterminate"
                    indeterminate
                    size="18"
                    width="2"
                    color="primary"
                    class="mr-2 flex-shrink-0"
                  />
                  <v-icon v-else size="18" color="primary" class="mr-2 flex-shrink-0">mdi-download</v-icon>
                  <span class="text-body-medium text-truncate">{{ installProgress.message }}</span>
                </div>
                <span
                  v-if="!validatingFiles && !completingFiles && !manualDownloads.length"
                  class="text-body-medium font-weight-medium text-primary num-mono ml-4"
                >
                  {{ installProgress.progress }}%
                </span>
              </div>
              <v-progress-linear
                v-if="!manualDownloads.length"
                :model-value="installProgress.progress"
                :indeterminate="installProgress.indeterminate"
                height="6"
                rounded
                color="primary"
                bg-color="surface-container"
              />

              <ManualDownloads
                v-if="manualDownloads.length"
                class="mt-3"
                :name="effectiveInstanceName"
                :files="manualDownloads"
                :game-dir="installGameDir"
                @checked="onManualChecked"
              />

              <div v-if="validatingFiles" class="d-flex align-center mt-3 text-body-small text-on-surface-variant">
                <v-progress-circular indeterminate size="14" width="2" class="mr-2" />
                {{ t('installModpack.validating') }}
              </div>

              <template v-else-if="postInstallChecked && missingFileCount > 0">
                <v-alert v-if="!completionError" type="info" variant="tonal" density="comfortable" class="mt-3">
                  <template #title>{{ t('installModpack.completingTitle') }}</template>
                  {{ t('installModpack.completingHint', { count: missingFileCount }, missingFileCount) }}
                </v-alert>
                <v-alert v-else type="warning" variant="tonal" density="comfortable" class="mt-3">
                  <template #title>{{ t('installModpack.completingFailedTitle') }}</template>
                  {{ t('installModpack.completingFailedHint', { count: missingFileCount }, missingFileCount) }}
                </v-alert>

                <div v-if="completingFiles" class="mt-3">
                  <div class="d-flex justify-space-between text-body-small text-on-surface-variant num-mono">
                    <span v-if="versionDownload">
                      {{ formatBytes(versionDownload.bytes_downloaded) }} /
                      {{ formatBytes(versionDownload.total_bytes) }}
                    </span>
                    <span v-else>{{ t('installModpack.preparingCompletion') }}</span>
                    <span v-if="versionDownload">
                      {{ formatSpeed(versionDownload.speed * 1024) }} · {{ versionDownload.percent }}%
                    </span>
                  </div>
                  <v-progress-linear
                    :model-value="versionDownload?.percent ?? 0"
                    :indeterminate="!versionDownload"
                    height="4"
                    rounded
                    color="primary"
                    bg-color="surface-container"
                    class="mt-1"
                  />
                </div>
                <div v-if="completionError" class="text-body-small text-error mt-2">{{ completionError }}</div>
              </template>

              <template v-else-if="filesStage">
                <div class="d-flex flex-wrap align-center ga-2 mt-3">
                  <v-chip size="x-small" color="primary" variant="tonal" prepend-icon="mdi-download">
                    {{ t('installModpack.downloadingCount', { count: activeFiles.length }) }}
                  </v-chip>
                  <v-chip v-if="queuedFileCount > 0" size="x-small" variant="tonal">
                    {{ t('installModpack.queuedCount', { count: queuedFileCount }) }}
                  </v-chip>
                  <v-chip v-if="fileProgress" size="x-small" color="success" variant="tonal">
                    {{
                      t('installModpack.completedCount', {
                        completed: fileProgress.completed_files,
                        total: fileProgress.total_files,
                      })
                    }}
                  </v-chip>
                  <v-spacer />
                  <span
                    v-if="fileProgress && fileProgress.speed > 0"
                    class="text-body-small text-on-surface-variant num-mono"
                  >
                    {{ formatSpeed(fileProgress.speed) }}
                  </span>
                </div>

                <div
                  v-if="fileProgress && fileProgress.total_bytes > 0"
                  class="d-flex justify-space-between text-body-small text-on-surface-variant num-mono mt-1"
                >
                  <span>
                    {{ formatBytes(fileProgress.downloaded_bytes) }} /
                    {{ formatBytes(fileProgress.total_bytes) }}
                  </span>
                  <span v-if="etaText">{{ etaText }}</span>
                </div>

                <div class="file-list mt-2">
                  <transition-group name="file-row" tag="div">
                    <div v-for="file in activeFiles" :key="file.path" class="file-row">
                      <div class="d-flex align-center ga-2">
                        <v-icon size="15" class="text-on-surface-variant flex-shrink-0">
                          mdi-file-download-outline
                        </v-icon>
                        <span class="file-name text-body-small" :title="file.path">{{ baseName(file.path) }}</span>
                        <v-spacer />
                        <span class="text-body-small text-on-surface-variant num-mono flex-shrink-0">
                          {{ fileSizeLabel(file) }}
                        </span>
                      </div>
                      <div v-if="dirName(file.path)" class="file-dir text-body-small text-on-surface-variant">
                        {{ dirName(file.path) }}
                      </div>
                      <v-progress-linear
                        class="mt-1"
                        :model-value="filePercent(file)"
                        :indeterminate="file.total === 0"
                        height="3"
                        rounded
                        color="primary"
                        bg-color="surface-container"
                      />
                    </div>
                  </transition-group>

                  <div
                    v-if="activeFiles.length === 0"
                    class="text-body-small text-on-surface-variant d-flex align-center pa-2"
                  >
                    <v-progress-circular indeterminate size="14" width="2" class="mr-2" />
                    {{ t('installModpack.schedulingNext') }}
                  </div>
                </div>
              </template>

              <!-- 核心文件与模组并行下载，所以这里不能是 else-if：两段同时进行时要一起显示 -->
              <div v-if="gameStage && versionDownload" class="mt-3">
                <div class="d-flex justify-space-between text-body-small text-on-surface-variant num-mono">
                  <span>
                    {{ formatBytes(versionDownload.bytes_downloaded) }} /
                    {{ formatBytes(versionDownload.total_bytes) }}
                  </span>
                  <span>{{ formatSpeed(versionDownload.speed * 1024) }} · {{ versionDownload.percent }}%</span>
                </div>
                <v-progress-linear
                  :model-value="versionDownload.percent"
                  height="4"
                  rounded
                  color="primary"
                  bg-color="surface-container"
                  class="mt-1"
                />
                <div v-if="versionDownloadDone" class="text-body-small text-on-surface-variant mt-2">
                  {{ t('installModpack.gameReady') }}
                </div>
              </div>

              <div v-if="!validatingFiles" class="d-flex justify-end ga-2 mt-3">
                <template v-if="postInstallChecked && missingFileCount > 0">
                  <v-btn
                    v-if="completingFiles"
                    variant="text"
                    color="error"
                    size="small"
                    :loading="cancelling"
                    :disabled="cancelling"
                    @click="stopCompletion"
                  >
                    <v-icon start size="16">mdi-close</v-icon>
                    {{ t('installModpack.stopCompletion') }}
                  </v-btn>
                  <template v-else-if="completionError">
                    <v-btn variant="text" @click="finishLater">{{ t('installModpack.finishLater') }}</v-btn>
                    <v-btn color="primary" variant="flat" @click="completeMissingFiles">
                      {{ t('installModpack.retryCompletion') }}
                    </v-btn>
                  </template>
                </template>
                <v-btn v-else-if="manualDownloads.length" variant="text" @click="finishLater">{{
                  t('installModpack.finishLater')
                }}</v-btn>
                <v-btn
                  v-else
                  variant="text"
                  color="error"
                  size="small"
                  :loading="cancelling"
                  :disabled="cancelling"
                  @click="cancelInstall"
                >
                  <v-icon start size="16">mdi-close</v-icon>
                  {{ t('installModpack.cancel') }}
                </v-btn>
              </div>
            </v-card-text>
          </v-card>
        </v-expand-transition>

        <template v-if="loadingVersions">
          <v-skeleton-loader type="text" class="mb-4" />
          <v-row>
            <v-col cols="12" md="6">
              <v-skeleton-loader type="text" />
            </v-col>
            <v-col cols="12" md="6">
              <v-skeleton-loader type="text" />
            </v-col>
          </v-row>
        </template>

        <template v-else-if="!installing && isLocal">
          <v-alert v-if="localError" type="error" variant="tonal" class="mb-4">
            <template #title>{{ t('localModpack.readFailed') }}</template>
            {{ localError }}
            <div class="text-body-small mt-1">{{ t('localModpack.readFailedHint') }}</div>
            <v-btn size="small" variant="text" @click="loadLocalPreview">{{ t('common.retry') }}</v-btn>
          </v-alert>

          <template v-else-if="localPreview">
            <div class="config-section mb-4">
              <div class="text-title-small text-on-surface-variant mb-3">
                <v-icon size="18" class="mr-1">mdi-package-variant-closed</v-icon>
                {{ t('localModpack.contentSection') }}
              </div>

              <v-row density="compact">
                <v-col cols="6" sm="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('localModpack.minecraftVersion') }}</div>
                  <div class="text-body-medium">{{ localPreview.minecraft }}</div>
                </v-col>
                <v-col cols="6" sm="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('localModpack.loaderLabel') }}</div>
                  <div class="text-body-medium">{{ localLoaderLabel }}</div>
                </v-col>
                <v-col cols="6" sm="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('localModpack.fileCount') }}</div>
                  <div class="text-body-medium">{{ localPreview.fileCount }}</div>
                </v-col>
                <v-col cols="6" sm="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('localModpack.totalSize') }}</div>
                  <div class="text-body-medium">{{ formatBytes(localPreview.totalSize) }}</div>
                </v-col>
              </v-row>
            </div>

            <div class="config-section mb-4">
              <div class="text-title-small text-on-surface-variant mb-3">
                <v-icon size="18" class="mr-1">mdi-rename</v-icon>
                {{ t('localModpack.instanceSection') }}
              </div>

              <v-text-field
                v-model="instanceName"
                :label="t('localModpack.instanceNameLabel')"
                :placeholder="effectiveInstanceName"
                density="comfortable"
                variant="outlined"
                :error-messages="instanceNameError || undefined"
                :loading="checkingInstanceName"
                hide-details="auto"
                counter="64"
                maxlength="64"
              >
                <template #prepend-inner>
                  <v-icon size="18" color="on-surface-variant">mdi-rename</v-icon>
                </template>
                <template #append-inner>
                  <v-fade-transition>
                    <v-icon
                      v-if="instanceName && !instanceNameError && !checkingInstanceName"
                      size="18"
                      color="success"
                    >
                      mdi-check-circle
                    </v-icon>
                  </v-fade-transition>
                </template>
              </v-text-field>

              <div class="text-body-small text-on-surface-variant mt-2">{{ t('localModpack.instanceNameHint') }}</div>
            </div>
          </template>
        </template>

        <template v-else-if="!installing">
          <v-alert v-if="versionsFailed" type="error" variant="tonal" class="mb-4">
            {{ t('installModpack.loadFailedHint') }}
            <v-btn size="small" variant="text" @click="loadVersions">{{ t('common.retry') }}</v-btn>
          </v-alert>
          <v-alert v-else-if="modpackVersions.length === 0" type="warning" variant="tonal" class="mb-4">
            <template #title>{{ t('installModpack.noVersionsTitle') }}</template>
            {{ t('installModpack.noVersionsHint') }}
          </v-alert>

          <template v-else>
            <v-alert v-if="filterMismatch" type="warning" variant="tonal" class="mb-4" data-testid="filter-mismatch">
              {{
                t('installModpack.filterMismatch', {
                  filters: [requestedGame, requestedLoader].filter(Boolean).join(' · '),
                })
              }}
            </v-alert>
            <div class="config-section mb-4">
              <div class="text-title-small text-on-surface-variant mb-3">
                <v-icon size="18" class="mr-1">mdi-tune</v-icon>
                {{ t('installModpack.versionConfig') }}
              </div>

              <v-row density="compact">
                <v-col cols="6" sm="4" md="3">
                  <v-select
                    v-model="selectedLoader"
                    :items="
                      loaderOptions.map((value) => ({
                        value,
                        title: value === 'unlisted' ? t('installModpack.unlisted') : value,
                      }))
                    "
                    :label="t('installModpack.loaderLabel')"
                    density="comfortable"
                    variant="outlined"
                    hide-details
                    @update:model-value="onLoaderChange"
                  >
                    <template #prepend-inner>
                      <v-icon size="18" color="on-surface-variant">mdi-puzzle</v-icon>
                    </template>
                  </v-select>
                </v-col>

                <v-col cols="6" sm="4" md="3">
                  <v-select
                    v-model="selectedGameVersion"
                    :items="filteredGameVersions"
                    :label="t('installModpack.gameVersionLabel')"
                    density="comfortable"
                    variant="outlined"
                    :disabled="!selectedLoader"
                    clearable
                    hide-details
                    @update:model-value="onGameVersionChange"
                  >
                    <template #prepend-inner>
                      <v-icon size="18" color="on-surface-variant">mdi-minecraft</v-icon>
                    </template>
                  </v-select>
                </v-col>

                <v-col cols="12" sm="4" md="6">
                  <v-select
                    v-model="selectedVersionId"
                    :items="filteredModpackVersions"
                    item-title="displayName"
                    item-value="id"
                    :label="t('installModpack.modpackVersionLabel')"
                    density="comfortable"
                    variant="outlined"
                    :disabled="!selectedLoader"
                    hide-details
                  >
                    <template #prepend-inner>
                      <v-icon size="18" color="on-surface-variant">mdi-package-variant</v-icon>
                    </template>
                    <template #item="{ item, props }">
                      <v-list-item v-bind="props">
                        <template #subtitle>
                          <span class="text-body-small">
                            {{ item.game_versions?.slice(0, 3).join(', ') }}
                            {{ item.game_versions?.length > 3 ? '...' : '' }}
                          </span>
                        </template>
                      </v-list-item>
                    </template>
                  </v-select>
                </v-col>
              </v-row>
            </div>

            <div class="config-section mb-4">
              <div class="text-title-small text-on-surface-variant mb-3">
                <v-icon size="18" class="mr-1">mdi-folder-cog</v-icon>
                {{ t('installModpack.instanceConfig') }}
              </div>

              <v-text-field
                v-model="instanceName"
                :label="t('installModpack.instanceNameLabel')"
                :placeholder="title"
                density="comfortable"
                variant="outlined"
                :error-messages="instanceNameError || undefined"
                :loading="checkingInstanceName"
                hide-details="auto"
                counter="64"
                maxlength="64"
              >
                <template #prepend-inner>
                  <v-icon size="18" color="on-surface-variant">mdi-rename</v-icon>
                </template>
                <template #append-inner>
                  <v-fade-transition>
                    <v-icon
                      v-if="instanceName && !instanceNameError && !checkingInstanceName"
                      size="18"
                      color="success"
                    >
                      mdi-check-circle
                    </v-icon>
                  </v-fade-transition>
                </template>
              </v-text-field>

              <div class="text-body-small text-on-surface-variant mt-2">{{ t('installModpack.instanceNameHint') }}</div>
            </div>

            <v-expand-transition>
              <v-card v-if="selectedVersionInfo" color="surface-container-high" variant="flat" class="mb-4">
                <v-card-text class="pa-3">
                  <div class="d-flex align-center justify-space-between">
                    <div>
                      <div class="text-body-medium font-weight-medium">{{ selectedVersionInfo.name }}</div>
                      <div class="text-body-small text-on-surface-variant">
                        {{ t('installModpack.versionNumber', { version: selectedVersionInfo.version_number }) }}
                      </div>
                    </div>
                    <div class="d-flex ga-1">
                      <v-chip
                        v-for="loader in selectedVersionInfo.loaders.slice(0, 2)"
                        :key="loader"
                        size="x-small"
                        color="primary"
                        variant="tonal"
                      >
                        {{ loader }}
                      </v-chip>
                    </div>
                  </div>
                </v-card-text>
              </v-card>
            </v-expand-transition>
          </template>
        </template>

        <p v-if="!installing && (localPreview || selectedVersionInfo)" class="text-body-small text-on-surface-variant">
          {{ t('customInstall.coreHint') }}
        </p>
        <div class="d-flex justify-end ga-2 mt-4">
          <v-btn v-if="!installing" variant="text" @click="goBack">{{ t('installModpack.cancel') }}</v-btn>
          <v-btn
            v-if="!installing"
            color="primary"
            class="install-btn"
            :disabled="!canInstall"
            :loading="checkingInstanceName"
            @click="install"
          >
            <v-icon start>mdi-download</v-icon>
            {{ t('installModpack.install') }}
          </v-btn>
        </div>
      </v-card-text>
    </v-card>
  </v-container>
</template>

<script setup lang="ts">
/**
 * 在线整合包安装与本地导入共用此页面。
 * 实例创建后如有手动下载待办，需先复查文件，再进入安装后的版本校验与补齐流程。
 */
import { ref, onMounted, onUnmounted, computed, watch } from 'vue';
import { useRoute, useRouter, onBeforeRouteLeave } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useMultiEventSubscription } from '../composables/useEventSubscription';
import { useNotificationStore } from '../stores/notificationStore';
import { useSettingsStore } from '../stores/settings';
import { configApi, modpackApi, instanceApi, versionApi, curseforgeApi } from '../services';
import type { CfManualFile } from '../types/events';
import ManualDownloads from '../components/instance/ManualDownloads.vue';
import { logError } from '../utils/logger';
import {
  compareVersionDesc,
  formatBytesPerSecond,
  formatBytesProgress,
  getErrorMessage,
  getErrorCode,
} from '../utils/format';
import type {
  DownloadProgress,
  InstallProgressPayload,
  LocalModpackPreview,
  ModpackActiveFile,
  ModpackFilesProgress,
  ModrinthVersion,
} from '../types/events';

const route = useRoute();
const router = useRouter();
const notificationStore = useNotificationStore();
const settingsStore = useSettingsStore();
const { t } = useI18n();

/** 本地导入时 query 里带 file，在线安装时带 projectId + source */
const localFilePath = String(route.query.file || '');
const isLocal = computed(() => localFilePath.length > 0);
const projectId = String(route.query.projectId || '');
const title = String(route.query.title || '');
const isCurseforge = String(route.query.source || 'modrinth') === 'curseforge';
const sourceLabel = isCurseforge ? 'CurseForge' : 'Modrinth';

const loadingVersions = ref(false);
const versionsFailed = ref(false);
const requestedGame = String(route.query.gameVersion || '');
const requestedLoader = String(route.query.loader || '').toLowerCase();
const filterMismatch = ref(false);
const modpackVersions = ref<ModrinthVersion[]>([]);
const localPreview = ref<LocalModpackPreview | null>(null);
const localError = ref('');
const selectedVersionId = ref<string | null>(null);
const selectedLoader = ref<string | null>(null);
const selectedGameVersion = ref<string | null>(null);
const instanceName = ref<string>('');
const installing = ref(false);
const cancelling = ref(false);
const installProgress = ref<InstallProgressPayload>({
  progress: 0,
  message: '',
  indeterminate: false,
});
const fileProgress = ref<ModpackFilesProgress | null>(null);
let operationId = crypto.randomUUID();
const versionDownload = ref<DownloadProgress | null>(null);
const versionDownloadDone = ref(false);
const validatingFiles = ref(false);
const postInstallChecked = ref(false);
const missingFileCount = ref(0);
const completingFiles = ref(false);
const completionError = ref<string | null>(null);
const awaitingPostInstall = ref(false);
/** 已写入实例元数据的手动下载待办，用户稍后仍可在实例详情页复查。 */
const manualDownloads = ref<CfManualFile[]>([]);

const instanceNameError = ref<string | null>(null);
const checkingInstanceName = ref(false);

let instanceNameCheckTimeout: ReturnType<typeof setTimeout> | null = null;

const activeFiles = computed(() => fileProgress.value?.files ?? []);
// 核心与清单文件并行下载，两个视图共享阶段区间，但分别消费各自的进度事件。
const filesStage = computed(
  () => installing.value && installProgress.value.progress >= 55 && installProgress.value.progress < 90,
);
const gameStage = computed(
  () => installing.value && installProgress.value.progress >= 55 && installProgress.value.progress < 90,
);
const queuedFileCount = computed(() => {
  const progress = fileProgress.value;
  if (!progress) return 0;
  return Math.max(0, progress.total_files - progress.completed_files - progress.files.length);
});
const etaText = computed(() => {
  const progress = fileProgress.value;
  if (!progress || progress.speed <= 0 || progress.total_bytes <= progress.downloaded_bytes) return '';

  const seconds = Math.ceil((progress.total_bytes - progress.downloaded_bytes) / progress.speed);
  if (!Number.isFinite(seconds) || seconds <= 0) return '';
  if (seconds >= 3600) {
    return t('installModpack.remainingHm', {
      hours: Math.floor(seconds / 3600),
      minutes: Math.floor((seconds % 3600) / 60),
    });
  }
  if (seconds >= 60) {
    return t('installModpack.remainingMs', { minutes: Math.floor(seconds / 60), seconds: seconds % 60 });
  }
  return t('installModpack.remainingS', { seconds });
});

const installSubscriptions = useMultiEventSubscription();
installSubscriptions.add<InstallProgressPayload>('modpack-install-progress', (event) => {
  // 后端安装完成后仍有文件复查和补齐步骤，先为这些步骤保留最后一段进度。
  installProgress.value = { ...event.payload, progress: Math.min(95, event.payload.progress) };
});
installSubscriptions.add<ModpackFilesProgress>('modpack-file-progress', (event) => {
  fileProgress.value = event.payload;
});
installSubscriptions.add<DownloadProgress>('download-progress', (event) => {
  if (event.payload.owner !== 'pack' || event.payload.operation_id !== operationId) return;
  versionDownload.value = event.payload;
  if (event.payload.status === 'completed') {
    versionDownloadDone.value = true;
  }
});

const selectedVersionInfo = computed(() => {
  if (!selectedVersionId.value) return null;
  return modpackVersions.value.find((v) => v.id === selectedVersionId.value) || null;
});

const effectiveInstanceName = computed(() => {
  return instanceName.value.trim() || localPreview.value?.suggestedInstanceName || title;
});

/** 没填实例名时用来校验/预览的默认名：本地包优先用清单里名字的净化结果 */
const fallbackInstanceName = computed(() => localPreview.value?.suggestedInstanceName || title);

const localLoaderLabel = computed(() => {
  const loader = localPreview.value?.loader;
  if (!loader) return t('localModpack.vanilla');
  const version = localPreview.value?.loaderVersion;
  return version ? `${loader} ${version}` : loader;
});

watch(instanceName, (newName) => {
  if (instanceNameCheckTimeout) {
    clearTimeout(instanceNameCheckTimeout);
  }

  instanceNameError.value = null;

  const nameToCheck = newName.trim() || fallbackInstanceName.value;
  if (!nameToCheck) return;

  instanceNameCheckTimeout = setTimeout(async () => {
    await checkInstanceName(nameToCheck);
  }, 300);
});

// 仅最近一次异步校验可以更新错误提示和安装按钮的禁用状态。
let instanceNameCheckSeq = 0;

async function checkInstanceName(name: string) {
  if (!name) return;

  checkingInstanceName.value = true;
  const seq = ++instanceNameCheckSeq;
  try {
    const result = await instanceApi.checkInstanceNameAvailable(name);
    if (seq !== instanceNameCheckSeq) return;
    instanceNameError.value = result.is_valid ? null : result.error_message;
  } catch (e) {
    logError('Failed to check instance name', e, 'InstallModpackView');
  } finally {
    if (seq === instanceNameCheckSeq) {
      checkingInstanceName.value = false;
    }
  }
}

const canInstall = computed(() => {
  if (isLocal.value) {
    return Boolean(localPreview.value) && !instanceNameError.value && !checkingInstanceName.value;
  }
  return (
    selectedVersionId.value &&
    !instanceNameError.value &&
    !checkingInstanceName.value &&
    modpackVersions.value.length > 0
  );
});

onBeforeRouteLeave(() => {
  if (installing.value) {
    notificationStore.warning(t('installModpack.installInProgress'), t('installModpack.installInProgressHint'));
    return false;
  }
  return true;
});

function goBack() {
  if (installing.value) {
    notificationStore.warning(t('installModpack.installInProgress'), t('installModpack.installInProgressHint'));
    return;
  }
  router.back();
}

async function cancelInstall() {
  if (cancelling.value) return;
  cancelling.value = true;
  try {
    await modpackApi.cancelModpackInstall();
    notificationStore.info(t('installModpack.cancelling'), t('installModpack.cancellingHint'));
  } catch (e) {
    cancelling.value = false;
    notificationStore.error(t('downloadStatus.cancelFailed'), getErrorMessage(e));
    logError('Failed to cancel install', e, 'InstallModpackView');
  }
}

// 有些旧包只在压缩包清单中声明加载器。未标注的文件不能命中指定加载器筛选。
function versionLoaders(version: ModrinthVersion) {
  return version.loaders.length ? version.loaders : ['unlisted'];
}

const loaderOptions = computed(() => {
  const loaders = new Set<string>();
  for (const v of modpackVersions.value) {
    for (const loader of versionLoaders(v)) {
      loaders.add(loader);
    }
  }
  const priority = ['forge', 'neoforge', 'fabric', 'quilt'];
  return Array.from(loaders).sort((a, b) => {
    const ai = priority.indexOf(a.toLowerCase());
    const bi = priority.indexOf(b.toLowerCase());
    return (ai === -1 ? 999 : ai) - (bi === -1 ? 999 : bi);
  });
});

const filteredGameVersions = computed(() => {
  if (!selectedLoader.value) return [];

  const versions = new Set<string>();
  for (const v of modpackVersions.value) {
    if (versionLoaders(v).some((l) => l.toLowerCase() === selectedLoader.value?.toLowerCase())) {
      for (const gv of v.game_versions) {
        versions.add(gv);
      }
    }
  }
  return Array.from(versions).sort(compareVersionDesc);
});

const filteredModpackVersions = computed(() => {
  if (!selectedLoader.value) return [];

  let filtered = modpackVersions.value.filter((v) =>
    versionLoaders(v).some((l) => l.toLowerCase() === selectedLoader.value?.toLowerCase()),
  );

  if (selectedGameVersion.value) {
    filtered = filtered.filter((v) => v.game_versions.includes(selectedGameVersion.value as string));
  }

  return filtered.map((v) => ({
    ...v,
    // CurseForge 的文件即版本模型里 name 与 version_number 同源，拼在一起会重复
    displayName: v.name === v.version_number ? v.name : `${v.name} (${v.version_number})`,
  }));
});

function onLoaderChange() {
  filterMismatch.value = false;
  selectedGameVersion.value = filteredGameVersions.value.includes(requestedGame)
    ? requestedGame
    : filteredGameVersions.value[0] || null;
  onGameVersionChange();
}

function onGameVersionChange() {
  const first = filteredModpackVersions.value[0];
  selectedVersionId.value = first ? first.id : null;
}

async function loadVersions() {
  if (!projectId || loadingVersions.value) return;
  versionsFailed.value = false;
  loadingVersions.value = true;
  try {
    const versions = isCurseforge
      ? await curseforgeApi.getModpackVersions(projectId)
      : await modpackApi.getModrinthModpackVersions(projectId);
    modpackVersions.value = versions || [];

    if (loaderOptions.value.length > 0) {
      const loader = loaderOptions.value.find(
        (option) =>
          (!requestedLoader || option.toLowerCase() === requestedLoader) &&
          modpackVersions.value.some(
            (v) => versionLoaders(v).includes(option) && (!requestedGame || v.game_versions.includes(requestedGame)),
          ),
      );
      if (!loader) {
        // 搜索可能只匹配到项目级标签。不能把另一份不匹配的文件默认提交给安装器。
        filterMismatch.value = true;
        return;
      }
      selectedLoader.value = loader;
      onLoaderChange();
    }
  } catch (e) {
    logError('Failed to load modpack versions', e, 'InstallModpackView');
    versionsFailed.value = true;
  } finally {
    loadingVersions.value = false;
  }
}

async function loadLocalPreview() {
  loadingVersions.value = true;
  localError.value = '';
  try {
    localPreview.value = await modpackApi.previewLocalModpack(localFilePath);
  } catch (e) {
    logError('Failed to read local modpack', e, 'InstallModpackView');
    localError.value = getErrorMessage(e);
  } finally {
    loadingVersions.value = false;
  }
}

let installGameDir: string;
async function install() {
  if (!canInstall.value) return;
  if (isLocal.value ? !localFilePath : !projectId || !selectedVersionId.value) return;

  installing.value = true;
  installProgress.value = { progress: 0, message: t('installModpack.prepareInstall'), indeterminate: false };
  fileProgress.value = null;
  versionDownload.value = null;
  versionDownloadDone.value = false;
  validatingFiles.value = false;
  postInstallChecked.value = false;
  missingFileCount.value = 0;
  completingFiles.value = false;
  completionError.value = null;
  awaitingPostInstall.value = false;
  manualDownloads.value = [];

  try {
    // 先订阅再启动安装以接收首个进度事件。订阅失败时也要执行下方的状态清理。
    operationId = crypto.randomUUID();
    installGameDir = await configApi.getGameDir();
    await installSubscriptions.subscribeAll();
    if (isLocal.value) {
      const warnings = await modpackApi.installLocalModpack(
        {
          filePath: localFilePath,
          instanceName: effectiveInstanceName.value,
          expectedGameDir: installGameDir,
        },
        operationId,
      );
      manualDownloads.value = warnings || [];
    } else {
      const installOptions = {
        modpack_id: projectId,
        version_id: selectedVersionId.value!,
        instance_name: effectiveInstanceName.value,
        install_path: installGameDir,
      };
      manualDownloads.value = isCurseforge ? await curseforgeApi.installModpack(installOptions, operationId) : [];
      if (!isCurseforge) {
        await modpackApi.installModrinthModpack(installOptions, operationId);
      }
    }

    installProgress.value = { progress: 95, message: t('installModpack.installDone'), indeterminate: false };

    if (manualDownloads.value.length > 0) {
      installProgress.value.message = t('installModpack.manualWaiting');
      return;
    }
    await runPostInstall();
  } catch (e) {
    if (getErrorCode(e) === 'cancelled') {
      notificationStore.info(t('installModpack.cancelledTitle'), t('installModpack.installCancelled'));
    } else {
      logError('Failed to install modpack', e, 'InstallModpackView');
      notificationStore.error(t('installModpack.installFailed'), getErrorMessage(e), true);
    }
  } finally {
    cancelling.value = false;
    // 手动下载和后台补齐会延续到安装命令返回之后，期间仍需保留面板与事件订阅。
    if (!awaitingPostInstall.value && manualDownloads.value.length === 0) {
      installSubscriptions.unsubscribeAll();
      installing.value = false;
    }
  }
}

async function onManualChecked(files: CfManualFile[]) {
  if (!installing.value) return;
  manualDownloads.value = files;
  if (!files.length) await runPostInstall();
}

async function runPostInstall() {
  installProgress.value.message = t('installModpack.validating');
  validatingFiles.value = true;
  let validationFailed = false;
  try {
    if (installGameDir !== (await configApi.getGameDir())) throw new Error(t('downloadStatus.dirChanged'));
    const missing = await versionApi.validateVersionFiles(effectiveInstanceName.value, undefined, installGameDir);
    missingFileCount.value = missing.length;
    if (installGameDir !== (await configApi.getGameDir())) throw new Error(t('downloadStatus.dirChanged'));
  } catch (e) {
    validationFailed = true;
    logError('Failed to validate installed files', e, 'InstallModpackView');
  } finally {
    validatingFiles.value = false;
    postInstallChecked.value = true;
  }

  if (validationFailed) {
    notificationStore.warning(
      t('installModpack.filesNotCompleted'),
      t('installModpack.installDoneUnvalidated', { name: effectiveInstanceName.value }),
    );
    closeInstallPanel();
    if (installGameDir === (await configApi.getGameDir().catch(() => null)))
      router.push({
        name: 'instance-detail',
        params: { name: effectiveInstanceName.value },
        query: { check: 'files' },
      });
    return;
  }

  if (missingFileCount.value === 0) {
    finishInstall(t('installModpack.installDoneValidated', { name: effectiveInstanceName.value }));
    return;
  }

  // 补齐任务异步继续，须在返回安装流程前标记为等待状态。
  awaitingPostInstall.value = true;
  void completeMissingFiles();
}

async function completeMissingFiles() {
  if (completingFiles.value) return;

  completingFiles.value = true;
  completionError.value = null;
  versionDownload.value = null;
  installProgress.value = { progress: 98, message: t('installModpack.completingFiles'), indeterminate: true };

  try {
    const mirror = settingsStore.downloadMirror || undefined;
    operationId = crypto.randomUUID();
    await versionApi.downloadVersion(
      effectiveInstanceName.value,
      mirror,
      'pack',
      operationId,
      undefined,
      installGameDir,
    );
    missingFileCount.value = (
      await versionApi.validateVersionFiles(effectiveInstanceName.value, undefined, installGameDir)
    ).length;
    if (installGameDir !== (await configApi.getGameDir())) throw new Error(t('downloadStatus.dirChanged'));
    if (missingFileCount.value) throw new Error(t('installModpack.filesNotCompleted'));
    finishInstall(t('installModpack.installDoneCompleted', { name: effectiveInstanceName.value }));
  } catch (e) {
    installProgress.value = { progress: 98, message: t('installModpack.filesNotCompleted'), indeterminate: false };
    if (getErrorCode(e) === 'cancelled') {
      completionError.value = t('installModpack.completionStopped');
    } else {
      logError('Failed to complete game files', e, 'InstallModpackView');
      completionError.value = getErrorMessage(e);
      notificationStore.error(t('installModpack.completionFailed'), getErrorMessage(e), true);
    }
  } finally {
    completingFiles.value = false;
    cancelling.value = false;
  }
}

async function stopCompletion() {
  if (cancelling.value) return;
  cancelling.value = true;
  try {
    await versionApi.cancelDownload('pack');
    notificationStore.info(t('installModpack.stopping'), t('installModpack.stoppingHint'));
  } catch (e) {
    logError('Failed to stop completion', e, 'InstallModpackView');
    cancelling.value = false;
  }
}

function finishInstall(message: string) {
  notificationStore.success(t('installModpack.installSuccess'), message);
  const name = effectiveInstanceName.value;
  closeInstallPanel();
  router.push({ name: 'instance-detail', params: { name } });
}

function finishLater() {
  notificationStore.warning(
    manualDownloads.value.length ? t('installModpack.pending') : t('installModpack.installFinished'),
    manualDownloads.value.length && !postInstallChecked.value
      ? t('installModpack.manualLaterHint')
      : t('installModpack.finishLaterHint', { name: effectiveInstanceName.value }),
  );
  closeInstallPanel();
  router.push('/instance-manager');
}

function closeInstallPanel() {
  awaitingPostInstall.value = false;
  installing.value = false;
  cancelling.value = false;
  installSubscriptions.unsubscribeAll();
  validatingFiles.value = false;
  postInstallChecked.value = false;
  missingFileCount.value = 0;
  completingFiles.value = false;
  completionError.value = null;
  versionDownload.value = null;
  manualDownloads.value = [];
}

function formatBytes(bytes: number): string {
  return formatBytesProgress(bytes);
}

function formatSpeed(bytesPerSecond: number): string {
  return formatBytesPerSecond(bytesPerSecond);
}

function filePercent(file: ModpackActiveFile): number {
  if (file.total <= 0) return 0;
  return Math.min(100, (file.downloaded / file.total) * 100);
}

function fileSizeLabel(file: ModpackActiveFile): string {
  return file.total > 0 ? `${formatBytes(file.downloaded)} / ${formatBytes(file.total)}` : formatBytes(file.downloaded);
}

function baseName(path: string): string {
  const index = path.lastIndexOf('/');
  return index === -1 ? path : path.slice(index + 1);
}

function dirName(path: string): string {
  const index = path.lastIndexOf('/');
  return index === -1 ? '' : path.slice(0, index);
}

onMounted(async () => {
  if (isLocal.value) {
    await loadLocalPreview();
  } else {
    await loadVersions();
  }

  const nameToCheck = title || fallbackInstanceName.value;
  if (nameToCheck) {
    await checkInstanceName(nameToCheck);
  }
});

onUnmounted(() => {
  if (instanceNameCheckTimeout) {
    clearTimeout(instanceNameCheckTimeout);
  }
});
</script>

<style scoped>
.config-section {
  padding: 16px;
  background: rgb(var(--v-theme-surface-container-low));
  border-radius: 12px;
}

.file-list {
  max-height: 300px;
  overflow-y: auto;
  padding-right: 4px;
}

.file-row {
  padding: 8px 10px;
  margin-bottom: 6px;
  border-radius: 8px;
  background: rgb(var(--v-theme-surface-container));
}

.file-row:last-child {
  margin-bottom: 0;
}

.file-name {
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.file-dir {
  margin-top: 1px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@media (prefers-reduced-motion: no-preference) {
  .file-row-enter-active,
  .file-row-leave-active {
    transition:
      opacity 0.2s ease,
      transform 0.2s ease;
  }

  .file-row-enter-from,
  .file-row-leave-to {
    opacity: 0;
    transform: translateX(8px);
  }
}
</style>
