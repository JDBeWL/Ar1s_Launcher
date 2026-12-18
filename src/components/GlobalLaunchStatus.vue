<script setup lang="ts">
import { useGameProcesses } from '../stores/gameProcesses';
import { useNotificationStore } from '../stores/notificationStore';
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useGameLaunch } from '../composables/useGameLaunch';
import { formatBytesPerSecond, formatBytesProgress } from '../utils/format';

const { t } = useI18n();
const games = useGameProcesses();
const dialogs = useNotificationStore();
const {
  javaFeature,
  cancelling,
  cancelRepair,
  activeInstance: launching,
  repairTarget,
  phase,
  repairProgress: progress,
  isRepairing,
} = useGameLaunch();
const activeInstance = computed(() => repairTarget.value ?? launching.value);
const running = computed(() => games.waiting ?? [...games.processes.values()].at(-1)?.instance);
const repairTitle = computed(() =>
  javaFeature.value ? t('launch.installing', { version: javaFeature.value }) : t('home.repairing'),
);
const label = computed(() => {
  if (!activeInstance.value) return games.waiting ? t('launch.waiting') : t('launch.running');
  if (phase.value === 'account') return t('launch.account');
  if (phase.value === 'java') return t('launch.checkingJava');
  if (phase.value === 'files') return t('launch.checkingFiles');
  return t('launch.startingProcess');
});
</script>

<template>
  <div role="status" class="launch-status">
    <template v-if="!isRepairing && !dialogs.choiceVisible && !dialogs.confirmVisible && (activeInstance || running)">
      <v-progress-circular
        v-if="activeInstance || games.waiting"
        size="15"
        width="2"
        indeterminate
        aria-hidden="true"
      />
      <v-icon v-else size="16" color="success">mdi-check-circle-outline</v-icon>
      <span class="text-truncate">{{ label }} · {{ activeInstance || running }}</span>
      <v-btn
        v-if="!activeInstance && games.waiting"
        size="small"
        variant="text"
        :to="{ name: 'instance-detail', params: { name: games.waiting }, query: { tab: 'logs' } }"
        >{{ t('instanceDetail.tabLogs') }}</v-btn
      >
    </template>
  </div>
  <v-dialog :model-value="isRepairing" persistent max-width="380" :aria-label="repairTitle">
    <v-card v-if="progress" color="surface-container-high">
      <v-card-text class="pa-5">
        <h2 class="text-title-large mb-1">{{ repairTitle }}</h2>
        <div class="text-truncate text-on-surface-variant mb-4">{{ activeInstance }}</div>
        <div class="d-flex justify-space-between mb-2">
          <span>{{ progress.status === 'downloading' ? t('home.downloading') : t('home.processing') }}</span>
          <span v-if="progress.total_bytes > 0">{{ progress.percent }}%</span>
        </div>
        <v-progress-linear
          :model-value="progress.percent"
          :indeterminate="!progress.total_bytes"
          :aria-label="repairTitle"
          height="6"
          rounded
          color="primary"
        />
        <div class="d-flex justify-space-between mt-2 text-body-small text-on-surface-variant">
          <span v-if="progress.total_bytes > 0">
            {{ formatBytesProgress(progress.bytes_downloaded) }} / {{ formatBytesProgress(progress.total_bytes) }}
          </span>
          <span v-else>{{ t('home.preparing') }}</span>
          <span v-if="progress.speed > 0">{{ formatBytesPerSecond(progress.speed * 1024) }}</span>
        </div>
      </v-card-text>
      <v-card-actions>
        <v-btn :disabled="cancelling || (!!javaFeature && progress.status !== 'downloading')" @click="cancelRepair">{{
          cancelling ? t('downloadStatus.cancelling') : t('common.cancel')
        }}</v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>

<style scoped>
.launch-status {
  display: flex;
  align-items: center;
  gap: 8px;
  min-inline-size: 0;
  max-inline-size: 38%;
  margin-inline: 8px;
  font-size: var(--app-size-caption);
  color: rgb(var(--v-theme-primary));
}
.launch-status .v-progress-circular {
  flex: none;
}
</style>
