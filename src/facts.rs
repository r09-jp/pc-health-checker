//! 収集した生データと、評価用の値への変換（OS に依存しない部分）

use crate::config::{Os, OsSupportConfig};
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize)]
pub struct DiskInfo {
    pub name: String,
    pub media_type: String,
    pub bus_type: String,
    pub size_gb: Option<f64>,
    /// 0=Healthy, 1=Warning, 2=Unhealthy, 5=Unknown
    pub health_status: Option<u32>,
    pub operational_status: Vec<String>,
    pub wear: Option<f64>,
    pub temperature: Option<f64>,
    pub temperature_max: Option<f64>,
    pub read_errors_uncorrected: Option<f64>,
    pub write_errors_uncorrected: Option<f64>,
    /// NVMe の訂正不能エラー総数。読み書き別の件数がない場合に使用
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_errors: Option<f64>,
    pub power_on_hours: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatteryInfo {
    pub present: bool,
    pub design_mwh: Option<f64>,
    pub full_charge_mwh: Option<f64>,
    pub cycle_count: Option<f64>,
    /// macOS の「最大容量」（%）。取れたときは mWh の比より優先する
    pub max_capacity_pct: Option<f64>,
    /// macOS のバッテリー状態（Good / Check Battery など）
    pub condition: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Facts {
    pub collected_at: String,
    pub tool_version: String,
    pub is_admin: bool,
    pub os: Os,
    pub hostname: String,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub os_caption: Option<String>,
    pub os_build: Option<u32>,
    pub os_is_enterprise: bool,
    /// macOS のメジャー版（27.2.1 なら 27）
    pub macos_major: Option<u32>,
    pub period_days: u32,
    /// システムログに残っている最古のイベントからの日数
    pub system_log_coverage_days: Option<f64>,
    pub disks: Vec<DiskInfo>,
    pub battery: BatteryInfo,
    pub memory_gb: Option<f64>,
    pub system_drive: String,
    pub system_free_gb: Option<f64>,
    pub system_size_gb: Option<f64>,
    pub stability_index: Option<f64>,
    pub boot_times_sec: Vec<f64>,
    pub last_patch_date: Option<NaiveDate>,
    pub last_patch_kb: Option<String>,
    /// イベント件数（キー → 件数）。取得失敗は None
    pub events: BTreeMap<String, Option<u64>>,
    pub warnings: Vec<String>,
}

pub fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = s.len();
    Some(if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    })
}

/// BIOS が返す「シリアル番号の代わりの定型文」。小文字化して比較する
const PLACEHOLDER_SERIALS: &[&str] = &[
    "",
    "to be filled by o.e.m.",
    "default string",
    "system serial number",
    "chassis serial number",
    "not specified",
    "not applicable",
    "n/a",
    "none",
    "oem",
    "invalid",
    "0123456789",
    "123456789",
];

/// 使えるシリアル番号だけを返す。空・定型文・すべて 0 は None
#[cfg_attr(not(windows), allow(dead_code))]
pub fn real_serial(raw: &str) -> Option<String> {
    let s = raw.trim();
    let lower = s.to_lowercase();
    if PLACEHOLDER_SERIALS.contains(&lower.as_str()) || s.chars().all(|c| c == '0') {
        return None;
    }
    Some(s.to_string())
}

/// Enterprise / Education 系の SKU（Win32_OperatingSystem.OperatingSystemSKU）
///
/// 値は Windows SDK winnt.h の PRODUCT_* 定数。
/// Pro Education (164/165) と Pro for Workstations (161/162) は Home/Pro と同じ終了日なので含めない。
/// LTSC 系（125/126/129/130/191/205/207）は本来別の終了日だが、ここでは Enterprise として扱う（#7 で対応）
#[cfg_attr(not(windows), allow(dead_code))]
#[rustfmt::skip]
pub const ENTERPRISE_SKUS: &[u32] = &[
    4,   // PRODUCT_ENTERPRISE
    27,  // PRODUCT_ENTERPRISE_N
    70,  // PRODUCT_ENTERPRISE_E
    72,  // PRODUCT_ENTERPRISE_EVALUATION
    84,  // PRODUCT_ENTERPRISE_N_EVALUATION
    121, // PRODUCT_EDUCATION
    122, // PRODUCT_EDUCATION_N
    125, // PRODUCT_ENTERPRISE_S（LTSC）
    126, // PRODUCT_ENTERPRISE_S_N（LTSC）
    129, // PRODUCT_ENTERPRISE_S_EVALUATION（LTSC）
    130, // PRODUCT_ENTERPRISE_S_N_EVALUATION（LTSC）
    140, // PRODUCT_ENTERPRISE_SUBSCRIPTION
    141, // PRODUCT_ENTERPRISE_SUBSCRIPTION_N
    171, // PRODUCT_ENTERPRISEG
    172, // PRODUCT_ENTERPRISEGN
    175, // PRODUCT_SERVERRDSH（Enterprise マルチセッション）
    188, // PRODUCT_IOTENTERPRISE
    191, // PRODUCT_IOTENTERPRISES（IoT Enterprise LTSC）
    205, // PRODUCT_IOTENTERPRISESK（IoT Enterprise LTSC）
    206, // PRODUCT_IOTENTERPRISEK
    207, // PRODUCT_IOTENTERPRISESEVAL（IoT Enterprise LTSC 評価版）
];

/// Home / Pro 系の SKU（Win32_OperatingSystem.OperatingSystemSKU）
///
/// 値は Windows SDK winnt.h の PRODUCT_* 定数。Caption に Education が含まれても Home/Pro として扱う
#[cfg_attr(not(windows), allow(dead_code))]
#[rustfmt::skip]
pub const CONSUMER_SKUS: &[u32] = &[
    48,  // PRODUCT_PROFESSIONAL
    49,  // PRODUCT_PROFESSIONAL_N
    98,  // PRODUCT_CORE_N
    99,  // PRODUCT_CORE_COUNTRYSPECIFIC
    100, // PRODUCT_CORE_SINGLELANGUAGE
    101, // PRODUCT_CORE
    138, // PRODUCT_PRO_SINGLE_LANGUAGE
    139, // PRODUCT_PRO_CHINA
    161, // PRODUCT_PRO_WORKSTATION
    162, // PRODUCT_PRO_WORKSTATION_N
    164, // PRODUCT_PRO_FOR_EDUCATION
    165, // PRODUCT_PRO_FOR_EDUCATION_N
];

/// Enterprise / Education 系のエディションか判定する
///
/// SKU が既知（ENTERPRISE_SKUS / CONSUMER_SKUS に含まれる）のときは SKU だけで判定し、Caption は使わない。
/// 未知の SKU や SKU が取れない（None または 0 = 未定義）ときは Caption で判定し、
/// `Pro Education` は Home/Pro 扱いにする。
#[cfg_attr(not(windows), allow(dead_code))] // 呼び出し元は Windows 専用の wmi_data.rs
pub fn is_enterprise_edition(sku: Option<u32>, caption: &str) -> bool {
    if let Some(s) = sku {
        if ENTERPRISE_SKUS.contains(&s) {
            return true;
        }
        if CONSUMER_SKUS.contains(&s) {
            return false;
        }
    }
    let c = caption.to_ascii_lowercase();
    if c.contains("pro education") {
        return false;
    }
    c.contains("enterprise") || c.contains("education")
}

/// OS がサポート中なら Some(true)。判定できなければ None
pub fn os_supported(
    cfg: &OsSupportConfig,
    build: u32,
    enterprise: bool,
    today: NaiveDate,
) -> Option<bool> {
    if let Some(b) = cfg.builds.iter().find(|b| b.build == build) {
        let end = if enterprise {
            b.enterprise_end.unwrap_or(b.consumer_end)
        } else {
            b.consumer_end
        };
        return Some(today <= end);
    }
    let max_known = cfg.builds.iter().map(|b| b.build).max()?;
    if build > max_known && cfg.unknown_newer_build_is_supported {
        return Some(true);
    }
    if build < max_known {
        // 一覧より古い未登録ビルドはサポート終了とみなす
        return Some(false);
    }
    None
}

impl Facts {
    /// 評価に使う値（指標キー → 値）を作る
    pub fn to_values(
        &self,
        os_cfg: &OsSupportConfig,
        today: NaiveDate,
    ) -> BTreeMap<String, Option<f64>> {
        let mut v: BTreeMap<String, Option<f64>> = BTreeMap::new();
        let disks = &self.disks;

        // ディスク: 最も悪いものを採用
        let health = disks
            .iter()
            .filter_map(|d| d.health_status)
            .filter(|h| *h <= 2)
            .max()
            .map(|h| h as f64);
        v.insert("disk_health".into(), health);
        v.insert("disk_wear".into(), max_opt(disks.iter().map(|d| d.wear)));
        let errs: Vec<f64> = disks
            .iter()
            .filter_map(
                |d| match (d.read_errors_uncorrected, d.write_errors_uncorrected) {
                    (None, None) => d.media_errors,
                    (r, w) => Some(r.unwrap_or(0.0) + w.unwrap_or(0.0)),
                },
            )
            .collect();
        v.insert(
            "disk_uncorrected_errors".into(),
            (!errs.is_empty()).then(|| errs.iter().sum()),
        );
        v.insert(
            "power_on_hours".into(),
            max_opt(disks.iter().map(|d| d.power_on_hours)),
        );

        for key in [
            "disk_events",
            "bsod",
            "unexpected_shutdown",
            "whea_corrected",
            "whea_fatal",
            "ntfs_corruption",
            "gpu_recovery",
            "cpu_throttle",
            "memory_exhaustion",
            "wu_failures",
            "kernel_panic",
            "jetsam_events",
        ] {
            v.insert(
                key.into(),
                self.events.get(key).copied().flatten().map(|n| n as f64),
            );
        }

        v.insert("stability_index".into(), self.stability_index);

        let battery = if self.battery.present {
            match (
                self.battery.max_capacity_pct,
                self.battery.full_charge_mwh,
                self.battery.design_mwh,
            ) {
                (Some(p), _, _) => Some((p * 10.0).round() / 10.0),
                (None, Some(f), Some(d)) if d > 0.0 && f > 0.0 => {
                    Some((f / d * 1000.0).round() / 10.0)
                }
                _ => None,
            }
        } else {
            None
        };
        v.insert("battery_health".into(), battery);

        v.insert("memory_gb".into(), self.memory_gb);
        v.insert(
            "boot_time_sec".into(),
            median(&self.boot_times_sec).map(|s| (s * 10.0).round() / 10.0),
        );
        let free_pct = match (self.system_free_gb, self.system_size_gb) {
            (Some(f), Some(s)) if s > 0.0 => Some((f / s * 1000.0).round() / 10.0),
            _ => None,
        };
        v.insert("system_free_pct".into(), free_pct);

        v.insert(
            "days_since_patch".into(),
            self.last_patch_date
                .map(|d| (today - d).num_days().max(0) as f64),
        );
        v.insert(
            "os_supported".into(),
            self.os_build
                .and_then(|b| os_supported(os_cfg, b, self.os_is_enterprise, today))
                .or_else(|| {
                    let major = self.macos_major?;
                    Some(major >= os_cfg.macos.as_ref()?.min_major)
                })
                .map(|s| if s { 1.0 } else { 0.0 }),
        );
        v
    }
}

fn max_opt(it: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    it.flatten()
        .fold(None, |acc, x| Some(acc.map_or(x, |a: f64| a.max(x))))
}

/// Win32_QuickFixEngineering.InstalledOn の文字列を日付に変換する
/// 形式は環境により "11/12/2026" "2026/11/12" "20261112" や 16 進の FILETIME がある
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_installed_on(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    for fmt in ["%m/%d/%Y", "%Y/%m/%d", "%Y-%m-%d", "%Y%m%d", "%d.%m.%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d);
        }
    }
    // 16 進 FILETIME（100ns 単位, 1601-01-01 起点）
    if s.len() >= 15 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        let ft = u64::from_str_radix(s, 16).ok()?;
        let secs = (ft / 10_000_000) as i64 - 11_644_473_600;
        return chrono::DateTime::from_timestamp(secs, 0).map(|d| d.date_naive());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn real_serial_keeps_valid_and_trims() {
        assert_eq!(real_serial("PF3ABCDE"), Some("PF3ABCDE".into()));
        assert_eq!(real_serial("  PF3ABCDE \r\n"), Some("PF3ABCDE".into()));
    }

    #[test]
    fn real_serial_rejects_placeholders() {
        for raw in [
            "",
            "   ",
            "To be filled by O.E.M.",
            "Default string",
            "System Serial Number",
            "Chassis Serial Number",
            "Not Specified",
            "Not Applicable",
            "N/A",
            "None",
            "OEM",
            "Invalid",
            "0123456789",
            "123456789",
            "0",
            "0000",
            "00000000",
        ] {
            assert_eq!(real_serial(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn real_serial_is_case_insensitive() {
        assert_eq!(real_serial("TO BE FILLED BY O.E.M."), None);
        assert_eq!(real_serial("default STRING"), None);
        assert_eq!(real_serial("n/a"), None);
    }

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn os_support_by_edition() {
        let c = Config::default_embedded().os_support;
        let today = d("2026-11-27");
        // 24H2: Home/Pro は終了、Enterprise はサポート中
        assert_eq!(os_supported(&c, 26100, false, today), Some(false));
        assert_eq!(os_supported(&c, 26100, true, today), Some(true));
        assert_eq!(os_supported(&c, 26200, false, today), Some(true));
        // 23H2 Enterprise も 2026-11-10 で終了
        assert_eq!(os_supported(&c, 22631, true, today), Some(false));
        // 未登録の新しいビルド
        assert_eq!(os_supported(&c, 29000, false, today), Some(true));
        // 未登録の古いビルド
        assert_eq!(os_supported(&c, 22000, true, today), Some(false));
    }

    #[test]
    fn edition_by_sku() {
        // SKU が既知のときは Caption を見ない
        assert!(!is_enterprise_edition(Some(48), "Microsoft Windows 11 Pro"));
        assert!(!is_enterprise_edition(
            Some(48),
            "Microsoft Windows 11 Enterprise"
        ));
        assert!(!is_enterprise_edition(
            Some(164),
            "Microsoft Windows 11 Pro Education"
        ));
        assert!(!is_enterprise_edition(
            Some(165),
            "Microsoft Windows 11 Pro Education N"
        ));
        assert!(!is_enterprise_edition(
            Some(161),
            "Microsoft Windows 11 Pro for Workstations"
        ));
        assert!(is_enterprise_edition(
            Some(121),
            "Microsoft Windows 11 Education"
        ));
        assert!(is_enterprise_edition(Some(121), ""));
        assert!(is_enterprise_edition(
            Some(4),
            "Microsoft Windows 11 Enterprise"
        ));
        assert!(is_enterprise_edition(Some(4), "Microsoft Windows 11 Pro"));
        // Enterprise 系の追加 SKU
        assert!(is_enterprise_edition(
            Some(188),
            "Microsoft Windows 11 IoT Enterprise"
        ));
        assert!(is_enterprise_edition(
            Some(191),
            "Microsoft Windows 11 IoT Enterprise LTSC"
        ));
        assert!(is_enterprise_edition(
            Some(171),
            "Microsoft Windows 11 Enterprise G"
        ));
        assert!(is_enterprise_edition(
            Some(140),
            "Microsoft Windows 11 Enterprise"
        ));
        for s in [141, 172, 205, 206, 207] {
            assert!(is_enterprise_edition(Some(s), ""));
        }
        // Ultimate E（71）は対象外
        assert!(!is_enterprise_edition(Some(71), ""));
    }

    #[test]
    fn edition_unknown_sku_uses_caption() {
        // 未知の SKU は Caption で判定
        assert!(is_enterprise_edition(
            Some(9999),
            "Microsoft Windows 11 Enterprise"
        ));
        assert!(is_enterprise_edition(
            Some(9999),
            "Microsoft Windows 11 Education"
        ));
        assert!(!is_enterprise_edition(
            Some(9999),
            "Microsoft Windows 11 Pro Education"
        ));
        assert!(!is_enterprise_edition(
            Some(9999),
            "Microsoft Windows 11 Pro"
        ));
        // 既知の Home/Pro 系 SKU は Caption より優先
        assert!(!is_enterprise_edition(
            Some(164),
            "Microsoft Windows 11 Education"
        ));
        assert!(!is_enterprise_edition(
            Some(48),
            "Microsoft Windows 11 Enterprise"
        ));
        assert!(!is_enterprise_edition(
            Some(101),
            "Microsoft Windows 11 Enterprise"
        ));
    }

    #[test]
    fn edition_by_caption() {
        // SKU が取れないときは Caption で判定
        assert!(!is_enterprise_edition(None, "Microsoft Windows 11 Pro"));
        assert!(!is_enterprise_edition(None, "Microsoft Windows 11 Home"));
        assert!(!is_enterprise_edition(
            None,
            "Microsoft Windows 11 Pro Education"
        ));
        assert!(!is_enterprise_edition(
            None,
            "Microsoft Windows 11 Pro for Workstations"
        ));
        assert!(is_enterprise_edition(
            None,
            "Microsoft Windows 11 Education"
        ));
        assert!(is_enterprise_edition(
            None,
            "Microsoft Windows 11 Enterprise"
        ));
        assert!(is_enterprise_edition(
            None,
            "Microsoft Windows 11 ENTERPRISE"
        ));
        // SKU 0（未定義）は取れなかった扱い
        assert!(!is_enterprise_edition(
            Some(0),
            "Microsoft Windows 11 Pro Education"
        ));
        assert!(is_enterprise_edition(
            Some(0),
            "Microsoft Windows 11 Education"
        ));
        assert!(!is_enterprise_edition(None, ""));
    }

    #[test]
    fn pro_education_uses_consumer_end() {
        // 設定ファイルの終了日に依存しないよう、終了日を明示した設定で確認する
        let cfg = OsSupportConfig {
            macos: None,
            unknown_newer_build_is_supported: false,
            builds: vec![crate::config::OsBuild {
                build: 26100,
                version: "24H2".into(),
                consumer_end: d("2026-10-13"),
                enterprise_end: Some(d("2027-10-12")),
            }],
        };
        // 2 つの終了日の間: Home/Pro は終了、Enterprise/Education はサポート中
        let today = d("2027-01-01");
        let mut f = Facts {
            os_build: Some(26100),
            ..Default::default()
        };
        f.os_is_enterprise = is_enterprise_edition(Some(164), "Microsoft Windows 11 Pro Education");
        assert_eq!(f.to_values(&cfg, today)["os_supported"], Some(0.0));
        f.os_is_enterprise = is_enterprise_edition(None, "Microsoft Windows 11 Pro Education");
        assert_eq!(f.to_values(&cfg, today)["os_supported"], Some(0.0));
        f.os_is_enterprise = is_enterprise_edition(Some(121), "Microsoft Windows 11 Education");
        assert_eq!(f.to_values(&cfg, today)["os_supported"], Some(1.0));
    }

    #[test]
    fn os_support_26h1_enterprise_end() {
        let c = Config::default_embedded().os_support;
        // 26H1 Enterprise/Education は 2029-03-13 までサポート
        assert_eq!(os_supported(&c, 28000, true, d("2028-03-15")), Some(true));
        assert_eq!(os_supported(&c, 28000, true, d("2029-03-13")), Some(true));
        assert_eq!(os_supported(&c, 28000, true, d("2029-03-14")), Some(false));
        // 26H1 Home/Pro は 2028-03-14 まで
        assert_eq!(os_supported(&c, 28000, false, d("2028-03-14")), Some(true));
        assert_eq!(os_supported(&c, 28000, false, d("2028-03-15")), Some(false));
    }

    #[test]
    fn os_support_26h2() {
        // 内蔵設定に 26H2（ビルド 26300）が登録されていること
        let c = Config::default_embedded().os_support;
        // 一般提供直後はサポート中
        assert_eq!(os_supported(&c, 26300, false, d("2026-12-02")), Some(true));
        assert_eq!(os_supported(&c, 26300, true, d("2026-12-02")), Some(true));
        // Home/Pro: 2028-10-10 まで
        assert_eq!(os_supported(&c, 26300, false, d("2028-10-10")), Some(true));
        assert_eq!(os_supported(&c, 26300, false, d("2028-10-11")), Some(false));
        // Enterprise/Education: 2029-10-09 まで
        assert_eq!(os_supported(&c, 26300, true, d("2029-10-09")), Some(true));
        assert_eq!(os_supported(&c, 26300, true, d("2029-10-10")), Some(false));
    }

    #[test]
    fn installed_on_formats() {
        assert_eq!(parse_installed_on("11/12/2026"), Some(d("2026-11-12")));
        assert_eq!(parse_installed_on("2026/11/12"), Some(d("2026-11-12")));
        assert_eq!(parse_installed_on("20261112"), Some(d("2026-11-12")));
        assert_eq!(parse_installed_on(""), None);
        // 2021-01-01 00:00:00 UTC の FILETIME
        assert_eq!(
            parse_installed_on("01d6dfd8d6d6c000"),
            Some(d("2021-01-01"))
        );
    }

    #[test]
    fn values_from_facts() {
        let cfg = Config::default_embedded();
        let mut f = Facts {
            disks: vec![
                DiskInfo {
                    health_status: Some(0),
                    wear: Some(12.0),
                    power_on_hours: Some(8000.0),
                    read_errors_uncorrected: Some(0.0),
                    ..Default::default()
                },
                DiskInfo {
                    health_status: Some(1),
                    wear: Some(30.0),
                    power_on_hours: Some(100.0),
                    write_errors_uncorrected: Some(2.0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        f.battery = BatteryInfo {
            present: true,
            design_mwh: Some(50000.0),
            full_charge_mwh: Some(42000.0),
            ..Default::default()
        };
        f.system_free_gb = Some(50.0);
        f.system_size_gb = Some(250.0);
        f.boot_times_sec = vec![40.0, 90.0, 50.0];
        f.last_patch_date = Some(d("2026-11-12"));
        f.os_build = Some(26200);
        f.events.insert("bsod".into(), Some(1));
        f.events.insert("cpu_throttle".into(), None);
        let v = f.to_values(&cfg.os_support, d("2026-11-27"));
        assert_eq!(v["disk_health"], Some(1.0));
        assert_eq!(v["disk_wear"], Some(30.0));
        assert_eq!(v["disk_uncorrected_errors"], Some(2.0));
        assert_eq!(v["power_on_hours"], Some(8000.0));
        assert_eq!(v["battery_health"], Some(84.0));
        assert_eq!(v["system_free_pct"], Some(20.0));
        assert_eq!(v["boot_time_sec"], Some(50.0));
        assert_eq!(v["days_since_patch"], Some(15.0));
        assert_eq!(v["os_supported"], Some(1.0));
        assert_eq!(v["bsod"], Some(1.0));
        assert_eq!(v["cpu_throttle"], None);
        assert_eq!(v["stability_index"], None);
    }

    #[test]
    fn no_battery_is_excluded() {
        let cfg = Config::default_embedded();
        let f = Facts::default();
        let v = f.to_values(&cfg.os_support, d("2026-11-27"));
        assert_eq!(v["battery_health"], None);
    }

    #[test]
    fn battery_uses_max_capacity_pct_first() {
        let cfg = Config::default_embedded();
        let f = Facts {
            battery: BatteryInfo {
                present: true,
                max_capacity_pct: Some(77.04),
                design_mwh: Some(50000.0),
                full_charge_mwh: Some(42000.0),
                ..Default::default()
            },
            ..Default::default()
        };
        let v = f.to_values(&cfg.os_support, d("2026-11-27"));
        assert_eq!(v["battery_health"], Some(77.0));
    }

    #[test]
    fn macos_support_by_major() {
        let cfg = Config::default_embedded();
        let f = |major| Facts {
            macos_major: major,
            ..Default::default()
        };
        let t = d("2026-12-04");
        assert_eq!(
            f(Some(27)).to_values(&cfg.os_support, t)["os_supported"],
            Some(1.0)
        );
        assert_eq!(
            f(Some(15)).to_values(&cfg.os_support, t)["os_supported"],
            Some(1.0)
        );
        assert_eq!(
            f(Some(14)).to_values(&cfg.os_support, t)["os_supported"],
            Some(0.0)
        );
        assert_eq!(f(None).to_values(&cfg.os_support, t)["os_supported"], None);
        // macos の設定がなければ判定しない
        let mut no_mac = cfg.os_support.clone();
        no_mac.macos = None;
        assert_eq!(f(Some(27)).to_values(&no_mac, t)["os_supported"], None);
    }

    #[test]
    fn mac_event_counts_become_values() {
        let cfg = Config::default_embedded();
        let mut f = Facts::default();
        f.events.insert("kernel_panic".into(), Some(2));
        f.events.insert("jetsam_events".into(), Some(0));
        let v = f.to_values(&cfg.os_support, d("2026-11-27"));
        assert_eq!(v["kernel_panic"], Some(2.0));
        assert_eq!(v["jetsam_events"], Some(0.0));
    }
}
