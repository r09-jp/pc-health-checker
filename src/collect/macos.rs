//! macOS からの情報収集
//!
//! 追加のライブラリを使わず、macOS 標準のコマンド（system_profiler・ioreg・df・sw_vers・sysctl）の
//! 出力を解析する。smartctl（Homebrew の smartmontools）が入っていれば、摩耗度・通電時間なども取得する。
//! 解析部分は OS に依存しない関数にして、Windows / Linux でもテストできるようにしている。

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::facts::{BatteryInfo, DiskInfo};
use chrono::NaiveDate;
use serde_json::Value;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn data_type<'a>(json: &'a Value, name: &str) -> &'a [Value] {
    json.get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

// ------------------------------------------------------------------
// 端末情報（system_profiler SPHardwareDataType -json）
// ------------------------------------------------------------------
#[derive(Debug, Default, PartialEq)]
pub struct Hardware {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub memory_gb: Option<f64>,
}

pub fn parse_hardware(text: &str) -> Result<Hardware, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("JSON を解析できません: {e}"))?;
    let Some(hw) = data_type(&json, "SPHardwareDataType").first() else {
        return Err("端末情報が含まれていません".into());
    };
    let model = match (str_of(hw, "machine_name"), str_of(hw, "machine_model")) {
        (Some(n), Some(m)) => Some(format!("{n} ({m})")),
        (n, m) => n.or(m).map(str::to_string),
    };
    Ok(Hardware {
        model,
        serial: str_of(hw, "serial_number").map(str::to_string),
        memory_gb: str_of(hw, "physical_memory").and_then(parse_memory_text),
    })
}

/// "16 GB" / "8 GB" / "512 MB" を GB にする
fn parse_memory_text(s: &str) -> Option<f64> {
    let mut it = s.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    match it.next()?.to_ascii_uppercase().as_str() {
        "TB" => Some(n * 1024.0),
        "GB" => Some(n),
        "MB" => Some(round1(n / 1024.0)),
        _ => None,
    }
}

// ------------------------------------------------------------------
// ディスク（system_profiler SPStorageDataType -json）
// ------------------------------------------------------------------

/// 内蔵の物理ディスクを一覧にする（ボリュームごとに同じディスクが出るので名前でまとめる）
pub fn parse_storage(text: &str) -> Result<Vec<DiskInfo>, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("JSON を解析できません: {e}"))?;
    let mut disks: Vec<DiskInfo> = Vec::new();
    for vol in data_type(&json, "SPStorageDataType") {
        let Some(pd) = vol.get("physical_drive") else {
            continue;
        };
        if str_of(pd, "is_internal_disk") != Some("yes") {
            continue;
        }
        let name = str_of(pd, "device_name")
            .unwrap_or("不明なディスク")
            .to_string();
        if disks.iter().any(|d| d.name == name) {
            continue;
        }
        let smart = str_of(pd, "smart_status");
        disks.push(DiskInfo {
            name,
            media_type: match str_of(pd, "medium_type") {
                Some("ssd") => "SSD".into(),
                Some("rotational") => "HDD".into(),
                _ => "Unspecified".into(),
            },
            bus_type: str_of(pd, "protocol").unwrap_or("Unknown").to_string(),
            health_status: smart.and_then(smart_status_to_health),
            operational_status: smart.map(|s| vec![s.to_string()]).unwrap_or_default(),
            ..Default::default()
        });
    }
    Ok(disks)
}

/// SMART 状態を Windows と同じ健康状態の値（0=Healthy, 2=Unhealthy）にする
fn smart_status_to_health(s: &str) -> Option<u32> {
    match s.to_ascii_lowercase().as_str() {
        "verified" => Some(0),
        "failing" => Some(2),
        _ => None, // "Not Supported" など
    }
}

// ------------------------------------------------------------------
// smartctl -a -j（任意）
// ------------------------------------------------------------------
#[derive(Debug, Default, PartialEq)]
pub struct Smart {
    pub model: Option<String>,
    pub size_gb: Option<f64>,
    pub passed: Option<bool>,
    pub wear: Option<f64>,
    pub power_on_hours: Option<f64>,
    pub media_errors: Option<f64>,
    pub temperature: Option<f64>,
}

pub fn parse_smartctl(text: &str) -> Result<Smart, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("JSON を解析できません: {e}"))?;
    let num = |path: &[&str]| -> Option<f64> {
        let mut v = &json;
        for p in path {
            v = v.get(p)?;
        }
        v.as_f64()
    };
    let nvme = |k: &str| num(&["nvme_smart_health_information_log", k]);
    let s = Smart {
        model: str_of(&json, "model_name").map(str::to_string),
        size_gb: num(&["user_capacity", "bytes"]).map(|b| round1(b / GB)),
        passed: json
            .get("smart_status")
            .and_then(|s| s.get("passed"))
            .and_then(Value::as_bool),
        wear: nvme("percentage_used"),
        power_on_hours: nvme("power_on_hours").or_else(|| num(&["power_on_time", "hours"])),
        media_errors: nvme("media_errors"),
        temperature: num(&["temperature", "current"]).or_else(|| nvme("temperature")),
    };
    if s == Smart::default() {
        return Err("SMART 情報が含まれていません".into());
    }
    Ok(s)
}

/// smartctl の結果をディスク一覧に反映する。
/// 同じ名前のディスク、なければ内蔵ディスクが 1 台だけのときそのディスクに付ける
pub fn apply_smart(disks: &mut Vec<DiskInfo>, s: Smart) {
    let idx = s
        .model
        .as_deref()
        .and_then(|m| disks.iter().position(|d| d.name == m))
        .or_else(|| (disks.len() == 1).then_some(0));
    let d = match idx {
        Some(i) => &mut disks[i],
        None => {
            disks.push(DiskInfo {
                name: s.model.clone().unwrap_or_else(|| "内蔵ディスク".into()),
                media_type: "Unspecified".into(),
                bus_type: "Unknown".into(),
                ..Default::default()
            });
            disks.last_mut().unwrap()
        }
    };
    if s.passed == Some(false) {
        d.health_status = Some(2);
    } else if d.health_status.is_none() && s.passed == Some(true) {
        d.health_status = Some(0);
    }
    d.size_gb = d.size_gb.or(s.size_gb);
    d.wear = s.wear;
    d.power_on_hours = s.power_on_hours;
    d.read_errors_uncorrected = s.media_errors;
    d.temperature = s.temperature;
}

// ------------------------------------------------------------------
// 空き容量（df -Pk /）
// ------------------------------------------------------------------

/// (空き GB, 全体 GB)
pub fn parse_df(text: &str) -> Option<(f64, f64)> {
    let line = text.lines().nth(1)?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    // Filesystem 1024-blocks Used Available Capacity Mounted-on
    let size: f64 = cols.get(1)?.parse().ok()?;
    let avail: f64 = cols.get(3)?.parse().ok()?;
    let k = 1024.0 / GB;
    Some((round1(avail * k), round1(size * k)))
}

// ------------------------------------------------------------------
// バッテリー（ioreg -r -c AppleSmartBattery -w0）
// ------------------------------------------------------------------

/// ioreg の `"Key" = 数値` の行から値を取る（入れ子の辞書の中は見ない）
fn ioreg_num(text: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\" = ");
    text.lines().find_map(|l| {
        let rest = l.trim().strip_prefix(&pat)?;
        rest.trim().parse::<f64>().ok()
    })
}

/// バッテリーがなければ Ok(None)
pub fn parse_ioreg_battery(text: &str) -> Result<Option<BatteryInfo>, String> {
    if !text.contains("AppleSmartBattery") {
        return Ok(None);
    }
    if text.contains("\"BatteryInstalled\" = No") {
        return Ok(None);
    }
    let design = ioreg_num(text, "DesignCapacity").filter(|v| *v > 0.0);
    // Apple シリコンの MaxCapacity は %（100 など）なので、mAh の AppleRawMaxCapacity を優先する
    let full = ioreg_num(text, "AppleRawMaxCapacity")
        .or_else(|| ioreg_num(text, "MaxCapacity").filter(|v| *v > 100.0))
        .filter(|v| *v > 0.0);
    Ok(Some(BatteryInfo {
        present: true,
        design_mwh: design,
        full_charge_mwh: full,
        cycle_count: ioreg_num(text, "CycleCount"),
        source: "ioreg".into(),
        capacity_unit: "mAh".into(),
    }))
}

// ------------------------------------------------------------------
// 最終アップデート（system_profiler SPInstallHistoryDataType -json）
// ------------------------------------------------------------------

/// Apple 提供の macOS アップデート（セキュリティ対応を含む）のうち最新のもの
pub fn parse_install_history(text: &str) -> Result<Option<(NaiveDate, String)>, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("JSON を解析できません: {e}"))?;
    let latest = data_type(&json, "SPInstallHistoryDataType")
        .iter()
        .filter(|r| str_of(r, "package_source") == Some("package_source_apple"))
        .filter_map(|r| {
            let name = str_of(r, "_name")?;
            if !is_os_update(name) {
                return None;
            }
            let date = parse_install_date(str_of(r, "install_date")?)?;
            Some((date, name.to_string()))
        })
        .max_by_key(|(d, _)| *d);
    Ok(latest)
}

/// XProtect などの定義ファイル更新は除き、macOS 本体とセキュリティ対応だけを対象にする
fn is_os_update(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("macos") || n.contains("security response") || n.contains("security improvement")
}

fn parse_install_date(s: &str) -> Option<NaiveDate> {
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&chrono::Local).date_naive());
    }
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

// ------------------------------------------------------------------
// カーネルパニック（/Library/Logs/DiagnosticReports）
// ------------------------------------------------------------------

/// パニックレポートのファイル名か判定する。
/// 1 回のパニックで panic-base と panic-full の 2 つが出ることがあるため、panic-base は数えない
pub fn is_panic_report(file_name: &str) -> bool {
    let n = file_name.to_ascii_lowercase();
    if n.starts_with("panic-base") {
        return false;
    }
    n.starts_with("panic-full") || n.ends_with(".panic")
}

#[cfg(target_os = "macos")]
pub use runner::collect;

#[cfg(target_os = "macos")]
mod runner {
    use super::*;
    use crate::config::Config;
    use crate::facts::{Facts, real_serial};
    use std::process::Command;

    fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
        let out = Command::new(cmd)
            .args(args)
            .output()
            .map_err(|e| format!("{cmd} を実行できません: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{cmd} が失敗しました (終了コード {:?})",
                out.status.code()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn system_profiler(data_type: &str) -> Result<String, String> {
        run("/usr/sbin/system_profiler", &[data_type, "-json"])
    }

    fn step(name: &str, run: impl FnOnce()) {
        eprint!("  {name} を収集中...");
        let t = std::time::Instant::now();
        run();
        eprintln!(" 完了 ({:.1} 秒)", t.elapsed().as_secs_f64());
    }

    pub fn collect(cfg: &Config, f: &mut Facts) {
        f.is_admin = run("/usr/bin/id", &["-u"]).is_ok_and(|s| s.trim() == "0");
        f.manufacturer = Some("Apple".into());

        step("端末・OS 情報", || collect_system(f));
        step("ディスク", || collect_disks(f));
        step("バッテリー", || collect_battery(f));
        step("アップデート履歴", || collect_updates(f));
        step("パニックレポート", || {
            collect_panics(f, cfg.period_days)
        });
    }

    fn collect_system(f: &mut Facts) {
        for key in ["LocalHostName", "ComputerName"] {
            if let Ok(n) = run("/usr/sbin/scutil", &["--get", key]) {
                let n = n.trim();
                if !n.is_empty() {
                    f.hostname = n.to_string();
                    break;
                }
            }
        }

        let raw_serial =
            match system_profiler("SPHardwareDataType").and_then(|t| parse_hardware(&t)) {
                Ok(hw) => {
                    f.model = hw.model;
                    f.memory_gb = hw.memory_gb;
                    hw.serial
                }
                Err(e) => {
                    f.warnings
                        .push(format!("端末情報を取得できませんでした: {e}"));
                    None
                }
            };
        f.serial = raw_serial.as_deref().and_then(real_serial);
        if f.serial.is_none() {
            f.warnings
                .push("シリアル番号を取得できませんでした。ファイル名には端末名を使います".into());
        }
        // 実装メモリ（バイト）。取れればこちらを優先
        if let Some(b) = run("/usr/sbin/sysctl", &["-n", "hw.memsize"])
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
        {
            f.memory_gb = Some(round1(b / GB));
        }

        let ver = run("/usr/bin/sw_vers", &["-productVersion"])
            .map(|s| s.trim().to_string())
            .ok()
            .filter(|s| !s.is_empty());
        let build = run("/usr/bin/sw_vers", &["-buildVersion"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        match &ver {
            Some(v) => {
                f.os_caption = Some(if build.is_empty() {
                    format!("macOS {v}")
                } else {
                    format!("macOS {v} ({build})")
                })
            }
            None => f
                .warnings
                .push("macOS のバージョンを取得できませんでした".into()),
        }
        f.os_version = ver;

        match run("/bin/df", &["-Pk", "/"]).map(|t| parse_df(&t)) {
            Ok(Some((free, size))) => {
                f.system_free_gb = Some(free);
                f.system_size_gb = Some(size);
            }
            Ok(None) => f.warnings.push("ドライブ容量を解析できませんでした".into()),
            Err(e) => f
                .warnings
                .push(format!("ドライブ容量を取得できませんでした: {e}")),
        }
    }

    /// smartctl のある場所（Finder から起動すると PATH が最小限なので、Homebrew の場所も探す）
    fn find_smartctl() -> Option<&'static str> {
        ["/opt/homebrew/sbin/smartctl", "/usr/local/sbin/smartctl"]
            .into_iter()
            .find(|p| std::path::Path::new(p).exists())
    }

    fn collect_disks(f: &mut Facts) {
        match system_profiler("SPStorageDataType").and_then(|t| parse_storage(&t)) {
            Ok(d) => f.disks = d,
            Err(e) => f
                .warnings
                .push(format!("ディスク情報を取得できませんでした: {e}")),
        }

        match find_smartctl() {
            Some(path) => {
                // smartctl は正常でも終了コードのビットが立つことがあるので、出力だけを見る
                let out = Command::new(path).args(["-a", "-j", "disk0"]).output();
                match out
                    .map_err(|e| e.to_string())
                    .and_then(|o| parse_smartctl(&String::from_utf8_lossy(&o.stdout)))
                {
                    Ok(s) => apply_smart(&mut f.disks, s),
                    Err(e) => f
                        .warnings
                        .push(format!("smartctl で SMART 情報を取得できませんでした: {e}")),
                }
            }
            None => f.warnings.push(
                "smartctl が見つからないため、SSD 摩耗度・訂正不能エラー・使用時間は取得していません（Homebrew で smartmontools を入れると取得します）".into(),
            ),
        }

        for d in &f.disks {
            if d.health_status == Some(2) {
                f.warnings
                    .push(format!("{}: SMART 状態が異常です（Failing）", d.name));
            }
        }
        if f.disks.is_empty() {
            f.warnings
                .push("評価対象の内蔵ディスクが見つかりませんでした".into());
        }
    }

    fn collect_battery(f: &mut Facts) {
        match run("/usr/sbin/ioreg", &["-r", "-c", "AppleSmartBattery", "-w0"])
            .and_then(|t| parse_ioreg_battery(&t))
        {
            Ok(Some(b)) => {
                if b.design_mwh.is_none() || b.full_charge_mwh.is_none() {
                    f.warnings
                        .push("バッテリー容量を取得できませんでした".into());
                }
                f.battery = b;
            }
            Ok(None) => {}
            Err(e) => f
                .warnings
                .push(format!("バッテリー情報を取得できませんでした: {e}")),
        }
    }

    fn collect_updates(f: &mut Facts) {
        match system_profiler("SPInstallHistoryDataType").and_then(|t| parse_install_history(&t)) {
            Ok(Some((d, name))) => {
                f.last_patch_date = Some(d);
                f.last_patch_kb = Some(name);
            }
            Ok(None) => f
                .warnings
                .push("macOS アップデートの適用履歴が見つかりませんでした".into()),
            Err(e) => f
                .warnings
                .push(format!("アップデート履歴を取得できませんでした: {e}")),
        }
    }

    fn collect_panics(f: &mut Facts, period_days: u32) {
        let base = std::path::Path::new("/Library/Logs/DiagnosticReports");
        let since = std::time::SystemTime::now()
            - std::time::Duration::from_secs(period_days as u64 * 86_400);
        let mut count = 0u64;
        let mut read_any = false;
        for dir in [base.to_path_buf(), base.join("Retired")] {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            read_any = true;
            for e in entries.flatten() {
                if !is_panic_report(&e.file_name().to_string_lossy()) {
                    continue;
                }
                if e.metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t >= since)
                {
                    count += 1;
                }
            }
        }
        if read_any {
            f.events.insert("kernel_panic".into(), Some(count));
        } else {
            f.events.insert("kernel_panic".into(), None);
            f.warnings.push(format!(
                "{} を読めないため、カーネルパニックを集計できませんでした",
                base.display()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware() {
        let t = r#"{"SPHardwareDataType":[{"_name":"hardware_overview","chip_type":"Apple M2",
            "machine_model":"Mac14,2","machine_name":"MacBook Air","physical_memory":"16 GB",
            "serial_number":"C02ABCDEFGH"}]}"#;
        assert_eq!(
            parse_hardware(t).unwrap(),
            Hardware {
                model: Some("MacBook Air (Mac14,2)".into()),
                serial: Some("C02ABCDEFGH".into()),
                memory_gb: Some(16.0),
            }
        );
        assert!(parse_hardware("{}").is_err());
        assert_eq!(parse_memory_text("512 MB"), Some(0.5));
    }

    #[test]
    fn storage_keeps_internal_disks_once() {
        let t = r#"{"SPStorageDataType":[
          {"_name":"Macintosh HD","mount_point":"/","physical_drive":{"device_name":"APPLE SSD AP0512Z",
            "is_internal_disk":"yes","medium_type":"ssd","protocol":"Apple Fabric","smart_status":"Verified"}},
          {"_name":"Data","mount_point":"/System/Volumes/Data","physical_drive":{"device_name":"APPLE SSD AP0512Z",
            "is_internal_disk":"yes","medium_type":"ssd","protocol":"Apple Fabric","smart_status":"Verified"}},
          {"_name":"USB","mount_point":"/Volumes/USB","physical_drive":{"device_name":"SanDisk",
            "is_internal_disk":"no","medium_type":"ssd","protocol":"USB","smart_status":"Not Supported"}},
          {"_name":"Recovery"}
        ]}"#;
        let d = parse_storage(t).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].name, "APPLE SSD AP0512Z");
        assert_eq!(d[0].media_type, "SSD");
        assert_eq!(d[0].bus_type, "Apple Fabric");
        assert_eq!(d[0].health_status, Some(0));
    }

    #[test]
    fn storage_failing_is_unhealthy() {
        let t = r#"{"SPStorageDataType":[{"physical_drive":{"device_name":"X",
            "is_internal_disk":"yes","medium_type":"rotational","smart_status":"Failing"}}]}"#;
        let d = parse_storage(t).unwrap();
        assert_eq!(d[0].health_status, Some(2));
        assert_eq!(d[0].media_type, "HDD");
    }

    #[test]
    fn smartctl_nvme() {
        let t = r#"{"model_name":"APPLE SSD AP0512Z","user_capacity":{"bytes":500277792768},
          "smart_status":{"passed":true},"temperature":{"current":31},
          "nvme_smart_health_information_log":{"percentage_used":3,"power_on_hours":1520,
            "media_errors":0,"temperature":31}}"#;
        let s = parse_smartctl(t).unwrap();
        assert_eq!(s.wear, Some(3.0));
        assert_eq!(s.power_on_hours, Some(1520.0));
        assert_eq!(s.media_errors, Some(0.0));
        assert_eq!(s.passed, Some(true));
        assert!(parse_smartctl("{}").is_err());

        let mut disks = vec![DiskInfo {
            name: "APPLE SSD AP0512Z".into(),
            health_status: Some(0),
            ..Default::default()
        }];
        apply_smart(&mut disks, s);
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].wear, Some(3.0));
        assert_eq!(disks[0].read_errors_uncorrected, Some(0.0));
        assert_eq!(disks[0].size_gb, Some(465.9));
    }

    #[test]
    fn smartctl_failed_overrides_health() {
        let mut disks = vec![DiskInfo {
            name: "A".into(),
            health_status: Some(0),
            ..Default::default()
        }];
        apply_smart(
            &mut disks,
            Smart {
                model: Some("B".into()),
                passed: Some(false),
                ..Default::default()
            },
        );
        // 名前が違っても内蔵ディスクが 1 台なら同じものとみなす
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].health_status, Some(2));
    }

    #[test]
    fn df_output() {
        let t = "Filesystem     1024-blocks      Used Available Capacity  Mounted on\n\
                 /dev/disk3s1s1   482797652  10563404 300000000     4%    /\n";
        let (free, size) = parse_df(t).unwrap();
        assert_eq!(free, 286.1);
        assert_eq!(size, 460.4);
        assert_eq!(parse_df(""), None);
    }

    #[test]
    fn ioreg_apple_silicon() {
        let t = r#"+-o AppleSmartBattery  <class AppleSmartBattery, id 0x100000abc>
    {
      "BatteryInstalled" = Yes
      "MaxCapacity" = 100
      "AppleRawMaxCapacity" = 4120
      "CycleCount" = 312
      "DesignCapacity" = 4382
      "BatteryData" = {"DesignCapacity"=9999,"CycleCount"=1}
    }"#;
        let b = parse_ioreg_battery(t).unwrap().unwrap();
        assert_eq!(b.design_mwh, Some(4382.0));
        assert_eq!(b.full_charge_mwh, Some(4120.0));
        assert_eq!(b.cycle_count, Some(312.0));
        assert_eq!(b.capacity_unit, "mAh");
    }

    #[test]
    fn ioreg_intel_and_absent() {
        let t = r#"+-o AppleSmartBattery
    {
      "MaxCapacity" = 5100
      "DesignCapacity" = 6000
    }"#;
        let b = parse_ioreg_battery(t).unwrap().unwrap();
        assert_eq!(b.full_charge_mwh, Some(5100.0));
        assert!(parse_ioreg_battery("").unwrap().is_none());
        let none = "+-o AppleSmartBattery\n  {\n  \"BatteryInstalled\" = No\n  }";
        assert!(parse_ioreg_battery(none).unwrap().is_none());
    }

    #[test]
    fn install_history_picks_latest_os_update() {
        let t = r#"{"SPInstallHistoryDataType":[
          {"_name":"macOS Sequoia 15.6","install_date":"2026-08-01T01:00:00Z","package_source":"package_source_apple"},
          {"_name":"XProtectPlistConfigData","install_date":"2026-11-30T01:00:00Z","package_source":"package_source_apple"},
          {"_name":"macOS Sequoia 15.7","install_date":"2026-10-10T01:00:00Z","package_source":"package_source_apple"},
          {"_name":"Some App","install_date":"2026-11-29T01:00:00Z","package_source":"package_source_other"}
        ]}"#;
        let (d, name) = parse_install_history(t).unwrap().unwrap();
        assert_eq!(name, "macOS Sequoia 15.7");
        // ローカル時刻に直すので、タイムゾーンによって前後 1 日ずれる
        let base = NaiveDate::from_ymd_opt(2026, 10, 10).unwrap();
        assert!((d - base).num_days().abs() <= 1);
        let empty = r#"{"SPInstallHistoryDataType":[]}"#;
        assert_eq!(parse_install_history(empty).unwrap(), None);
    }

    #[test]
    fn panic_report_names() {
        assert!(is_panic_report("panic-full-2026-11-20-101010.0002.panic"));
        assert!(is_panic_report("panic-full-2026-11-20-101010.0002.ips"));
        assert!(is_panic_report("Kernel_2019-05-01-101010_MBP.panic"));
        assert!(!is_panic_report("panic-base-2026-11-20-101010.panic"));
        assert!(!is_panic_report("Safari-2026-11-20-101010.ips"));
        assert!(!is_panic_report("JetsamEvent-2026-11-20-101010.ips"));
    }
}
