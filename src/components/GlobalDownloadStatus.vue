<script setup lang="ts">
import { useI18n } from 'vue-i18n';
import { useDownloadStore } from '../stores/downloadStore';
import { useNotificationStore } from '../stores/notificationStore';
import NotificationDownload from './NotificationDownload.vue';
import { useInstanceCreationStore } from '../composables/useInstanceCreation';
defineProps<{ showCreation?: boolean }>();
const creation = useInstanceCreationStore();
const store = useDownloadStore();
const notices = useNotificationStore();
const { t } = useI18n();
</script>

<template>
  <v-footer v-if="showCreation && creation.showProgress" app height="48" color="surface-container" class="downloads">
    <div class="bar" role="status">
      <v-btn size="small" variant="tonal" color="primary" to="/add-instance">{{
        t('addInstance.customInstall')
      }}</v-btn>
      <span class="summary">{{ creation.effectiveInstanceName }} · {{ creation.progressText }}</span>
      <v-progress-linear
        class="creation-progress"
        :indeterminate="creation.progressIndeterminate"
        :model-value="creation.progressValue"
        height="6"
        rounded
        color="primary"
      />
      <span v-if="!creation.progressIndeterminate">{{ creation.progressValue }}%</span>
    </div>
  </v-footer>
  <v-footer
    v-if="store.isDownloading || store.downloadError || store.queue.length"
    app
    height="48"
    color="surface-container"
    class="downloads"
  >
    <div class="bar">
      <template v-if="store.downloadError">
        <v-icon color="error" size="20">mdi-alert-circle</v-icon>
        <span role="alert" class="summary"
          >{{ store.selectedVersion }} · {{ t('downloadStatus.failed') }} · {{ store.downloadError }}</span
        >
        <v-btn
          variant="text"
          size="small"
          @click="notices.showErrorDialog(t('downloadStatus.title'), store.downloadError)"
          >{{ t('downloadStatus.details') }}</v-btn
        >
        <v-btn variant="tonal" color="primary" size="small" @click="store.resolveFailure(true)">{{
          t('common.retry')
        }}</v-btn>
        <v-btn variant="text" size="small" @click="store.resolveFailure(false)">{{
          store.queue.length ? t('downloadStatus.skip') : t('common.close')
        }}</v-btn>
      </template>
      <NotificationDownload v-else-if="store.isDownloading" />
      <span v-else class="summary">{{ t('downloadStatus.alreadyRunning') }}</span>
      <v-menu v-if="store.queue.length" location="top end" :close-on-content-click="false" max-height="300">
        <template #activator="{ props }">
          <v-btn
            v-bind="props"
            variant="tonal"
            color="primary"
            size="small"
            prepend-icon="mdi-playlist-play"
            :aria-label="t('downloadStatus.queue', { n: store.queue.length })"
            >{{ store.queue.length }}</v-btn
          >
        </template>
        <v-list min-width="230" density="compact">
          <v-list-subheader>{{ t('downloadStatus.queue', { n: store.queue.length }) }}</v-list-subheader>
          <v-list-item v-for="job in store.queue" :key="job.version" :title="job.version">
            <template #append
              ><v-btn
                icon="mdi-close"
                size="small"
                variant="text"
                :aria-label="t('downloadStatus.removeQueued') + ' ' + job.version"
                @click="store.removeQueued(job.version)"
            /></template>
          </v-list-item>
        </v-list>
      </v-menu>
    </div>
  </v-footer>
</template>
<style scoped>
.downloads {
  container: downloads / inline-size;
  padding: 0 var(--app-gutter);
  border-top: 1px solid var(--app-line);
}
.bar {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-width: 0;
  font-size: var(--app-size-body);
}
.summary {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.creation-progress {
  flex: 0 0 22%;
}
@container downloads (width < 560px) {
  .bar {
    gap: 4px;
  }
  .bar :deep(.v-btn) {
    padding-inline: 8px;
    min-width: 0;
  }
}
</style>
