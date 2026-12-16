<script setup lang="ts">
import { computed } from 'vue';
import type { ModrinthModpack } from '../../types/events';

const props = defineProps<{
  modpack: ModrinthModpack;
  selected: boolean;
}>();

const emit = defineEmits<{
  (e: 'select', modpack: ModrinthModpack): void;
}>();

function formatNumber(num: number): string {
  if (num >= 1000000) return (num / 1000000).toFixed(1) + 'M';
  if (num >= 1000) return (num / 1000).toFixed(1) + 'K';
  return num.toString();
}

const ALLOWED_IMAGE_HOSTS = new Set(['cdn.modrinth.com', 'assets.modrinth.com', 'api-file.tudouai.cn']);

function sanitizeModrinthImageUrl(url: string | null | undefined): string {
  if (!url) return '';
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== 'https:') return '';
    if (!ALLOWED_IMAGE_HOSTS.has(parsed.hostname)) return '';
    return url;
  } catch {
    return '';
  }
}

const iconUrl = computed(() => sanitizeModrinthImageUrl(props.modpack.icon_url));
</script>

<template>
  <v-card
    variant="flat"
    color="surface-container"
    class="modpack-card"
    tag="button"
    type="button"
    :aria-label="modpack.title"
    :class="{ 'modpack-card--selected': selected }"
    @click="emit('select', modpack)"
  >
    <v-card-text class="pack-body">
      <div class="d-flex align-start mb-3">
        <v-avatar size="46" rounded="lg" class="pack-art mr-3 flex-shrink-0" color="secondary-container">
          <v-img v-if="iconUrl" :src="iconUrl" cover>
            <template #error>
              <div class="d-flex align-center justify-center w-100 h-100">
                <v-icon size="28" color="on-secondary-container">mdi-package-variant</v-icon>
              </div>
            </template>
          </v-img>
          <v-icon v-else size="28" color="on-secondary-container">mdi-package-variant</v-icon>
        </v-avatar>

        <div class="flex-grow-1 min-width-0">
          <h3 class="pack-title" :title="modpack.title">{{ modpack.title }}</h3>
          <div class="text-body-small text-on-surface-variant text-truncate">{{ modpack.author }}</div>
        </div>
      </div>

      <div class="text-body-medium text-on-surface-variant mb-3 modpack-desc">
        {{ modpack.description }}
      </div>

      <div class="pack-meta">
        <v-chip
          v-for="loader in modpack.loaders.slice(0, 2)"
          :key="loader"
          size="x-small"
          color="primary"
          variant="tonal"
        >
          {{ loader }}
        </v-chip>
        <v-chip v-if="modpack.game_versions.length > 0" size="x-small" color="secondary" variant="tonal">
          {{ modpack.game_versions[0] }}
        </v-chip>
        <div class="d-flex align-center ml-auto text-body-small text-on-surface-variant">
          <v-icon size="16" class="mr-1">mdi-download</v-icon>
          <span>{{ formatNumber(modpack.downloads) }}</span>
        </div>
      </div>
    </v-card-text>
  </v-card>
</template>

<style scoped>
.modpack-card {
  display: flex;
  cursor: pointer;
  text-align: start;
}

.modpack-card:is(:hover, :focus-visible, .modpack-card--selected) {
  box-shadow: inset 0 0 0 2px rgb(var(--v-theme-primary));
}

.pack-body {
  display: flex;
  flex-direction: column;
  padding: 16px;
  min-width: 0;
}

.pack-art {
  border-radius: 10px;
}

.min-width-0 {
  min-width: 0;
}

.pack-title,
.modpack-desc {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: clip;
  overflow-wrap: anywhere;
}

.pack-title {
  font-size: var(--app-size-title);
  line-height: 1.35;
  margin-block-end: 3px;
}

.modpack-desc {
  line-height: 1.55;
}

.pack-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
  margin-block-start: auto;
}
</style>
