<script setup lang="ts">
import { useI18n } from 'vue-i18n';

const model = defineModel<string>({ required: true });
const { t } = useI18n();
</script>

<template>
  <v-btn-toggle v-model="model" mandatory variant="text" color="primary" class="segmented-control">
    <v-btn value="release">{{ t('download.typeRelease') }}</v-btn>
    <v-btn value="snapshot">{{ t('download.typeSnapshot') }}</v-btn>
    <v-btn value="all">{{ t('download.typeAll') }}</v-btn>
  </v-btn-toggle>
</template>
