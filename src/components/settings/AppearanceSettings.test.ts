// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import { useThemeStore } from '../../stores/theme';
import { configApi } from '../../services';
import { extractWallpaperColors } from '../../theme/wallpaper';
import AppearanceSettings from './AppearanceSettings.vue';

vi.mock('../../services', () => ({ configApi: { saveConfigKey: vi.fn(), getSystemWallpaper: vi.fn() } }));
vi.mock('../../theme/wallpaper', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../theme/wallpaper')>()),
  extractWallpaperColors: vi.fn(),
}));

beforeEach(() => localStorage.clear());
afterEach(() => {
  useThemeStore().$dispose();
  vi.clearAllMocks();
});

it('输入十六进制颜色、拒绝非法值并恢复预设', async () => {
  const wrapper = mountComponent(AppearanceSettings);
  const store = useThemeStore();
  try {
    const input = wrapper.get<HTMLInputElement>('.hex-input input');
    await input.setValue('dA3874');
    await input.trigger('keydown.enter');
    expect(store.seed).toBe('#DA3874');
    expect(input.element.value).toBe('#DA3874');
    await input.setValue('#123');
    await input.trigger('blur');
    expect(wrapper.find('[role=alert]').exists()).toBe(true);
    expect(store.seed).toBe('#DA3874');
    await wrapper.get('input[value=rose]').setValue(true);
    expect(input.element.value).toBe('#9A4050');
    expect(wrapper.find('[role=alert]').exists()).toBe(false);
    await wrapper.get('input[value=vibrant]').setValue(true);
    expect(store.options.scheme).toBe('vibrant');
  } finally {
    wrapper.unmount();
  }
});

it('拖动时预览饱和度，松手时保存一次', async () => {
  const wrapper = mountComponent(AppearanceSettings);
  try {
    const slider = wrapper.getComponent({ name: 'VSlider' });
    slider.vm.$emit('update:modelValue', 70);
    slider.vm.$emit('start', 70);
    slider.vm.$emit('update:modelValue', 0);
    await settle();
    expect(useThemeStore().options.saturation).toBe(0);
    expect(configApi.saveConfigKey).not.toHaveBeenCalled();
    slider.vm.$emit('end', 0);
    await settle();
    expect(configApi.saveConfigKey).toHaveBeenCalledTimes(1);
    expect(configApi.saveConfigKey).toHaveBeenCalledWith('themeOptions', expect.stringContaining('"saturation":0'));
    await wrapper.get('[role="slider"]').trigger('keydown', { key: 'ArrowRight' });
    await wrapper.get('[role="slider"]').trigger('keyup', { key: 'ArrowRight' });
    await settle();
    expect(configApi.saveConfigKey).toHaveBeenCalledWith('themeOptions', expect.stringContaining('"saturation":1'));
  } finally {
    wrapper.unmount();
  }
});

it('应用壁纸主色，允许改选，取色失败保留上一次结果', async () => {
  vi.mocked(extractWallpaperColors).mockResolvedValueOnce(['#112233', '#EE9933']).mockRejectedValueOnce(new Error());
  const wrapper = mountComponent(AppearanceSettings);
  try {
    const upload = wrapper.get('input[type=file]');
    Object.defineProperty(upload.element, 'files', { value: [new File([''], 'local-only.png')] });
    await upload.trigger('change');
    await settle();
    expect(useThemeStore().seed).toBe('#112233');
    await wrapper.get('button[aria-label="#EE9933"]').trigger('click');
    await upload.trigger('change');
    await settle();
    expect(wrapper.find('[role=alert]').exists()).toBe(true);
    expect(useThemeStore().seed).toBe('#EE9933');
    expect(wrapper.findAll('.candidate')).toHaveLength(2);
    expect(localStorage.getItem('themeOptions')).not.toContain('local-only.png');
  } finally {
    wrapper.unmount();
  }
});

it('跟随系统壁纸时显示取色结果并保留风格调节，关闭后恢复手动选择', async () => {
  vi.mocked(configApi.getSystemWallpaper).mockResolvedValue({
    status: 'updated',
    revision: 'test',
    pixels: [80, 50, 100, 255],
  });
  const wrapper = mountComponent(AppearanceSettings);
  try {
    const toggle = wrapper.get<HTMLInputElement>('input[aria-label="跟随系统壁纸"]');
    expect(toggle.element.checked).toBe(false);
    expect(configApi.getSystemWallpaper).not.toHaveBeenCalled();
    await wrapper.get('input[value=rose]').setValue(true);
    await toggle.setValue(true);
    await settle();
    expect(wrapper.get('[role=status]').text()).toContain('#503264');
    expect(wrapper.find('.hex-input').exists()).toBe(false);
    expect(wrapper.find('[role=slider]').exists()).toBe(true);
    expect(configApi.saveConfigKey).toHaveBeenCalledWith(
      'themeOptions',
      expect.stringContaining('"followSystemWallpaper":true'),
    );
    await toggle.setValue(false);
    await settle();
    expect(wrapper.get<HTMLInputElement>('.hex-input input').element.value).toBe('#9A4050');
  } finally {
    wrapper.unmount();
  }
});
