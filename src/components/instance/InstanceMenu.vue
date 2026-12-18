<script setup lang="ts">
import { useGameLaunch } from '../../composables/useGameLaunch';
import { useI18n } from 'vue-i18n';
import type { GameInstance } from '../../types/events';

defineProps<{
  instance: GameInstance;
}>();

const emit = defineEmits<{
  (e: 'open-folder', instance: GameInstance): void;
  (e: 'open', instance: GameInstance): void;
  (e: 'delete', instance: GameInstance): void;
  (e: 'rename', instance: GameInstance): void;
  (e: 'export-diagnostics', instance: GameInstance): void;
  (e: 'export-modpack', instance: GameInstance): void;
}>();

const { t } = useI18n();
const { checkAndRepair, loading } = useGameLaunch();
</script>
<template>
  <v-menu>
    <template v-slot:activator="{ props }">
      <v-btn
        icon
        variant="text"
        size="small"
        :aria-label="`${t('instanceManager.instanceMenu')} ${instance.name}`"
        v-bind="props"
      >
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
      <v-list-item :disabled="loading" @click="checkAndRepair(instance.name)">
        <template #prepend><v-icon size="18">mdi-wrench-outline</v-icon></template>
        <v-list-item-title class="text-body-medium">{{ t('launch.repair') }}</v-list-item-title>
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
      <v-list-item
        v-if="instance.requiredBy?.length"
        class="text-body-small"
        style="max-width: 260px; overflow-wrap: anywhere"
        >{{ t('launch.requiredBy', { names: instance.requiredBy.join(', ') }) }}</v-list-item
      >
      <v-list-item :disabled="!!instance.requiredBy?.length" @click="emit('rename', instance)">
        <template #prepend>
          <v-icon size="18">mdi-pencil-outline</v-icon>
        </template>
        <v-list-item-title class="text-body-medium">{{ t('instanceManager.rename') }}</v-list-item-title>
      </v-list-item>
      <v-divider class="my-1" />
      <v-list-item :disabled="!!instance.requiredBy?.length" @click="emit('delete', instance)">
        <template #prepend>
          <v-icon size="18" color="error">mdi-delete-outline</v-icon>
        </template>
        <v-list-item-title class="text-body-medium text-error">{{ t('instanceManager.delete') }}</v-list-item-title>
      </v-list-item>
    </v-list>
  </v-menu>
</template>
