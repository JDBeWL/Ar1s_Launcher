<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import type { GameInstance } from '../../types/events';
import InstanceAvatar from './InstanceAvatar.vue';

defineProps<{
  instance: GameInstance;
  size: number;
  query?: { from?: string; search?: string };
}>();
const { t } = useI18n();
</script>

<template>
  <router-link
    class="instance-link"
    :to="{ name: 'instance-detail', params: { name: instance.name }, query }"
    :aria-label="`${t('instanceManager.details')} ${instance.name}`"
  >
    <InstanceAvatar :instance="instance" :size="size" />
    <span class="instance-copy">
      <span class="instance-title">
        <span class="text-truncate">{{ instance.name }}</span>
        <v-icon size="16">mdi-chevron-right</v-icon>
      </span>
      <span class="instance-meta"><slot /></span>
      <span v-if="instance.manualDownloads?.length" class="d-block text-body-small text-warning">
        <v-icon size="14">mdi-file-alert-outline</v-icon>
        {{
          t('installModpack.viewPending', { count: instance.manualDownloads.length }, instance.manualDownloads.length)
        }}
      </span>
    </span>
    <v-tooltip activator="parent" location="bottom" :open-delay="500">
      {{ t('instanceManager.details') }} · {{ instance.name }}
    </v-tooltip>
  </router-link>
</template>

<style scoped>
.instance-link {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 12px;
  min-inline-size: 0;
  border-radius: 12px;
  color: inherit;
  text-decoration: none;
}
.instance-copy {
  min-inline-size: 0;
}
.instance-title {
  display: flex;
  align-items: center;
  gap: 4px;
  font-weight: 600;
}
.instance-title .v-icon {
  color: var(--app-muted);
}
.instance-meta {
  display: block;
  margin-block-start: 2px;
  color: var(--app-muted);
  font-size: var(--app-size-caption);
  line-height: 1rem;
  overflow-wrap: anywhere;
}
.instance-link:is(:hover, :focus-visible) .instance-title,
.instance-link:is(:hover, :focus-visible) .v-icon {
  color: rgb(var(--v-theme-primary));
}
</style>
