<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { useInstanceInfo } from '../../composables/useInstanceInfo';
import type { GameInstance } from '../../types/events';
import InstanceAvatar from './InstanceAvatar.vue';

const props = defineProps<{ instances: GameInstance[]; selected: string }>();
const emit = defineEmits<{ select: [name: string] }>();
const { t } = useI18n();
const { filterInstances, versionLabel } = useInstanceInfo();
const open = ref(false);
const menu = ref<{ activatorEl?: HTMLElement }>();
const query = ref<string | null>('');
const list = ref<{ focus: (location: 'first') => void }>();
const searchable = computed(() => props.instances.length > 5);
const results = computed(() => filterInstances(props.instances, searchable.value ? query.value : ''));

function select(name: string) {
  open.value = false;
  menu.value?.activatorEl?.focus();
  if (name !== props.selected) emit('select', name);
}

function selectFirst(event: KeyboardEvent) {
  if (!event.isComposing && results.value.length) select(results.value[0].name);
}

function focusResults(event: KeyboardEvent) {
  if (event.isComposing || !list.value) return;
  event.preventDefault();
  list.value.focus('first');
}
</script>

<template>
  <v-menu
    ref="menu"
    v-model="open"
    activator="parent"
    location="bottom start"
    width="320"
    max-height="340"
    :close-on-content-click="false"
    @after-leave="query = ''"
  >
    <v-card color="surface-container-high" class="switcher">
      <v-text-field
        v-if="searchable"
        v-model="query"
        class="ma-2 mb-1"
        autofocus
        hide-details
        clearable
        prepend-inner-icon="mdi-magnify"
        :aria-label="t('instanceManager.searchLabel')"
        :placeholder="t('instanceManager.searchHint')"
        @keydown.down="focusResults"
        @keydown.enter="selectFirst"
      />
      <v-list v-if="results.length" ref="list" density="compact" class="pa-1" bg-color="transparent" prepend-gap="10">
        <v-list-item
          v-for="instance in results"
          :key="instance.id"
          :active="selected === instance.name"
          :aria-current="selected === instance.name ? 'true' : undefined"
          @click="select(instance.name)"
        >
          <template #prepend><InstanceAvatar :instance="instance" :size="30" /></template>
          <v-list-item-title :title="instance.name">{{ instance.name }}</v-list-item-title>
          <v-list-item-subtitle class="text-body-small">{{ versionLabel(instance) }}</v-list-item-subtitle>
          <template #append>
            <v-icon v-if="selected === instance.name" size="18">mdi-check</v-icon>
          </template>
        </v-list-item>
      </v-list>
      <div v-else role="status" class="pa-4 text-center text-on-surface-variant">
        {{ t('instanceManager.noMatchTitle') }}
      </div>
    </v-card>
  </v-menu>
</template>

<style scoped>
.switcher {
  display: flex;
  flex-direction: column;
  box-shadow: var(--app-elevation);
}
.switcher .v-text-field {
  flex: none;
}
.switcher .v-list {
  min-block-size: 0;
  overflow-y: auto;
}
</style>
