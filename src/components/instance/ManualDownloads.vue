<script setup lang="ts">
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { openUrl } from '@tauri-apps/plugin-opener';
import { instanceApi, logApi } from '../../services';
import { useNotificationStore } from '../../stores/notificationStore';
import type { CfManualFile } from '../../types/events';
import { copyText } from '../../utils/clipboard';
import { getErrorMessage } from '../../utils/format';

const props = defineProps<{ name: string; files: CfManualFile[]; gameDir?: string }>();
const emit = defineEmits<{ checked: [files: CfManualFile[]] }>();
const { t } = useI18n();
const notifications = useNotificationStore();
const checking = ref(false);
const remaining = ref(false);
// 缺少真实文件名时用下载页 URL 标识待办，列表复查后下标可能发生变化。
const fileNames = ref<Record<string, string>>({});

/** 由后端核验并更新实例元数据，`checked` 仅向父组件报告剩余待办。 */
async function recheck() {
  if (checking.value) return;
  checking.value = true;
  remaining.value = false;
  try {
    const files = await instanceApi.checkManualDownloads(props.name, fileNames.value, props.gameDir);
    remaining.value = files.length > 0;
    emit('checked', files);
  } catch (error) {
    notifications.error(t('installModpack.checkFailed'), getErrorMessage(error));
  } finally {
    checking.value = false;
  }
}

function validUrl(url: string) {
  return /^https:\/\/www\.curseforge\.com\/(minecraft\/|projects\/)/i.test(url);
}

async function openFile(url: string) {
  if (!validUrl(url)) return;
  try {
    await openUrl(url);
  } catch (error) {
    notifications.error(t('installModpack.linkFailed'), getErrorMessage(error));
  }
}

async function openMods() {
  try {
    await logApi.openContent(props.name, 'modsFolder');
  } catch (error) {
    notifications.error(t('instanceDetail.openFolderFailed'), getErrorMessage(error));
  }
}

async function copyUrls() {
  const urls = props.files
    .map((file) => file.url)
    .filter(validUrl)
    .join('\n');
  if (await copyText(urls)) notifications.info(t('installModpack.urlsCopied'));
  else notifications.error(t('installModpack.copyFailed'));
}
</script>

<template>
  <v-alert type="warning" variant="tonal" density="comfortable">
    <template #title>{{ t('installModpack.manualDownloadsTitle', { count: files.length }, files.length) }}</template>
    <div class="text-body-small">{{ t('installModpack.manualDownloadsHint') }}</div>
    <ul class="manual-list my-2">
      <li v-for="file in files" :key="file.url || file.name">
        <button v-if="validUrl(file.url)" type="button" @click="openFile(file.url)">
          {{ file.name }} <v-icon size="14">mdi-open-in-new</v-icon>
        </button>
        <span v-else>{{ file.name }}</span>
        <v-text-field
          v-if="/^projectID \d+ \/ fileID \d+$/.test(file.name)"
          v-model.trim="fileNames[file.url]"
          :label="t('installModpack.manualFileName')"
          density="compact"
          hide-details
          class="mb-2"
        />
      </li>
    </ul>
    <div v-if="remaining" role="status" class="text-body-small mb-2">{{ t('installModpack.stillPending') }}</div>
    <div class="d-flex flex-wrap ga-2">
      <v-btn size="small" variant="text" prepend-icon="mdi-folder-open-outline" @click="openMods">{{
        t('installModpack.openMods')
      }}</v-btn>
      <v-btn
        v-if="files.some((file) => validUrl(file.url))"
        size="small"
        variant="text"
        prepend-icon="mdi-content-copy"
        @click="copyUrls"
        >{{ t('installModpack.copyManualUrls') }}</v-btn
      >
      <v-btn size="small" variant="tonal" color="primary" :loading="checking" @click="recheck">{{
        t('installModpack.recheck')
      }}</v-btn>
    </div>
  </v-alert>
</template>

<style scoped>
.manual-list {
  list-style: none;
  max-block-size: 220px;
  overflow: auto;
  overflow-wrap: anywhere;
}
.manual-list button {
  padding-block: 4px;
  text-align: start;
  text-decoration: underline;
}
</style>
