<script setup lang="ts">
import { ref, onMounted, computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRouter } from 'vue-router';
import BlockIcon from '../components/BlockIcon.vue';
import InstanceAvatar from '../components/instance/InstanceAvatar.vue';
import PlayerHead from '../components/PlayerHead.vue';
import { useVersionManager } from '../composables/useVersionManager';
import { useGameLaunch } from '../composables/useGameLaunch';
import { useAuthStore } from '../stores/authStore';
import { instanceApi } from '../services';
import { formatLastPlayed } from '../utils/format';
import { logError } from '../utils/logger';
import type { GameInstance } from '../types/events';

const { t } = useI18n();
const router = useRouter();
const accountRoute = '/settings?section=auth';

const { selectedVersion: selectedInstance, loadGameDir, initListeners } = useVersionManager();

const { loading: launchLoading, launchInstance, isRepairing, repairProgress } = useGameLaunch();

const authStore = useAuthStore();
const pageLoading = ref(true);

const instances = ref<GameInstance[]>([]);
const instancesLoading = ref(false);
const instanceNames = computed(() => instances.value.map((i) => i.name));
const selectedInstanceData = computed<GameInstance | null>(
  () => instances.value.find((i) => i.name === selectedInstance.value) ?? null,
);
const recentPlays = computed(() => {
  return [...instances.value]
    .filter((i) => i.lastPlayed != null)
    .sort((a, b) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
    .slice(0, 5);
});

const instanceSummary = computed(() => {
  const i = selectedInstanceData.value;
  if (!i) return t('home.createHint');
  const loader =
    i.loaderType && i.loaderType !== 'None' && i.loaderType !== 'Modded'
      ? i.loaderVersion
        ? `${i.loaderType} ${i.loaderVersion}`
        : i.loaderType
      : '';
  const memory = i.autoMemoryMb ? t('home.autoMemory', { size: (i.autoMemoryMb / 1024).toFixed(1) }) : '';
  // 实例名经常就是版本号本身，副标题再写一遍只会变成噪音
  const parts = [
    i.gameVersion || i.version,
    loader,
    i.modCount ? t('home.modCount', { count: i.modCount }, i.modCount) : '',
    memory,
  ]
    .filter(Boolean)
    .filter((p) => p !== i.name);
  if (parts.length === 0 && i.lastPlayed != null) {
    parts.push(t('home.lastPlayed', { time: formatLastPlayed(i.lastPlayed) }));
  }
  return parts.join(' · ') || t('loader.vanilla');
});

const accountLabel = computed(() => {
  if (authStore.authType === 'microsoft') return authStore.msLoggedIn ? authStore.msUsername : t('home.notLoggedIn');
  return authStore.username || t('home.noPlayerName');
});

function quickLaunch(instanceName: string) {
  selectedInstance.value = instanceName;
  if (authStore.isLoggedIn) void handleLaunch();
  else void router.push(accountRoute);
}

async function loadInstances() {
  instancesLoading.value = true;
  try {
    const list = await instanceApi.getInstances();
    instances.value = list || [];
    if (!instanceNames.value.includes(selectedInstance.value)) {
      selectedInstance.value = instanceNames.value[0] ?? '';
    }
  } catch (e) {
    logError('Failed to load instances', e, 'HomeView');
  } finally {
    instancesLoading.value = false;
  }
}

async function handleLaunch() {
  const launched = await launchInstance(selectedInstance.value);
  if (launched) {
    await loadInstances();
  }
}

onMounted(async () => {
  await Promise.all([loadGameDir(), authStore.init(), initListeners()]);
  await loadInstances();
  pageLoading.value = false;
});
</script>

<template>
  <v-container fluid class="page-container home">
    <template v-if="pageLoading">
      <v-skeleton-loader type="image, list-item-avatar" class="launch-panel" />
      <v-skeleton-loader type="list-item-two-line@3" />
    </template>
    <template v-else>
      <v-card class="launch-panel" color="surface-container" variant="flat">
        <div class="landscape">
          <div class="edition">
            <v-icon size="17">mdi-cube-outline</v-icon>
            Minecraft Java Edition
          </div>
          <h2 class="game-title text-truncate" :title="selectedInstance || undefined">
            {{ selectedInstance || t('home.welcome') }}
          </h2>
          <p class="game-summary" :title="instanceSummary">{{ instanceSummary }}</p>

          <div class="launch-actions">
            <template v-if="!instances.length">
              <v-btn to="/add-instance" prepend-icon="mdi-plus" class="hero-primary" variant="flat">
                {{ t('home.createInstance') }}
              </v-btn>
              <v-btn
                to="/add-instance?tab=local"
                prepend-icon="mdi-file-import-outline"
                class="hero-secondary"
                variant="text"
              >
                {{ t('home.importModpack') }}
              </v-btn>
            </template>
            <template v-else>
              <v-btn
                v-if="authStore.isLoggedIn"
                prepend-icon="mdi-play"
                class="hero-primary"
                variant="flat"
                :loading="launchLoading"
                :disabled="!selectedInstance"
                @click="handleLaunch"
              >
                {{ t('home.launchGame') }}
              </v-btn>
              <v-btn v-else :to="accountRoute" prepend-icon="mdi-account-outline" class="hero-primary" variant="flat">
                {{ authStore.authType === 'microsoft' ? t('home.stepLoginMicrosoft') : t('home.stepSetPlayerName') }}
              </v-btn>
              <v-menu location="bottom start" max-height="320" min-width="240" max-width="360">
                <template #activator="{ props }">
                  <v-btn
                    v-bind="props"
                    class="hero-secondary"
                    variant="text"
                    append-icon="mdi-chevron-down"
                    :disabled="launchLoading"
                  >
                    {{ t('home.switchInstance') }}
                  </v-btn>
                </template>
                <v-list density="compact" prepend-gap="8">
                  <v-list-item
                    v-for="instance in instances"
                    :key="instance.id"
                    :active="selectedInstance === instance.name"
                    color="primary"
                    @click="selectedInstance = instance.name"
                  >
                    <template #prepend><InstanceAvatar :instance="instance" :size="28" /></template>
                    <v-list-item-title :title="instance.name">{{ instance.name }}</v-list-item-title>
                    <template #append>
                      <v-icon v-if="selectedInstance === instance.name" size="18">mdi-check</v-icon>
                    </template>
                  </v-list-item>
                </v-list>
              </v-menu>
            </template>
          </div>
        </div>
        <div class="account-row">
          <PlayerHead v-if="authStore.msSkinUrl" :skin-url="authStore.msSkinUrl" :size="32" />
          <v-avatar v-else size="34" class="account-avatar">
            <v-icon size="20">{{
              authStore.authType === 'microsoft' ? 'mdi-microsoft' : 'mdi-account-outline'
            }}</v-icon>
          </v-avatar>
          <span class="text-truncate font-weight-medium" :title="accountLabel">{{ accountLabel }}</span>
          <span class="account-kind">{{
            authStore.authType === 'microsoft' ? 'Microsoft' : t('settings.auth.offline')
          }}</span>
          <v-btn size="small" variant="text" :to="accountRoute" append-icon="mdi-chevron-right" class="ml-auto">
            {{ t('home.account') }}
          </v-btn>
        </div>
      </v-card>

      <div class="home-columns">
        <v-card variant="flat" color="surface-container" class="recent-panel">
          <div class="home-heading">
            <v-icon size="20">mdi-history</v-icon>
            <h2>{{ t('home.recentPlays') }}</h2>
            <v-btn
              icon="mdi-refresh"
              variant="text"
              size="x-small"
              :aria-label="t('home.reloadInstances')"
              :title="t('home.reloadInstances')"
              :loading="instancesLoading"
              :disabled="launchLoading"
              @click="loadInstances"
            />
            <v-btn
              size="small"
              variant="text"
              color="primary"
              to="/instance-manager"
              class="ml-auto"
              append-icon="mdi-chevron-right"
            >
              {{ t('home.instanceListLink') }}
              <span v-if="instances.length" class="ml-1">{{ instances.length }}</span>
            </v-btn>
          </div>
          <div v-if="!recentPlays.length" class="recent-empty">
            <BlockIcon type="release" class="empty-block" />
            <strong>{{ t('home.noRecentPlays') }}</strong>
            <p>{{ t('home.recentHint') }}</p>
          </div>
          <v-list v-else density="compact" bg-color="transparent" class="py-0">
            <v-list-item v-for="instance in recentPlays" :key="instance.id" class="recent-item">
              <template #prepend>
                <InstanceAvatar :instance="instance" :size="34" class="mr-3" />
              </template>
              <v-list-item-title class="text-body-medium font-weight-medium" :title="instance.name">
                {{ instance.name }}
              </v-list-item-title>
              <v-list-item-subtitle class="text-body-small">
                {{ instance.gameVersion || instance.version }}
                <template
                  v-if="instance.loaderType && instance.loaderType !== 'None' && instance.loaderType !== 'Modded'"
                >
                  · {{ instance.loaderType }} {{ instance.loaderVersion }}
                </template>
                · {{ formatLastPlayed(instance.lastPlayed) }}
              </v-list-item-subtitle>
              <template #append>
                <v-btn
                  size="small"
                  icon="mdi-play"
                  variant="tonal"
                  color="primary"
                  :disabled="launchLoading"
                  :aria-label="`${t('home.launch')} ${instance.name}`"
                  :title="t('home.launch')"
                  @click="quickLaunch(instance.name)"
                />
                <v-btn
                  size="small"
                  variant="text"
                  icon="mdi-chevron-right"
                  :aria-label="`${t('home.details')} ${instance.name}`"
                  :title="t('home.details')"
                  :to="{ name: 'instance-detail', params: { name: instance.name } }"
                />
              </template>
            </v-list-item>
          </v-list>
        </v-card>

        <v-card variant="flat" color="surface-container" class="quick-panel">
          <div class="home-heading">
            <v-icon size="20">mdi-lightning-bolt-outline</v-icon>
            <h2>{{ t('home.quickActions') }}</h2>
          </div>
          <router-link to="/download" class="quick-link">
            <v-icon class="quick-icon">mdi-tray-arrow-down</v-icon>
            <span
              >{{ t('home.downloadVersion') }}<small>{{ t('home.versionHint') }}</small></span
            >
            <v-icon size="18">mdi-chevron-right</v-icon>
          </router-link>
          <router-link to="/add-instance?tab=online" class="quick-link">
            <v-icon class="quick-icon pack-icon">mdi-package-variant-closed</v-icon>
            <span>{{ t('home.browseModpacks') }}<small>Modrinth · CurseForge</small></span>
            <v-icon size="18">mdi-chevron-right</v-icon>
          </router-link>
          <router-link v-if="instances.length" to="/add-instance" class="quick-link">
            <v-icon class="quick-icon">mdi-plus</v-icon>
            <span>{{ t('home.createInstance') }}</span>
            <v-icon size="18">mdi-chevron-right</v-icon>
          </router-link>
        </v-card>
      </div>
    </template>

    <v-dialog :model-value="isRepairing" persistent max-width="380">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-center mb-4">
            <v-progress-circular v-if="!repairProgress" indeterminate size="44" color="primary" />
            <v-avatar v-else size="52" color="primary-container">
              <v-icon size="26" color="on-primary-container">mdi-wrench</v-icon>
            </v-avatar>
          </div>
          <div class="text-title-large font-weight-bold text-center mb-4">{{ t('home.repairing') }}</div>

          <template v-if="repairProgress">
            <div class="d-flex justify-space-between mb-2 text-body-medium num-mono">
              <span>{{ repairProgress.status === 'downloading' ? t('home.downloading') : t('home.processing') }}</span>
              <span class="font-weight-medium">{{ repairProgress.percent }}%</span>
            </div>
            <v-progress-linear :model-value="repairProgress.percent" height="6" rounded color="primary" />
            <div class="d-flex justify-space-between mt-2 text-body-small text-on-surface-variant num-mono">
              <span>{{ (repairProgress.bytes_downloaded / 1024 / 1024).toFixed(1) }} MB</span>
              <span>{{
                repairProgress.speed < 1024
                  ? repairProgress.speed.toFixed(0) + ' KB/s'
                  : (repairProgress.speed / 1024).toFixed(1) + ' MB/s'
              }}</span>
            </div>
          </template>
          <div v-else class="text-center text-body-medium text-on-surface-variant">{{ t('home.preparing') }}</div>
        </v-card-text>
      </v-card>
    </v-dialog>
  </v-container>
</template>

<style scoped>
.home {
  display: grid;
  gap: 16px;
  grid-template-columns: minmax(0, 1fr);
}

.home .launch-panel {
  border-radius: 28px;
}

.landscape {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  justify-content: center;
  min-block-size: clamp(210px, min(34cqi, 37dvh), 340px);
  position: relative;
  isolation: isolate;
  padding: 24px clamp(20px, 4cqi, 48px);
  background: rgb(var(--v-theme-primary-container));
  color: rgb(var(--v-theme-on-primary-container));
}
.landscape::before {
  content: '';
  position: absolute;
  inset: 0 0 0 53%;
  z-index: -1;
  background: url('/twilight.webp') 70% center / cover;
  border-radius: 160px 0 0 160px;
}
.edition {
  display: flex;
  align-items: center;
  gap: 7px;
  color: inherit;
  font-size: var(--app-size-caption);
  font-weight: 500;
  text-transform: uppercase;
  letter-spacing: 0.14em;
}

.game-title {
  margin-block-start: 10px;
  max-inline-size: 51%;
  font-size: clamp(1.75rem, 1rem + 2cqi, 2.5rem);
  font-weight: 500;
  line-height: 1.25;
}

.game-summary {
  max-inline-size: 51%;
  margin-block: 8px 0;
  color: inherit;
  font-size: var(--app-size-body);
  overflow-wrap: anywhere;
}

.launch-actions {
  max-inline-size: 55%;
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  margin-block-start: 24px;
}

.launch-actions .v-btn {
  min-width: 126px;
  height: 44px;
  font-weight: 500;
}

.hero-primary {
  background: rgb(var(--v-theme-primary));
  color: rgb(var(--v-theme-on-primary));
}
.hero-secondary {
  background: rgb(var(--v-theme-surface));
  color: rgb(var(--v-theme-primary));
}
.account-row {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 13px 16px 13px 20px;
  font-size: var(--app-size-body);
}

.account-avatar {
  background: var(--app-accent-soft);
  color: rgb(var(--v-theme-primary));
}

.account-kind {
  flex: none;
  padding-inline: 8px;
  line-height: 22px;
  border-radius: 999px;
  font-size: var(--app-size-caption);
  background: rgb(var(--v-theme-surface-container-high));
  color: rgb(var(--v-theme-on-surface-variant));
}

.home-columns {
  display: grid;
  grid-template-columns: minmax(0, 1.55fr) minmax(252px, 1fr);
  align-items: start;
  gap: 16px;
}

.home-columns > .v-card {
  padding: 10px;
  min-block-size: 195px;
}

.home-heading {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 38px;
  padding-inline: 8px 0;
}

.home-heading h2 {
  font-size: var(--app-size-title);
  font-weight: 500;
}

.home-heading > .v-icon {
  color: rgb(var(--v-theme-primary));
}

.recent-panel {
  align-self: stretch;
  display: flex;
  flex-direction: column;
}

.recent-item {
  min-height: 54px;
  padding-inline: 8px 0;
}

.home:has(.recent-item) .landscape {
  min-block-size: clamp(210px, min(32cqi, 34dvh), 320px);
}

.home:has(.recent-item) .quick-link {
  min-height: 56px;
}

.recent-item :deep(.v-list-item__prepend .v-list-item__spacer) {
  width: 0;
}

.recent-empty {
  flex: 1;
  display: grid;
  place-content: center;
  justify-items: center;
  gap: 4px;
  text-align: center;
  padding: 10px 10px 18px;
  font-size: var(--app-size-body);
}

.empty-block {
  inline-size: 48px;
  margin-block-end: 8px;
  filter: drop-shadow(0 5px 5px rgba(42, 35, 51, 0.14));
}

.recent-empty p,
.quick-link small {
  margin: 0;
  font-size: var(--app-size-caption);
  font-weight: 400;
  color: var(--app-muted);
}

.quick-link {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 65px;
  border-radius: 16px;
  padding-inline: 9px;
  color: inherit;
  text-decoration: none;
  font-size: var(--app-size-body);
  font-weight: 500;
}

.quick-link:hover {
  background: rgb(var(--v-theme-surface-container-highest));
}

.quick-link small {
  display: block;
  margin-block-start: 2px;
}

.quick-icon {
  width: 38px;
  height: 38px;
  font-size: 21px;
  background: var(--app-accent-soft);
  color: rgb(var(--v-theme-primary));
  border-radius: 50%;
}

.pack-icon {
  background: rgb(var(--v-theme-tertiary-container));
  color: rgb(var(--v-theme-on-tertiary-container));
}

.quick-link > :last-child {
  margin-inline-start: auto;
  color: var(--app-muted);
}

@media (height <= 620px) {
  .home {
    padding-block: 12px;
  }
}

@container workspace (width < 670px) {
  .home-columns {
    grid-template-columns: minmax(0, 1fr);
  }

  .landscape::before {
    inset-inline-start: 64%;
  }
  .launch-actions,
  .game-title,
  .game-summary {
    max-inline-size: 64%;
  }
}
@container workspace (width < 565px) {
  .landscape::before {
    inset-inline-start: 70%;
  }
  .launch-actions {
    max-inline-size: 72%;
  }
}
</style>
