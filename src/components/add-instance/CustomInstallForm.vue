<script setup lang="ts">
import { onMounted, computed } from 'vue';
import { storeToRefs } from 'pinia';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import BlockIcon from '../BlockIcon.vue';
import VersionFilter from '../VersionFilter.vue';
import { useInstanceCreationStore } from '../../composables/useInstanceCreation';
import { getLoaderIcon } from '../../utils/format';
import type { ForgeVersion, LoaderVersionInfo } from '../../types/events';

const router = useRouter();
const { t } = useI18n();

const creation = useInstanceCreationStore();
const { fetchAvailableLoaders, fetchModLoaderVersions, fetchVersions, createInstance } = creation;
const {
  loadingVersions,
  versionsFailed,
  loadersFailed,
  loaderVersionsFailed,
  failedLoaderNames,
  selectedVersion,
  searchVersion,
  versionTypeFilter,
  filteredVersions,
  instanceName,
  instanceNameError,
  effectiveInstanceName,
  nameAvailable,
  defaultInstanceName,
  installing,
  showProgress,
  createdName,
  progressStep,
  progressValue,
  progressIndeterminate,
  progressText,
  loadingAvailableLoaders,
  modLoaderTypes,
  selectedModLoaderType,
  modLoaderVersions,
  loadingModLoaderVersions,
  selectedModLoaderVersion,
} = storeToRefs(creation);

// 类型守卫：有 stable 属性即为 LoaderVersionInfo
function hasStableProperty(item: ForgeVersion | LoaderVersionInfo): item is LoaderVersionInfo {
  return 'stable' in item;
}

const canCreate = computed(() => {
  return (
    selectedVersion.value &&
    !installing.value &&
    !instanceNameError.value &&
    (selectedModLoaderType.value === 'None' || selectedModLoaderVersion.value)
  );
});

function getLoaderVersionText(item: ForgeVersion | LoaderVersionInfo | null | undefined): string {
  if (!item) return '';
  if ('version' in item) {
    // ForgeVersion 有 mcversion 字段
    if ('mcversion' in item) {
      return item.version;
    }
    const stableText =
      'stable' in item && item.stable === true
        ? t('customInstall.stableSuffix')
        : 'stable' in item && item.stable === false
          ? t('customInstall.betaSuffix')
          : '';
    return item.version + stableText;
  }
  return String(item);
}

async function handleCreate() {
  if (installing.value) return;
  const origin = router.currentRoute.value;
  const ready = await createInstance();
  const current = router.currentRoute.value;
  const returned = current.path === '/add-instance' && (!current.query.tab || current.query.tab === 'custom');
  if (createdName.value && (origin === current || returned)) {
    await router.push({
      name: 'instance-detail',
      params: { name: createdName.value },
      ...(ready ? {} : { query: { check: 'files' } }),
    });
  }
}

onMounted(() => {
  if (installing.value) return;
  selectedVersion.value = null;
  instanceName.value = '';
  searchVersion.value = '';
  versionTypeFilter.value = 'release';
  fetchVersions();
});
</script>

<template>
  <div class="install-grid">
    <v-card color="surface-container" variant="flat" class="install-form" :inert="installing">
      <section>
        <div class="section-title">
          <h2><span>1</span>{{ t('customInstall.gameVersionTitle') }}</h2>
          <VersionFilter v-model="versionTypeFilter" class="version-filter" />
        </div>
        <v-alert v-if="versionsFailed" type="error" variant="tonal" density="compact">
          {{ t('customInstall.versionsFailed') }}
          <v-btn size="small" variant="text" @click="fetchVersions">{{ t('common.retry') }}</v-btn>
        </v-alert>
        <div v-else class="version-fields">
          <v-select
            v-model="selectedVersion"
            :items="filteredVersions"
            item-title="id"
            item-value="id"
            :loading="loadingVersions"
            :label="t('customInstall.versionLabel')"
            hide-details
            return-object
          >
            <template #prepend-inner>
              <v-icon size="18" color="on-surface-variant">mdi-gamepad-variant</v-icon>
            </template>
            <template #item="{ item, props }">
              <v-list-item v-bind="props">
                <template #append>
                  <v-chip size="x-small" :color="item.type === 'release' ? 'success' : 'warning'" variant="tonal">
                    {{ item.type === 'release' ? t('customInstall.release') : t('customInstall.snapshot') }}
                  </v-chip>
                </template>
              </v-list-item>
            </template>
            <template #no-data>
              <v-list-item>
                <v-list-item-title class="text-on-surface-variant">
                  {{ loadingVersions ? t('customInstall.loading') : t('customInstall.noVersionFound') }}
                </v-list-item-title>
              </v-list-item>
            </template>
          </v-select>

          <v-text-field
            v-model="searchVersion"
            :placeholder="t('customInstall.searchLabel')"
            :aria-label="t('customInstall.searchLabel')"
            hide-details
            clearable
          >
            <template #prepend-inner>
              <v-icon size="18" color="on-surface-variant">mdi-magnify</v-icon>
            </template>
          </v-text-field>
        </div>
      </section>
      <section>
        <div class="section-title">
          <h2>
            <span>2</span>{{ t('customInstall.loaderTitle') }}
            <small>{{ t('customInstall.optional') }}</small>
          </h2>
          <v-progress-circular v-if="loadingAvailableLoaders" indeterminate size="16" width="2" color="primary" />
        </div>
        <v-btn-toggle
          v-model="selectedModLoaderType"
          mandatory
          variant="text"
          color="primary"
          class="segmented-control loader-options"
        >
          <v-btn
            v-for="loader in modLoaderTypes"
            :key="loader.value"
            :value="loader.value"
            :disabled="loader.disabled || !selectedVersion || loadingAvailableLoaders"
          >
            <v-icon start size="16">{{ getLoaderIcon(loader.value, 'select') }}</v-icon>
            {{ loader.title }}
            <v-tooltip
              v-if="
                loader.disabled &&
                selectedVersion &&
                !loadingAvailableLoaders &&
                !loadersFailed &&
                !failedLoaderNames.includes(loader.title)
              "
              activator="parent"
              location="top"
            >
              {{ t('customInstall.loaderUnsupported', { loader: loader.title }) }}
            </v-tooltip>
          </v-btn>
        </v-btn-toggle>

        <v-alert
          v-if="!loadingAvailableLoaders && (loadersFailed || failedLoaderNames.length)"
          class="mt-3"
          type="warning"
          variant="tonal"
          density="compact"
        >
          {{
            loadersFailed
              ? t('customInstall.loadersFailed')
              : t('customInstall.partialLoadersFailed', { names: failedLoaderNames.join(', ') })
          }}
          <v-btn size="small" variant="text" @click="fetchAvailableLoaders">{{ t('common.retry') }}</v-btn>
        </v-alert>
        <p class="text-body-small text-on-surface-variant mt-2">{{ t('customInstall.loaderGuide') }}</p>
        <v-expand-transition>
          <div v-if="selectedModLoaderType !== 'None'" class="mt-3">
            <v-alert v-if="loaderVersionsFailed" type="error" density="compact" variant="tonal">
              {{ t('customInstall.loaderVersionsFailed', { loader: selectedModLoaderType }) }}
              <v-btn size="small" variant="text" @click="fetchModLoaderVersions">{{ t('common.retry') }}</v-btn>
            </v-alert>
            <p v-else-if="!loadingModLoaderVersions && !modLoaderVersions.length" class="field-hint">
              {{ t('customInstall.noLoaderVersion') }}
            </p>
            <v-select
              v-else
              v-model="selectedModLoaderVersion"
              :items="modLoaderVersions"
              :item-title="getLoaderVersionText"
              item-value="version"
              :label="t('customInstall.loaderVersionLabel')"
              :placeholder="t('customInstall.loaderVersionPlaceholder', { loader: selectedModLoaderType })"
              :disabled="loadingModLoaderVersions"
              hide-details
              return-object
            >
              <template #prepend-inner>
                <v-progress-circular
                  v-if="loadingModLoaderVersions"
                  indeterminate
                  size="16"
                  width="2"
                  color="primary"
                  class="mr-1"
                />
                <v-icon v-else size="18" color="on-surface-variant">mdi-tag</v-icon>
              </template>
              <template #item="{ item, props }">
                <v-list-item v-bind="props">
                  <template #append>
                    <v-chip
                      v-if="hasStableProperty(item) && item.stable === true"
                      size="x-small"
                      color="success"
                      variant="tonal"
                    >
                      {{ t('customInstall.stable') }}
                    </v-chip>
                    <v-chip
                      v-else-if="hasStableProperty(item) && item.stable === false"
                      size="x-small"
                      color="warning"
                      variant="tonal"
                    >
                      {{ t('customInstall.beta') }}
                    </v-chip>
                  </template>
                </v-list-item>
              </template>
              <template #no-data>
                <v-list-item>
                  <v-list-item-title class="text-on-surface-variant">
                    {{ loadingModLoaderVersions ? t('customInstall.loading') : t('customInstall.noLoaderVersion') }}
                  </v-list-item-title>
                </v-list-item>
              </template>
            </v-select>
          </div>
        </v-expand-transition>

        <p v-if="!selectedVersion" class="field-hint">
          <v-icon size="15" class="mr-1">mdi-information-outline</v-icon>
          {{ t('customInstall.selectVersionFirst') }}
        </p>
      </section>
      <section>
        <div class="section-title">
          <h2><span>3</span>{{ t('customInstall.nameTitle') }}</h2>
        </div>
        <v-text-field
          v-model="instanceName"
          :aria-label="t('customInstall.nameLabel')"
          :placeholder="defaultInstanceName || t('customInstall.nameLabel')"
          prepend-inner-icon="mdi-pencil-outline"
          :error-messages="instanceNameError || undefined"
          hide-details="auto"
          counter="64"
          maxlength="64"
        >
          <template #append-inner>
            <v-fade-transition>
              <v-icon v-if="nameAvailable" size="18" color="success"> mdi-check-circle </v-icon>
            </v-fade-transition>
          </template>
        </v-text-field>

        <i18n-t keypath="customInstall.nameHint" tag="p" class="field-hint">
          <template #version>
            <strong>{{ defaultInstanceName || t('customInstall.versionIdFallback') }}</strong>
          </template>
        </i18n-t>
      </section>
    </v-card>

    <v-card color="surface-container" variant="flat" class="preview">
      <h2>{{ t('customInstall.preview') }}</h2>
      <div class="preview-id">
        <BlockIcon :type="selectedVersion?.type || 'release'" />
        <strong>{{ effectiveInstanceName || t('customInstall.untitled') }}</strong>
      </div>
      <dl>
        <dt>{{ t('customInstall.gameVersionTitle') }}</dt>
        <dd>{{ selectedVersion?.id || '—' }}</dd>
        <dt>{{ t('customInstall.loaderTitle') }}</dt>
        <dd>{{ selectedModLoaderType === 'None' ? t('loader.vanilla') : selectedModLoaderType }}</dd>
        <template v-if="selectedModLoaderType !== 'None' && selectedModLoaderVersion">
          <dt>{{ t('customInstall.loaderVersionLabel') }}</dt>
          <dd>{{ selectedModLoaderVersion.version }}</dd>
        </template>
      </dl>
      <p v-if="selectedModLoaderType !== 'None'" class="field-hint">{{ t('customInstall.coreHint') }}</p>
      <div v-if="showProgress" role="status" class="install-progress text-body-small">
        <div class="d-flex align-center justify-space-between ga-2 mb-2">
          <span>{{ t('customInstall.stage', { step: progressStep }) }} · {{ progressText }}</span>
          <span v-if="!progressIndeterminate" class="num-mono text-primary">{{ progressValue }}%</span>
        </div>
        <v-progress-linear
          :model-value="progressValue"
          :indeterminate="progressIndeterminate"
          height="6"
          rounded
          color="primary"
        />
      </div>
      <v-btn
        v-else
        block
        color="primary"
        variant="flat"
        height="40"
        prepend-icon="mdi-plus"
        :disabled="!canCreate"
        :loading="installing"
        @click="handleCreate"
      >
        {{ t('customInstall.createInstance') }}
      </v-btn>
    </v-card>
  </div>
</template>

<style scoped>
.install-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) clamp(208px, 30cqi, 300px);
  gap: 16px;
}

.install-form {
  container: form / inline-size;
  padding-inline: 18px;
}

section {
  padding-block: 18px;
}

section + section {
  border-block-start: 1px solid var(--app-line);
}

.section-title,
h2 {
  display: flex;
  align-items: center;
  gap: 10px;
}

.section-title {
  justify-content: space-between;
  flex-wrap: wrap;
  margin-block-end: 12px;
}

h2 {
  font-size: var(--app-size-title);
  font-weight: 700;
}

h2 span {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border-radius: 50%;
  background: var(--app-accent-soft);
  color: rgb(var(--v-theme-primary));
  font-size: var(--app-size-body);
}

h2 small,
.field-hint {
  font-weight: 400;
  color: var(--app-muted);
  font-size: var(--app-size-caption);
}

.field-hint {
  margin-block: 8px 0;
  overflow-wrap: anywhere;
}

.version-fields {
  display: grid;
  grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr);
  gap: 10px;
}

.loader-options.segmented-control > .v-btn {
  padding-inline: 6px;
}

.preview.bg-surface-container {
  background: rgb(var(--v-theme-secondary-container));
  color: rgb(var(--v-theme-on-secondary-container));
}
.preview {
  padding: 18px;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.preview .v-btn {
  flex: none;
}

.preview-id {
  display: grid;
  place-content: center;
  justify-items: center;
  text-align: center;
  gap: 16px;
  padding-block: 12px;
  flex: 1;
  overflow-wrap: anywhere;
}

.preview-id .block-icon {
  width: 64px;
  filter: drop-shadow(0 6px 5px rgba(42, 35, 51, 0.14));
}

dl {
  margin: 0;
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 10px 8px;
  font-size: var(--app-size-body);
  padding-block: 16px 4px;
  border-block-start: 1px solid var(--app-line);
}

dt {
  color: var(--app-muted);
}

dd {
  text-align: end;
  margin: 0;
  font-weight: 500;
  overflow-wrap: anywhere;
}

.install-progress {
  overflow-wrap: anywhere;
}

@container form (width < 450px) {
  .loader-options .v-icon {
    display: none;
  }
}

@container workspace (width < 700px) {
  .install-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .preview h2 {
    display: none;
  }

  .preview-id {
    display: flex;
    align-items: center;
    padding: 0;
  }

  .preview-id .block-icon {
    width: 36px;
  }
}
</style>
