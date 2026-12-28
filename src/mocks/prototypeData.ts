import type {
  ActiveConnection,
  AppSettings,
  LogEntry,
  ProfileItem,
  ProxyGroup,
  RuleEntry,
} from '@/types'

/**
 * PHASE 1 PROTOTYPE MOCK DATA ONLY
 * Clearly separated from real backend integration (Phase 2/3).
 * Never used to disguise fake latency or traffic as live kernel telemetry.
 */

export const MOCK_PROFILES: ProfileItem[] = [
  {
    id: 'mock-prof-1',
    name: '示例订阅 · 亚太高速',
    sourceType: 'remote',
    urlMasked: 'https://sub.example.com/api/v1/client/subscribe?***',
    fileName: 'mock-apac.yaml',
    nodeCount: 12,
    isActive: true,
    status: 'success',
    lastError: null,
    updatedAt: Date.now() - 1000 * 60 * 18,
  },
  {
    id: 'mock-prof-2',
    name: '示例订阅 · 备用线路',
    sourceType: 'remote',
    urlMasked: 'https://backup.example.org/link/config?***',
    fileName: 'mock-backup.yaml',
    nodeCount: 6,
    isActive: false,
    status: 'idle',
    lastError: null,
    updatedAt: Date.now() - 1000 * 60 * 60 * 5,
  },
  {
    id: 'mock-prof-3',
    name: '本地导入配置 · 公司内网规则',
    sourceType: 'local',
    urlMasked: null,
    fileName: 'office-rules.yaml',
    nodeCount: 4,
    isActive: false,
    status: 'success',
    lastError: null,
    updatedAt: Date.now() - 1000 * 60 * 60 * 24 * 2,
  },
]

export const MOCK_PROXY_GROUPS: ProxyGroup[] = [
  {
    name: '节点选择',
    type: 'Selector',
    selected: '香港 · 专线 01',
    nodes: [
      { name: '香港 · 专线 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 38 },
      { name: '香港 · 专线 02', protocol: 'Trojan', delayStatus: 'ok', delayMs: 52 },
      { name: '新加坡 · 优化 01', protocol: 'Hysteria2', delayStatus: 'ok', delayMs: 64 },
      { name: '日本 · 东京 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 79 },
      { name: '日本 · 大阪 02', protocol: 'Shadowsocks', delayStatus: 'untested', delayMs: null },
      { name: '台湾 · 台北 01', protocol: 'Trojan', delayStatus: 'ok', delayMs: 46 },
      { name: '美国 · 洛杉矶 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 168 },
      { name: '美国 · 西雅图 02', protocol: 'TUIC', delayStatus: 'timeout', delayMs: null },
      { name: '英国 · 伦敦 01', protocol: 'VMess', delayStatus: 'ok', delayMs: 224 },
      { name: '德国 · 法兰克福 01', protocol: 'Shadowsocks', delayStatus: 'error', delayMs: null },
    ],
  },
  {
    name: '流媒体服务',
    type: 'Selector',
    selected: '新加坡 · 优化 01',
    nodes: [
      { name: '新加坡 · 优化 01', protocol: 'Hysteria2', delayStatus: 'ok', delayMs: 64 },
      { name: '台湾 · 台北 01', protocol: 'Trojan', delayStatus: 'ok', delayMs: 46 },
      { name: '日本 · 东京 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 79 },
      { name: '美国 · 洛杉矶 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 168 },
    ],
  },
  {
    name: '自动测速',
    type: 'URLTest',
    selected: '香港 · 专线 01',
    nodes: [
      { name: '香港 · 专线 01', protocol: 'VLESS', delayStatus: 'ok', delayMs: 38 },
      { name: '台湾 · 台北 01', protocol: 'Trojan', delayStatus: 'ok', delayMs: 46 },
      { name: '新加坡 · 优化 01', protocol: 'Hysteria2', delayStatus: 'ok', delayMs: 64 },
    ],
  },
]

export const MOCK_RULES: RuleEntry[] = [
  { id: 1, type: 'DOMAIN-SUFFIX', payload: 'github.com', target: '节点选择' },
  { id: 2, type: 'DOMAIN-SUFFIX', payload: 'googleapis.com', target: '节点选择' },
  { id: 3, type: 'DOMAIN-SUFFIX', payload: 'openai.com', target: '节点选择' },
  { id: 4, type: 'DOMAIN-SUFFIX', payload: 'netflix.com', target: '流媒体服务' },
  { id: 5, type: 'DOMAIN-SUFFIX', payload: 'cn', target: 'DIRECT' },
  { id: 6, type: 'GEOIP', payload: 'LAN', target: 'DIRECT' },
  { id: 7, type: 'GEOIP', payload: 'CN', target: 'DIRECT' },
  { id: 8, type: 'MATCH', payload: '兜底规则', target: '节点选择' },
]

export const MOCK_CONNECTIONS: ActiveConnection[] = [
  {
    id: 'conn-101',
    target: 'api.github.com:443',
    network: 'TCP',
    proxyNode: '香港 · 专线 01',
    rule: 'DOMAIN-SUFFIX(github.com)',
    uploadBytes: 184_320,
    downloadBytes: 2_458_624,
    startedAt: Date.now() - 1000 * 142,
  },
  {
    id: 'conn-102',
    target: 'docs.rs:443',
    network: 'TCP',
    proxyNode: '香港 · 专线 01',
    rule: 'MATCH',
    uploadBytes: 42_100,
    downloadBytes: 912_384,
    startedAt: Date.now() - 1000 * 65,
  },
  {
    id: 'conn-103',
    target: 'www.bilibili.com:443',
    network: 'TCP',
    proxyNode: 'DIRECT',
    rule: 'GEOIP(CN)',
    uploadBytes: 95_200,
    downloadBytes: 8_421_120,
    startedAt: Date.now() - 1000 * 310,
  },
]

export const MOCK_INITIAL_LOGS: LogEntry[] = [
  {
    id: 'log-1',
    timestamp: '11:20:01',
    level: 'info',
    source: 'app',
    message: '[Phase 1 原型] Vectra UI 原型已启动（当前使用本地模拟数据，尚未接入真实代理内核）',
  },
  {
    id: 'log-2',
    timestamp: '11:20:02',
    level: 'info',
    source: 'app',
    message: '[安全] 日志脱敏过滤器已启用，订阅凭据与密钥将不会明文输出',
  },
]

export const MOCK_DEFAULT_SETTINGS: AppSettings = {
  autostart: false,
  minimizeToTray: true,
  closeToTray: true,
  autoConnectOnStart: false,
  language: 'zh-CN',
  theme: 'system',
  systemProxy: false,
  tunMode: false,
  mixedPort: 7897,
  httpPort: 7898,
  socksPort: 7899,
  proxyMode: 'rule',
  logLevel: 'info',
  dataDir: '%APPDATA%\\Vectra',
  coreVersion: '未集成（将于 Phase 3 接入 Mihomo）',
}
