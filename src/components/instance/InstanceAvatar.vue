<script setup lang="ts">
import { computed } from 'vue';
import type { GameInstance } from '../../types/events';
import { getLoaderIcon } from '../../utils/format';
import BlockIcon from '../BlockIcon.vue';

const props = withDefaults(
  defineProps<{
    instance: GameInstance;
    size?: number;
  }>(),
  {
    size: 44,
  },
);

const isVanilla = computed(() => !props.instance.loaderType || props.instance.loaderType === 'None');
const iconUrl = computed(() => props.instance.iconUrl);
const loaderIcon = computed(() => getLoaderIcon(props.instance.loaderType));
const glyphSize = computed(() => Math.round(props.size * 0.5));
</script>

<template>
  <BlockIcon v-if="isVanilla && !iconUrl" type="release" :width="size" :height="size" />
  <v-avatar v-else :size="size" :color="iconUrl ? 'transparent' : 'primary-container'" rounded="lg">
    <v-img v-if="iconUrl" :src="iconUrl" cover>
      <template #error>
        <v-icon :size="glyphSize" color="primary">{{ loaderIcon }}</v-icon>
      </template>
    </v-img>
    <v-icon v-else :size="glyphSize" color="on-primary-container">{{ loaderIcon }}</v-icon>
  </v-avatar>
</template>
