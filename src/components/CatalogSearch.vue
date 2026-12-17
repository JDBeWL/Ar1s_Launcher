<script setup lang="ts">
const query = defineModel<string | null>({ required: true });
const source = defineModel<'modrinth' | 'curseforge'>('source');
defineProps<{ label: string; placeholder: string }>();
const emit = defineEmits<{ enter: [event: KeyboardEvent]; submit: [] }>();
</script>
<template>
  <div class="catalog-search">
    <v-btn-toggle v-if="source" v-model="source" mandatory variant="text" color="primary" class="segmented-control">
      <v-btn value="modrinth" prepend-icon="mdi-alpha-m-circle-outline">Modrinth</v-btn>
      <v-btn value="curseforge" prepend-icon="mdi-fire">CurseForge</v-btn>
    </v-btn-toggle>
    <v-text-field
      v-model="query"
      :aria-label="label"
      :placeholder="placeholder"
      prepend-inner-icon="mdi-magnify"
      hide-details
      clearable
      @keydown.enter="emit('enter', $event)"
    >
      <template #append-inner>
        <v-btn
          icon="mdi-arrow-right"
          size="x-small"
          color="primary"
          variant="text"
          :aria-label="label"
          @click="emit('submit')"
        />
      </template>
    </v-text-field>
  </div>
</template>
<style scoped>
.catalog-search {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.catalog-search .v-text-field {
  flex: 1 1 280px;
  min-width: 0;
}
.segmented-control {
  flex: none;
}
</style>
