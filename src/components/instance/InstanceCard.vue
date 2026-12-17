<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { GameInstance } from '../../types/events';
import { formatLastPlayed } from '../../utils/format';
import InstanceMenu from './InstanceMenu.vue';
import { useInstanceInfo } from '../../composables/useInstanceInfo';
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

const { versionLabel: formatVersion } = useInstanceInfo();
const versionLabel = computed(() => formatVersion(props.instance));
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

        <InstanceMenu
          :instance="instance"
          @open-folder="emit('open-folder', instance)"
          @open="emit('open', instance)"
          @export-diagnostics="emit('export-diagnostics', instance)"
          @export-modpack="emit('export-modpack', instance)"
          @rename="emit('rename', instance)"
          @delete="emit('delete', instance)"
        />
      </div>

      <div class="info-row d-flex align-center ga-3 text-body-small text-on-surface-variant mt-auto pt-3 mb-3">
        <div class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-clock-outline</v-icon>
          {{ formatLastPlayed(instance.lastPlayed) }}
        </div>
        <div v-if="instance.modCount" class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-puzzle-outline</v-icon>
          {{ t('home.modCount', { count: instance.modCount }, instance.modCount) }}
        </div>
        <div v-if="instance.autoMemoryMb" class="d-flex align-center">
          <v-icon size="14" class="mr-1" color="on-surface-variant">mdi-memory</v-icon>
          {{ t('home.autoMemory', { size: (instance.autoMemoryMb / 1024).toFixed(1) }) }}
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
