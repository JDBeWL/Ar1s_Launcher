<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { GameInstance } from '../../types/events';
import { formatLastPlayed } from '../../utils/format';
import InstanceAvatar from './InstanceAvatar.vue';

const props = defineProps<{
  instance: GameInstance;
  launching?: boolean;
}>();

const emit = defineEmits<{
  (e: 'launch', instance: GameInstance): void;
  (e: 'open-folder', instance: GameInstance): void;
  (e: 'open', instance: GameInstance): void;
  (e: 'delete', instance: GameInstance): void;
  (e: 'rename', instance: GameInstance): void;
  (e: 'export-diagnostics', instance: GameInstance): void;
  (e: 'export-modpack', instance: GameInstance): void;
}>();

const { t } = useI18n();

const versionLabel = computed(() => {
  const lt = props.instance.loaderType;
  const gv = props.instance.gameVersion || props.instance.version;
  const lv = props.instance.loaderVersion;

  if (!lt || lt === 'None') {
    return gv || t('loader.vanilla');
  }
  if (lt === 'Modded') {
    return lv ? `${gv} - ${t('loader.modpack')}` : `${gv} - ${t('loader.modded')}`;
  }
  if (lt === 'Unknown') {
    return gv || t('loader.unknownLoader');
  }

  if (lv) {
    return `${gv} - ${lt} ${lv}`;
  }
  return `${gv} - ${lt}`;
});
</script>

<template>
  <v-card color="surface-container" variant="flat" class="h-100 d-flex flex-column">
    <v-card-text class="pa-4 flex-grow-1 d-flex flex-column">
      <div class="d-flex align-center mb-3">
        <InstanceAvatar :instance="instance" :size="40" class="mr-3" />
        <div class="flex-grow-1 min-width-0 mr-2">
          <div class="text-title-medium font-weight-bold text-truncate" :title="instance.name">
            {{ instance.name }}
          </div>
          <div class="text-body-small text-on-surface-variant text-truncate" :title="versionLabel">
            {{ versionLabel }}
          </div>
        </div>

        <v-menu>
          <template v-slot:activator="{ props }">
            <v-btn icon variant="text" size="x-small" :aria-label="t('instanceManager.instanceMenu')" v-bind="props">
              <v-icon size="20">mdi-dots-vertical</v-icon>
            </v-btn>
          </template>
          <v-list density="compact" color="surface-container-high" elevation="4">
            <v-list-item @click="emit('open-folder', instance)">
              <template #prepend>
                <v-icon size="18">mdi-folder-open-outline</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">{{ t('instanceManager.openFolder') }}</v-list-item-title>
            </v-list-item>
            <v-list-item @click="emit('open', instance)">
              <template #prepend>
                <v-icon size="18">mdi-view-dashboard-outline</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">{{ t('instanceManager.details') }}</v-list-item-title>
            </v-list-item>
            <v-list-item @click="emit('export-diagnostics', instance)">
              <template #prepend>
                <v-icon size="18">mdi-zip-box-outline</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">
                {{ t('instanceManager.exportDiagnostics') }}
              </v-list-item-title>
            </v-list-item>
            <v-list-item @click="emit('export-modpack', instance)">
              <template #prepend>
                <v-icon size="18">mdi-package-variant-closed</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">
                {{ t('instanceManager.exportModpack') }}
              </v-list-item-title>
            </v-list-item>
            <v-list-item @click="emit('rename', instance)">
              <template #prepend>
                <v-icon size="18">mdi-pencil-outline</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">{{ t('instanceManager.rename') }}</v-list-item-title>
            </v-list-item>
            <v-divider class="my-1" />
            <v-list-item @click="emit('delete', instance)" color="error">
              <template #prepend>
                <v-icon size="18" color="error">mdi-delete-outline</v-icon>
              </template>
              <v-list-item-title class="text-body-medium">{{ t('instanceManager.delete') }}</v-list-item-title>
            </v-list-item>
          </v-list>
        </v-menu>
      </div>

      <div class="info-row d-flex align-center ga-3 text-body-small text-on-surface-variant mt-auto pt-3 mb-3">
        <div class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-clock-outline</v-icon>
          {{ formatLastPlayed(instance.lastPlayed) }}
        </div>
        <div v-if="instance.modCount" class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-puzzle-outline</v-icon>
          {{ t('loader.modsSuffix', { count: instance.modCount }, instance.modCount) }}
        </div>
        <div v-if="instance.autoMemoryMb" class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-memory</v-icon>
          {{ t('loader.autoMemoryShort', { size: (instance.autoMemoryMb / 1024).toFixed(1) }) }}
        </div>
      </div>

      <v-btn
        variant="tonal"
        color="primary"
        height="36"
        block
        class="launch-btn font-weight-bold"
        :loading="props.launching"
        @click="emit('launch', instance)"
      >
        <v-icon start size="18" class="mr-2">mdi-play</v-icon>
        {{ t('instanceManager.launch') }}
      </v-btn>
    </v-card-text>
  </v-card>
</template>

<style scoped>
.info-row {
  border-top: 1px solid var(--app-line);
  flex-wrap: wrap;
  row-gap: 4px;
}

.min-width-0 {
  min-width: 0;
}
</style>
