<template>
  <v-container fluid class="page-container add-page">
    <v-tabs v-model="installType" color="primary" class="install-tabs" height="42">
      <v-tab value="custom">
        <v-icon start size="20">mdi-tune-variant</v-icon>
        {{ t('addInstance.customInstall') }}
      </v-tab>
      <v-tab value="online">
        <v-icon start size="20">mdi-package-variant-closed</v-icon>
        {{ t('addInstance.modpack') }}
      </v-tab>
      <v-tab value="local">
        <v-icon start size="20">mdi-file-import-outline</v-icon>
        {{ t('addInstance.fromFile') }}
      </v-tab>
    </v-tabs>

    <v-window v-model="installType">
      <v-window-item value="custom">
        <CustomInstallForm />
      </v-window-item>

      <v-window-item value="online">
        <ModrinthBrowser v-model:source="selectedPlatform" />
      </v-window-item>

      <v-window-item value="local">
        <LocalModpackImport />
      </v-window-item>
    </v-window>
  </v-container>
</template>

<script setup lang="ts">
import { ref, defineAsyncComponent, watch } from 'vue';
import { useI18n } from 'vue-i18n';

const CustomInstallForm = defineAsyncComponent(() => import('../components/add-instance/CustomInstallForm.vue'));
const ModrinthBrowser = defineAsyncComponent(() => import('../components/add-instance/ModrinthBrowser.vue'));
const LocalModpackImport = defineAsyncComponent(() => import('../components/add-instance/LocalModpackImport.vue'));

const { t } = useI18n();

const props = defineProps<{ tab: 'custom' | 'online' | 'local' }>();
const installType = ref(props.tab);
watch(
  () => props.tab,
  (tab) => (installType.value = tab),
);
const selectedPlatform = ref<'modrinth' | 'curseforge'>('modrinth');
</script>

<style scoped>
.add-page {
  padding-block-start: 10px;
}

.install-tabs {
  border-block-end: 1px solid var(--app-line);
  margin-block-end: 18px;
}

.install-tabs :deep(.v-tab) {
  padding-inline: 20px;
  font-weight: 500;
  font-size: var(--app-size-body);
  border-radius: 8px 8px 0 0;
}

.install-tabs :deep(.v-tab--selected) {
  font-weight: 700;
}

@container workspace (width < 550px) {
  .install-tabs :deep(.v-tab) {
    flex: 1;
    padding-inline: 10px;
  }
}
</style>
