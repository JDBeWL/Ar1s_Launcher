<script setup lang="ts">
/**
 * 主题色选择器
 *
 * 预设展示主色、次色容器和第三色容器；色块固定取浅色 tone 40，
 * 深色模式的浅色调主色偏粉白，十颗摆一起分不出色相。
 */
import { computed, useId } from 'vue';
import { useI18n } from 'vue-i18n';
import { buildTheme } from '../../theme/md3';
import { THEME_PRESETS } from '../../theme/presets';

const props = defineProps<{ modelValue: string }>();
const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

const { t } = useI18n();

const groupName = useId();
const swatches = computed(() =>
  THEME_PRESETS.map((preset) => {
    const colors = buildTheme(preset.seed).light;
    return {
      id: preset.id,
      label: t(`theme.presets.${preset.id}`),
      primary: colors.primary,
      secondary: colors['secondary-container'],
      tertiary: colors['tertiary-container'],
    };
  }),
);
</script>

<template>
  <div class="palette-grid" role="radiogroup" :aria-label="t('theme.paletteAria')">
    <label
      v-for="swatch in swatches"
      :key="swatch.id"
      class="palette-item"
      :class="{ active: swatch.id === props.modelValue }"
      :style="{ '--swatch': swatch.primary, '--secondary': swatch.secondary, '--tertiary': swatch.tertiary }"
    >
      <input
        type="radio"
        :name="groupName"
        :value="swatch.id"
        :checked="swatch.id === props.modelValue"
        @change="emit('update:modelValue', swatch.id)"
      />
      <span class="swatch">
        <v-icon v-if="swatch.id === props.modelValue" size="18">mdi-check</v-icon>
      </span>
      <span class="label">{{ swatch.label }}</span>
    </label>
  </div>
</template>

<style scoped>
.palette-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(max(62px, 18%), 1fr));
  gap: 14px 6px;
}

@container workspace (width >= 1000px) {
  .palette-grid {
    grid-template-columns: repeat(10, minmax(0, 1fr));
  }
}

.palette-item input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
  cursor: pointer;
}

.palette-item {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 2px 0;
  border: 0;
  background: none;
  color: inherit;
  cursor: pointer;
}

.swatch {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  background: conic-gradient(var(--swatch) 25%, var(--secondary) 25% 50%, var(--tertiary) 50% 75%, var(--swatch) 75%);
  border-radius: 50%;
  box-shadow: inset 0 0 0 1px rgba(var(--v-theme-on-surface), 0.14);
  transition:
    transform 0.15s ease,
    box-shadow 0.15s ease;
}

@media (prefers-reduced-motion: no-preference) {
  .palette-item:hover .swatch {
    transform: scale(1.06);
  }
}

.swatch .v-icon {
  background: rgb(var(--v-theme-surface));
  color: rgb(var(--v-theme-on-surface));
  width: 24px;
  height: 24px;
  border-radius: 50%;
}
.palette-item.active .swatch {
  box-shadow:
    0 0 0 2px rgb(var(--v-theme-surface-container)),
    0 0 0 4px rgb(var(--v-theme-primary));
}

.palette-item input:focus-visible + .swatch {
  box-shadow:
    0 0 0 2px rgb(var(--v-theme-surface-container)),
    0 0 0 4px rgb(var(--v-theme-on-surface));
}

.label {
  font-size: var(--app-size-caption);
  line-height: 1.2;
  color: rgba(var(--v-theme-on-surface), 0.7);
  white-space: nowrap;
}

.palette-item.active .label {
  color: rgb(var(--v-theme-on-surface));
  font-weight: 500;
}
</style>
