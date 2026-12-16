<script setup lang="ts">
import { Window } from '@tauri-apps/api/window';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { ref, watch, onMounted, onUnmounted, computed } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useTheme, useDisplay } from 'vuetify';
import { useLauncherStore } from './stores/launcherStore';
import { useDownloadStore } from './stores/downloadStore';
import { useAuthStore } from './stores/authStore';
import { useSettingsStore } from './stores/settings';
import { useUiLanguageStore } from './stores/uiLanguage';
import { getThemePalette, getTheme, isValidThemePalette } from './utils/storage';
import { configApi } from './services';
import { logError } from './utils/logger';
import GlobalDownloadStatus from './components/GlobalDownloadStatus.vue';
import GlobalNotification from './components/GlobalNotification.vue';
import CrashReportDialog from './components/CrashReportDialog.vue';

const appWindow = Window.getCurrent();
const isMaximized = ref(false);
let unlistenResized: UnlistenFn | null = null;

const windowControls = {
  minimize: () => appWindow.minimize(),
  toggleMaximize: async () => {
    const maximized = await appWindow.isMaximized();
    if (maximized) {
      await appWindow.unmaximize();
    } else {
      await appWindow.maximize();
    }
  },
  close: () => appWindow.close(),
};

async function syncMaximized() {
  isMaximized.value = await appWindow.isMaximized();
}

// 小窗口用临时抽屉，保留用户在桌面布局下选择的侧栏宽度。
const { width } = useDisplay();
const small = computed(() => width.value < 660);
const drawerOpen = ref(false);
const railPreference = ref<boolean>();
const rail = computed(() => !small.value && (railPreference.value ?? width.value < 860));
watch(small, () => (drawerOpen.value = false));

function toggleRail() {
  if (small.value) drawerOpen.value = !drawerOpen.value;
  else railPreference.value = !rail.value;
}

const theme = useTheme();
const isDarkMode = ref(getTheme() === 'dark');
const themePalette = ref(getThemePalette());

const router = useRouter();
const authStore = useAuthStore();
const settingsStore = useSettingsStore();

// 多实例：切回窗口时把另一实例可能改过的登录态和全局设置重新读一遍
function refreshCrossInstanceState() {
  void authStore.loadAuthStatus();
  void settingsStore.loadSettings();
}

function isTypingTarget(target: EventTarget | null) {
  if (!target || !(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || target.isContentEditable;
}

function handleGlobalShortcut(event: KeyboardEvent) {
  if (isTypingTarget(event.target)) return;
  const isCommand = event.ctrlKey || event.metaKey;
  if (!isCommand || event.altKey) return;

  const key = event.key.toLowerCase();
  if (key === ',') {
    event.preventDefault();
    router.push('/settings');
  } else if (key === 'd') {
    event.preventDefault();
    router.push('/download');
  } else if (key === 'n') {
    event.preventDefault();
    router.push('/add-instance');
  } else if (key === 'i') {
    event.preventDefault();
    router.push('/instance-manager');
  } else if (key === '/') {
    event.preventDefault();
    shortcutHelpVisible.value = !shortcutHelpVisible.value;
  }
}

function getThemeName() {
  return `${isDarkMode.value ? 'dark' : 'light'}-${themePalette.value}`;
}

function applyTheme() {
  theme.change(getThemeName());
  // localStorage 只当首屏缓存，配置文件才是持久化来源
  localStorage.setItem('theme', isDarkMode.value ? 'dark' : 'light');
  localStorage.setItem('themePalette', themePalette.value);
}

async function loadThemeFromConfig() {
  try {
    const [mode, palette] = await Promise.all([
      configApi.loadConfigKey('themeMode'),
      configApi.loadConfigKey('themePalette'),
    ]);
    if (mode === 'dark' || mode === 'light') isDarkMode.value = mode === 'dark';
    if (palette && isValidThemePalette(palette)) themePalette.value = palette;
  } catch (err) {
    logError('Failed to load theme settings', err, 'App');
  }
}

async function persistTheme() {
  try {
    await Promise.all([
      configApi.saveConfigKey('themeMode', isDarkMode.value ? 'dark' : 'light'),
      configApi.saveConfigKey('themePalette', themePalette.value),
    ]);
  } catch (err) {
    logError('Failed to save theme settings', err, 'App');
  }
}

function toggleTheme() {
  isDarkMode.value = !isDarkMode.value;
  applyTheme();
  void persistTheme();
}

function handlePaletteChange(event: Event) {
  const nextPalette = (event as CustomEvent<string>).detail;
  if (nextPalette) {
    themePalette.value = nextPalette;
    applyTheme();
    void persistTheme();
  }
}

const launcherStore = useLauncherStore();
const downloadStore = useDownloadStore();
const uiLanguageStore = useUiLanguageStore();
const { t } = useI18n();

const route = useRoute();
const navItems = computed(() => [
  { to: '/', title: t('nav.launch'), icon: 'mdi-gamepad-variant-outline' },
  { to: '/download', title: t('nav.download'), icon: 'mdi-tray-arrow-down', keys: 'Ctrl+D' },
  { to: '/add-instance', title: t('nav.addInstance'), icon: 'mdi-plus-box-outline', keys: 'Ctrl+N' },
  { to: '/instance-manager', title: t('nav.instanceList'), icon: 'mdi-folder-multiple-outline', keys: 'Ctrl+I' },
]);
const currentSection = computed(() => {
  if (route.name === 'instance-detail') return '/instance-manager';
  if (route.path === '/install-modpack') return '/add-instance';
  return route.path;
});
const pageTitle = computed(() => {
  if (route.name === 'instance-detail') return t('instanceManager.details');
  if (route.path === '/settings') return t('nav.settings');
  return navItems.value.find((item) => item.to === currentSection.value)?.title ?? 'Ar1s Launcher';
});
const shortcutHelpVisible = ref(false);
// 描述随语言切换实时变化，不能存成静态数组
const shortcuts = computed(() => [
  { keys: 'Ctrl + ,', description: t('shell.shortcutSettings') },
  { keys: 'Ctrl + D', description: t('shell.shortcutDownload') },
  { keys: 'Ctrl + N', description: t('shell.shortcutAddInstance') },
  { keys: 'Ctrl + I', description: t('shell.shortcutInstanceList') },
  { keys: 'Ctrl + /', description: t('shell.shortcutHelp') },
]);

onMounted(async () => {
  // 主题和界面语言各自只读一个配置键，彼此没有依赖，串行等于白白多等一轮 IPC。
  // 主题仍要最先「应用」，但读取可以和语言并行
  await Promise.all([loadThemeFromConfig(), uiLanguageStore.load()]);
  applyTheme();

  await Promise.all([launcherStore.subscribe(), downloadStore.init()]);

  window.addEventListener('keydown', handleGlobalShortcut);
  window.addEventListener('theme-palette-changed', handlePaletteChange);
  window.addEventListener('focus', refreshCrossInstanceState);

  // 最大化/还原（含拖动边框放大）都会触发 resized，用它同步按钮图标
  unlistenResized = await appWindow.onResized(() => {
    void syncMaximized();
  });
  await syncMaximized();
});

onUnmounted(() => {
  launcherStore.unsubscribe();
  downloadStore.cleanup();
  window.removeEventListener('keydown', handleGlobalShortcut);
  window.removeEventListener('theme-palette-changed', handlePaletteChange);
  window.removeEventListener('focus', refreshCrossInstanceState);
  unlistenResized?.();
});
</script>

<template>
  <v-app>
    <v-navigation-drawer
      id="launcher-nav"
      :model-value="!small || drawerOpen"
      :temporary="small"
      :mobile-breakpoint="0"
      disable-resize-watcher
      :rail="rail"
      rail-width="64"
      width="176"
      class="launcher-nav"
      color="surface"
      @update:model-value="drawerOpen = $event"
    >
      <template #prepend>
        <div class="launcher-brand" data-tauri-drag-region>
          <img src="/icons/ArisPixel.svg" width="32" height="32" alt="" draggable="false" />
          <span v-if="!rail">Ar1s Launcher</span>
        </div>
      </template>
      <v-list nav class="nav-list" bg-color="transparent">
        <v-list-item
          v-for="item in navItems"
          :key="item.to"
          :prepend-icon="item.icon"
          :title="item.title"
          :aria-label="item.title"
          :aria-current="route.path === item.to ? 'page' : undefined"
          :active="currentSection === item.to"
          :to="item.to"
          class="nav-item"
        >
          <v-tooltip activator="parent" location="right" :disabled="!rail">
            {{ item.title }} <kbd v-if="item.keys" class="shortcut-key">{{ item.keys }}</kbd>
          </v-tooltip>
        </v-list-item>
      </v-list>

      <template #append>
        <v-list nav class="nav-list nav-bottom" bg-color="transparent">
          <v-list-item
            prepend-icon="mdi-cog-outline"
            :title="t('nav.settings')"
            :aria-label="t('nav.settings')"
            :aria-current="route.path === '/settings' ? 'page' : undefined"
            to="/settings"
            class="nav-item"
          >
            <v-tooltip activator="parent" location="right" :disabled="!rail">
              {{ t('nav.settings') }} <kbd class="shortcut-key">Ctrl+,</kbd>
            </v-tooltip>
          </v-list-item>
        </v-list>
      </template>
    </v-navigation-drawer>

    <v-app-bar class="titlebar" data-tauri-drag-region height="44" elevation="0" color="surface">
      <v-btn
        icon="mdi-menu"
        size="small"
        class="ml-3"
        variant="text"
        :aria-label="t('nav.toggleSidebar')"
        aria-controls="launcher-nav"
        :aria-expanded="small ? drawerOpen : !rail"
        @click="toggleRail"
        data-tauri-no-drag
      />
      <h1 class="page-title">{{ pageTitle }}</h1>
      <v-spacer />
      <v-btn
        icon
        size="small"
        data-tauri-no-drag
        variant="text"
        :aria-label="t('shell.shortcutsTitle')"
        @click="shortcutHelpVisible = true"
      >
        <v-icon size="20">mdi-keyboard-outline</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('shell.shortcutsTitle') }} · Ctrl+/</v-tooltip>
      </v-btn>

      <v-btn
        icon
        data-tauri-no-drag
        :aria-label="isDarkMode ? t('shell.lightMode') : t('shell.darkMode')"
        @click="toggleTheme"
        size="small"
        variant="text"
      >
        <v-icon size="19">{{ isDarkMode ? 'mdi-weather-sunny' : 'mdi-weather-night' }}</v-icon>
        <v-tooltip activator="parent" location="bottom">
          {{ isDarkMode ? t('shell.lightMode') : t('shell.darkMode') }}
        </v-tooltip>
      </v-btn>

      <span class="control-divider" />
      <v-btn
        icon
        :aria-label="t('shell.minimize')"
        data-tauri-no-drag
        @click="windowControls.minimize()"
        variant="text"
        class="window-control-btn"
      >
        <v-icon size="20">mdi-minus</v-icon>
      </v-btn>
      <v-btn
        icon
        :aria-label="isMaximized ? t('shell.restore') : t('shell.maximize')"
        data-tauri-no-drag
        @click="windowControls.toggleMaximize()"
        variant="text"
        class="window-control-btn"
      >
        <v-icon size="18">{{ isMaximized ? 'mdi-window-restore' : 'mdi-window-maximize' }}</v-icon>
      </v-btn>
      <v-btn
        icon
        :aria-label="t('shell.closeWindow')"
        data-tauri-no-drag
        @click="windowControls.close()"
        variant="text"
        class="window-control-btn close-btn me-0"
      >
        <v-icon size="20">mdi-close</v-icon>
      </v-btn>
    </v-app-bar>

    <v-main scrollable>
      <router-view />
    </v-main>

    <GlobalDownloadStatus />
    <GlobalNotification />
    <CrashReportDialog />

    <v-dialog v-model="shortcutHelpVisible" max-width="380">
      <v-card color="surface-container-high">
        <v-card-text class="pa-5">
          <div class="text-title-large font-weight-bold mb-4">{{ t('shell.shortcutsTitle') }}</div>
          <div class="shortcut-list">
            <div v-for="s in shortcuts" :key="s.keys" class="shortcut-row">
              <span class="text-body-medium">{{ s.description }}</span>
              <kbd class="shortcut-key-lg">{{ s.keys }}</kbd>
            </div>
          </div>
        </v-card-text>
        <v-card-actions class="pa-4 pt-0">
          <v-spacer />
          <v-btn variant="text" @click="shortcutHelpVisible = false">{{ t('common.close') }}</v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>
  </v-app>
</template>

<style>
.v-main__scroller {
  container: workspace / inline-size;
}

.launcher-nav,
.titlebar {
  border-color: var(--app-line);
}

.titlebar {
  border-block-end: 1px solid var(--app-line);
}

.titlebar .v-toolbar__content,
.launcher-brand > * {
  pointer-events: none;
}

.titlebar .v-btn {
  pointer-events: auto;
  color: rgb(var(--v-theme-on-surface-variant));
}

.page-title {
  font-size: 1.0625rem;
  font-weight: 700;
  margin-inline-start: 10px;
}

.launcher-brand {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  block-size: 44px;
  font-size: 1rem;
  font-weight: 700;
  letter-spacing: -0.25px;
  user-select: none;
}

.launcher-brand img {
  image-rendering: pixelated;
}

.nav-list {
  padding: 16px 10px;
}

.nav-bottom {
  padding-block: 10px;
  border-block-start: 1px solid var(--app-line);
  border-radius: 0;
}

.nav-list .nav-item {
  min-height: 42px;
  padding-inline: 11px;
  color: rgb(var(--v-theme-on-surface-variant));
}

.nav-list .nav-item + .nav-item {
  margin-block-start: 5px;
}

.nav-item .v-list-item-title {
  font-size: 0.875rem;
  font-weight: 500;
}

.nav-item .v-icon {
  font-size: 21px;
  opacity: 1;
}

.nav-item.v-list-item--active {
  background: var(--app-accent-soft);
  color: rgb(var(--v-theme-primary));
}

.nav-item.v-list-item--active .v-list-item-title {
  font-weight: 700;
}

.nav-item.v-list-item--active:not(:hover, :focus-visible) .v-list-item__overlay {
  opacity: 0;
}

.nav-item.v-list-item--active::after {
  content: '';
  position: absolute;
  inset: auto auto auto 0;
  opacity: 1;
  border: none;
  block-size: 18px;
  inline-size: 3px;
  border-radius: 3px;
  background: currentColor;
}

.v-navigation-drawer--rail .nav-item > .v-list-item__content {
  display: none;
}

.control-divider {
  block-size: 18px;
  border-inline-start: 1px solid var(--app-line);
  margin-inline: 10px;
}

.titlebar .window-control-btn {
  width: 42px;
  height: 100%;
  border-radius: 0;
}

.titlebar .close-btn:hover {
  background-color: rgb(var(--v-theme-error));
  color: rgb(var(--v-theme-on-error));
}

@media (height < 355px) {
  .nav-list {
    padding-block: 4px;
  }
  .nav-list .nav-item {
    min-height: 32px;
  }
}

.shortcut-key {
  display: inline-block;
  padding: 1px 5px;
  margin-left: 6px;
  font-size: 11px;
  font-family: inherit;
  line-height: 1.4;
  background: rgba(var(--v-theme-on-surface), 0.12);
  border-radius: 4px;
  color: rgba(var(--v-theme-on-surface), 0.7);
}

.shortcut-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.shortcut-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.shortcut-key-lg {
  display: inline-block;
  padding: 2px 8px;
  font-size: 12px;
  font-family: inherit;
  line-height: 1.5;
  background: rgba(var(--v-theme-on-surface), 0.08);
  border: 1px solid rgba(var(--v-theme-on-surface), 0.15);
  border-radius: 6px;
  color: rgba(var(--v-theme-on-surface), 0.8);
}
</style>
