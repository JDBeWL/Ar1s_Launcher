// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import ModBrowserDialog from './ModBrowserDialog.vue';

const services = vi.hoisted(() => ({
  modApi: { searchModrinthMods: vi.fn(), installModrinthMod: vi.fn() },
  curseforgeApi: { searchMods: vi.fn(), installMod: vi.fn() },
}));
vi.mock('../../services', () => services);

function mountDialog() {
  return mountComponent(ModBrowserDialog, {
    props: { instanceName: 'A', modelValue: true },
    global: { stubs: { VDialog: { template: '<div><slot /></div>' } } },
  });
}

const success = { installed: [{ name: 'Sodium' }] };

describe('ModBrowserDialog', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    const page = { hits: [{ slug: 'sodium', title: 'Sodium', downloads: 10 }], total_hits: 1 };
    services.modApi.searchModrinthMods.mockResolvedValue(page);
    services.curseforgeApi.searchMods.mockResolvedValue(page);
  });

  it('安装期间切换来源时只标记原来源的模组', async () => {
    const pending = Promise.withResolvers<typeof success>();
    services.modApi.installModrinthMod.mockReturnValue(pending.promise);
    const wrapper = mountDialog();
    await settle();
    await wrapper.get('.v-list-item button').trigger('click');
    await wrapper
      .findAll('button')
      .find((button) => button.text() === 'CurseForge')!
      .trigger('click');
    await settle();
    pending.resolve(success);
    await settle();
    expect(services.curseforgeApi.searchMods).toHaveBeenCalledOnce();
    expect(wrapper.get('.v-list-item button').text()).toBe('安装');
    expect(wrapper.emitted('installed')).toHaveLength(1);
    await wrapper
      .findAll('button')
      .find((button) => button.text() === 'Modrinth')!
      .trigger('click');
    await settle();
    expect(wrapper.get('.v-list-item button').text()).toBe('已安装');
  });

  it('旧实例的安装结果不会影响新实例的安装', async () => {
    const first = Promise.withResolvers<typeof success>();
    const second = Promise.withResolvers<typeof success>();
    services.modApi.installModrinthMod.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const wrapper = mountDialog();
    await settle();
    await wrapper.get('.v-list-item button').trigger('click');
    await wrapper.setProps({ instanceName: 'B' });
    await settle();
    await wrapper.get('.v-list-item button').trigger('click');
    expect(services.modApi.installModrinthMod).toHaveBeenLastCalledWith('B', 'sodium', undefined, true);

    first.resolve(success);
    await settle();
    expect(wrapper.emitted('installed')).toBeUndefined();
    expect(wrapper.get('.v-list-item button').attributes('disabled')).toBeDefined();
    second.resolve(success);
    await settle();
    expect(wrapper.emitted('installed')).toHaveLength(1);
    expect(wrapper.get('.v-list-item button').text()).toBe('已安装');
  });
});
