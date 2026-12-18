/**
 * 前端路由
 * HTML5 history 模式下的懒加载路由
 */
import { createRouter, createWebHistory } from 'vue-router';
import type { RouteRecordRaw } from 'vue-router';

const routes: RouteRecordRaw[] = [
  { path: '/', component: () => import('../views/HomeView.vue') },
  { path: '/download', redirect: '/add-instance?tab=vanilla' },
  {
    path: '/settings',
    component: () => import('../views/SettingsView.vue'),
    props: (route) => ({
      resume: typeof route.query.resume === 'string' ? route.query.resume : undefined,
      section: route.query.section === 'auth' ? 'auth' : 'general',
    }),
  },
  {
    path: '/instance-manager',
    name: 'instance-manager',
    component: () => import('../views/InstanceManagerView.vue'),
  },
  {
    path: '/instance/:name',
    name: 'instance-detail',
    component: () => import('../views/InstanceDetailView.vue'),
  },
  {
    path: '/add-instance',
    component: () => import('../views/AddInstanceView.vue'),
    props: (route) => {
      const tab = route.query.tab;
      return { tab: tab === 'vanilla' || tab === 'online' || tab === 'local' ? tab : 'custom' };
    },
  },
  { path: '/install-modpack', component: () => import('../views/InstallModpackView.vue') },
];

const router = createRouter({
  history: createWebHistory(),
  routes,
});

export default router;
