<script setup lang="ts">
/** 实例详情页依据路由中的实例名同步摘要和各管理面板。 */
import { useGameProcesses } from '../stores/gameProcesses';
import { useLaunchButton } from '../composables/useLaunchButton';
import { computed, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import InstanceAvatar from '../components/instance/InstanceAvatar.vue';
import InstanceSettingsPanel from '../components/instance/InstanceSettingsPanel.vue';
import LogsPanel from '../components/instance/LogsPanel.vue';
import ManualDownloads from '../components/instance/ManualDownloads.vue';
import ModsPanel from '../components/instance/ModsPanel.vue';
import ResourcePacksPanel from '../components/instance/ResourcePacksPanel.vue';
import SavesPanel from '../components/instance/SavesPanel.vue';
import ScreenshotsPanel from '../components/instance/ScreenshotsPanel.vue';
import ShaderPacksPanel from '../components/instance/ShaderPacksPanel.vue';
import ExportModpackDialog from '../components/instance/ExportModpackDialog.vue';
import { useNotificationStore } from '../stores/notificationStore';
import { getInstanceListCache } from '../stores/instanceListCache';
import { instanceApi } from '../services';
import { useInstanceInfo } from '../composables/useInstanceInfo';
import { useGameLaunch } from '../composables/useGameLaunch';
import type { GameInstance } from '../types/events';
import { formatLastPlayed } from '../utils/format';
import { logError } from '../utils/logger';

const route = useRoute();
const router = useRouter();
const notificationStore = useNotificationStore();
const {
  activeInstance,
  checkAndRepair,
  loading: launchBusy,
  launchInstance: startInstance,
} = useGameLaunch((name) => void router.push({ path: '/settings', query: { section: 'auth', resume: name } }));
const { t } = useI18n();
const games = useGameProcesses();
const { buttonLabel, buttonIcon, isWaiting } = useLaunchButton();
const { instanceMeta } = useInstanceInfo();

const tab = ref<'mods' | 'settings' | 'resourcepacks' | 'shaderpacks' | 'saves' | 'screenshots' | 'logs'>('settings');

watch(
  () => route.query.tab,
  (value) => {
    if (value === 'logs') tab.value = 'logs';
  },
  { immediate: true },
);
watch(tab, (value) => {
  if (value !== 'logs' && route.query.tab === 'logs') {
    const query = { ...route.query };
    delete query.tab;
    void router.replace({ query });
  }
});
const instanceName = computed(() => String(route.params.name ?? ''));

// 先显示列表缓存中的实例摘要，后台刷新时保留已挂载的面板。
const cachedInstance = getInstanceListCache().find((item) => item.name === instanceName.value) ?? null;
const instance = ref<GameInstance | null>(cachedInstance);
const loading = ref(cachedInstance === null);
const error = ref('');
const exportDialog = ref(false);

/** `silent` 刷新保留子面板，防止重新挂载时丢失模组更新结果。 */
async function loadInstance(silent = false) {
  if (!silent) {
    loading.value = true;
  }
  error.value = '';
  try {
    const instances = await instanceApi.getInstances();
    instance.value = instances.find((item) => item.name === instanceName.value) ?? null;
    if (!instance.value) {
      error.value = t('instanceDetail.notFound', { name: instanceName.value });
    }
  } catch (e) {
    logError('Failed to load instance detail', e, 'InstanceDetailView');
    error.value = t('instanceDetail.loadFailed');
  } finally {
    if (!silent) {
      loading.value = false;
    }
  }
}

function onManualChecked(files: NonNullable<GameInstance['manualDownloads']>) {
  if (!instance.value) return;
  instance.value.manualDownloads = files;
  if (!files.length) {
    notificationStore.success(t('installModpack.checked'));
    void loadInstance(true);
  }
}

async function repair() {
  const routeAtStart = router.currentRoute.value;
  if (
    (await checkAndRepair(instanceName.value)) &&
    routeAtStart === router.currentRoute.value &&
    route.query.check === 'files'
  ) {
    const query = { ...route.query };
    delete query.check;
    await router.replace({ query });
  }
}
async function launch() {
  if (!instance.value) return;

  if (await startInstance(instance.value.name)) await loadInstance(true);
}

async function openFolder() {
  if (!instance.value) return;
  try {
    await instanceApi.openInstanceFolder(instance.value.name);
  } catch (e) {
    logError('Failed to open instance folder', e, 'InstanceDetailView');
    notificationStore.error(t('instanceDetail.openFolderFailed'), t('instanceDetail.openFolderFailedHint'));
  }
}

const fromHome = computed(() => route.query.from === 'home');
const backLabel = computed(() => (fromHome.value ? t('instanceDetail.backHome') : t('instanceDetail.back')));
const backRoute = computed(() => {
  if (fromHome.value) return '/';
  const search = route.query.search;
  return { name: 'instance-manager', query: typeof search === 'string' ? { search } : {} };
});

watch(instanceName, () => {
  const cached = getInstanceListCache().find((item) => item.name === instanceName.value) ?? null;
  instance.value = cached;
  loading.value = cached === null;
  void loadInstance(cached !== null);
});

onMounted(() => {
  void loadInstance(cachedInstance !== null);
});
</script>

<template>
  <v-container fluid class="page-container pa-4">
    <div class="d-flex align-center mb-3">
      <v-btn variant="text" prepend-icon="mdi-arrow-left" :to="backRoute">{{ backLabel }}</v-btn>
    </div>

    <v-card v-if="loading" variant="flat" color="surface-container" class="pa-8">
      <div class="d-flex align-center justify-center">
        <v-progress-circular indeterminate color="primary" />
      </div>
    </v-card>

    <v-card v-else-if="error" variant="flat" color="surface-container" class="pa-8 text-center">
      <v-icon size="40" class="mb-2" color="on-surface-variant">mdi-alert-circle-outline</v-icon>
      <div class="text-body-large mb-4">{{ error }}</div>
      <v-btn color="primary" variant="tonal" :to="backRoute">{{ backLabel }}</v-btn>
    </v-card>

    <template v-else-if="instance">
      <v-card variant="flat" color="secondary-container" class="mb-3">
        <v-card-text class="pa-4 d-flex align-center flex-wrap ga-3">
          <InstanceAvatar :instance="instance" :size="56" />

          <div class="instance-summary">
            <div class="text-title-large font-weight-medium text-truncate">{{ instance.name }}</div>
            <div v-if="instance.requiredBy?.length" class="text-body-small">
              {{ t('launch.requiredBy', { names: instance.requiredBy.join(', ') }) }}
            </div>
            <div class="text-body-small text-on-surface-variant">
              {{ instanceMeta(instance) }}
              <template v-if="instance.lastPlayed"> · {{ formatLastPlayed(instance.lastPlayed) }}</template>
            </div>
          </div>

          <div class="d-flex align-center ga-2">
            <v-btn variant="text" prepend-icon="mdi-folder-open-outline" @click="openFolder">
              {{ t('instanceDetail.openFolder') }}
            </v-btn>
            <v-btn variant="text" prepend-icon="mdi-wrench-outline" :disabled="launchBusy" @click="repair">
              {{ t('launch.repair') }}
            </v-btn>
            <v-btn
              color="primary"
              :disabled="launchBusy || isWaiting(instance.name) || !!instance.manualDownloads?.length"
              @click="launch"
            >
              <v-icon start>{{ buttonIcon(instance.name, activeInstance === instance.name) }}</v-icon>
              {{ buttonLabel(instance.name, activeInstance === instance.name, 'instanceDetail.launch') }}
            </v-btn>
          </div>
        </v-card-text>
      </v-card>

      <v-alert v-if="route.query.check === 'files'" type="warning" variant="tonal" class="mb-3">
        {{ t('customInstall.createdIncompleteHint') }}
      </v-alert>
      <ManualDownloads
        v-if="instance.manualDownloads?.length"
        :key="instance.name"
        :name="instance.name"
        :files="instance.manualDownloads"
        class="mb-3"
        @checked="onManualChecked"
      />

      <v-alert v-if="games.has(instance.name)" type="info" variant="tonal" class="mb-3">
        {{ t('errors.backend.content_in_use') }}
      </v-alert>

      <v-tabs show-arrows v-model="tab" color="primary" class="mb-3">
        <v-tab value="settings">
          <v-icon start size="18">mdi-cog-outline</v-icon>
          {{ t('instanceDetail.tabSettings') }}
        </v-tab>
        <v-tab value="mods">
          <v-icon start size="18">mdi-puzzle-outline</v-icon>
          {{ t('instanceDetail.tabMods') }}
        </v-tab>
        <v-tab value="resourcepacks">
          <v-icon start size="18">mdi-texture-box</v-icon>
          {{ t('instanceDetail.tabResourcePacks') }}
        </v-tab>
        <v-tab value="shaderpacks">
          <v-icon start size="18">mdi-shimmer</v-icon>
          {{ t('instanceDetail.tabShaderPacks') }}
        </v-tab>
        <v-tab value="saves">
          <v-icon start size="18">mdi-content-save-outline</v-icon>
          {{ t('instanceDetail.tabSaves') }}
        </v-tab>
        <v-tab value="screenshots">
          <v-icon start size="18">mdi-monitor</v-icon>
          {{ t('instanceDetail.tabScreenshots') }}
        </v-tab>
        <v-tab value="logs">
          <v-icon start size="18">mdi-text-box-search-outline</v-icon>
          {{ t('instanceDetail.tabLogs') }}
        </v-tab>
      </v-tabs>

      <v-window v-model="tab">
        <v-window-item value="mods">
          <ModsPanel
            :instance-name="instance.name"
            :game-version="instance.gameVersion"
            :loader="instance.loaderType"
            :is-modpack="instance.isModpack"
            @backup="exportDialog = true"
            @changed="loadInstance(true)"
          />
        </v-window-item>

        <v-window-item value="settings">
          <InstanceSettingsPanel
            :active="tab === 'settings'"
            :auto-memory-mb="instance.autoMemoryMb"
            :instance-name="instance.name"
          />

          <v-card variant="flat" color="surface-container">
            <v-card-text class="pa-4">
              <div class="text-title-small mb-3">{{ t('instanceDetail.instanceInfo') }}</div>
              <v-row density="compact">
                <v-col cols="12" sm="6" md="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('instanceDetail.minecraftVersion') }}</div>
                  <div class="text-body-medium">{{ instance.gameVersion || instance.version }}</div>
                </v-col>
                <v-col cols="12" sm="6" md="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('instanceDetail.loader') }}</div>
                  <div class="text-body-medium">
                    {{
                      instance.loaderType && instance.loaderType !== 'None'
                        ? instance.loaderType
                        : t('instanceDetail.vanilla')
                    }}
                    <template v-if="instance.loaderVersion"> {{ instance.loaderVersion }}</template>
                  </div>
                </v-col>
                <v-col cols="12" sm="6" md="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('instanceDetail.modCount') }}</div>
                  <div class="text-body-medium">{{ instance.modCount ?? 0 }}</div>
                </v-col>
                <v-col cols="12" sm="6" md="3">
                  <div class="text-body-small text-on-surface-variant">{{ t('instanceDetail.lastLaunch') }}</div>
                  <div class="text-body-medium">{{ formatLastPlayed(instance.lastPlayed) }}</div>
                </v-col>
              </v-row>

              <v-divider class="my-4" />

              <div class="d-flex flex-wrap ga-2 mt-4">
                <v-btn variant="tonal" prepend-icon="mdi-folder-open-outline" @click="openFolder">
                  {{ t('instanceDetail.openInstanceFolder') }}
                </v-btn>
                <v-btn variant="tonal" prepend-icon="mdi-package-variant-closed" @click="exportDialog = true">
                  {{ t('instanceManager.exportModpack') }}
                </v-btn>
                <v-btn variant="text" prepend-icon="mdi-cog-outline" to="/settings">
                  {{ t('instanceDetail.openGlobalSettings') }}
                </v-btn>
              </div>
            </v-card-text>
          </v-card>
        </v-window-item>

        <v-window-item value="resourcepacks">
          <ResourcePacksPanel
            :instance-name="instance.name"
            :game-version="instance.gameVersion"
            @changed="loadInstance(true)"
          />
        </v-window-item>

        <v-window-item value="shaderpacks">
          <ShaderPacksPanel
            :active="tab === 'shaderpacks'"
            :instance-name="instance.name"
            :game-version="instance.gameVersion"
            @changed="loadInstance(true)"
          />
        </v-window-item>

        <v-window-item value="saves">
          <SavesPanel :instance-name="instance.name" />
        </v-window-item>

        <v-window-item value="screenshots">
          <ScreenshotsPanel :instance-name="instance.name" />
        </v-window-item>

        <v-window-item value="logs">
          <LogsPanel :active="tab === 'logs'" :instance-name="instance.name" />
        </v-window-item>
      </v-window>
    </template>

    <ExportModpackDialog v-model="exportDialog" :instance="instance" />
  </v-container>
</template>

<style scoped>
.instance-summary {
  flex: 1 1 240px;
  overflow-wrap: anywhere;
  min-width: 0;
}
</style>
