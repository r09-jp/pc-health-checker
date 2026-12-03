//! 結果の表示とファイル出力

use crate::config::Config;
use crate::facts::Facts;
use crate::scoring::Evaluation;
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// 全角文字を幅 2 として数える
pub fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0x1100..=0x115F).contains(&u)
                || (0x2E80..=0xA4CF).contains(&u)
                || (0xAC00..=0xD7A3).contains(&u)
                || (0xF900..=0xFAFF).contains(&u)
                || (0xFE30..=0xFE4F).contains(&u)
                || (0xFF00..=0xFF60).contains(&u)
                || (0xFFE0..=0xFFE6).contains(&u)
            {
                2
            } else {
                1
            }
        })
        .sum()
}

fn pad(s: &str, width: usize) -> String {
    let w = display_width(s);
    if w >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - w))
    }
}

fn fmt_score(s: Option<f64>) -> String {
    s.map_or("-".to_string(), |v| format!("{v:.1}"))
}

pub fn render_console(cfg: &Config, f: &Facts, e: &Evaluation) -> String {
    let line = "=".repeat(64);
    let thin = "-".repeat(64);
    let mut o = String::new();
    let _ = writeln!(o, "{line}");
    let _ = writeln!(o, " PC 状態評価  pc-health v{}", f.tool_version);
    let _ = writeln!(o, "{line}");
    let _ = writeln!(o, " 端末名   : {}", f.hostname);
    let _ = writeln!(
        o,
        " 機種     : {} {}",
        f.manufacturer.as_deref().unwrap_or("-"),
        f.model.as_deref().unwrap_or("-")
    );
    let _ = writeln!(o, " シリアル : {}", f.serial.as_deref().unwrap_or("-"));
    let mac = f.platform == "macos";
    if mac {
        let _ = writeln!(o, " OS       : {}", f.os_caption.as_deref().unwrap_or("-"));
    } else {
        let ver = f
            .os_build
            .and_then(|b| cfg.os_support.builds.iter().find(|x| x.build == b))
            .map(|x| format!(" {}", x.version))
            .unwrap_or_default();
        let _ = writeln!(
            o,
            " OS       : {} (ビルド {}{ver}){}",
            f.os_caption.as_deref().unwrap_or("-"),
            f.os_build.map_or("-".to_string(), |b| b.to_string()),
            if f.os_is_enterprise {
                " [Enterprise/Education]"
            } else {
                ""
            }
        );
    }
    let when: String = f
        .collected_at
        .replacen('T', " ", 1)
        .chars()
        .take(16)
        .collect();
    let _ = writeln!(
        o,
        " 実行日時 : {when}   集計期間: 直近 {} 日",
        f.period_days
    );
    let _ = writeln!(o, "{thin}");
    let _ = writeln!(o, " 総合評価 : {}  ({} 点)", e.rank, fmt_score(e.total));
    for c in &e.categories {
        let w = cfg.weights.get(&c.key).copied().unwrap_or(0.0);
        let _ = writeln!(
            o,
            "   {} {:>5} 点   (重み {}, 取得 {}/{} 項目)",
            pad(&c.label, 10),
            fmt_score(c.score),
            w,
            c.available,
            c.total
        );
    }
    if e.ko_reasons.is_empty() {
        let _ = writeln!(o, " KO 該当 : なし");
    } else {
        let _ = writeln!(o, " KO 該当 : あり（総合評価を D にしています）");
        for r in &e.ko_reasons {
            let _ = writeln!(o, "   X {r}");
        }
    }

    for c in &e.categories {
        let _ = writeln!(o, "{thin}");
        let _ = writeln!(o, " [{}]", c.label);
        for m in e.metrics.iter().filter(|m| m.category == c.key) {
            let mark = match m.score {
                None => " ",
                Some(s) if s >= 100.0 => " ",
                Some(s) if s > 40.0 => "*",
                _ => "!",
            };
            let mark = if m.ko { "X" } else { mark };
            let _ = writeln!(
                o,
                " {}{} {} {}",
                pad(mark, 2),
                pad(&m.label, 32),
                pad(&m.display, 14),
                m.score.map_or("-".to_string(), |s| format!("{s:>3.0}"))
            );
        }
    }

    // 補足情報
    let _ = writeln!(o, "{thin}");
    let _ = writeln!(o, " [補足]");
    for d in &f.disks {
        let _ = writeln!(
            o,
            "   ディスク: {} ({} / {} / {}GB) 温度 {}℃ 最高 {}℃",
            d.name,
            d.media_type,
            d.bus_type,
            d.size_gb.map_or("-".into(), |v| format!("{v:.0}")),
            d.temperature.map_or("-".into(), |v| format!("{v:.0}")),
            d.temperature_max.map_or("-".into(), |v| format!("{v:.0}")),
        );
    }
    if f.battery.present {
        let unit = if f.battery.capacity_unit.is_empty() {
            "mWh"
        } else {
            &f.battery.capacity_unit
        };
        let _ = writeln!(
            o,
            "   バッテリー: 設計 {} {unit} / 満充電 {} {unit} / サイクル {} （取得元: {}）",
            f.battery
                .design_mwh
                .map_or("-".into(), |v| format!("{v:.0}")),
            f.battery
                .full_charge_mwh
                .map_or("-".into(), |v| format!("{v:.0}")),
            f.battery
                .cycle_count
                .map_or("-".into(), |v| format!("{v:.0}")),
            if f.battery.source.is_empty() {
                "-"
            } else {
                &f.battery.source
            }
        );
    } else {
        let _ = writeln!(o, "   バッテリー: なし（評価から除外）");
    }
    if let Some(d) = f.last_patch_date {
        let _ = writeln!(
            o,
            "   {}: {} ({})",
            if mac {
                "最終アップデート"
            } else {
                "最終パッチ"
            },
            d,
            f.last_patch_kb.as_deref().unwrap_or("-")
        );
    }
    if let Some(n) = f.events.get("unexpected_stop_6008").copied().flatten() {
        let _ = writeln!(o, "   予期しない停止(6008): {n} 件（参考値・採点対象外）");
    }
    if let Some(d) = f.system_log_coverage_days {
        let _ = writeln!(o, "   システムログ保存期間: 約 {d:.0} 日分");
    }
    if !mac {
        let _ = writeln!(o, "   起動記録: {} 件", f.boot_times_sec.len());
    }

    if !f.warnings.is_empty() {
        let _ = writeln!(o, "{thin}");
        let _ = writeln!(o, " [注意]");
        for w in &f.warnings {
            let _ = writeln!(o, "   ・{w}");
        }
    }
    let _ = writeln!(o, "{line}");
    let _ = writeln!(
        o,
        " 記号: *=減点あり  !=40点以下  X=KO  （各指標は 100 点満点）"
    );
    o
}

#[derive(Serialize)]
struct JsonReport<'a> {
    config_source: &'a str,
    facts: &'a Facts,
    evaluation: &'a Evaluation,
}

pub fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_header(cfg: &Config) -> Vec<String> {
    let mut h: Vec<String> = [
        "実行日時",
        "端末名",
        "メーカー",
        "機種",
        "シリアル",
        "OS",
        "ビルド",
        "総合ランク",
        "総合スコア",
        "KO理由",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for cat in ["health", "comfort", "maintenance"] {
        if cfg.weights.contains_key(cat) {
            h.push(Config::category_label(cat).to_string());
        }
    }
    for cat in cfg
        .weights
        .keys()
        .filter(|k| !["health", "comfort", "maintenance"].contains(&k.as_str()))
    {
        h.push(cat.clone());
    }
    for m in &cfg.metrics {
        h.push(m.label.clone());
        h.push(format!("{}_点", m.label));
    }
    h.push("注意".into());
    h
}

fn csv_row(f: &Facts, e: &Evaluation) -> Vec<String> {
    let num =
        |v: Option<f64>| v.map_or(String::new(), |x| format!("{}", (x * 10.0).round() / 10.0));
    let mut r = vec![
        f.collected_at.clone(),
        f.hostname.clone(),
        f.manufacturer.clone().unwrap_or_default(),
        f.model.clone().unwrap_or_default(),
        f.serial.clone().unwrap_or_default(),
        f.os_caption.clone().unwrap_or_default(),
        f.os_build.map(|b| b.to_string()).unwrap_or_default(),
        e.rank.clone(),
        num(e.total),
        e.ko_reasons.join(" / "),
    ];
    for c in &e.categories {
        r.push(num(c.score));
    }
    for m in &e.metrics {
        r.push(num(m.value));
        r.push(num(m.score));
    }
    r.push(f.warnings.join(" / "));
    r
}

pub struct Written {
    pub json: PathBuf,
    pub csv: PathBuf,
}

pub fn write_files(
    dir: &Path,
    cfg: &Config,
    config_source: &str,
    f: &Facts,
    e: &Evaluation,
    today: chrono::NaiveDate,
) -> Result<Written, String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("出力フォルダ {} を作成できません: {err}", dir.display()))?;

    let json = serde_json::to_string_pretty(&JsonReport {
        config_source,
        facts: f,
        evaluation: e,
    })
    .map_err(|err| err.to_string())?;
    // シリアル番号が使えない場合は端末名で代用する
    let base = format!(
        "{}_{}",
        sanitize(f.serial.as_deref().unwrap_or(&f.hostname)),
        today.format("%Y%m%d")
    );
    let json_path = write_new_json(dir, &base, json.as_bytes())?;

    let header = csv_header(cfg)
        .iter()
        .map(|s| csv_escape(s))
        .collect::<Vec<_>>()
        .join(",");
    let row = csv_row(f, e)
        .iter()
        .map(|s| csv_escape(s))
        .collect::<Vec<_>>()
        .join(",");

    // Mac は指標が違うので別ファイルにする。
    // 既存ファイルと列構成が違う（設定を変えた）場合も別ファイルにする
    let csv_base = if f.platform == "macos" {
        "summary_mac"
    } else {
        "summary"
    };
    let mut n = 0;
    let csv_path = loop {
        let p = if n == 0 {
            dir.join(format!("{csv_base}.csv"))
        } else {
            dir.join(format!("{csv_base}_{n}.csv"))
        };
        match std::fs::read(&p) {
            Err(_) => break p,
            Ok(bytes) => {
                let text = String::from_utf8_lossy(
                    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes),
                )
                .into_owned();
                if text.lines().next() == Some(header.as_str()) {
                    break p;
                }
            }
        }
        n += 1;
    };

    let is_new = !csv_path.exists();
    let mut buf = Vec::new();
    if is_new {
        buf.extend_from_slice(&[0xEF, 0xBB, 0xBF]); // Excel で文字化けしないよう BOM を付ける
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(b"\r\n");
    }
    buf.extend_from_slice(row.as_bytes());
    buf.extend_from_slice(b"\r\n");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&csv_path)
        .map_err(|err| format!("{} を開けません: {err}", csv_path.display()))?;
    file.write_all(&buf)
        .map_err(|err| format!("{} に書き込めません: {err}", csv_path.display()))?;

    Ok(Written {
        json: json_path,
        csv: csv_path,
    })
}

/// `<base>.json` を新規作成して書き込む。既にあれば `<base>_2.json`、`_3`… と進める（上書きしない）
fn write_new_json(dir: &Path, base: &str, data: &[u8]) -> Result<PathBuf, String> {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{base}.json")
        } else {
            format!("{base}_{n}.json")
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(data)
                    .map_err(|err| format!("{} に書き込めません: {err}", path.display()))?;
                return Ok(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(err) => return Err(format!("{} を開けません: {err}", path.display())),
        }
    }
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::evaluate;

    #[test]
    fn width_counts_cjk_as_two() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("健全性"), 6);
        assert_eq!(pad("健全", 6), "健全  ");
    }

    #[test]
    fn csv_escaping() {
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("x\"y"), "\"x\"\"y\"");
        assert_eq!(csv_escape("plain"), "plain");
    }

    #[test]
    fn header_and_row_have_same_length() {
        let cfg = Config::default_embedded();
        let f = Facts::default();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let e = evaluate(&cfg, &f.to_values(&cfg.os_support, today));
        assert_eq!(csv_header(&cfg).len(), csv_row(&f, &e).len());
        let text = render_console(&cfg, &f, &e);
        assert!(text.contains("総合評価"));
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pc_health_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn json_name(w: &Written) -> String {
        w.json.file_name().unwrap().to_string_lossy().into_owned()
    }

    fn write_with(dir: &Path, f: &Facts, today: chrono::NaiveDate) -> Written {
        let cfg = Config::default_embedded();
        let e = evaluate(&cfg, &f.to_values(&cfg.os_support, today));
        write_files(dir, &cfg, "embedded", f, &e, today).unwrap()
    }

    #[test]
    fn json_name_uses_serial_and_date_with_same_day_suffix() {
        let dir = temp_dir("serial_name");
        let mut f = Facts {
            hostname: "TEST-PC".into(),
            serial: Some("PF3ABCDE".into()),
            ..Default::default()
        };
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let w1 = write_with(&dir, &f, day);
        assert_eq!(json_name(&w1), "PF3ABCDE_20261203.json");
        let first = std::fs::read(&w1.json).unwrap();
        f.hostname = "RENAMED".into();
        let w2 = write_with(&dir, &f, day);
        let w3 = write_with(&dir, &f, day);
        assert_eq!(json_name(&w2), "PF3ABCDE_20261203_2.json");
        assert_eq!(json_name(&w3), "PF3ABCDE_20261203_3.json");
        assert_eq!(std::fs::read(&w1.json).unwrap(), first);
        let next_day = chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        assert_eq!(
            json_name(&write_with(&dir, &f, next_day)),
            "PF3ABCDE_20261204.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_name_falls_back_to_hostname() {
        let dir = temp_dir("hostname_name");
        let f = Facts {
            hostname: "TEST-PC".into(),
            ..Default::default()
        };
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        assert_eq!(
            json_name(&write_with(&dir, &f, day)),
            "TEST-PC_20261203.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_name_sanitizes_serial() {
        let dir = temp_dir("sanitize_name");
        let f = Facts {
            hostname: "TEST-PC".into(),
            serial: Some("AB/12 34".into()),
            ..Default::default()
        };
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        assert_eq!(
            json_name(&write_with(&dir, &f, day)),
            "AB_12_34_20261203.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mac_results_go_to_separate_csv() {
        let dir = temp_dir("mac_csv");
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let win = Facts {
            hostname: "WIN".into(),
            platform: "windows".into(),
            ..Default::default()
        };
        let mac = Facts {
            hostname: "MAC".into(),
            platform: "macos".into(),
            os_caption: Some("macOS 15.7 (24G100)".into()),
            ..Default::default()
        };
        let cfg = Config::default_embedded().for_platform("macos");
        let e = evaluate(&cfg, &mac.to_values(&cfg.os_support, day));
        let w = write_files(&dir, &cfg, "embedded", &mac, &e, day).unwrap();
        assert_eq!(w.csv.file_name().unwrap(), "summary_mac.csv");
        assert_eq!(csv_header(&cfg).len(), csv_row(&mac, &e).len());
        let text = render_console(&cfg, &mac, &e);
        assert!(text.contains("macOS 15.7 (24G100)"));
        assert!(text.contains("カーネルパニック"));
        assert!(!text.contains("BSOD"));
        assert_eq!(
            write_with(&dir, &win, day).csv.file_name().unwrap(),
            "summary.csv"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_files_and_appends() {
        let cfg = Config::default_embedded();
        let mut f = Facts::default();
        f.hostname = "TEST-PC".into();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let e = evaluate(&cfg, &f.to_values(&cfg.os_support, today));
        let dir = temp_dir("writes_files_and_appends");
        let w1 = write_files(&dir, &cfg, "embedded", &f, &e, today).unwrap();
        let w2 = write_files(&dir, &cfg, "embedded", &f, &e, today).unwrap();
        assert_eq!(w1.csv, w2.csv);
        let text = std::fs::read_to_string(&w1.csv).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(w1.json.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod sample {
    use super::*;
    use crate::facts::{BatteryInfo, DiskInfo};
    use crate::scoring::evaluate;

    /// `cargo test sample_render -- --nocapture` で表示例を確認できる
    #[test]
    fn sample_render() {
        let cfg = Config::default_embedded();
        let mut f = Facts {
            tool_version: "0.1.0".into(),
            collected_at: "2026-11-27T12:00:00+09:00".into(),
            hostname: "PC-0001".into(),
            manufacturer: Some("LENOVO".into()),
            model: Some("21AH00ABJP".into()),
            serial: Some("PF3ABCDE".into()),
            os_caption: Some("Microsoft Windows 11 Pro".into()),
            os_build: Some(26200),
            period_days: 30,
            memory_gb: Some(16.0),
            system_free_gb: Some(40.0),
            system_size_gb: Some(237.0),
            stability_index: Some(6.8),
            boot_times_sec: vec![42.0, 55.0, 61.0],
            last_patch_date: chrono::NaiveDate::from_ymd_opt(2026, 11, 12),
            last_patch_kb: Some("KB5070000".into()),
            system_log_coverage_days: Some(22.0),
            ..Default::default()
        };
        f.disks.push(DiskInfo {
            name: "SAMSUNG MZVL2256HCHQ".into(),
            media_type: "SSD".into(),
            bus_type: "NVMe".into(),
            size_gb: Some(238.0),
            health_status: Some(0),
            wear: Some(23.0),
            temperature: Some(38.0),
            temperature_max: Some(71.0),
            read_errors_uncorrected: Some(0.0),
            write_errors_uncorrected: Some(0.0),
            power_on_hours: Some(12650.0),
            ..Default::default()
        });
        f.battery = BatteryInfo {
            present: true,
            design_mwh: Some(57000.0),
            full_charge_mwh: Some(41500.0),
            cycle_count: Some(412.0),
            source: "WMI".into(),
            ..Default::default()
        };
        for (k, n) in [
            ("disk_events", 0),
            ("bsod", 0),
            ("unexpected_shutdown", 2),
            ("unexpected_stop_6008", 2),
            ("whea_corrected", 0),
            ("whea_fatal", 0),
            ("ntfs_corruption", 0),
            ("gpu_recovery", 1),
            ("cpu_throttle", 14),
            ("memory_exhaustion", 0),
            ("wu_failures", 0),
        ] {
            f.events.insert(k.into(), Some(n));
        }
        f.warnings.push("システムログには直近 22 日分しか残っていません（集計期間 30 日）。件数が少なめに出ている可能性があります".into());
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let e = evaluate(&cfg, &f.to_values(&cfg.os_support, today));
        println!("{}", render_console(&cfg, &f, &e));
    }
}
