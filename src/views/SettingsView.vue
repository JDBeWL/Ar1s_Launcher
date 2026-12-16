<script setup lang="ts">
import { useDisplay } from 'vuetify';
import { ref, computed, defineAsyncComponent, watch } from 'vue';
import { useI18n } from 'vue-i18n';

const GeneralSettings = defineAsyncComponent(() => import('../components/settings/GeneralSettings.vue'));
const AuthSettings = defineAsyncComponent(() => import('../components/settings/AuthSettings.vue'));
const JavaSettings = defineAsyncComponent(() => import('../components/settings/JavaSettings.vue'));
const MemorySettings = defineAsyncComponent(() => import('../components/settings/MemorySettings.vue'));
const WindowSettings = defineAsyncComponent(() => import('../components/settings/WindowSettings.vue'));
const AdvancedSettings = defineAsyncComponent(() => import('../components/settings/AdvancedSettings.vue'));

const { t } = useI18n();

const props = withDefaults(defineProps<{ section?: 'general' | 'auth' }>(), { section: 'general' });
const activeSection = ref<string>(props.section);
const content = ref<HTMLElement>();
watch(
  () => props.section,
  (section) => (activeSection.value = section),
);
watch(activeSection, () => {
  if (content.value) content.value.scrollTop = 0;
});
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
      <v-list v-else nav density="comfortable" bg-color="transparent">
        <v-list-item
          v-for="section in sections"
          :key="section.id"
          :active="activeSection === section.id"
          :prepend-icon="section.icon"
          :title="section.title"
          class="settings-nav-item"
          :aria-current="activeSection === section.id ? 'true' : undefined"
          @click="activeSection = section.id"
        />
      </v-list>
    </div>

    <div ref="content" class="settings-content">
      <div class="content-wrapper">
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
  gap: 16px;
  max-width: 1170px;
  margin-inline: auto;
  block-size: 100%;
  padding-inline-start: var(--app-gutter);
}

.settings-nav {
  flex: 0 0 clamp(158px, 22cqi, 188px);
  align-self: flex-start;
  margin-block: var(--app-gutter);
  max-height: calc(100% - 2 * var(--app-gutter));
  overflow-y: auto;
  background: rgb(var(--v-theme-surface-container));
  border-radius: var(--app-radius);
}

.settings-nav-item {
  min-height: 48px;
  border-radius: 999px;
  color: rgb(var(--v-theme-on-surface-variant));
}

.settings-nav-item + .settings-nav-item {
  margin-block-start: 4px;
}

.settings-nav-item :deep(.v-icon) {
  font-size: 22px;
  opacity: 1;
}

.settings-nav-item :deep(.v-list-item-title) {
  font-size: var(--app-size-body);
}

.settings-nav-item.v-list-item--active {
  color: rgb(var(--v-theme-on-secondary-container));
  background: rgb(var(--v-theme-secondary-container));
}

.settings-nav-item.v-list-item--active :deep(.v-list-item-title) {
  font-weight: 700;
}

.settings-nav-item.v-list-item--active:not(:hover, :focus-visible) :deep(.v-list-item__overlay) {
  opacity: 0;
}

.settings-content {
  flex: 1;
  overflow-y: auto;
  padding-inline-end: var(--app-gutter);
}

.content-wrapper {
  padding-block: var(--app-gutter);
}

.compact {
  flex-direction: column;
  gap: 0;
  padding: 0;
}

.compact .settings-nav {
  flex: none;
  width: 100%;
  margin: 0;
  background: transparent;
  border: none;
  border-radius: 0;
  border-block-end: 1px solid var(--app-line);
}

.compact .settings-nav :deep(.v-slide-group__container) {
  scrollbar-width: none;
}

.compact .settings-content {
  padding-inline-start: var(--app-gutter);
}
</style>

<style>
.settings-content .settings-group > .v-card {
  margin-block-end: 12px;
}

.settings-group .text-title-medium {
  font-weight: 500;
  font-size: var(--app-size-title);
}

.settings-group .v-card-text > .d-flex > .v-icon:first-child,
.settings-group .v-card-text > .d-flex > .d-flex:first-child > .v-icon:first-child {
  color: rgb(var(--v-theme-primary));
}

.settings-group p:not([class*='mt-']) {
  margin-block-start: 0;
}

/* Vuetify 把 v-alert 的 prepend 图标默认垂直居中，多行提示需手动钉到首行 */
.tip-alert .v-alert__prepend {
  align-self: flex-start;
}
</style>
