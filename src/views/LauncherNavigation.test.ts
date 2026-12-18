// @vitest-environment happy-dom
import { expect, it } from 'vitest';
import { createMemoryHistory, createRouter, RouterView } from 'vue-router';
import { mountComponent, settle } from '../test/mount';
import router from '../router';

function mountRoute() {
  const testRouter = createRouter({ history: createMemoryHistory(), routes: router.options.routes });
  const wrapper = mountComponent(RouterView, {
    global: {
      plugins: [testRouter],
      stubs: {
        GeneralSettings: { template: '<div class="general" />' },
        AuthSettings: { template: '<div class="auth" />' },
        CustomInstallForm: true,
        ModrinthBrowser: true,
        LocalModpackImport: true,
        VTabs: true,
        VList: true,
        VWindow: true,
      },
    },
  });
  return { testRouter, wrapper };
}

it('从账户快捷入口打开认证页，返回设置入口后显示常规设置', async () => {
  const { testRouter, wrapper } = mountRoute();
  try {
    await testRouter.push('/settings?section=auth');
    await settle();
    expect(wrapper.find('.auth').exists()).toBe(true);
    await testRouter.push('/settings');
    await settle();
    expect(wrapper.find('.general').exists()).toBe(true);
  } finally {
    wrapper.unmount();
  }
});

it('按快捷入口选择安装方式，无效参数回到自定义安装', async () => {
  const { testRouter, wrapper } = mountRoute();
  try {
    await testRouter.push('/download');
    await settle();
    expect(testRouter.currentRoute.value.fullPath).toBe('/add-instance?tab=vanilla');
    expect(wrapper.getComponent({ name: 'VWindow' }).props('modelValue')).toBe('vanilla');
    for (const [tab, expected] of [
      ['local', 'local'],
      ['online', 'online'],
      ['unknown', 'custom'],
    ]) {
      await testRouter.push({ path: '/add-instance', query: { tab } });
      await settle();
      expect(wrapper.getComponent({ name: 'VWindow' }).props('modelValue')).toBe(expected);
    }
  } finally {
    wrapper.unmount();
  }
});
