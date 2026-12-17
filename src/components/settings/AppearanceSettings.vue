<script setup lang="ts">
import { computed, onUnmounted, ref, useId, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useThemeStore } from '../../stores/theme';
import { CONTRAST_LEVELS, contrastRatio, isHexColor, previewAccents, THEME_SCHEMES } from '../../theme/md3';
import { extractWallpaperColors } from '../../theme/wallpaper';
import ThemePalettePicker from './ThemePalettePicker.vue';

const { t } = useI18n();
const store = useThemeStore();
const schemeGroup = useId();
const fileInput = ref<HTMLInputElement>();
const extracting = ref(false);
const extractionFailed = ref(false);
const hex = ref(store.seed);
const invalidHex = ref(false);
let disposed = false;
onUnmounted(() => (disposed = true));

function syncHex() {
  hex.value = store.seed;
  invalidHex.value = false;
}
watch(() => store.seed, syncHex);

function selectColor(value: string) {
  store.selectPalette(value);
  syncHex();
}

function setWallpaperFollow(enabled: boolean | null) {
  store.updateOptions({ followSystemWallpaper: enabled === true });
  extractionFailed.value = false;
  syncHex();
}

function commitHex() {
  const value = hex.value.trim().replace(/^#?/, '#').toUpperCase();
  if (!isHexColor(value)) {
    invalidHex.value = true;
    return;
  }
  if (value !== store.seed) selectColor(value);
  else syncHex();
}

async function pickWallpaper() {
  const input = fileInput.value;
  const file = input?.files?.[0];
  if (!input || !file) return;
  input.value = '';
  extracting.value = true;
  extractionFailed.value = false;
  const previous = store.palette;
  try {
    const colors = await extractWallpaperColors(file);
    if (disposed || store.options.followSystemWallpaper) return;
    if (!colors.length) {
      extractionFailed.value = true;
      return;
    }
    store.updateOptions({ wallpaperColors: colors });
    if (store.palette === previous) selectColor(colors[0]);
  } catch {
    extractionFailed.value = true;
  } finally {
    extracting.value = false;
  }
}

const schemes = computed(() =>
  THEME_SCHEMES.map((scheme) => ({
    scheme,
    colors: previewAccents(
      store.seed,
      { scheme, saturation: store.options.saturation, contrast: store.contrast },
      store.mode,
    ),
  })),
);
const levels = computed(() => [
  { value: 'system' as const, title: `${t('theme.levels.system')} · ${t(`theme.levels.${store.systemContrast}`)}` },
  ...CONTRAST_LEVELS.map((value) => ({ value, title: t(`theme.levels.${value}`) })),
]);
const ratio = computed(() => {
  const colors = store.colors[store.mode];
  return contrastRatio(colors.primary, colors.background).toFixed(1);
});

// 点击轨道时 Vuetify 会在 start 之前先发一次更新，键盘调节则没有 end。
let saturationChanged = false;
function previewSaturation(saturation: number) {
  store.previewSaturation(saturation);
  saturationChanged = true;
}

function saveSaturation() {
  if (!saturationChanged) return;
  saturationChanged = false;
  store.updateOptions({ saturation: store.options.saturation });
}
onUnmounted(saveSaturation);

function reset() {
  store.resetColors();
  syncHex();
  extractionFailed.value = false;
}
</script>

<template>
  <div class="settings-group appearance">
    <v-card variant="flat" color="surface-container">
      <v-card-text class="pa-4">
        <div class="d-flex align-center justify-space-between mb-4">
          <h2 class="text-title-medium">{{ t('theme.title') }}</h2>
          <v-btn
            variant="text"
            size="small"
            color="primary"
            prepend-icon="mdi-restore"
            :disabled="extracting"
            @click="reset"
          >
            {{ t('theme.reset') }}
          </v-btn>
        </div>
        <div class="d-flex align-center justify-space-between">
          <div>
            <div class="text-body-medium">{{ t('theme.followWallpaper') }}</div>
            <p class="text-body-small text-on-surface-variant">{{ t('theme.followHint') }}</p>
          </div>
          <v-switch
            :model-value="store.options.followSystemWallpaper"
            :aria-label="t('theme.followWallpaper')"
            :disabled="extracting"
            class="flex-grow-0 ml-3"
            density="compact"
            hide-details
            @update:model-value="setWallpaperFollow"
          />
        </div>
        <v-divider class="my-4" />
        <div v-if="store.options.followSystemWallpaper" class="color-controls" role="status">
          <span class="current-color" :style="{ backgroundColor: store.seed }" />
          <div>
            <div class="text-body-medium">{{ t('theme.currentColor', { color: store.seed }) }}</div>
            <p v-if="store.wallpaperUnavailable" class="text-body-small text-on-surface-variant">
              {{ t('theme.systemUnavailable') }}
            </p>
            <p v-else-if="!store.systemSeed" class="text-body-small text-on-surface-variant">
              {{ t('theme.readingWallpaper') }}
            </p>
          </div>
        </div>
        <template v-else>
          <ThemePalettePicker :model-value="store.palette" @update:model-value="selectColor" />
          <v-divider class="my-4" />
          <div class="color-controls">
            <input
              class="custom-color"
              type="color"
              :value="store.seed"
              :title="t('theme.seed')"
              :aria-label="t('theme.seed')"
              @change="selectColor(($event.target as HTMLInputElement).value.toUpperCase())"
            />
            <v-text-field
              v-model="hex"
              class="hex-input"
              :label="t('theme.hex')"
              :error="invalidHex"
              :aria-invalid="invalidHex"
              hide-details
              spellcheck="false"
              autocomplete="off"
              @update:model-value="invalidHex = false"
              @blur="commitHex"
              @keydown.enter.prevent="commitHex"
              @keydown.esc="syncHex"
            />
            <input
              ref="fileInput"
              type="file"
              accept="image/png,image/jpeg,image/webp,image/bmp,image/avif"
              hidden
              @change="pickWallpaper"
            />
            <v-btn
              color="primary"
              variant="tonal"
              prepend-icon="mdi-image-outline"
              :loading="extracting"
              @click="fileInput?.click()"
            >
              {{ t('theme.wallpaper') }}
            </v-btn>
          </div>
          <p v-if="invalidHex" class="text-body-small text-error mt-2" role="alert">{{ t('theme.invalidHex') }}</p>
          <p v-if="extractionFailed" class="text-body-small text-error mt-2" role="alert">
            {{ t('theme.wallpaperError') }}
          </p>
          <p v-else class="text-body-small text-on-surface-variant mt-2">{{ t('theme.wallpaperHint') }}</p>
          <div
            v-if="store.options.wallpaperColors.length"
            role="group"
            :aria-label="t('theme.candidates')"
            class="candidates mt-3"
          >
            <button
              v-for="color in store.options.wallpaperColors"
              :key="color"
              class="candidate"
              type="button"
              :style="{ backgroundColor: color }"
              :title="color"
              :aria-label="color"
              :aria-pressed="color === store.seed"
              @click="selectColor(color)"
            >
              <v-icon v-if="color === store.seed" size="16" class="selected-icon">mdi-check</v-icon>
            </button>
            <v-btn variant="text" size="small" @click="store.updateOptions({ wallpaperColors: [] })">
              {{ t('theme.clear') }}
            </v-btn>
          </div>
        </template>
      </v-card-text>
    </v-card>
    <v-card variant="flat" color="surface-container">
      <v-card-text class="pa-4">
        <h2 class="text-title-medium mb-3">{{ t('theme.scheme') }}</h2>
        <div class="schemes" role="radiogroup" :aria-label="t('theme.scheme')">
          <label v-for="{ scheme, colors } in schemes" :key="scheme">
            <input
              type="radio"
              :name="schemeGroup"
              :value="scheme"
              :checked="store.options.scheme === scheme"
              @change="store.updateOptions({ scheme })"
            />
            <span class="sample" aria-hidden="true">
              <span v-for="(color, index) in colors" :key="index" :style="{ backgroundColor: color }"></span>
            </span>
            {{ t(`theme.schemes.${scheme}`) }}
          </label>
        </div>
        <div class="d-flex align-center justify-space-between mt-4">
          <span class="text-body-medium">{{ t('theme.saturation') }}</span>
          <span class="text-body-medium text-primary">{{ store.options.saturation }}%</span>
        </div>
        <v-slider
          color="primary"
          :aria-label="t('theme.saturation')"
          :model-value="store.options.saturation"
          :min="0"
          :max="200"
          :step="1"
          hide-details
          @update:model-value="previewSaturation"
          @end="saveSaturation"
          @keyup="saveSaturation"
        />
        <div class="contrast-row mt-2">
          <v-select
            :label="t('theme.contrast')"
            :model-value="store.options.contrast"
            :items="levels"
            hide-details
            @update:model-value="store.updateOptions({ contrast: $event })"
          />
          <p class="text-body-small text-on-surface-variant">{{ t('theme.ratio', { ratio }) }}</p>
        </div>
      </v-card-text>
    </v-card>
  </div>
</template>

<style scoped>
.appearance {
  container-type: inline-size;
}

.color-controls,
.candidates,
.contrast-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
}

.custom-color,
.current-color,
.candidate {
  width: 38px;
  height: 38px;
  flex: none;
  border: 1px solid rgba(var(--v-theme-on-surface), 0.24);
  border-radius: 50%;
  padding: 0;
  overflow: hidden;
}

.custom-color,
.candidate {
  cursor: pointer;
}

.current-color + div {
  flex: 1;
}

.custom-color::-webkit-color-swatch-wrapper {
  padding: 0;
}

.custom-color::-webkit-color-swatch {
  border: 0;
}

.hex-input {
  flex: 1 1 120px;
}

.contrast-row .v-select {
  flex: 1 1 180px;
}

.contrast-row p {
  flex: 1 1 180px;
}

.candidates button[aria-pressed='true'] {
  box-shadow:
    0 0 0 2px rgb(var(--v-theme-surface-container)),
    0 0 0 4px rgb(var(--v-theme-primary));
}

.selected-icon {
  border-radius: 50%;
  background: rgb(var(--v-theme-surface));
  color: rgb(var(--v-theme-on-surface));
  width: 22px;
  height: 22px;
}

.schemes {
  display: grid;
  grid-template-columns: repeat(5, minmax(min-content, 1fr));
  gap: 6px;
}

.schemes label {
  position: relative;
  display: grid;
  justify-items: center;
  align-content: start;
  gap: 6px;
  border-radius: 12px;
  background: rgb(var(--v-theme-surface));
  font-size: var(--app-size-caption);
  line-height: 1.3;
  padding: 12px 2px;
  text-align: center;
}

.schemes input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
  cursor: pointer;
}

.schemes label:has(:checked) {
  box-shadow: inset 0 0 0 2px rgb(var(--v-theme-primary));
  font-weight: 600;
}

.schemes label:has(:focus-visible),
.candidates button:focus-visible,
.custom-color:focus-visible {
  outline: 2px solid currentColor;
  outline-offset: 3px;
}

.sample {
  display: flex;
}

.sample span {
  width: 22px;
  height: 22px;
  border-radius: 50%;
  box-shadow: 0 0 0 2px rgb(var(--v-theme-surface));
}

.sample span + span {
  margin-left: -5px;
}

@container (width < 432px) {
  .schemes {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
</style>
