//! WMI からの情報収集（Windows 専用）

#![allow(non_camel_case_types)]

use super::flex;
use crate::facts::{
    BatteryInfo, DiskInfo, Facts, is_enterprise_edition, parse_installed_on, real_serial,
};
use serde::Deserialize;
use wmi::WMIConnection;

fn conn(ns: &str) -> Result<WMIConnection, String> {
    WMIConnection::with_namespace_path(ns)
        .map_err(|e| format!("WMI 名前空間 {ns} に接続できません: {e}"))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

// ------------------------------------------------------------------
// 端末情報・OS
// ------------------------------------------------------------------
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CsRow {
    name: Option<String>,
    manufacturer: Option<String>,
    model: Option<String>,
    #[serde(default, deserialize_with = "flex::num")]
    total_physical_memory: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BiosRow {
    serial_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct OsRow {
    caption: Option<String>,
    build_number: Option<String>,
    #[serde(default, deserialize_with = "flex::num")]
    operating_system_s_k_u: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MemRow {
    #[serde(default, deserialize_with = "flex::num")]
    capacity: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LogicalDiskRow {
    #[serde(default, deserialize_with = "flex::num")]
    free_space: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    size: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct StabilityRow {
    #[serde(default, deserialize_with = "flex::num")]
    system_stability_index: Option<f64>,
    time_generated: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QfeRow {
    hot_fix_i_d: Option<String>,
    installed_on: Option<String>,
}

pub fn collect_cimv2(f: &mut Facts) {
    let c = match conn("ROOT\\CIMV2") {
        Ok(c) => c,
        Err(e) => {
            f.warnings.push(e);
            return;
        }
    };

    match c.raw_query::<CsRow>(
        "SELECT Name, Manufacturer, Model, TotalPhysicalMemory FROM Win32_ComputerSystem",
    ) {
        Ok(rows) => {
            if let Some(r) = rows.into_iter().next() {
                if let Some(n) = r.name {
                    f.hostname = n;
                }
                f.manufacturer = r.manufacturer.map(|s| s.trim().to_string());
                f.model = r.model.map(|s| s.trim().to_string());
                f.memory_gb = r.total_physical_memory.map(|b| round1(b / GB));
            }
        }
        Err(e) => f
            .warnings
            .push(format!("端末情報を取得できませんでした: {e}")),
    }

    // 搭載メモリ（物理モジュールの合計）。取れればこちらを優先
    match c.raw_query::<MemRow>("SELECT Capacity FROM Win32_PhysicalMemory") {
        Ok(rows) => {
            let sum: f64 = rows.iter().filter_map(|r| r.capacity).sum();
            if sum > 0.0 {
                f.memory_gb = Some(round1(sum / GB));
            }
        }
        Err(e) => f
            .warnings
            .push(format!("メモリ情報を取得できませんでした: {e}")),
    }

    let raw_serial = c
        .raw_query::<BiosRow>("SELECT SerialNumber FROM Win32_BIOS")
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .and_then(|r| r.serial_number);
    f.serial = raw_serial.as_deref().and_then(real_serial);
    if f.serial.is_none() {
        let got = raw_serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or(String::new(), |s| format!("（取得値: \"{s}\"）"));
        f.warnings.push(format!(
            "シリアル番号を取得できませんでした{got}。ファイル名には端末名を使います"
        ));
    }

    match c.raw_query::<OsRow>(
        "SELECT Caption, BuildNumber, OperatingSystemSKU FROM Win32_OperatingSystem",
    ) {
        Ok(rows) => {
            if let Some(r) = rows.into_iter().next() {
                let caption = r.caption.unwrap_or_default();
                let sku = r.operating_system_s_k_u.map(|v| v as u32);
                f.os_is_enterprise = is_enterprise_edition(sku, &caption);
                f.os_caption = Some(caption.trim().to_string());
                f.os_build = r.build_number.and_then(|b| b.trim().parse().ok());
            }
        }
        Err(e) => f
            .warnings
            .push(format!("OS 情報を取得できませんでした: {e}")),
    }

    // システムドライブの空き容量
    let q = format!(
        "SELECT FreeSpace, Size FROM Win32_LogicalDisk WHERE DeviceID='{}'",
        f.system_drive
    );
    match c.raw_query::<LogicalDiskRow>(q) {
        Ok(rows) => {
            if let Some(r) = rows.into_iter().next() {
                f.system_free_gb = r.free_space.map(|b| round1(b / GB));
                f.system_size_gb = r.size.map(|b| round1(b / GB));
            }
        }
        Err(e) => f
            .warnings
            .push(format!("ドライブ容量を取得できませんでした: {e}")),
    }

    // システム安定性指数（最新値）
    match c.raw_query::<StabilityRow>(
        "SELECT SystemStabilityIndex, TimeGenerated FROM Win32_ReliabilityStabilityMetrics",
    ) {
        Ok(rows) => {
            let latest = rows
                .into_iter()
                .filter(|r| r.system_stability_index.is_some())
                .max_by(|a, b| a.time_generated.cmp(&b.time_generated));
            match latest {
                Some(r) => f.stability_index = r.system_stability_index.map(round1),
                None => f.warnings.push(
                    "システム安定性指数のデータがありません（信頼性モニターのデータ収集が無効の可能性）".into(),
                ),
            }
        }
        Err(e) => f
            .warnings
            .push(format!("システム安定性指数を取得できませんでした: {e}")),
    }

    // 最終パッチ適用日
    match c.raw_query::<QfeRow>("SELECT HotFixID, InstalledOn FROM Win32_QuickFixEngineering") {
        Ok(rows) => {
            let latest = rows
                .into_iter()
                .filter_map(|r| {
                    let d = parse_installed_on(r.installed_on.as_deref().unwrap_or(""))?;
                    Some((d, r.hot_fix_i_d.unwrap_or_default()))
                })
                .max_by_key(|(d, _)| *d);
            match latest {
                Some((d, kb)) => {
                    f.last_patch_date = Some(d);
                    f.last_patch_kb = Some(kb);
                }
                None => f
                    .warnings
                    .push("更新プログラムの適用日を取得できませんでした".into()),
            }
        }
        Err(e) => f
            .warnings
            .push(format!("更新プログラム情報を取得できませんでした: {e}")),
    }

    // バッテリーの有無
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct BattRow {
        #[allow(dead_code)]
        name: Option<String>,
    }
    match c.raw_query::<BattRow>("SELECT Name FROM Win32_Battery") {
        Ok(rows) => f.battery.present = !rows.is_empty(),
        Err(e) => f
            .warnings
            .push(format!("バッテリーの有無を判定できませんでした: {e}")),
    }
}

// ------------------------------------------------------------------
// バッテリー容量（root\wmi → だめなら powercfg）
// ------------------------------------------------------------------
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BatteryStaticData {
    #[serde(default, deserialize_with = "flex::num")]
    designed_capacity: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BatteryFullChargedCapacity {
    #[serde(default, deserialize_with = "flex::num")]
    full_charged_capacity: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BatteryCycleCount {
    #[serde(default, deserialize_with = "flex::num")]
    cycle_count: Option<f64>,
}

fn sum_positive(it: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let s: f64 = it.flatten().filter(|v| *v > 0.0).sum();
    (s > 0.0).then_some(s)
}

pub fn collect_battery(f: &mut Facts) {
    if !f.battery.present {
        return;
    }
    let mut b = BatteryInfo {
        present: true,
        ..Default::default()
    };
    if let Ok(c) = conn("ROOT\\WMI") {
        b.design_mwh = c
            .raw_query::<BatteryStaticData>("SELECT DesignedCapacity FROM BatteryStaticData")
            .ok()
            .and_then(|r| sum_positive(r.into_iter().map(|x| x.designed_capacity)));
        b.full_charge_mwh = c
            .raw_query::<BatteryFullChargedCapacity>(
                "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity",
            )
            .ok()
            .and_then(|r| sum_positive(r.into_iter().map(|x| x.full_charged_capacity)));
        b.cycle_count = c
            .raw_query::<BatteryCycleCount>("SELECT CycleCount FROM BatteryCycleCount")
            .ok()
            .and_then(|r| r.into_iter().filter_map(|x| x.cycle_count).reduce(f64::max));
        b.source = "WMI".into();
    }
    if b.design_mwh.is_none() || b.full_charge_mwh.is_none() {
        match battery_from_powercfg() {
            Ok(p) => {
                b.design_mwh = p.design_mwh;
                b.full_charge_mwh = p.full_charge_mwh;
                b.cycle_count = b.cycle_count.or(p.cycle_count);
                b.source = "powercfg".into();
            }
            Err(e) => f
                .warnings
                .push(format!("バッテリー容量を取得できませんでした: {e}")),
        }
    }
    f.battery = b;
}

fn battery_from_powercfg() -> Result<BatteryInfo, String> {
    let path = std::env::temp_dir().join(format!("pc_health_battery_{}.xml", std::process::id()));
    let out = std::process::Command::new("powercfg")
        .args(["/batteryreport", "/xml", "/output"])
        .arg(&path)
        .output()
        .map_err(|e| format!("powercfg を実行できません: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "powercfg が失敗しました (終了コード {:?})",
            out.status.code()
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("レポートを読めません: {e}"))?;
    let _ = std::fs::remove_file(&path);
    let text = decode_text(&bytes);
    parse_battery_xml(&text)
}

/// UTF-16 / UTF-8（BOM 付き含む）を文字列にする
fn decode_text(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        return String::from_utf16_lossy(&u);
    }
    String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)).into_owned()
}

pub fn parse_battery_xml(text: &str) -> Result<BatteryInfo, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("XML を解析できません: {e}"))?;
    let num = |n: roxmltree::Node, tag: &str| -> Option<f64> {
        n.children()
            .find(|c| c.tag_name().name() == tag)
            .and_then(|c| c.text())
            .and_then(|t| t.trim().parse().ok())
    };
    let batteries: Vec<_> = doc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "Battery"
                && n.parent()
                    .is_some_and(|p| p.tag_name().name() == "Batteries")
        })
        .collect();
    if batteries.is_empty() {
        return Err("レポートにバッテリー情報がありません".into());
    }
    Ok(BatteryInfo {
        present: true,
        design_mwh: sum_positive(batteries.iter().map(|b| num(*b, "DesignCapacity"))),
        full_charge_mwh: sum_positive(batteries.iter().map(|b| num(*b, "FullChargeCapacity"))),
        cycle_count: batteries
            .iter()
            .filter_map(|b| num(*b, "CycleCount"))
            .reduce(f64::max),
        source: "powercfg".into(),
        ..Default::default()
    })
}

// ------------------------------------------------------------------
// ディスク（ROOT\Microsoft\Windows\Storage）
// ------------------------------------------------------------------
#[derive(Deserialize)]
#[serde(rename = "MSFT_PhysicalDisk", rename_all = "PascalCase")]
struct MSFT_PhysicalDisk {
    #[serde(rename = "__Path")]
    path: Option<String>,
    device_id: Option<String>,
    friendly_name: Option<String>,
    #[serde(default, deserialize_with = "flex::num")]
    media_type: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    bus_type: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    health_status: Option<f64>,
    #[serde(default, deserialize_with = "flex::num_vec")]
    operational_status: Vec<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    size: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(rename = "MSFT_StorageReliabilityCounter", rename_all = "PascalCase")]
struct MSFT_StorageReliabilityCounter {
    device_id: Option<String>,
    #[serde(default, deserialize_with = "flex::num")]
    wear: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    temperature: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    temperature_max: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    read_errors_uncorrected: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    write_errors_uncorrected: Option<f64>,
    #[serde(default, deserialize_with = "flex::num")]
    power_on_hours: Option<f64>,
}

#[derive(Deserialize)]
struct MSFT_PhysicalDiskToStorageReliabilityCounter {}

fn bus_name(b: u32) -> &'static str {
    match b {
        1 => "SCSI",
        3 => "ATA",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "FileBackedVirtual",
        16 => "StorageSpaces",
        17 => "NVMe",
        _ => "Unknown",
    }
}

/// 評価対象から外すバス（外付け・仮想）
const EXCLUDED_BUS: &[u32] = &[7, 9, 12, 14, 15, 16];

fn media_name(m: u32) -> &'static str {
    match m {
        3 => "HDD",
        4 => "SSD",
        5 => "SCM",
        _ => "Unspecified",
    }
}

fn op_status_name(s: u32) -> String {
    match s {
        2 => "OK".into(),
        3 => "Degraded".into(),
        5 => "Predictive Failure".into(),
        6 => "Error".into(),
        7 => "Non-Recoverable Error".into(),
        10 => "Stopped".into(),
        13 => "Lost Communication".into(),
        other => format!("{other}"),
    }
}

pub fn collect_disks(f: &mut Facts) {
    let c = match conn("ROOT\\Microsoft\\Windows\\Storage") {
        Ok(c) => c,
        Err(e) => {
            f.warnings.push(e);
            return;
        }
    };
    let pds = match c.raw_query::<MSFT_PhysicalDisk>("SELECT * FROM MSFT_PhysicalDisk") {
        Ok(p) => p,
        Err(e) => {
            f.warnings
                .push(format!("物理ディスク情報を取得できませんでした: {e}"));
            return;
        }
    };
    // 関連付けで取れなかったときの予備
    let mut all_counters: Option<Vec<MSFT_StorageReliabilityCounter>> = None;

    for pd in pds {
        let bus = pd.bus_type.map(|b| b as u32).unwrap_or(0);
        if EXCLUDED_BUS.contains(&bus) {
            continue;
        }
        let name = pd
            .friendly_name
            .clone()
            .unwrap_or_else(|| "不明なディスク".into());

        let mut counter = pd.path.as_deref().and_then(|p| {
            c.associators::<MSFT_StorageReliabilityCounter, MSFT_PhysicalDiskToStorageReliabilityCounter>(p)
                .ok()
                .and_then(|v| v.into_iter().next())
        });
        if counter.is_none() {
            if all_counters.is_none() {
                all_counters = Some(
                    c.raw_query::<MSFT_StorageReliabilityCounter>(
                        "SELECT * FROM MSFT_StorageReliabilityCounter",
                    )
                    .unwrap_or_default(),
                );
            }
            let list = all_counters.as_mut().unwrap();
            if let Some(i) = list
                .iter()
                .position(|x| x.device_id.is_some() && x.device_id == pd.device_id)
            {
                counter = Some(list.remove(i));
            }
        }
        if counter.is_none() {
            f.warnings.push(format!(
                "{name}: 信頼性カウンター（摩耗度・エラー数）を取得できませんでした"
            ));
        }
        let rc = counter.unwrap_or_default();

        let op: Vec<u32> = pd.operational_status.iter().map(|v| *v as u32).collect();
        let mut health = pd.health_status.map(|h| h as u32);
        if op.iter().any(|s| matches!(s, 3 | 5 | 6 | 7)) {
            // 故障予兆などが出ている場合は少なくとも Warning として扱う
            health = Some(health.map_or(1, |h| if h == 5 { 1 } else { h.max(1) }));
            f.warnings.push(format!(
                "{name}: 動作状態に異常があります（{}）",
                op.iter()
                    .map(|s| op_status_name(*s))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }

        f.disks.push(DiskInfo {
            name,
            media_type: media_name(pd.media_type.map(|m| m as u32).unwrap_or(0)).into(),
            bus_type: bus_name(bus).into(),
            size_gb: pd.size.map(|s| round1(s / GB)),
            health_status: health,
            operational_status: op.iter().map(|s| op_status_name(*s)).collect(),
            wear: rc.wear,
            temperature: rc.temperature,
            temperature_max: rc.temperature_max,
            read_errors_uncorrected: rc.read_errors_uncorrected,
            write_errors_uncorrected: rc.write_errors_uncorrected,
            media_errors: None,
            power_on_hours: rc.power_on_hours,
        });
    }
    if f.disks.is_empty() {
        f.warnings
            .push("評価対象の内蔵ディスクが見つかりませんでした".into());
    }
}
