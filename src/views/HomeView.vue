<script setup lang="ts">
import { useLaunchButton } from '../composables/useLaunchButton';
import { ref, onMounted, onUnmounted, computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRouter } from 'vue-router';
import InstanceLink from '../components/instance/InstanceLink.vue';
import InstanceSwitcher from '../components/instance/InstanceSwitcher.vue';
import PlayerHead from '../components/PlayerHead.vue';
import { useEventSubscription } from '../composables/useEventSubscription';
import { useInstanceInfo } from '../composables/useInstanceInfo';
import { useGameLaunch } from '../composables/useGameLaunch';
import { useAuthStore } from '../stores/authStore';
import { useNotificationStore } from '../stores/notificationStore';
import { setInstanceListCache } from '../stores/instanceListCache';
import { configApi, instanceApi } from '../services';
import { formatLastPlayed } from '../utils/format';
import { logError } from '../utils/logger';
import type { GameInstance } from '../types/events';

const { t } = useI18n();
const { buttonLabel, buttonIcon, isWaiting } = useLaunchButton();
const { versionLabel } = useInstanceInfo();
const router = useRouter();
const accountRoute = '/settings?section=auth';
const authStore = useAuthStore();
const notifications = useNotificationStore();
const { loading: launchLoading, activeInstance, launchInstance } = useGameLaunch();

const pageLoading = ref(true);
const loadFailed = ref(false);
const instances = ref<GameInstance[]>([]);
const instancesLoading = ref(false);
const manualRefresh = ref(false);
async function refreshList() {
  if (instancesLoading.value) return;
  manualRefresh.value = true;
  try {
    await loadInstances();
  } finally {
    manualRefresh.value = false;
  }
}
let lastLoadedAt = 0;
const selectedInstance = ref(activeInstance.value ?? '');
const savingSelection = ref(false);
const checkingAccount = ref(false);
const current = computed(() => instances.value.find((i) => i.name === selectedInstance.value));
const recentPlays = computed(() =>
  instances.value
    .filter((i) => i.lastPlayed)
    .sort((a, b) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
    .slice(0, 5),
);
const featuredInstances = computed(() => (recentPlays.value.length ? recentPlays.value : instances.value.slice(0, 5)));

const accountLabel = computed(() => {
  if (authStore.authType === 'microsoft') return authStore.msLoggedIn ? authStore.msUsername : t('home.notLoggedIn');
  return authStore.username || t('home.noPlayerName');
});
const accountAction = computed(() =>
  authStore.authType === 'microsoft' ? t('home.stepLoginMicrosoft') : t('home.stepSetPlayerName'),
);

/** 立即切换当前会话的实例，保存失败时保留本次选择并提示用户。 */
async function selectInstance(name: string) {
  if (name === selectedInstance.value || savingSelection.value || launchLoading.value) return;
  selectedInstance.value = name;
  savingSelection.value = true;
  try {
    await configApi.setLastSelectedVersion(name);
  } catch (error) {
    logError('Failed to save selected instance', error, 'HomeView');
    notifications.warning(t('home.selectionSaveFailed'));
  } finally {
    savingSelection.value = false;
  }
}

async function loadInstances() {
  if (instancesLoading.value) return;
  instancesLoading.value = true;
  try {
    const [list, saved] = await Promise.all([
      instanceApi.getInstances(),
      selectedInstance.value ||
        configApi.getLastSelectedVersion().catch((error) => {
          logError('Failed to restore selected instance', error, 'HomeView');
          return null;
        }),
    ]);
    instances.value = list;
    lastLoadedAt = Date.now();
    setInstanceListCache(list);
    loadFailed.value = false;
    // 刷新期间用户可能已切换实例，仅在当前选择失效时恢复已保存或最近使用的实例。
    if (!current.value) {
      selectedInstance.value =
        list.find((item) => item.name === saved)?.name ?? recentPlays.value[0]?.name ?? list[0]?.name ?? '';
    }
  } catch (e) {
    loadFailed.value = true;
    logError('Failed to load instances', e, 'HomeView');
  } finally {
    instancesLoading.value = false;
  }
}

async function handleLaunch(name: string) {
  if (launchLoading.value || savingSelection.value || checkingAccount.value) return;
  if (!authStore.isLoggedIn) {
    // 聚焦时的状态请求可能尚未返回。等同一份结果，再决定是否需要打开账户页。
    const route = router.currentRoute.value;
    checkingAccount.value = true;
    try {
      const ok = await authStore.loadAuthStatus();
      if (route !== router.currentRoute.value || launchLoading.value) return;
      if (!ok) {
        notifications.error(t('launch.statusFailed'));
        return;
      }
      if (!authStore.isLoggedIn) {
        await selectInstance(name);
        if (route === router.currentRoute.value)
          await router.push({ path: '/settings', query: { section: 'auth', resume: name } });
        return;
      }
    } finally {
      checkingAccount.value = false;
    }
  }
  selectedInstance.value = name;
  if (await launchInstance(name)) await loadInstances();
}

function refreshOnFocus() {
  if (!launchLoading.value && !pageLoading.value && Date.now() - lastLoadedAt > 2000) void loadInstances();
}
const dirChanged = useEventSubscription('game-dir-changed', () => void loadInstances());

onMounted(async () => {
  window.addEventListener('focus', refreshOnFocus);
  void dirChanged
    .subscribe()
    .catch((error) => logError('Failed to listen for game directory changes', error, 'HomeView'));
  await Promise.all([loadInstances(), authStore.init()]);
  pageLoading.value = false;
});
onUnmounted(() => window.removeEventListener('focus', refreshOnFocus));
</script>

<template>
  <v-container fluid class="page-container home">
    <template v-if="pageLoading">
      <v-skeleton-loader type="image, list-item-avatar" class="launch-panel" />
      <v-skeleton-loader type="list-item-two-line@3" />
    </template>
    <div v-else-if="loadFailed && !instances.length" class="text-center py-12">
      <v-icon size="40" color="error" class="mb-3">mdi-alert-circle-outline</v-icon>
      <div class="text-body-large mb-3">{{ t('instanceManager.loadFailed') }}</div>
      <v-btn
        color="primary"
        variant="tonal"
        prepend-icon="mdi-refresh"
        :loading="instancesLoading"
        @click="loadInstances"
        >{{ t('common.retry') }}</v-btn
      >
    </div>
    <template v-else>
      <v-alert v-if="loadFailed && instances.length" type="warning">{{ t('instanceManager.loadFailed') }}</v-alert>
      <v-card class="launch-panel" color="surface-container" variant="flat">
        <div class="landscape">
          <template v-if="current">
            <div class="edition">
              <v-icon size="17">mdi-cube-outline</v-icon>
              <span class="text-truncate">Minecraft {{ versionLabel(current) }}</span>
            </div>
            <h2 class="game-title">
              <router-link
                :to="{ name: 'instance-detail', params: { name: current.name }, query: { from: 'home' } }"
                class="game-link"
                :aria-label="`${t('instanceManager.details')} ${current.name}`"
              >
                <span class="text-truncate">{{ current.name }}</span>
                <v-icon size="24">mdi-chevron-right</v-icon>
                <v-tooltip activator="parent" location="bottom"
                  >{{ t('instanceManager.details') }} · {{ current.name }}</v-tooltip
                >
              </router-link>
            </h2>
            <div class="game-summary">
              <span><v-icon size="16">mdi-clock-outline</v-icon>{{ formatLastPlayed(current.lastPlayed) }}</span>
              <router-link
                v-if="current.manualDownloads?.length"
                class="game-link"
                :to="{ name: 'instance-detail', params: { name: current.name }, query: { from: 'home' } }"
              >
                <v-icon size="16">mdi-file-alert-outline</v-icon>
                {{
                  t(
                    'installModpack.viewPending',
                    { count: current.manualDownloads.length },
                    current.manualDownloads.length,
                  )
                }}
              </router-link>
              <span v-if="current.modCount"
                ><v-icon size="16">mdi-puzzle-outline</v-icon
                >{{ t('home.modCount', { count: current.modCount }, current.modCount) }}</span
              >
              <span v-if="current.autoMemoryMb"
                ><v-icon size="16">mdi-memory</v-icon
                >{{ t('loader.autoMemoryShort', { size: (current.autoMemoryMb / 1024).toFixed(1) }) }}</span
              >
            </div>
            <div class="launch-actions">
              <v-btn
                v-if="authStore.isLoggedIn"
                class="hero-primary"
                variant="flat"
                :disabled="checkingAccount || savingSelection || launchLoading || isWaiting(current.name)"
                @click="handleLaunch(current.name)"
                >{{ buttonLabel(current.name, activeInstance === current.name, 'home.launchGame') }}</v-btn
              >
              <v-btn
                v-else
                @click="handleLaunch(current.name)"
                :loading="checkingAccount"
                prepend-icon="mdi-account-outline"
                class="hero-primary"
                variant="flat"
              >
                {{ accountAction }}
              </v-btn>
              <v-btn
                v-if="instances.length > 1"
                class="hero-secondary"
                variant="text"
                append-icon="mdi-chevron-down"
                :aria-label="t('home.switchInstance')"
                :disabled="launchLoading || checkingAccount"
                :loading="savingSelection"
              >
                {{ t('home.switchInstance') }}
                <InstanceSwitcher :instances="instances" :selected="current.name" @select="selectInstance" />
              </v-btn>
              <v-btn
                v-else
                class="hero-secondary"
                variant="text"
                prepend-icon="mdi-tune-variant"
                :to="{ name: 'instance-detail', params: { name: current.name }, query: { from: 'home' } }"
              >
                {{ t('instanceManager.details') }}
              </v-btn>
            </div>
          </template>
          <template v-else>
            <div class="edition"><v-icon size="17">mdi-cube-outline</v-icon>Minecraft Java Edition</div>
            <h2 class="game-title">{{ t('home.welcome') }}</h2>
            <p class="game-summary">{{ t('home.createHint') }}</p>
            <div class="launch-actions">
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
            </div>
          </template>
        </div>
        <router-link :to="accountRoute" class="account-row">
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
          <span class="account-action">{{
            !current && !authStore.isLoggedIn ? accountAction : t('home.account')
          }}</span>
          <v-icon size="18">mdi-chevron-right</v-icon>
        </router-link>
      </v-card>

      <div class="home-columns" :class="{ 'first-run': !current }">
        <v-card v-if="current" variant="flat" color="surface-container" class="recent-panel">
          <div class="home-heading">
            <v-icon size="20">{{ recentPlays.length ? 'mdi-history' : 'mdi-folder-multiple-outline' }}</v-icon>
            <h2>{{ recentPlays.length ? t('home.recentPlays') : t('home.myInstances') }}</h2>
            <v-btn
              icon
              variant="text"
              size="x-small"
              :aria-label="t('home.reloadInstances')"
              :loading="manualRefresh"
              :disabled="launchLoading || instancesLoading"
              @click="refreshList"
            >
              <v-icon size="18">mdi-refresh</v-icon>
              <v-tooltip activator="parent" location="bottom">{{ t('home.reloadInstances') }}</v-tooltip>
            </v-btn>
            <v-btn
              size="small"
              variant="text"
              color="primary"
              to="/instance-manager"
              class="ml-auto"
              append-icon="mdi-chevron-right"
            >
              {{ t('home.instanceListLink') }}
              <span class="ml-1">{{ instances.length }}</span>
            </v-btn>
          </div>
          <ul class="recent-list">
            <li v-for="instance in featuredInstances" :key="instance.id" class="recent-item">
              <InstanceLink :instance="instance" :size="34" :query="{ from: 'home' }">
                {{ versionLabel(instance)
                }}<template v-if="instance.lastPlayed"> · {{ formatLastPlayed(instance.lastPlayed) }}</template>
              </InstanceLink>
              <v-btn
                size="small"
                icon
                variant="tonal"
                color="primary"
                :disabled="checkingAccount || savingSelection || launchLoading || isWaiting(instance.name)"
                :aria-label="`${authStore.isLoggedIn ? buttonLabel(instance.name, activeInstance === instance.name, 'home.launch') : accountAction} ${instance.name}`"
                @click="handleLaunch(instance.name)"
              >
                <v-icon size="20">{{
                  authStore.isLoggedIn
                    ? buttonIcon(instance.name, activeInstance === instance.name)
                    : 'mdi-account-outline'
                }}</v-icon>
                <v-tooltip activator="parent" location="bottom">{{
                  authStore.isLoggedIn
                    ? buttonLabel(instance.name, activeInstance === instance.name, 'home.launch')
                    : accountAction
                }}</v-tooltip>
              </v-btn>
            </li>
          </ul>
        </v-card>

        <v-card variant="flat" color="surface-container" class="quick-panel">
          <div class="home-heading">
            <v-icon size="20">mdi-lightning-bolt-outline</v-icon>
            <h2>{{ t('home.quickActions') }}</h2>
            <v-btn
              v-if="!current"
              size="small"
              class="ml-auto"
              variant="text"
              prepend-icon="mdi-refresh"
              :loading="instancesLoading"
              @click="loadInstances"
              >{{ t('home.reloadInstances') }}</v-btn
            >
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
          <router-link v-if="current" to="/add-instance" class="quick-link">
            <v-icon class="quick-icon">mdi-plus</v-icon>
            <span
              >{{ t('nav.addInstance') }}<small>{{ t('home.addHint') }}</small></span
            >
            <v-icon size="18">mdi-chevron-right</v-icon>
          </router-link>
        </v-card>
      </div>
    </template>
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
  --content-width: 56%;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  justify-content: center;
  min-block-size: clamp(210px, min(32cqi, 35dvh), 320px);
  position: relative;
  isolation: isolate;
  padding: 22px clamp(20px, 4cqi, 48px);
  background: rgb(var(--v-theme-primary-container));
  color: rgb(var(--v-theme-on-primary-container));
}

.landscape::before {
  content: '';
  position: absolute;
  inset: 0 0 0 40%;
  z-index: -1;
  background: url('/twilight.webp') 75% center / cover;
  mask-image: linear-gradient(to right, transparent, rgb(0 0 0 / 10%) 20%, black 52%);
}

.landscape > :not(.launch-actions) {
  max-inline-size: var(--content-width);
}

.edition {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: var(--app-size-body);
  font-weight: 500;
}

.game-title {
  margin-block-start: 8px;
  font-size: clamp(1.75rem, 1rem + 2cqi, 2.5rem);
  font-weight: 600;
  line-height: 1.25;
}

.game-link,
.account-row {
  display: flex;
  align-items: center;
  color: inherit;
  text-decoration: none;
}

.game-link {
  gap: 6px;
  border-radius: 6px;
}
.game-link:is(:hover, :focus-visible) span {
  text-decoration: underline;
  text-underline-offset: 4px;
  text-decoration-thickness: 2px;
}
.game-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 14px;
  margin-block: 8px 0;
  font-size: var(--app-size-body);
}
.game-summary span {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  font-size: var(--app-size-caption);
}

.launch-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  margin-block-start: 22px;
}

.launch-actions .v-btn {
  min-width: 126px;
  height: 44px;
  padding-inline: 18px;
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
  gap: 10px;
  padding: 12px 20px;
  font-size: var(--app-size-body);
}
.account-row:focus-visible {
  outline-offset: -3px;
  border-radius: 0 0 28px 28px;
}
.account-row:hover {
  background: rgb(var(--v-theme-surface-container-high));
}
.account-action {
  margin-inline-start: auto;
  color: rgb(var(--v-theme-primary));
  font-weight: 500;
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
}

.recent-list {
  margin: 0;
  padding: 0;
  list-style: none;
}

.recent-item {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 56px;
  padding: 6px 8px;
  border-radius: 14px;
}

.recent-item:has(.instance-link:hover) {
  background: rgb(var(--v-theme-surface-container-highest));
}

.first-run {
  grid-template-columns: minmax(0, 1fr);
}
.first-run .quick-panel {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px;
  padding: 14px;
  min-block-size: 0;
}
.first-run .home-heading {
  grid-column: 1 / -1;
}
.first-run .quick-link {
  min-block-size: 84px;
}

.quick-link small {
  display: block;
  margin: 2px 0 0;
  font-size: var(--app-size-caption);
  font-weight: 400;
  color: var(--app-muted);
}

.quick-link {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 56px;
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

@media (height < 360px) {
  .home .landscape {
    min-block-size: 0;
    padding-block: 14px;
  }
  .launch-actions {
    margin-block-start: 14px;
  }
}

@container workspace (width < 670px) {
  .home-columns {
    grid-template-columns: minmax(0, 1fr);
  }
  .landscape {
    --content-width: 72%;
  }
  .landscape::before {
    inset-inline-start: 52%;
    background-position: 62% center;
  }
}
@container workspace (width < 580px) {
  .landscape {
    --content-width: 80%;
    padding-block: 18px;
  }
  .landscape::before {
    inset-inline-start: 60%;
  }
  .launch-actions {
    gap: 8px;
  }
  .launch-actions .v-btn {
    min-width: 0;
    padding-inline: 14px;
  }
  .account-row {
    gap: 8px;
    padding-inline: 16px;
  }
  .account-action {
    font-size: var(--app-size-caption);
  }
}
@container workspace (width < 540px) {
  .first-run .quick-panel {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
