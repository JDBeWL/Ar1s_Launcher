/**
 * 前后端事件与命令载荷类型
 * 字段命名按后端对应结构保持 snake_case 或 camelCase
 */
export type DownloadStatus = 'downloading' | 'completed' | 'cancelled' | 'error';

export interface DownloadProgress {
  operation_id?: string;
  owner?: 'queue' | 'pack' | 'background' | 'creation' | 'internal';
  bytes_downloaded: number;
  total_bytes: number;
  speed: number;
  status: DownloadStatus;
  percent: number;
  error?: string;
}

export type ManagedJavaState = 'notInstalled' | 'installed' | 'broken';
export type JavaDownloadPhase = 'downloading' | 'extracting' | 'completed' | 'cancelled' | 'error';

export interface JavaDownloadOption {
  feature: number;
  releaseName: string;
  packageName: string;
  size: number;
  state: ManagedJavaState;
  installedVersion?: string;
  installedPath?: string;
}

export interface JavaDownloadProgress {
  feature: number;
  phase: JavaDownloadPhase;
  bytesDownloaded: number;
  totalBytes: number;
  speed: number;
  percent: number;
  error?: string;
}

export interface GameExitPayload {
  code: number | null;
  signal: string | null;
}

export type LaunchCommandPayload = string;

export interface MinecraftVersion {
  id: string;
  type: 'release' | 'snapshot' | 'old_beta' | 'old_alpha';
  url: string;
  time: string;
  releaseTime: string;
}

export interface VersionManifest {
  latest: {
    release: string;
    snapshot: string;
  };
  versions: MinecraftVersion[];
}

// 对应后端 MemoryStats，snake_case
export interface MemoryStats {
  total_memory_mb: number;
  used_memory_mb: number;
  available_memory_mb: number;
  memory_usage_percent: number;
}

export interface InstanceDeletionInfo {
  target: string;
  worlds: number;
  backups: number;
  bytes: number;
}

// 对应后端 InstanceInfo，camelCase
export interface UpdateReport<T> {
  total: number;
  matched: number;
  updates: T[];
}
export interface GameInstance {
  id: string;
  name: string;
  version: string;
  path: string;
  createdTime?: string;
  loaderType?: string;
  loaderVersion?: string;
  gameVersion?: string;
  lastPlayed?: number;
  modCount?: number;
  requiredBy?: string[];
  isModpack?: boolean;
  manualDownloads?: CfManualFile[];
  /** 整合包自带封面，没有时回退到加载器图标 */
  iconUrl?: string;
  /** 自动内存开启时，该实例启动预计分配的堆大小（MB） */
  autoMemoryMb?: number;
}

export interface ModInfo {
  /** 磁盘上的实际文件名，禁用时带 .disabled 后缀 */
  fileName: string;
  displayName: string;
  version?: string | null;
  enabled: boolean;
  size: number;
}

/** 后端安装结果里的一条记录，依赖也会出现在这里 */
export interface InstalledMod {
  versionId: string;
  projectId: string;
  name: string;
  versionNumber: string;
  fileName: string;
}

export interface ModInstallResult {
  installed: InstalledMod[];
}

/** 本地文件与它可更新的版本，fileName 带 .disabled 时表示更新后仍保持禁用 */
export interface ModUpdate {
  expectedSha1: string;
  fileName: string;
  versionId: string;
  projectId: string;
  versionNumber: string;
}

/** 资源包与当前实例版本的匹配程度；unknown 表示读不到游戏的资源包格式 */
export type ResourcePackCompatibility = 'compatible' | 'outdated' | 'tooNew' | 'unknown';

/** 对应后端 ResourcePackInfo，camelCase */
export interface ResourcePackInfo {
  /** 磁盘上的名字，`.zip` 文件名或文件夹名 */
  fileName: string;
  /** pack.mcmeta 里的描述，读不到时是文件名 */
  displayName: string;
  description: string | null;
  minFormat: number | null;
  maxFormat: number | null;
  compatibility: ResourcePackCompatibility;
  enabled: boolean;
  size: number;
  isDirectory: boolean;
  /** pack.png 的 data URL */
  iconDataUrl: string | null;
}

/** 对应后端 ImportSummary */
export interface ResourcePackImportSummary {
  imported: string[];
  skipped: string[];
}

export interface InstalledResourcePack {
  versionId: string;
  projectId: string;
  name: string;
  versionNumber: string;
  fileName: string;
}

/** 本地文件与它可更新的版本 */
export interface ResourcePackUpdate {
  expectedSha1: string;
  fileName: string;
  versionId: string;
  projectId: string;
  versionNumber: string;
}

/** 实例装的是哪套光影加载器；unknown 表示既没有 Iris/Oculus 也没有 OptiFine */
export type ShaderBackend = 'iris' | 'oculus' | 'optifine' | 'unknown';

/** 对应后端 ShaderPackInfo，camelCase */
export interface ShaderPackInfo {
  /** 磁盘上的名字，`.zip` 文件名或文件夹名，也是配置里 shaderPack 的值 */
  fileName: string;
  /** 展示名：压缩包去掉 .zip，文件夹保持原名 */
  displayName: string;
  size: number;
  isDirectory: boolean;
  /** 包里有没有 shaders 目录；没有的话游戏会拒绝加载 */
  valid: boolean;
  selected: boolean;
}

/** 对应后端 ShaderPackList */
export interface ShaderPackList {
  backend: ShaderBackend;
  /** 只有 Iris / Oculus 有独立总开关，OptiFine 靠 shaderPack=OFF 表示关闭 */
  supportsToggle: boolean;
  enabled: boolean;
  /** 配置里选中的包名，文件已不在磁盘上时也会原样返回 */
  selected: string | null;
  packs: ShaderPackInfo[];
}

/** 对应后端光影包的 ImportSummary */
export interface ShaderPackImportSummary {
  imported: string[];
  skipped: string[];
}

export interface InstalledShaderPack {
  versionId: string;
  projectId: string;
  name: string;
  versionNumber: string;
  fileName: string;
}

/** 本地文件与它可更新的版本 */
export interface ShaderPackUpdate {
  expectedSha1: string;
  fileName: string;
  versionId: string;
  projectId: string;
  versionNumber: string;
}

export interface CreateInstancePayload {
  newInstanceName: string;
  baseVersionId: string;
  loader?: LoaderPayload;
}

// 匹配后端 LoaderType
export type LoaderPayload =
  | { type: 'forge'; mc_version: string; loader_version: string }
  | { type: 'fabric'; mc_version: string; loader_version: string }
  | { type: 'quilt'; mc_version: string; loader_version: string }
  | { type: 'neoforge'; mc_version: string; loader_version: string };

export interface InstallProgressPayload {
  progress: number;
  message: string;
  indeterminate: boolean;
}

export interface ModpackActiveFile {
  path: string;
  downloaded: number;
  total: number;
}

// 对应后端 ModpackFilesProgress，只包含当前正在下载的文件
export interface ModpackFilesProgress {
  files: ModpackActiveFile[];
  completed_files: number;
  total_files: number;
  downloaded_bytes: number;
  total_bytes: number;
  speed: number;
}

export interface ForgeVersion {
  version: string;
  mcversion: string;
  build: number;
}

export interface LoaderVersionInfo {
  version: string;
  stable?: boolean;
}

export interface AvailableLoaders {
  /** null 表示该来源查询失败，false 表示查询成功但没有适配版本。 */
  forge: boolean | null;
  fabric: boolean | null;
  quilt: boolean | null;
  neoforge: boolean | null;
}

export type ModLoaderType = 'None' | 'Forge' | 'Fabric' | 'Quilt' | 'NeoForge';

export interface InstanceNameValidation {
  is_valid: boolean;
  error_message: string | null;
}

// 对应后端 GameDirInfo，snake_case
export interface GameDirInfo {
  path: string;
  versions: string[];
}

export interface ModrinthModpack {
  slug: string;
  title: string;
  author: string;
  downloads: number;
  game_versions: string[];
  loaders: string[];
  description: string;
  icon_url?: string;
  date_created: string;
  date_modified: string;
  latest_version: string;
  categories: string[];
}

export interface ModrinthSearchResult {
  hits: ModrinthModpack[];
  total_hits: number;
}

// 对应后端 ModrinthModpackVersion，snake_case
export interface ModrinthVersion {
  id: string;
  name: string;
  version_number: string;
  game_versions: string[];
  loaders: string[];
  featured: boolean;
  date_published: string;
  downloads: number;
  files: ModrinthFile[];
  dependencies: ModrinthDependency[];
}

export interface ModrinthFile {
  url: string;
  filename: string;
  primary: boolean;
  size: number;
  hashes: {
    sha1: string;
    sha512: string;
  };
}

export interface ModrinthDependency {
  version_id?: string;
  project_id?: string;
  dependency_type: string;
}

/** 本地 .mrpack 的预览信息，对应后端 LocalModpackPreview（camelCase） */
export interface LocalModpackPreview {
  path: string;
  name: string;
  versionId: string;
  summary: string | null;
  minecraft: string;
  /** Modrinth 加载器标识；原版整合包为 null */
  loader: string | null;
  loaderVersion: string | null;
  fileCount: number;
  totalSize: number;
  suggestedInstanceName: string;
}

/** 需手动下载的 CurseForge 受限文件，对应后端 CfManualFile（camelCase） */
export interface CfManualFile {
  name: string;
  url: string;
  sha1?: string;
  size?: number;
}

/** CurseForge 分类标签，对应后端 CfCategory */
export interface CfCategory {
  slug: string;
  name: string;
}

/** 由 CurseForge 链接/slug/数字 ID 解析出的项目引用，对应后端 CfProjectRef */
export interface CfProjectRef {
  projectId: string;
  title: string;
  iconUrl: string | null;
}

export interface ModpackExportOptions {
  name: string;
  version: string;
  summary?: string;
  targetPath: string;
  includeSaves: boolean;
}

/** 对应后端 ModpackExportResult（camelCase） */
export interface ModpackExportResult {
  path: string;
  name: string;
  versionId: string;
  /** 写进 index.files、装的时候从 Modrinth 下载的文件数 */
  linkedFiles: number;
  /** 打进 overrides、随包分发的文件数 */
  overrideFiles: number;
  totalBytes: number;
}

export interface WindowSettings {
  width: number | null;
  height: number | null;
  fullscreen: boolean;
}

// 对应后端 GcStrategy，lowercase
export type GcStrategy = 'auto' | 'g1' | 'default' | 'parallel' | 'serial' | 'z';

// 对应后端 JvmAdvancedOptions，camelCase
export interface JvmAdvancedOptions {
  gcStrategy: GcStrategy;
  alwaysPreTouch: boolean;
  disableExplicitGc: boolean;
  stringDeduplication: boolean;
  perfDisableSharedMem: boolean;
  metaspaceSizeMb: number | null;
  metaspaceMaxSizeMb: number | null;
  heapDumpOnOom: boolean;
  extraArgs: string;
}

export interface AuthStatus {
  authType: 'offline' | 'microsoft';
  loggedIn: boolean;
  username: string | null;
  uuid: string | null;
  skinUrl: string | null;
  expiresAt: number | null;
}

// 刻意不含敏感的 device_code
export interface DeviceCodeDisplay {
  userCode: string;
  verificationUri: string;
  expiresIn: number;
}

// 不含 access_token 和 refresh_token
export interface MicrosoftLoginResult {
  username: string;
  uuid: string;
  skinUrl: string | null;
  expiresAt: number;
}

export interface JavaCompatibilityResult {
  downloadSupported: boolean;
  compatible: boolean;
  hardBlock: boolean;
  diagnostic: string;
  currentJavaVersion: number | null;
  requiredJavaVersion: number;
  recommendedMaxJavaVersion: number;
  instanceJavaFixed: boolean;
  currentJavaPath: string | null;
  recommendedJavaPath: string | null;
  recommendedJavaVersion: number | null;
  /** 推荐项是否正好满足判据（被模组抬高下限后仍算满足） */
  recommendedJavaOptimal: boolean;
  /** 只能退而求其次时的说明，例如本机缺声明版本、或模组把下限抬高了 */
  recommendedJavaWarning: string | null;
  autoMatchEnabled: boolean;
}

export type ProxyMode = 'system' | 'direct' | 'custom';

export interface ProxySettings {
  mode: ProxyMode;
  url: string | null;
}

export interface ProxyTestResult {
  latencyMs: number;
  status: number;
}

export interface GameConfig {
  game_dir: string;
  version_isolation: boolean;
  java_path: string | null;
  custom_java_paths: string[];
  auto_match_java: boolean;
  download_threads: number;
  language: string | null;
  username: string | null;
  uuid: string | null;
  skin_url: string | null;
  max_memory: number;
  download_mirror: string | null;
  proxy_mode: ProxyMode;
  proxy_url: string | null;
  auto_memory_enabled: boolean;
  window_width: number | null;
  window_height: number | null;
  fullscreen: boolean;
  last_selected_version: string | null;
  auth_type: 'offline' | 'microsoft';
  jvm_advanced: JvmAdvancedOptions;
  save_auto_backup: boolean;
  save_backup_retention: number;
}

/** 对应后端 InstanceSettings；null 表示跟随全局 */
export interface InstanceSettings {
  javaPath: string | null;
  memoryMb: number | null;
  jvmExtraArgs: string | null;
  windowWidth: number | null;
  windowHeight: number | null;
}

export interface SaveInfo {
  folder: string;
  displayName: string;
  lastPlayed: number | null;
  size: number;
  iconDataUrl: string | null;
}

export type SaveBackupKind = 'manual' | 'auto' | 'preRestore';

export interface SaveBackupInfo {
  isolated?: boolean | null;
  world: string;
  fileName: string;
  displayName: string;
  createdAt: number;
  size: number;
  kind: SaveBackupKind;
}

export interface SaveImportSummary {
  imported: string[];
  skipped: string[];
}

export type LaunchOutcome = 'running' | 'exited' | 'crashed' | 'unknown';

export interface LaunchRecord {
  id: number;
  startedAt: number;
  endedAt: number | null;
  durationSecs: number | null;
  exitCode: number | null;
  outcome: LaunchOutcome;
  logFile: string | null;
  crashReport: string | null;
}

export interface LogTail {
  lines: string[];
  truncated: boolean;
  path: string;
}

export interface CrashReportInfo {
  fileName: string;
  size: number;
  modifiedAt: number;
}

export interface CrashReportText {
  fileName: string;
  content: string;
  truncated: boolean;
}

export type ContentTarget = 'latestLog' | 'logsFolder' | 'crashReportsFolder' | 'modsFolder';

export interface ScreenshotInfo {
  fileName: string;
  path: string;
  capturedAt: number;
  size: number;
  width: number;
  height: number;
}

/** 对应后端 crash_diagnosis，camelCase */
export type CrashConfidence = 'high' | 'medium';

export type CrashFindingKind =
  | 'mixin'
  | 'classReaderTooOld'
  | 'javaVersion'
  | 'classVersion'
  | 'mainClass'
  | 'missingClass'
  | 'memory'
  | 'natives'
  | 'jvmCrash'
  | 'securityManager'
  | 'gameCrashReport'
  | 'unknown';

export interface CrashEvidence {
  lineNo: number;
  text: string;
}

export interface CrashFinding {
  kind: CrashFindingKind;
  /** root = 根因，symptom = 被根因带出来的表象 */
  role: 'root' | 'symptom';
  conclusion: string;
  confidence: CrashConfidence;
  /** 一句话摘要，弹窗顶部只用它 */
  summary: string;
  /** 「问题模组」「问题类」这类人话标签，与 culprits 配套 */
  culpritLabel: string;
  /** 能定位到的 jar 文件名或类名 */
  culprits: string[];
  evidence: CrashEvidence[];
  suggestion: string;
}

export interface CrashContextLine {
  label: string;
  value: string;
}

export interface CrashSuggestedJava {
  path: string;
  version: number;
  /** true = 低于判据下限，仅作尝试 */
  belowRequirement: boolean;
}

export interface CrashDiagnosis {
  exitCode: number | null;
  headline: string;
  recognized: boolean;
  findings: CrashFinding[];
  context: CrashContextLine[];
  excerpt: CrashEvidence[];
  rawOutput: string;
  /** 复制给上游用的纯文本，与弹窗同源 */
  reportText: string;
  /** 实例 id，供「换 Java 重试」直接重启 */
  instance: string;
  /** 判据允许、且不是本次用过的那份 Java */
  suggestedJava: CrashSuggestedJava | null;
}
