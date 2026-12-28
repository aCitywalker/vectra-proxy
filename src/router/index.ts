import { createRouter, createWebHashHistory } from 'vue-router'
import OverviewView from '@/views/overview/OverviewView.vue'
import ProfilesView from '@/views/profiles/ProfilesView.vue'
import ProxiesView from '@/views/proxies/ProxiesView.vue'
import RulesView from '@/views/rules/RulesView.vue'
import ConnectionsView from '@/views/connections/ConnectionsView.vue'
import SettingsView from '@/views/settings/SettingsView.vue'

export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/', redirect: '/overview' },
    { path: '/overview', name: 'overview', component: OverviewView, meta: { title: '首页' } },
    { path: '/profiles', name: 'profiles', component: ProfilesView, meta: { title: '订阅管理' } },
    { path: '/proxies', name: 'proxies', component: ProxiesView, meta: { title: '节点管理' } },
    { path: '/rules', name: 'rules', component: RulesView, meta: { title: '代理规则' } },
    {
      path: '/connections',
      name: 'connections',
      component: ConnectionsView,
      meta: { title: '连接管理' },
    },
    { path: '/settings', name: 'settings', component: SettingsView, meta: { title: '设置' } },
  ],
})
