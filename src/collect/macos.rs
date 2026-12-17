//! macOS からの情報収集
//!
//! コマンドを実行する部分は macOS 専用。
//! 出力を読み取る `parse_*` と集計は純粋な関数にして、どの OS でもテストできるようにしている

#[cfg(target_os = "macos")]
use crate::facts::Facts;
use crate::facts::{BatteryInfo, DiskInfo, real_serial};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

// ------------------------------------------------------------------
// 出力の読み取り（純粋関数）
// ------------------------------------------------------------------

/// system_profiler の機種情報
#[derive(Debug, PartialEq)]
pub struct Hardware {
    pub serial: Option<String>,
    pub model: Option<String>,
}

pub fn parse_hardware(root: &Value) -> Option<Hardware> {
    let hw = root.get("SPHardwareDataType")?.get(0)?;
    let text = |key: &str| hw.get(key).and_then(Value::as_str).map(str::to_string);
    let model = match (text("machine_name"), text("machine_model")) {
        (Some(n), Some(m)) => Some(format!("{n} ({m})")),
        (n, m) => n.or(m),
    };
    Some(Hardware {
        serial: text("serial_number").and_then(|s| real_serial(&s)),
        model,
    })
}

/// 「77%」のような文字列から数値を取り出す
fn parse_percent(s: &str) -> Option<f64> {
    s.trim().trim_end_matches('%').trim().parse().ok()
}

/// バッテリー情報。`sppower_battery_health_info` を持つ項目がなければ、バッテリーなし
pub fn parse_battery(root: &Value) -> BatteryInfo {
    let health = root
        .get("SPPowerDataType")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find_map(|i| i.get("sppower_battery_health_info"))
        });
    let Some(h) = health else {
        return BatteryInfo::default();
    };
    BatteryInfo {
        present: true,
        max_capacity_pct: h
            .get("sppower_battery_health_maximum_capacity")
            .and_then(Value::as_str)
            .and_then(parse_percent),
        cycle_count: h.get("sppower_battery_cycle_count").and_then(Value::as_f64),
        condition: h
            .get("sppower_battery_health")
            .and_then(Value::as_str)
            .map(str::to_string),
        source: "system_profiler".into(),
        ..Default::default()
    }
}

/// 内蔵ディスク（NVMe と SATA）。USB メモリなど取り外せるものは除く
pub fn parse_disks(root: &Value) -> Vec<DiskInfo> {
    let mut disks = Vec::new();
    for (section, bus) in [("SPNVMeDataType", "NVMe"), ("SPSerialATADataType", "SATA")] {
        let controllers = root.get(section).and_then(Value::as_array);
        for item in controllers
            .into_iter()
            .flatten()
            .filter_map(|c| c.get("_items").and_then(Value::as_array))
            .flatten()
        {
            let yes = |key: &str| item.get(key).and_then(Value::as_str) == Some("yes");
            if yes("removable_media") || yes("detachable_drive") {
                continue;
            }
            disks.push(DiskInfo {
                name: item
                    .get("_name")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_string(),
                media_type: "SSD".into(),
                bus_type: bus.into(),
                size_gb: item
                    .get("size_in_bytes")
                    .and_then(Value::as_f64)
                    .map(|b| round1(b / 1e9)),
                health_status: match item.get("smart_status").and_then(Value::as_str) {
                    Some("Verified") => Some(0),
                    Some("Failing") => Some(2),
                    _ => None,
                },
                ..Default::default()
            });
        }
    }
    disks
}

/// `sw_vers -productVersion`（例: 27.2.1）からメジャー版を取り出す
pub fn parse_major(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}

pub fn os_caption(version: &str, build: Option<&str>) -> String {
    match build {
        Some(b) => format!("macOS {} ({})", version.trim(), b.trim()),
        None => format!("macOS {}", version.trim()),
    }
}

/// `sysctl -n hw.memsize`（バイト）を GB にする
pub fn parse_memsize(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().map(|b| round1(b / GB))
}

/// ボリュームの容量と空き（GB）
#[derive(Debug, PartialEq)]
pub struct DiskSpace {
    pub size_gb: f64,
    pub free_gb: f64,
}

/// `df -kP /` から容量と空きを取り出す
pub fn parse_df(s: &str) -> Option<DiskSpace> {
    let mut cols = s.lines().nth(1)?.split_whitespace();
    let blocks: f64 = cols.nth(1)?.parse().ok()?;
    let avail: f64 = cols.nth(1)?.parse().ok()?;
    Some(DiskSpace {
        size_gb: round1(blocks * 1024.0 / GB),
        free_gb: round1(avail * 1024.0 / GB),
    })
}

/// InstallHistory.plist（XML 形式）から、最後の macOS 本体の更新を探す。
/// XProtect などのデータ更新も processName が softwareupdated で記録されるので、
/// displayName に macOS を含むものだけを数える
pub fn parse_install_history(xml: &str) -> Result<Option<(DateTime<Utc>, String)>, String> {
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(xml, opt).map_err(|e| e.to_string())?;
    let mut latest: Option<(DateTime<Utc>, String)> = None;
    for dict in doc
        .descendants()
        .filter(|n| n.has_tag_name("dict") && n.parent().is_some_and(|p| p.has_tag_name("array")))
    {
        let (mut date, mut name, mut process) = (None, None, None);
        let mut key = "";
        for n in dict.children().filter(|n| n.is_element()) {
            if n.has_tag_name("key") {
                key = n.text().unwrap_or("");
                continue;
            }
            let text = n.text().unwrap_or("");
            match key {
                "date" => date = DateTime::parse_from_rfc3339(text).ok(),
                "displayName" => name = Some(text),
                "processName" => process = Some(text),
                _ => {}
            }
        }
        let (Some(date), Some(name), Some(process)) = (date, name, process) else {
            continue;
        };
        if process != "softwareupdated" || !name.contains("macOS") {
            continue;
        }
        let date = date.with_timezone(&Utc);
        if latest.as_ref().is_none_or(|(d, _)| date > *d) {
            latest = Some((date, name.to_string()));
        }
    }
    Ok(latest)
}

/// 診断レポートのファイル 1 つ
pub struct ReportFile {
    pub name: String,
    pub modified: DateTime<Utc>,
}

/// 期間内の診断レポートの件数
#[derive(Debug, PartialEq)]
pub struct ReportCounts {
    pub kernel_panic: u64,
    pub jetsam: u64,
}

/// 診断レポートのファイルから、期間内の件数を数える。
/// Apple Silicon では 1 回のパニックで panic-base-<日時>.panic と panic-full-<日時>.panic の
/// 2 つが残ることがあるので、日時の部分が同じものは 1 件として数える
pub fn count_reports(files: &[ReportFile], now: DateTime<Utc>, period_days: u32) -> ReportCounts {
    let since = now - Duration::days(period_days as i64);
    let mut panics = std::collections::BTreeSet::new();
    let mut jetsam = 0;
    for name in files
        .iter()
        .filter(|f| f.modified >= since)
        .map(|f| f.name.as_str())
    {
        if name.ends_with(".panic") {
            let key = ["panic-base-", "panic-full-"]
                .iter()
                .find_map(|p| name.strip_prefix(p))
                .unwrap_or(name);
            panics.insert(key);
        } else if name.starts_with("JetsamEvent-") && name.ends_with(".ips") {
            jetsam += 1;
        }
    }
    ReportCounts {
        kernel_panic: panics.len() as u64,
        jetsam,
    }
}

// ------------------------------------------------------------------
// コマンドの実行（macOS 専用の部分）
// ------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program} を実行できません: {e}"))?;
    if !out.status.success() {
        return Err(format!("{program} が失敗しました（{}）", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 端末名。取れなければ `hostname -s`、それも駄目なら unknown
#[cfg(target_os = "macos")]
pub fn hostname() -> String {
    [
        ("scutil", &["--get", "ComputerName"][..]),
        ("hostname", &["-s"][..]),
    ]
    .iter()
    .find_map(|(p, a)| {
        run(p, a)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })
    .unwrap_or_else(|| "unknown".into())
}

#[cfg(target_os = "macos")]
pub fn is_root() -> bool {
    run("id", &["-u"]).is_ok_and(|s| s.trim() == "0")
}

/// 機種・シリアル・ディスク・バッテリー（system_profiler を 1 回だけ呼ぶ）
#[cfg(target_os = "macos")]
pub fn collect_hardware(f: &mut Facts) {
    let json = run(
        "system_profiler",
        &[
            "-json",
            "SPHardwareDataType",
            "SPPowerDataType",
            "SPNVMeDataType",
            "SPSerialATADataType",
        ],
    )
    .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
    let root = match json {
        Ok(v) => v,
        Err(e) => {
            f.warnings.push(format!(
                "機種・ディスク・バッテリーの情報を取得できませんでした: {e}"
            ));
            return;
        }
    };
    f.manufacturer = Some("Apple".into());
    match parse_hardware(&root) {
        Some(hw) => {
            f.serial = hw.serial;
            f.model = hw.model;
        }
        None => f
            .warnings
            .push("機種とシリアル番号を取得できませんでした".into()),
    }
    f.disks = parse_disks(&root);
    if f.disks.is_empty() {
        f.warnings
            .push("内蔵ディスクの情報を取得できませんでした".into());
    }
    f.battery = parse_battery(&root);
}

#[cfg(target_os = "macos")]
pub fn collect_os(f: &mut Facts) {
    match run("sw_vers", &["-productVersion"]) {
        Ok(v) => {
            let build = run("sw_vers", &["-buildVersion"]).ok();
            f.os_caption = Some(os_caption(&v, build.as_deref()));
            f.macos_major = parse_major(&v);
        }
        Err(e) => f
            .warnings
            .push(format!("macOS のバージョンを取得できませんでした: {e}")),
    }
}

#[cfg(target_os = "macos")]
pub fn collect_memory(f: &mut Facts) {
    match run("sysctl", &["-n", "hw.memsize"]) {
        Ok(s) => f.memory_gb = parse_memsize(&s),
        Err(e) => f
            .warnings
            .push(format!("メモリ容量を取得できませんでした: {e}")),
    }
}

#[cfg(target_os = "macos")]
pub fn collect_system_drive(f: &mut Facts) {
    match run("df", &["-kP", "/"]).ok().as_deref().and_then(parse_df) {
        Some(space) => {
            f.system_size_gb = Some(space.size_gb);
            f.system_free_gb = Some(space.free_gb);
        }
        None => f
            .warnings
            .push("システムドライブの空き容量を取得できませんでした".into()),
    }
}

/// 最終パッチ適用日（macOS 本体のソフトウェア・アップデート履歴）
#[cfg(target_os = "macos")]
pub fn collect_patch(f: &mut Facts) {
    let result = run(
        "plutil",
        &[
            "-convert",
            "xml1",
            "-o",
            "-",
            "/Library/Receipts/InstallHistory.plist",
        ],
    )
    .and_then(|xml| parse_install_history(&xml));
    match result {
        Ok(Some((date, name))) => {
            f.last_patch_date = Some(date.with_timezone(&chrono::Local).date_naive());
            f.last_patch_kb = Some(name);
        }
        Ok(None) => f
            .warnings
            .push("macOS のアップデート履歴が見つかりませんでした".into()),
        Err(e) => f
            .warnings
            .push(format!("アップデート履歴を読み取れませんでした: {e}")),
    }
}

/// 診断レポートからカーネルパニックと Jetsam イベントを数える
#[cfg(target_os = "macos")]
pub fn collect_reports(f: &mut Facts, period_days: u32) {
    const DIR: &str = "/Library/Logs/DiagnosticReports";
    let mut files = Vec::new();
    for dir in [DIR.to_string(), format!("{DIR}/Retired")] {
        match list_files(std::path::Path::new(&dir)) {
            Ok(mut v) => files.append(&mut v),
            Err(e) => {
                f.warnings.push(format!(
                    "診断レポート {dir} を読めませんでした: {e}（管理者アカウントで実行するか、sudo を付けて実行してください）"
                ));
                f.events.insert("kernel_panic".into(), None);
                f.events.insert("jetsam_events".into(), None);
                return;
            }
        }
    }
    let counts = count_reports(&files, Utc::now(), period_days);
    f.events
        .insert("kernel_panic".into(), Some(counts.kernel_panic));
    f.events.insert("jetsam_events".into(), Some(counts.jetsam));
}

/// フォルダ内のファイル。フォルダがなければ空
#[cfg(target_os = "macos")]
fn list_files(dir: &std::path::Path) -> std::io::Result<Vec<ReportFile>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(entries
        .flatten()
        .filter_map(|e| {
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some(ReportFile {
                name: e.file_name().to_string_lossy().into_owned(),
                modified: mtime.into(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn profiler() -> Value {
        json!({
            "SPHardwareDataType": [{
                "machine_model": "MacBookPro18,3",
                "machine_name": "MacBook Pro",
                "serial_number": "ABCDE12345"
            }],
            "SPNVMeDataType": [{
                "_items": [
                    {
                        "_name": "APPLE SSD AP0512R",
                        "detachable_drive": "no",
                        "removable_media": "no",
                        "size_in_bytes": 500277792768u64,
                        "smart_status": "Verified"
                    },
                    {
                        "_name": "USB SSD",
                        "detachable_drive": "yes",
                        "removable_media": "no",
                        "size_in_bytes": 1000204886016u64,
                        "smart_status": "Verified"
                    }
                ],
                "_name": "Apple SSD Controller"
            }],
            "SPSerialATADataType": [{
                "_items": [{
                    "_name": "Samsung SSD 860",
                    "removable_media": "no",
                    "size_in_bytes": 250059350016u64,
                    "smart_status": "Failing"
                }]
            }],
            "SPPowerDataType": [
                {
                    "_name": "spbattery_information",
                    "sppower_battery_health_info": {
                        "sppower_battery_cycle_count": 1146,
                        "sppower_battery_health": "Check Battery",
                        "sppower_battery_health_maximum_capacity": "77%"
                    }
                },
                { "_name": "sppower_information" }
            ]
        })
    }

    #[test]
    fn hardware_model_and_serial() {
        let hw = parse_hardware(&profiler()).unwrap();
        assert_eq!(hw.serial.as_deref(), Some("ABCDE12345"));
        assert_eq!(hw.model.as_deref(), Some("MacBook Pro (MacBookPro18,3)"));
        assert_eq!(parse_hardware(&json!({})), None);
    }

    #[test]
    fn battery_max_capacity_and_condition() {
        let b = parse_battery(&profiler());
        assert!(b.present);
        assert_eq!(b.max_capacity_pct, Some(77.0));
        assert_eq!(b.cycle_count, Some(1146.0));
        assert_eq!(b.condition.as_deref(), Some("Check Battery"));
        assert_eq!(b.source, "system_profiler");
    }

    #[test]
    fn desktop_mac_has_no_battery() {
        let root = json!({ "SPPowerDataType": [{ "_name": "sppower_information" }] });
        assert!(!parse_battery(&root).present);
        assert!(!parse_battery(&json!({})).present);
    }

    #[test]
    fn disks_skip_removable_and_map_smart_status() {
        let d = parse_disks(&profiler());
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].name, "APPLE SSD AP0512R");
        assert_eq!(d[0].bus_type, "NVMe");
        assert_eq!(d[0].media_type, "SSD");
        assert_eq!(d[0].size_gb, Some(500.3));
        assert_eq!(d[0].health_status, Some(0));
        assert_eq!(d[1].bus_type, "SATA");
        assert_eq!(d[1].health_status, Some(2));
    }

    #[test]
    fn unknown_smart_status_is_none() {
        let root = json!({ "SPNVMeDataType": [{ "_items": [
            { "_name": "x", "smart_status": "Not Supported" }
        ]}]});
        assert_eq!(parse_disks(&root)[0].health_status, None);
    }

    #[test]
    fn version_and_caption() {
        assert_eq!(parse_major("27.2.1\n"), Some(27));
        assert_eq!(parse_major("15"), Some(15));
        assert_eq!(parse_major("abc"), None);
        assert_eq!(
            os_caption("27.2.1\n", Some("26B131\n")),
            "macOS 27.2.1 (26B131)"
        );
        assert_eq!(os_caption("27.2.1", None), "macOS 27.2.1");
    }

    #[test]
    fn memory_in_gib() {
        assert_eq!(parse_memsize("17179869184\n"), Some(16.0));
        assert_eq!(parse_memsize("x"), None);
    }

    #[test]
    fn df_output() {
        let out = "Filesystem     1024-blocks      Used Available Capacity  Mounted on\n\
                   /dev/disk3s1s1   482797652  13434668 300831796     5%    /\n";
        assert_eq!(
            parse_df(out),
            Some(DiskSpace {
                size_gb: 460.4,
                free_gb: 286.9
            })
        );
        assert_eq!(parse_df("Filesystem\n"), None);
    }

    const HISTORY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
	<dict>
		<key>date</key>
		<date>2026-02-07T01:52:36Z</date>
		<key>displayName</key>
		<string>macOS 26.2</string>
		<key>displayVersion</key>
		<string>26.2</string>
		<key>processName</key>
		<string>softwareupdated</string>
	</dict>
	<dict>
		<key>date</key>
		<date>2026-11-13T16:14:24Z</date>
		<key>displayName</key>
		<string>macOS 26.1</string>
		<key>displayVersion</key>
		<string>26.1</string>
		<key>processName</key>
		<string>softwareupdated</string>
	</dict>
	<dict>
		<key>contentType</key>
		<string>config-data</string>
		<key>date</key>
		<date>2026-12-02T02:08:13Z</date>
		<key>displayName</key>
		<string>XProtectPlistConfigData</string>
		<key>displayVersion</key>
		<string>5327</string>
		<key>packageIdentifiers</key>
		<array>
			<string>com.apple.pkg.XProtectPlistConfigData_10_15.16U4410</string>
		</array>
		<key>processName</key>
		<string>softwareupdated</string>
	</dict>
	<dict>
		<key>date</key>
		<date>2026-12-03T00:00:00Z</date>
		<key>displayName</key>
		<string>macOS Tahoe の手動インストール</string>
		<key>processName</key>
		<string>installer</string>
	</dict>
</array>
</plist>"#;

    #[test]
    fn install_history_takes_latest_macos_update_only() {
        let (date, name) = parse_install_history(HISTORY).unwrap().unwrap();
        assert_eq!(date, t("2026-11-13T16:14:24Z"));
        assert_eq!(name, "macOS 26.1");
    }

    #[test]
    fn install_history_without_macos_update() {
        let xml = r#"<?xml version="1.0"?><plist version="1.0"><array></array></plist>"#;
        assert_eq!(parse_install_history(xml), Ok(None));
        assert!(parse_install_history("<plist>").is_err());
    }

    #[test]
    fn report_counts_within_period() {
        let now = t("2026-12-04T00:00:00Z");
        let f = |n: &str, ts: &str| ReportFile {
            name: n.to_string(),
            modified: t(ts),
        };
        let files = vec![
            f("Kernel_2026-12-01-101010.panic", "2026-12-01T10:10:10Z"),
            f("Kernel_2026-11-20-101010.panic", "2026-11-20T10:10:10Z"),
            // 同じパニックの base と full は 1 件
            f("panic-base-2026-11-25-101010.panic", "2026-11-25T10:10:10Z"),
            f("panic-full-2026-11-25-101010.panic", "2026-11-25T10:10:10Z"),
            // 期間（30 日）より前
            f("Kernel_2026-10-01-101010.panic", "2026-10-01T10:10:10Z"),
            f("JetsamEvent-2026-11-30-082706.ips", "2026-11-30T08:27:06Z"),
            f("JetsamEvent-2026-09-30-082706.ips", "2026-09-30T08:27:06Z"),
            // 数えないもの
            f("Chrome_2026-12-01-101010.diag", "2026-12-01T10:10:10Z"),
            f("JetsamEvent-2026-12-01-101010.diag", "2026-12-01T10:10:10Z"),
            f("Safari_2026-12-01.ips", "2026-12-01T10:10:10Z"),
        ];
        let counts = |files: &[ReportFile]| {
            let c = count_reports(files, now, 30);
            (c.kernel_panic, c.jetsam)
        };
        assert_eq!(counts(&files), (3, 1));
        assert_eq!(counts(&[]), (0, 0));
    }
}
