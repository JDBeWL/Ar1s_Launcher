//! 内存测算与 JVM 参数模块
//!
//! 按系统可用内存、版本、加载器与模组规模计算启动堆大小，产出 -Xmx/-Xms、GC 策略与 Metaspace 参数

use crate::errors::LauncherError;
use crate::models::{GcStrategy, JvmAdvancedOptions};
use crate::services::java::JavaArch;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use sysinfo::{MemoryRefreshKind, System};

/// sysinfo 0.40 起构造 System 会失败（取不到系统信息时），失败就退化成「内存未知」
static MEMORY_SYSTEM: std::sync::LazyLock<Option<Mutex<System>>> =
    std::sync::LazyLock::new(|| match System::new() {
        Ok(system) => Some(Mutex::new(system)),
        Err(error) => {
            log::warn!("初始化系统信息失败，内存统计将显示为 0: {}", error);
            None
        }
    });

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStats {
    pub total_memory_mb: u64,
    pub used_memory_mb: u64,
    pub available_memory_mb: u64,
    pub memory_usage_percent: f64,
}

const UNKNOWN_MEMORY_MB: u32 = 2048;
const AUTO_MEMORY_MIN_MB: u32 = 512;
pub const AUTO_MEMORY_MAX_MB: u32 = 16384;

const AUTO_MEMORY_DEFAULT_TARGET_MB: u32 = 4096;
const AUTO_MEMORY_AVAILABLE_PERCENT: u32 = 75;
const AUTO_MEMORY_32BIT_LIMIT_MB: u32 = 1536;
const AUTO_MEMORY_STEP_MB: u32 = 256;

#[derive(Debug, Clone)]
pub struct AutoMemoryPlan {
    pub memory_mb: u32,
    /// 按实例规模算出的需求，不含默认目标
    pub need_mb: u32,
    /// 本次实际想要分配的值：max(需求, 4GB)
    pub target_mb: u32,
    pub cap_mb: u32,
    pub base_mb: u32,
    pub loader_mb: u32,
    pub mods_mb: u32,
    pub mod_count: usize,
    pub available_memory_mb: u32,
    pub is_32bit: bool,
    pub clamped: bool,
    pub pack_target_mb: Option<u32>,
}

impl AutoMemoryPlan {
    pub fn describe(&self, version: &str, loader: &str) -> String {
        let mut text = format!(
            "自动内存 {} MB（{} / {}：版本基准 {} + 加载器 {} + {} 个模组 {} = 需求 {}，目标 {}；可用 {} MB，按 {}% 上限 {} MB",
            self.memory_mb,
            version,
            loader,
            self.base_mb,
            self.loader_mb,
            self.mod_count,
            self.mods_mb,
            self.need_mb,
            self.target_mb,
            self.available_memory_mb,
            AUTO_MEMORY_AVAILABLE_PERCENT,
            self.cap_mb
        );
        if let Some(target) = self.pack_target_mb {
            text.push_str(&format!("，整合包建议 {target} MB"));
        }
        if self.clamped {
            text.push_str("，已按上限压缩");
        }
        if self.is_32bit {
            text.push_str("，32 位 Java");
        }
        text.push('）');
        text
    }
}

pub fn get_system_memory() -> MemoryStats {
    let Some(system) = MEMORY_SYSTEM.as_ref() else {
        return MemoryStats {
            total_memory_mb: 0,
            used_memory_mb: 0,
            available_memory_mb: 0,
            memory_usage_percent: 0.0,
        };
    };

    let mut system = system
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());

    let total_memory_mb = system.total_memory() / 1024 / 1024;
    let used_memory_mb = system.used_memory() / 1024 / 1024;
    let available_memory_mb = system.available_memory() / 1024 / 1024;
    let memory_usage_percent = if total_memory_mb == 0 {
        0.0
    } else {
        (used_memory_mb as f64 / total_memory_mb as f64) * 100.0
    };

    MemoryStats {
        total_memory_mb,
        used_memory_mb,
        available_memory_mb,
        memory_usage_percent,
    }
}

/// 每次启动时按系统当前可用内存和实例规模计算堆大小
///
/// 默认目标 4GB；大包按需求抬高。上限取可用内存的 75%，正常范围为 512MB~16GB
pub fn plan_auto_memory(
    version: &str,
    modded: bool,
    mod_count: usize,
    is_32bit: bool,
    content_dir: &std::path::Path,
    stats: &MemoryStats,
) -> AutoMemoryPlan {
    let mut plan = compute_auto_memory(
        version,
        modded,
        mod_count,
        stats.available_memory_mb as u32,
        is_32bit,
    );
    let path = content_dir.join("config/memorysettings.json");
    if let Ok(meta) = path.metadata()
        && meta.is_file()
        && meta.len() <= 65536
        && let Ok(data) = std::fs::read(path)
        && let Some(target) = pack_recommendation(&data, stats.total_memory_mb)
    {
        plan.pack_target_mb = Some(target);
        plan.target_mb = target;
        plan.memory_mb = target.min(plan.cap_mb);
        plan.clamped = target > plan.cap_mb;
    }
    plan
}

// Memory Settings 的表格键是系统总内存，值是客户端建议堆。取最近档位，
// 可用内存和 32 位地址空间仍是上限，不把服务端配置或警告阈值当推荐值。
fn pack_recommendation(data: &[u8], total_mb: u64) -> Option<u32> {
    if total_mb == 0 {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(data).ok()?;
    if json["disableWarnings"]["disableWarnings"].as_bool() == Some(true) {
        return None;
    }
    json["recommendedMemory"]["memory values"]
        .as_array()?
        .iter()
        .filter_map(|row| {
            let (ram, heap) = row.as_str()?.split_once(':')?;
            let ram = ram.trim().parse::<u64>().ok()?;
            let heap = heap.trim().parse::<u32>().ok()?;
            (ram > 0 && heap >= AUTO_MEMORY_MIN_MB && u64::from(heap) <= ram).then_some((ram, heap))
        })
        .min_by_key(|(ram, _)| (ram.abs_diff(total_mb), *ram))
        .map(|(_, heap)| heap)
}

pub fn compute_auto_memory(
    version: &str,
    modded: bool,
    mod_count: usize,
    available_memory_mb: u32,
    is_32bit: bool,
) -> AutoMemoryPlan {
    let base_mb = version_base_mb(version);
    let loader_mb = if modded { 512 } else { 0 };
    let mods_mb = mods_extra_mb(mod_count);
    let need_mb = base_mb + loader_mb + mods_mb;
    let target_mb = need_mb.max(AUTO_MEMORY_DEFAULT_TARGET_MB);

    let available_cap = if available_memory_mb == 0 {
        UNKNOWN_MEMORY_MB
    } else {
        available_memory_mb.saturating_mul(AUTO_MEMORY_AVAILABLE_PERCENT) / 100
    };
    let mut cap_mb = available_cap.clamp(AUTO_MEMORY_MIN_MB, AUTO_MEMORY_MAX_MB);
    // 32 位限制只作为上限，不强制分配 1536MB。
    if is_32bit {
        cap_mb = cap_mb.min(AUTO_MEMORY_32BIT_LIMIT_MB);
    }

    let clamped = target_mb > cap_mb;
    let memory_mb = target_mb.min(cap_mb) / AUTO_MEMORY_STEP_MB * AUTO_MEMORY_STEP_MB;

    AutoMemoryPlan {
        pack_target_mb: None,
        memory_mb,
        need_mb,
        target_mb,
        cap_mb,
        base_mb,
        loader_mb,
        mods_mb,
        mod_count,
        available_memory_mb,
        is_32bit,
        clamped,
    }
}

fn version_base_mb(version: &str) -> u32 {
    if crate::utils::minecraft::is_new_version(version) {
        2048
    } else if crate::utils::minecraft::is_mid_version(version) {
        1536
    } else if crate::utils::minecraft::parse_mc_version(version).is_some() {
        1024
    } else {
        // 版本号认不出时宁可多给，不要一启动就 OOM
        2048
    }
}

fn mods_extra_mb(count: usize) -> u32 {
    match count {
        0 => 0,
        1..=30 => 512,
        31..=80 => 1024,
        81..=150 => 2048,
        151..=250 => 3072,
        251..=300 => 4096,
        // 超大整合包每增加 25 个模组增加 256 MB，需求仍受可用内存和总上限约束。
        _ => 4096 + ((count - 300) / 25).min(48) as u32 * AUTO_MEMORY_STEP_MB,
    }
}

/// 设置预览和实际启动共用，显式指定的堆大小保留固定初始堆。
pub fn runtime_args(
    memory_mb: u32,
    auto_memory: bool,
    java_version: Option<u32>,
    arch: JavaArch,
    advanced: &JvmAdvancedOptions,
) -> Vec<String> {
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    let initial_mb = if auto_memory {
        (memory_mb / 4).clamp(512, 2048).min(memory_mb)
    } else {
        memory_mb
    };
    let mut args = Vec::new();
    let mut extras = parse_extra_args(&advanced.extra_args);
    let custom = extras.iter().rev().find(|arg| is_collector(arg)).cloned();
    extras.retain(|arg| !is_collector(arg));
    let requested = match custom.as_deref() {
        Some("-XX:+UseG1GC") => GcStrategy::G1,
        Some("-XX:+UseZGC") => GcStrategy::Z,
        Some("-XX:+UseParallelGC") => GcStrategy::Parallel,
        Some("-XX:+UseSerialGC") => GcStrategy::Serial,
        Some(other) => {
            extras.push(other.to_string());
            GcStrategy::Default
        }
        None => advanced.gc_strategy,
    };
    let java_major = java_version.unwrap_or(0);
    let custom_heap = extras.iter().rev().find_map(|arg| {
        arg.strip_prefix("-Xmx")
            .or_else(|| arg.strip_prefix("-XX:MaxHeapSize="))
    });
    let heap_mb = custom_heap.map_or(memory_mb, |size| parse_heap_mb(size).unwrap_or(0));
    let has_custom_heap = custom_heap.is_some();
    let gc = select_gc(requested, java_major, arch, heap_mb, cpus);
    if requested == GcStrategy::Z && gc != requested {
        log::warn!("当前 Java 无法确认支持 ZGC，回退到 G1（版本 {java_version:?}，架构 {arch:?}）");
    }

    args.push(format!("-Xmx{}M", memory_mb));
    args.push(format!("-Xms{}M", initial_mb));

    // 新版 Java 下 LWJGL/JNA/JOML 正常工作的前提，不属于调优项
    if java_major >= 17 {
        args.push("--enable-native-access=ALL-UNNAMED".to_string());
    }
    if java_major >= 23 {
        args.push("--sun-misc-unsafe-memory-access=allow".to_string());
    }

    match gc {
        GcStrategy::G1 => {
            args.push("-XX:+UseG1GC".to_string());
            // 分区大小、年轻代比例和停顿目标由当前 JVM 自适应。
        }
        GcStrategy::Parallel => {
            args.push("-XX:+UseParallelGC".to_string());
        }
        GcStrategy::Serial => {
            args.push("-XX:+UseSerialGC".to_string());
        }
        GcStrategy::Z => {
            args.push("-XX:+UseZGC".into());
            if (21..=22).contains(&java_major)
                && !extras.iter().any(|a| a.ends_with("ZGenerational"))
            {
                args.push("-XX:+ZGenerational".into());
            }
        }
        GcStrategy::Auto => unreachable!("auto resolved by select_gc"),
        // 不加参数，行为等同官方启动器
        GcStrategy::Default => {}
    }

    extras.retain(|arg| match arg.as_str() {
        "-XX:+ZGenerational" | "-XX:-ZGenerational" => {
            gc == GcStrategy::Z && (21..=23).contains(&java_major)
        }
        _ => true,
    });

    if advanced.always_pre_touch {
        args.push("-XX:+AlwaysPreTouch".to_string());
    }

    if advanced.disable_explicit_gc {
        args.push("-XX:+DisableExplicitGC".to_string());
    }

    if advanced.string_deduplication {
        args.push("-XX:+UseStringDeduplication".to_string());
    }

    if advanced.perf_disable_shared_mem {
        args.push("-XX:+PerfDisableSharedMem".to_string());
    }

    // Metaspace 上限默认留空：不设上限会持续索取本地内存拖垮系统，限太紧又触发 Metaspace OOM
    let metaspace_initial = advanced.metaspace_size_mb.filter(|mb| *mb > 0);
    let metaspace_max = advanced.metaspace_max_size_mb.filter(|mb| *mb > 0);

    match (metaspace_initial, metaspace_max) {
        (Some(initial), Some(max)) => {
            // 初始水位不能高于上限，否则参数自相矛盾
            args.push(format!("-XX:MetaspaceSize={}m", initial.min(max)));
            args.push(format!("-XX:MaxMetaspaceSize={}m", max));
        }
        (Some(initial), None) => {
            args.push(format!("-XX:MetaspaceSize={}m", initial));
        }
        (None, Some(max)) => {
            // 只填上限时初始值对齐上限，避免加载期反复触发带 Full GC 的类卸载
            args.push(format!("-XX:MetaspaceSize={}m", max));
            args.push(format!("-XX:MaxMetaspaceSize={}m", max));
        }
        (None, None) => {}
    }

    if advanced.heap_dump_on_oom {
        args.push("-XX:+HeapDumpOnOutOfMemoryError".to_string());
        args.push("-XX:HeapDumpPath=./logs/heapdump.hprof".to_string());
    }

    // 用户覆盖最大堆时，避免保留一个可能更大的自动初始堆。
    if has_custom_heap {
        args.retain(|a| !a.starts_with("-Xmx") && !a.starts_with("-Xms"));
    }
    if extras
        .iter()
        .any(|a| a.starts_with("-Xms") || a.starts_with("-XX:InitialHeapSize="))
    {
        args.retain(|a| !a.starts_with("-Xms"));
    }
    let unlock = extras.iter().any(|a| {
        a == UNLOCK_EXPERIMENTAL
            || a == "-XX:+UseEpsilonGC"
            || a.starts_with("-XX:G1NewSizePercent=")
            || a.starts_with("-XX:G1MaxNewSizePercent=")
    });
    args.extend(extras);
    if unlock {
        ensure_experimental_unlock(&mut args);
    }
    args
}

fn parse_heap_mb(value: &str) -> Option<u32> {
    let scale = match value.as_bytes().last()?.to_ascii_lowercase() {
        b'g' => 1024 * 1024 * 1024,
        b'm' => 1024 * 1024,
        b'k' => 1024,
        b'0'..=b'9' => 1,
        _ => return None,
    };
    let digits = if scale == 1 {
        value
    } else {
        &value[..value.len() - 1]
    };
    u32::try_from(digits.parse::<u64>().ok()?.checked_mul(scale)? / (1024 * 1024)).ok()
}

pub(crate) fn is_collector(arg: &str) -> bool {
    matches!(
        arg,
        "-XX:+UseG1GC"
            | "-XX:+UseZGC"
            | "-XX:+UseParallelGC"
            | "-XX:+UseSerialGC"
            | "-XX:+UseShenandoahGC"
            | "-XX:+UseConcMarkSweepGC"
            | "-XX:+UseEpsilonGC"
    )
}

fn select_gc(
    requested: GcStrategy,
    java: u32,
    arch: JavaArch,
    heap: u32,
    cpus: usize,
) -> GcStrategy {
    match requested {
        GcStrategy::Auto if java >= 21 && arch == JavaArch::Bits64 && heap >= 8192 && cpus >= 4 => {
            GcStrategy::Z
        }
        GcStrategy::Auto => GcStrategy::G1,
        GcStrategy::Z if java < 15 || arch == JavaArch::Bits32 => GcStrategy::G1,
        other => other,
    }
}

const UNLOCK_EXPERIMENTAL: &str = "-XX:+UnlockExperimentalVMOptions";

/// 解锁开关必须先于实验性选项，否则 JVM 直接拒绝创建虚拟机
fn ensure_experimental_unlock(args: &mut Vec<String>) {
    if !args.iter().any(|a| a.starts_with("-XX:")) {
        return;
    }

    // 旧位置的开关（多来自自定义参数）同样不合法，先删再插到最前
    args.retain(|a| a != UNLOCK_EXPERIMENTAL);
    args.insert(0, UNLOCK_EXPERIMENTAL.to_string());
}

/// 解析用户自定义 JVM 参数：支持换行或空格分隔，`#` 开头视为注释
fn parse_extra_args(raw: &str) -> Vec<String> {
    let mut result = Vec::new();

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for token in line.split_whitespace() {
            result.push(token.to_string());
        }
    }

    result
}

/// 仅校验最低 512MB，不检查上限
pub fn is_memory_setting_safe(requested_memory_mb: u32) -> Result<bool, LauncherError> {
    if requested_memory_mb < 512 {
        return Err(LauncherError::Custom(
            "内存设置过低！Minecraft 至少需要 512MB 内存。".to_string(),
        ));
    }

    Ok(true)
}

pub fn get_memory_warning_message(requested_memory_mb: u32) -> Option<String> {
    let memory_stats = get_system_memory();
    let warning_limit = (memory_stats.total_memory_mb as f32 * 0.9) as u32;

    if requested_memory_mb > warning_limit {
        Some(format!(
            "警告：内存设置 {}MB 超过系统总内存 {}MB 的90%。这可能导致系统不稳定。",
            requested_memory_mb, memory_stats.total_memory_mb
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_memory_uses_physical_ram_and_respects_caps() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("config")).unwrap();
        let data = br#"{"recommendedMemory":{"memory values":["bad","16000:8192","32000:9500","64000:10256"]}}"#;
        assert_eq!(pack_recommendation(data, 32768), Some(9500));
        assert_eq!(pack_recommendation(data, 0), None);
        assert_eq!(pack_recommendation(b"{}", 65536), None);
        std::fs::write(dir.path().join("config/memorysettings.json"), data).unwrap();
        let mut stats = MemoryStats {
            total_memory_mb: 65271,
            available_memory_mb: 30000,
            used_memory_mb: 0,
            memory_usage_percent: 0.0,
        };
        assert_eq!(
            plan_auto_memory("1.20.1", true, 450, false, dir.path(), &stats).memory_mb,
            10256
        );
        assert_eq!(
            plan_auto_memory("1.20.1", true, 450, true, dir.path(), &stats).memory_mb,
            1536
        );
        stats.available_memory_mb = 8192;
        assert_eq!(
            plan_auto_memory("1.20.1", true, 450, false, dir.path(), &stats).memory_mb,
            6144
        );
    }

    fn optimize_jvm_memory_args(
        memory: u32,
        java: Option<u32>,
        opts: &JvmAdvancedOptions,
    ) -> Vec<String> {
        runtime_args(memory, false, java, JavaArch::Bits64, opts)
    }

    #[test]
    fn custom_heap_and_collector_override_generated_defaults() {
        let opts = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Auto,
            extra_args: "-Xmx2g".into(),
            ..Default::default()
        };
        let args = runtime_args(16384, true, Some(25), JavaArch::Bits64, &opts);
        assert!(args.iter().any(|a| a == "-XX:+UseG1GC"));
        assert!(!args.iter().any(|a| a.starts_with("-Xms")));
        assert_eq!(args.iter().filter(|a| a.starts_with("-Xmx")).count(), 1);
        assert_eq!(parse_heap_mb("8G"), Some(8192));
        assert_eq!(parse_heap_mb("8589934592"), Some(8192));
        let opts = JvmAdvancedOptions {
            extra_args: "-XX:+UseParallelGC -XX:+UseZGC -XX:+ZGenerational".into(),
            ..Default::default()
        };
        for (java, arch, expected) in [
            (Some(25), JavaArch::Bits64, "-XX:+UseZGC"),
            (Some(21), JavaArch::Bits32, "-XX:+UseG1GC"),
            (None, JavaArch::Unknown, "-XX:+UseG1GC"),
        ] {
            let args = runtime_args(4096, false, java, arch, &opts);
            assert_eq!(
                args.iter()
                    .filter(|arg| is_collector(arg))
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                [expected]
            );
            assert!(!args.iter().any(|arg| arg.ends_with("ZGenerational")));
        }
    }

    #[test]
    fn adaptive_collector_requires_all_conditions() {
        for (java, arch, heap, cpus, expected) in [
            (21, JavaArch::Bits64, 8192, 4, GcStrategy::Z),
            (17, JavaArch::Bits64, 8192, 4, GcStrategy::G1),
            (21, JavaArch::Bits32, 8192, 4, GcStrategy::G1),
            (21, JavaArch::Bits64, 4096, 4, GcStrategy::G1),
            (21, JavaArch::Bits64, 8192, 2, GcStrategy::G1),
        ] {
            assert_eq!(
                select_gc(GcStrategy::Auto, java, arch, heap, cpus),
                expected
            );
        }
    }

    #[test]
    fn test_auto_memory_need_and_default_target() {
        let vanilla_new = compute_auto_memory("1.20.1", false, 0, 32768, false);
        assert_eq!(vanilla_new.need_mb, 2048);
        assert_eq!(vanilla_new.target_mb, 4096);
        assert_eq!(vanilla_new.memory_mb, 4096);

        let modded_mid = compute_auto_memory("1.16.5", true, 0, 32768, false);
        assert_eq!(modded_mid.need_mb, 2048);

        let old = compute_auto_memory("1.7.10", false, 0, 32768, false);
        assert_eq!(old.need_mb, 1024);
        assert_eq!(old.memory_mb, 4096);

        let small_pack = compute_auto_memory("1.20.1-Forge", true, 30, 32768, false);
        assert_eq!(small_pack.need_mb, 3072);
        assert_eq!(small_pack.memory_mb, 4096);

        let large_pack = compute_auto_memory("1.20.1-Forge", true, 300, 32768, false);
        assert_eq!(large_pack.need_mb, 6656);
        assert_eq!(large_pack.memory_mb, 6656);
    }

    #[test]
    fn test_auto_memory_cap_is_75_percent_of_available() {
        // 可用 8GB → 上限 6GB；大包需要 6.5GB，只能给 6GB
        let plan = compute_auto_memory("1.20.1-Forge", true, 300, 8192, false);
        assert_eq!(plan.cap_mb, 6144);
        assert_eq!(plan.memory_mb, 6144);
        assert!(plan.clamped);

        // 可用 4GB → 上限 3GB，低于默认目标 4GB
        let plan = compute_auto_memory("1.20.1", false, 0, 4096, false);
        assert_eq!(plan.cap_mb, 3072);
        assert_eq!(plan.memory_mb, 3072);
        assert!(plan.clamped);

        // 普通实例在内存充足时不会吃满 75%，仍按 4GB 目标
        let plan = compute_auto_memory("1.20.1", false, 0, 16384, false);
        assert_eq!(plan.cap_mb, 12288);
        assert_eq!(plan.memory_mb, 4096);
        assert!(!plan.clamped);
    }

    #[test]
    fn test_auto_memory_floor_and_ceiling() {
        // 低可用内存时不再强行分配 2GB
        let plan = compute_auto_memory("1.20.1", false, 0, 1000, false);
        assert_eq!(plan.cap_mb, 750);
        assert_eq!(plan.memory_mb, AUTO_MEMORY_MIN_MB);
        assert!(plan.clamped);

        // 再大的可用内存也只到 16GB
        let plan = compute_auto_memory("1.20.1-Forge", true, 300, 65536, false);
        assert_eq!(plan.cap_mb, AUTO_MEMORY_MAX_MB);
        assert_eq!(plan.memory_mb, 6656);
    }

    #[test]
    fn auto_heap_scales_without_reserving_the_whole_target() {
        let plan = compute_auto_memory("1.20.1", true, 500, 32768, false);
        assert_eq!(plan.memory_mb, 8704);
        assert_eq!(
            compute_auto_memory("1.20.1", true, 500, 1024, true).memory_mb,
            768
        );
        assert_eq!(
            compute_auto_memory("1.20.1", true, 500, 0, false).memory_mb,
            2048
        );
        let args = runtime_args(
            plan.memory_mb,
            true,
            Some(21),
            JavaArch::Bits64,
            &JvmAdvancedOptions::default(),
        );
        assert!(args.iter().any(|arg| arg == "-Xms2048M"));
        assert!(args.iter().any(|arg| arg == "-Xmx8704M"));
    }

    #[test]
    fn test_auto_memory_caps_32bit_java() {
        let plan = compute_auto_memory("1.20.1-Forge", true, 300, 32768, true);
        assert_eq!(plan.cap_mb, 1536);
        assert_eq!(plan.memory_mb, 1536);
        assert!(plan.clamped);
    }

    #[test]
    fn test_auto_memory_rounds_down_to_step() {
        // 可用 8800 → 75% = 6600，向下取整到 6400
        let plan = compute_auto_memory("1.20.1-Forge", true, 300, 8800, false);
        assert_eq!(plan.cap_mb, 6600);
        assert_eq!(plan.memory_mb, 6400);
        assert!(plan.clamped);
    }

    #[test]
    fn test_jvm_args_generation() {
        let args = optimize_jvm_memory_args(2048, Some(17), &JvmAdvancedOptions::default());
        assert!(args.iter().any(|arg| arg.contains("-Xmx2048M")));
        assert!(args.iter().any(|arg| arg.contains("-Xms2048M")));
    }

    #[test]
    fn test_jvm_args_default_has_only_g1gc() {
        let args = optimize_jvm_memory_args(2048, Some(17), &JvmAdvancedOptions::default());
        assert!(args.iter().any(|arg| arg == "-XX:+UseG1GC"));
        assert!(!args.iter().any(|a| a.contains("G1HeapRegionSize")
            || a.contains("CICompilerCount")
            || a.contains("UnlockExperimental")));
        for unexpected in [
            "-XX:+AlwaysPreTouch",
            "-XX:+DisableExplicitGC",
            "-XX:+PerfDisableSharedMem",
            "-XX:+HeapDumpOnOutOfMemoryError",
            "-XX:+UseStringDeduplication",
            "-XX:+UseParallelGC",
            "-XX:+UseZGC",
        ] {
            assert!(!args.iter().any(|arg| arg == unexpected), "{}", unexpected);
        }
        assert!(!args.iter().any(|arg| arg.starts_with("-XX:MetaspaceSize")));
    }

    #[test]
    fn test_jvm_args_advanced_options_are_off_by_default() {
        let opts = JvmAdvancedOptions::default();
        assert_eq!(
            opts.gc_strategy,
            GcStrategy::G1,
            "默认应为 G1，与官方启动器一致"
        );
        assert!(!opts.always_pre_touch);
        assert!(!opts.disable_explicit_gc);
        assert!(!opts.string_deduplication);
        assert!(!opts.perf_disable_shared_mem);
        assert!(!opts.heap_dump_on_oom);
        assert!(opts.metaspace_size_mb.is_none());
        assert!(opts.metaspace_max_size_mb.is_none());
        assert!(opts.extra_args.is_empty());
    }

    #[test]
    fn test_jvm_args_advanced_flags_applied_when_enabled() {
        let opts = JvmAdvancedOptions {
            always_pre_touch: true,
            disable_explicit_gc: true,
            perf_disable_shared_mem: true,
            string_deduplication: true,
            heap_dump_on_oom: true,
            metaspace_size_mb: Some(256),
            metaspace_max_size_mb: Some(512),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:+AlwaysPreTouch"));
        assert!(args.iter().any(|arg| arg == "-XX:+DisableExplicitGC"));
        assert!(args.iter().any(|arg| arg == "-XX:+PerfDisableSharedMem"));
        assert!(args.iter().any(|arg| arg == "-XX:+UseStringDeduplication"));
        assert!(args.iter().any(|arg| arg == "-XX:MetaspaceSize=256m"));
        assert!(
            args.iter()
                .any(|arg| arg == "-XX:+HeapDumpOnOutOfMemoryError")
        );
    }

    #[test]
    fn test_jvm_args_gc_strategy_default_matches_official() {
        // Default 策略不加任何 GC 参数，与官方启动器一致
        let opts = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Default,
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        for gc in [
            "-XX:+UseG1GC",
            "-XX:+UseParallelGC",
            "-XX:+UseSerialGC",
            "-XX:+UseZGC",
        ] {
            assert!(!args.iter().any(|arg| arg == gc), "{}", gc);
        }
        assert!(!args.iter().any(|arg| arg.starts_with("-XX:G1")));
    }

    #[test]
    fn test_jvm_args_gc_strategy_parallel_and_serial() {
        let parallel = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Parallel,
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(2048, Some(17), &parallel);
        assert!(args.iter().any(|arg| arg == "-XX:+UseParallelGC"));
        assert!(!args.iter().any(|arg| arg == "-XX:+UseG1GC"));

        let serial = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Serial,
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(2048, Some(17), &serial);
        assert!(args.iter().any(|arg| arg == "-XX:+UseSerialGC"));
        assert!(!args.iter().any(|arg| arg == "-XX:+UseG1GC"));
    }

    #[test]
    fn test_jvm_args_gc_strategy_z_selected_explicitly() {
        let opts = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Z,
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(8192, Some(21), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:+UseZGC"));
        assert!(args.iter().any(|arg| arg == "-XX:+ZGenerational"));
        assert!(!args.iter().any(|arg| arg == "-XX:+UseG1GC"));
    }

    #[test]
    fn test_jvm_args_gc_strategy_z_falls_back_on_old_java() {
        // Java 8 无 ZGC，必须回退 G1 而不是启动失败
        let opts = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Z,
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(8), &opts);
        assert!(!args.iter().any(|arg| arg == "-XX:+UseZGC"));
        assert!(args.iter().any(|arg| arg == "-XX:+UseG1GC"));
    }

    #[test]
    fn test_jvm_args_metaspace_initial_and_max() {
        let opts = JvmAdvancedOptions {
            metaspace_size_mb: Some(256),
            metaspace_max_size_mb: Some(512),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:MetaspaceSize=256m"));
        assert!(args.iter().any(|arg| arg == "-XX:MaxMetaspaceSize=512m"));
    }

    #[test]
    fn test_jvm_args_metaspace_max_only_sets_initial_too() {
        let opts = JvmAdvancedOptions {
            metaspace_max_size_mb: Some(768),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:MetaspaceSize=768m"));
        assert!(args.iter().any(|arg| arg == "-XX:MaxMetaspaceSize=768m"));
    }

    #[test]
    fn test_jvm_args_metaspace_initial_clamped_to_max() {
        let opts = JvmAdvancedOptions {
            metaspace_size_mb: Some(1024),
            metaspace_max_size_mb: Some(512),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:MetaspaceSize=512m"));
        assert!(!args.iter().any(|arg| arg == "-XX:MetaspaceSize=1024m"));
        assert!(args.iter().any(|arg| arg == "-XX:MaxMetaspaceSize=512m"));
    }

    #[test]
    fn test_jvm_args_metaspace_zero_values_ignored() {
        let opts = JvmAdvancedOptions {
            metaspace_size_mb: Some(0),
            metaspace_max_size_mb: Some(0),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(17), &opts);
        assert!(!args.iter().any(|arg| arg.starts_with("-XX:MetaspaceSize")));
        assert!(
            !args
                .iter()
                .any(|arg| arg.starts_with("-XX:MaxMetaspaceSize"))
        );
    }

    #[test]
    fn test_jvm_args_custom_experimental_arg_gets_unlock_prepended() {
        let opts = JvmAdvancedOptions {
            gc_strategy: GcStrategy::Default,
            extra_args: "-XX:+UseG1GC\n-XX:G1NewSizePercent=20".to_string(),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(21), &opts);
        assert_eq!(args.first().unwrap(), "-XX:+UnlockExperimentalVMOptions");
        assert!(args.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn test_jvm_args_no_duplicate_unlock() {
        let opts = JvmAdvancedOptions {
            extra_args: "-XX:+UnlockExperimentalVMOptions\n-XX:+UseZGC".to_string(),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(21), &opts);
        let count = args
            .iter()
            .filter(|a| *a == "-XX:+UnlockExperimentalVMOptions")
            .count();
        assert_eq!(count, 1, "解锁开关不应重复出现");
    }

    #[test]
    fn test_jvm_args_extra_args_parsed_and_appended() {
        let opts = JvmAdvancedOptions {
            extra_args:
                "# 我想试试 ZGC\n-XX:+UseZGC\n-XX:+ZGenerational\n\n  -Dfoo=bar -Dbar=baz \n"
                    .to_string(),
            ..JvmAdvancedOptions::default()
        };
        let args = optimize_jvm_memory_args(4096, Some(21), &opts);
        assert!(args.iter().any(|arg| arg == "-XX:+UseZGC"));
        assert!(args.iter().any(|arg| arg == "-XX:+ZGenerational"));
        assert!(args.iter().any(|arg| arg == "-Dfoo=bar"));
        assert!(args.iter().any(|arg| arg == "-Dbar=baz"));
        assert!(!args.iter().any(|arg| arg.starts_with('#')));
        assert_eq!(args.iter().filter(|a| is_collector(a)).count(), 1);
        assert_eq!(
            args.iter().filter(|a| a.ends_with("ZGenerational")).count(),
            1
        );
    }

    #[test]
    fn test_jvm_args_enable_native_access_java17() {
        let args = optimize_jvm_memory_args(2048, Some(17), &JvmAdvancedOptions::default());
        assert!(
            args.iter()
                .any(|arg| arg == "--enable-native-access=ALL-UNNAMED")
        );
    }

    #[test]
    fn test_jvm_args_no_native_access_java8() {
        let args = optimize_jvm_memory_args(2048, Some(8), &JvmAdvancedOptions::default());
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--enable-native-access=ALL-UNNAMED")
        );
    }

    #[test]
    fn test_jvm_args_unsafe_memory_access_java25() {
        // Java 23+ 需显式允许 Unsafe 内存访问
        let args = optimize_jvm_memory_args(2048, Some(25), &JvmAdvancedOptions::default());
        assert!(
            args.iter()
                .any(|arg| arg == "--sun-misc-unsafe-memory-access=allow")
        );
    }

    #[test]
    fn test_jvm_args_no_unsafe_memory_access_java21() {
        let args = optimize_jvm_memory_args(2048, Some(21), &JvmAdvancedOptions::default());
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--sun-misc-unsafe-memory-access=allow")
        );
    }

    #[test]
    fn test_jvm_args_no_zgc_on_java8() {
        let args = optimize_jvm_memory_args(4096, Some(8), &JvmAdvancedOptions::default());
        assert!(!args.iter().any(|arg| arg == "-XX:+UseZGC"));
        assert!(args.iter().any(|arg| arg == "-XX:+UseG1GC"));
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--enable-native-access=ALL-UNNAMED")
        );
    }

    #[test]
    fn test_memory_setting_safe() {
        assert!(is_memory_setting_safe(256).is_err());
        assert!(is_memory_setting_safe(511).is_err());
        assert!(is_memory_setting_safe(512).is_ok());
        assert!(is_memory_setting_safe(4096).is_ok());
    }
}
