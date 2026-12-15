<script setup lang="ts">
import { useDisplay } from 'vuetify';
import { ref, computed, defineAsyncComponent } from 'vue';
import { useI18n } from 'vue-i18n';

const GeneralSettings = defineAsyncComponent(() => import('../components/settings/GeneralSettings.vue'));
const AuthSettings = defineAsyncComponent(() => import('../components/settings/AuthSettings.vue'));
const JavaSettings = defineAsyncComponent(() => import('../components/settings/JavaSettings.vue'));
const MemorySettings = defineAsyncComponent(() => import('../components/settings/MemorySettings.vue'));
const WindowSettings = defineAsyncComponent(() => import('../components/settings/WindowSettings.vue'));
const AdvancedSettings = defineAsyncComponent(() => import('../components/settings/AdvancedSettings.vue'));

const { t } = useI18n();

const activeSection = ref('general');
const { width } = useDisplay();
const isSmallScreen = computed(() => width.value < 768);

const sections = computed(() => [
  { id: 'general', title: t('settings.sections.general'), icon: 'mdi-cog-outline' },
  { id: 'auth', title: t('settings.sections.auth'), icon: 'mdi-account-circle-outline' },
  { id: 'java', title: t('settings.sections.java'), icon: 'mdi-language-java' },
  { id: 'memory', title: t('settings.sections.memory'), icon: 'mdi-memory' },
  { id: 'window', title: t('settings.sections.window'), icon: 'mdi-monitor' },
  { id: 'advanced', title: t('settings.sections.advanced'), icon: 'mdi-tune-variant' },
]);
</script>

<template>
  <div class="settings-container" :class="{ compact: isSmallScreen }">
    <div class="settings-nav">
      <div class="nav-header pa-4">
        <h1 class="text-headline-small font-weight-bold">{{ t('settings.title') }}</h1>
        <p class="text-body-medium text-on-surface-variant mt-1">{{ t('settings.subtitle') }}</p>
      </div>
      <v-tabs
        v-if="isSmallScreen"
        v-model="activeSection"
        color="primary"
        density="comfortable"
        class="px-2"
        show-arrows
      >
        <v-tab
          v-for="section in sections"
          :key="section.id"
          :value="section.id"
          :prepend-icon="section.icon"
          size="small"
        >
          {{ section.title }}
        </v-tab>
      </v-tabs>
      <v-list v-else nav density="comfortable" class="px-2" bg-color="transparent">
        <v-list-item
          v-for="section in sections"
          :key="section.id"
          :active="activeSection === section.id"
          :prepend-icon="section.icon"
          :title="section.title"
          class="mb-1 settings-nav-item"
          @click="activeSection = section.id"
        />
      </v-list>
    </div>

    <div class="settings-content">
      <div class="content-wrapper" :class="isSmallScreen ? 'pa-4' : 'pa-6'">
        <GeneralSettings v-if="activeSection === 'general'" />
        <AuthSettings v-else-if="activeSection === 'auth'" />
        <JavaSettings v-else-if="activeSection === 'java'" />
        <MemorySettings v-else-if="activeSection === 'memory'" />
        <WindowSettings v-else-if="activeSection === 'window'" />
        <AdvancedSettings v-else-if="activeSection === 'advanced'" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.settings-container {
  display: flex;
  height: calc(100vh - 64px);
  overflow: hidden;
}

.compact {
  flex-direction: column;
}

.compact .settings-nav {
  width: 100%;
  margin: 0;
  background: transparent;
  border-radius: 0;
  max-height: none;
}

.compact .nav-header {
  padding-bottom: 0 !important;
  border-bottom: none;
}

.settings-nav {
  width: 220px;
  min-width: 220px;
  background-color: rgb(var(--v-theme-surface-container));
  overflow-y: auto;
  margin: 12px 0 12px 12px;
  border-radius: 16px;
  max-height: calc(100vh - 64px - 24px);
}

.nav-header {
  border-bottom: 1px solid rgb(var(--v-theme-outline-variant));
  border-radius: 16px 16px 0 0;
}

.settings-nav-item.v-list-item--active {
  background: rgb(var(--v-theme-secondary-container));
  color: rgb(var(--v-theme-on-secondary-container));
}

.settings-content {
  flex: 1;
  overflow-y: auto;
}

.content-wrapper {
  max-width: 900px;
}
</style>

<style>
.settings-group {
  margin-bottom: 32px;
}

/* Vuetify 把 v-alert 的 prepend 图标默认垂直居中，多行提示需手动钉到首行 */
.tip-alert .v-alert__prepend {
  align-self: flex-start;
}
</style>
