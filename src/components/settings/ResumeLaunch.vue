<script setup lang="ts">
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useGameLaunch } from '../../composables/useGameLaunch';
const props = defineProps<{ name: string; ready: boolean }>();
const emit = defineEmits<{ flush: [] }>();
const { t } = useI18n();
const router = useRouter();
const { launchInstance, loading } = useGameLaunch();
async function resume() {
  const name = props.name;
  const route = router.currentRoute.value;
  emit('flush');
  if ((await launchInstance(name)) && router.currentRoute.value === route)
    await router.replace({ name: 'instance-detail', params: { name } });
}
</script>
<template>
  <v-alert color="primary" variant="tonal" class="mb-4" role="status">
    {{ t('launch.pending', { name }) }}
    <template #append
      ><v-btn color="primary" variant="flat" :disabled="!ready || loading" @click="resume">{{
        t('launch.resume')
      }}</v-btn></template
    >
  </v-alert>
</template>
