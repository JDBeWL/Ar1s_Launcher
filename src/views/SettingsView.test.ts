// @vitest-environment happy-dom
import { expect, it } from 'vitest';
import { nextTick } from 'vue';
import { mountComponent } from '../test/mount';
import SettingsView from './SettingsView.vue';
import ThemePalettePicker from '../components/settings/ThemePalettePicker.vue';

it('keeps the same settings panel when switching between tabs and sidebar', async () => {
  const original = window.innerWidth;
  const resize = async (width: number) => {
    window.innerWidth = width;
    window.dispatchEvent(new Event('resize'));
    await nextTick();
  };
  const wrapper = mountComponent(SettingsView, {
    global: { stubs: { GeneralSettings: { template: '<input class="draft" />' }, VTabs: true, VList: true } },
  });
  try {
    await resize(900);
    const input = wrapper.get('.draft').element;
    for (const width of [767, 768]) {
      await resize(width);
      expect(wrapper.find('v-tabs-stub').exists()).toBe(width < 768);
      expect(wrapper.get('.draft').element).toBe(input);
    }
  } finally {
    wrapper.unmount();
    await resize(original);
  }
});

it('groups native palette radios per picker and emits the selected preset', async () => {
  const mountPicker = () => mountComponent(ThemePalettePicker, { props: { modelValue: 'indigo' } });
  const picker = mountPicker();
  const other = mountPicker();
  try {
    const selected = picker.get<HTMLInputElement>('input[type=radio][value=indigo]');
    const ocean = picker.get<HTMLInputElement>('input[type=radio][value=ocean]');
    expect(selected.element.checked).toBe(true);
    expect(ocean.element.name).toBe(selected.element.name);
    expect(ocean.element.name).toBeTruthy();
    await ocean.setValue(true);
    expect(picker.emitted('update:modelValue')).toEqual([['ocean']]);
    expect(other.get<HTMLInputElement>('input[value=indigo]').element.checked).toBe(true);
  } finally {
    picker.unmount();
    other.unmount();
  }
});
