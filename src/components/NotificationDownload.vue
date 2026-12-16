<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useDownloadStore } from '../stores/downloadStore';
import { formatBytesProgress, formatBytesPerSecond } from '../utils/format';

const store = useDownloadStore();
const { t } = useI18n();
const progress = computed(() => store.downloadProgress);
const remaining = computed(() => {
  const { total_bytes, bytes_downloaded, speed } = progress.value;
  if (speed <= 0 || total_bytes <= bytes_downloaded) return '';
  const seconds = Math.ceil((total_bytes - bytes_downloaded) / (speed * 1024));
  return seconds >= 3600
    ? Math.floor(seconds / 3600) + 'h ' + Math.floor((seconds % 3600) / 60) + 'm'
    : seconds >= 60
      ? Math.floor(seconds / 60) + 'm ' + (seconds % 60) + 's'
      : seconds + 's';
});
</script>
<template>
  <v-progress-linear
    absolute
    location="top"
    :model-value="store.percentage ?? 0"
    :indeterminate="store.percentage === null"
    height="3"
    color="primary"
    :aria-label="t('download.download') + ' ' + store.selectedVersion"
  />
  <v-icon color="primary" size="20">mdi-tray-arrow-down</v-icon>
  <strong class="version" :title="store.selectedVersion">{{ store.selectedVersion }}</strong>
  <span
    class="num-mono text-primary"
    :title="
      progress.total_bytes
        ? formatBytesProgress(progress.bytes_downloaded) + ' / ' + formatBytesProgress(progress.total_bytes)
        : undefined
    "
  >
    {{
      store.cancelling
        ? t('downloadStatus.cancelling')
        : store.percentage === null
          ? t('downloadStatus.preparing')
          : store.percentage.toFixed(1) + '%'
    }}
  </span>
  <v-spacer />
  <span v-if="progress.speed > 0" class="speed num-mono">{{ formatBytesPerSecond(progress.speed * 1024) }}</span>
  <span v-if="remaining" class="eta">{{ t('downloadStatus.remaining') }} {{ remaining }}</span>
  <v-btn
    variant="text"
    size="small"
    :disabled="store.cancelling"
    :aria-label="t('downloadStatus.cancelDownload')"
    @click="store.cancelDownload"
    >{{ t('common.cancel') }}</v-btn
  >
</template>
<style scoped>
.version {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
  font-weight: 500;
}
.speed,
.eta {
  color: var(--app-muted);
  margin-inline-start: 8px;
}
@container downloads (width < 600px) {
  .eta {
    display: none;
  }
}
@container downloads (width < 490px) {
  .speed {
    display: none;
  }
}
</style>
