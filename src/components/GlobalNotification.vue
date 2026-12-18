<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useNotificationStore } from '../stores/notificationStore';
import { copyText } from '../utils/clipboard';

const store = useNotificationStore();
const { t } = useI18n();

const expanded = ref(false);
watch(
  () => store.choiceOptions,
  () => {
    expanded.value = false;
  },
);
const visibleOptions = computed(() => store.choiceOptions.filter((opt) => !opt.advanced || expanded.value));
const icons = {
  success: 'mdi-check-circle',
  error: 'mdi-alert-circle',
  warning: 'mdi-alert',
  info: 'mdi-information',
};

// 队列只监听长度变化，挂载前积压的消息也要在挂载后送入。
const ready = ref(false);
onMounted(() => {
  ready.value = true;
});
const messages = computed({
  get: () =>
    ready.value
      ? store.notifications.map((n) => ({
          title: n.title,
          text: n.message,
          prependIcon: icons[n.type],
          class: 'app-notice notice-' + n.type,
          timeout: n.timeout > 0 ? n.timeout : -1,
        }))
      : [],
  set: (remaining) => {
    store.notifications.splice(0, store.notifications.length - remaining.length);
  },
});

async function copyDialogContent() {
  if (await copyText(store.dialogContent)) {
    store.success(t('notifications.copySuccess'));
  } else {
    store.error(t('notifications.copyFailed'));
  }
}
</script>
<template>
  <v-snackbar-queue v-model="messages" location="bottom center" :total-visible="1" variant="flat">
    <template #text="{ item }">
      <span v-if="item.text" class="notice-detail">{{ item.text }}</span>
    </template>
    <template #actions="{ props }">
      <v-btn
        v-bind="props"
        icon="mdi-close"
        variant="text"
        size="small"
        :aria-label="t('common.close')"
        :title="t('common.close')"
      />
    </template>
  </v-snackbar-queue>
  <v-dialog v-model="store.dialogVisible" max-width="520">
    <v-card>
      <v-card-title :class="`text-${store.dialogType}`">
        <v-icon start :color="store.dialogType">{{ icons[store.dialogType] }}</v-icon>
        {{ store.dialogTitle }}
      </v-card-title>
      <v-card-text>
        <pre class="dialog-content">{{ store.dialogContent }}</pre>
      </v-card-text>
      <v-card-actions>
        <v-btn variant="text" prepend-icon="mdi-content-copy" @click="copyDialogContent">{{ t('common.copy') }}</v-btn>
        <v-spacer />
        <v-btn color="primary" @click="store.closeDialog">{{ t('common.confirm') }}</v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>

  <v-dialog v-model="store.confirmVisible" max-width="420" persistent>
    <v-card>
      <v-card-title :class="`text-${store.confirmType}`">
        <v-icon start :color="store.confirmType">{{ icons[store.confirmType] }}</v-icon>
        {{ store.confirmTitle }}
      </v-card-title>
      <v-card-text>
        {{ store.confirmContent }}
      </v-card-text>
      <v-card-actions>
        <v-spacer />
        <v-btn variant="text" @click="store.handleConfirm(false)">{{ t('common.cancel') }}</v-btn>
        <v-btn :color="store.destructive ? 'error' : 'primary'" variant="elevated" @click="store.handleConfirm(true)">{{
          store.destructive ? t('common.delete') : t('common.confirm')
        }}</v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>

  <v-dialog v-model="store.choiceVisible" max-width="560" persistent>
    <v-card>
      <v-card-title class="d-flex align-center justify-space-between py-3 px-4">
        <span :class="`text-${store.choiceType} d-flex align-center`">
          <v-icon start :color="store.choiceType" class="mr-2">{{ icons[store.choiceType] }}</v-icon>
          {{ store.choiceTitle }}
        </span>
        <v-btn icon="mdi-close" variant="text" density="comfortable" size="small" @click="store.handleChoice(null)" />
      </v-card-title>
      <v-divider />
      <v-card-text class="pt-4 choice-content">
        {{ store.choiceContent }}
      </v-card-text>
      <v-card-actions class="d-flex flex-wrap ga-2 px-4 pb-4">
        <v-spacer class="d-none d-sm-flex" />
        <v-btn
          v-if="store.choiceOptions.some((opt) => opt.advanced)"
          variant="text"
          :aria-expanded="expanded"
          :append-icon="expanded ? 'mdi-chevron-up' : 'mdi-chevron-down'"
          @click="expanded = !expanded"
          >{{ t('launch.moreOptions') }}</v-btn
        >
        <v-btn
          v-for="opt in visibleOptions"
          :key="opt.id"
          :color="opt.color || 'primary'"
          :variant="opt.variant || 'elevated'"
          class="text-none flex-grow-1 flex-sm-grow-0"
          @click="store.handleChoice(opt.id)"
        >
          {{ opt.label }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>

<style scoped>
.dialog-content {
  white-space: pre-wrap;
  word-wrap: break-word;
  font-family: inherit;
  margin: 0;
}

/* 诊断报告是多行的，默认会被 HTML 折叠成一坨 */
.choice-content {
  white-space: pre-line;
  max-height: 40vh;
  overflow-y: auto;
}
</style>
