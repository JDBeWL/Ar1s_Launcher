// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import ShaderPackBrowserDialog from './ShaderPackBrowserDialog.vue';

const api = vi.hoisted(() => ({
  searchModrinthShaderPacks: vi.fn(),
  searchCurseForgeShaderPacks: vi.fn(),
  installCurseForgeShaderPack: vi.fn(),
  installModrinthShaderPack: vi.fn(),
  selectShaderPack: vi.fn(),
}));
vi.mock('../../services', () => ({ shaderPackApi: api }));
const page = (title: string) => ({ hits: [{ slug: '627557', title, downloads: 5 }], total_hits: 21 });
function mountDialog() {
  return mountComponent(ShaderPackBrowserDialog, {
    props: { instanceName: 'A', modelValue: true, gameVersion: '26.4' },
    global: { stubs: { VDialog: { template: '<div><slot /></div>' } } },
  });
}
async function switchTo(wrapper: ReturnType<typeof mountDialog>, source: string) {
  await wrapper
    .findAll('button')
    .find((button) => button.text() === source)!
    .trigger('click');
  await settle();
}
beforeEach(() => {
  vi.resetAllMocks();
  api.searchModrinthShaderPacks.mockResolvedValue(page('MR pack'));
  api.searchCurseForgeShaderPacks.mockResolvedValue(page('CF pack'));
});

it('切换光影包来源后忽略旧请求并按当前实例提交关键词', async () => {
  const slow = Promise.withResolvers<ReturnType<typeof page>>();
  api.searchModrinthShaderPacks.mockReturnValueOnce(slow.promise);
  const wrapper = mountDialog();
  try {
    await switchTo(wrapper, 'CurseForge');
    slow.resolve(page('MR pack'));
    await settle();
    expect(wrapper.text()).toContain('CF pack');
    expect(wrapper.text()).not.toContain('MR pack');
    const input = wrapper.get('.catalog-search input');
    await input.setValue(' complementary ');
    await input.trigger('keydown.enter');
    await settle();
    expect(api.searchCurseForgeShaderPacks).toHaveBeenLastCalledWith('A', {
      query: 'complementary',
      limit: 10,
      offset: 0,
      sortBy: 'relevance',
    });
    await wrapper.setProps({ instanceName: 'B', gameVersion: '26.3' });
    await settle();
    expect(api.searchCurseForgeShaderPacks).toHaveBeenLastCalledWith('B', expect.objectContaining({ offset: 0 }));
  } finally {
    wrapper.unmount();
  }
});

it('CurseForge 光影安装后启用，安装标志按来源隔离', async () => {
  api.installCurseForgeShaderPack.mockResolvedValue({ fileName: 'pack.zip', name: 'test', versionNumber: '1' });
  const wrapper = mountDialog();
  try {
    await switchTo(wrapper, 'CurseForge');
    await wrapper.get('.v-list-item button').trigger('click');
    await settle();
    expect(api.installCurseForgeShaderPack).toHaveBeenCalledWith('A', '627557');
    expect(api.selectShaderPack).toHaveBeenCalledWith('A', 'pack.zip');
    expect(wrapper.emitted('installed')).toHaveLength(1);
    expect(wrapper.get('.v-list-item button').attributes('disabled')).toBeDefined();
    await switchTo(wrapper, 'Modrinth');
    expect(wrapper.get('.v-list-item button').attributes('disabled')).toBeUndefined();
    expect(api.installModrinthShaderPack).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});
