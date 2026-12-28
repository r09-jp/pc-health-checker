//! 結果の表示とファイル出力

use crate::config::{CATEGORIES, Config, Grade, Os};
use crate::facts::Facts;
use crate::scoring::{Evaluation, grade_str};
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

/// 総合ランクの意味
fn rank_meaning(g: Option<Grade>) -> &'static str {
    match g {
        Some(Grade::A) => "良好",
        Some(Grade::B) => "軽い注意点あり",
        Some(Grade::C) => "劣化",
        Some(Grade::D) => "貸出不可",
        None => "判定できません",
    }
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
    let ver = f
        .os_build
        .and_then(|b| cfg.os_support.builds.iter().find(|x| x.build == b))
        .map(|x| format!(" {}", x.version))
        .unwrap_or_default();
    let enterprise = if f.os_is_enterprise {
        " [Enterprise/Education]"
    } else {
        ""
    };
    let build = f
        .os_build
        .map(|b| format!(" (ビルド {b}{ver})"))
        .unwrap_or_default();
    let _ = writeln!(
        o,
        " OS       : {}{build}{enterprise}",
        f.os_caption.as_deref().unwrap_or("-"),
    );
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
    let _ = writeln!(
        o,
        " 総合評価 : {}  （{}）",
        grade_str(e.rank),
        rank_meaning(e.rank)
    );
    for r in &e.reasons {
        let _ = writeln!(o, "   理由: {r}");
    }
    for c in &e.categories {
        let _ = writeln!(
            o,
            "   {} {}   (取得 {}/{} 項目)",
            pad(&c.label, 10),
            grade_str(c.grade),
            c.available,
            c.total
        );
    }

    if !e.actions.is_empty() {
        let _ = writeln!(o, "{thin}");
        let _ = writeln!(o, " [貸出前の対応事項]");
        for action in &e.actions {
            let _ = writeln!(o, "  - {action}");
        }
    }

    for c in &e.categories {
        let _ = writeln!(o, "{thin}");
        let _ = writeln!(o, " [{}]", c.label);
        for m in e.metrics.iter().filter(|m| m.category == c.key) {
            let _ = writeln!(
                o,
                "  {} {} {}{}",
                grade_str(m.grade),
                pad(&m.label, 32),
                m.display,
                if m.affects_overall {
                    ""
                } else {
                    "（参考・総合評価の対象外）"
                }
            );
        }
    }

    // 補足情報
    let _ = writeln!(o, "{thin}");
    let _ = writeln!(o, " [補足]");
    for d in &f.disks {
        let temp = if f.os == Os::Windows {
            format!(
                " 温度 {}℃ 最高 {}℃",
                d.temperature.map_or("-".into(), |v| format!("{v:.0}")),
                d.temperature_max.map_or("-".into(), |v| format!("{v:.0}")),
            )
        } else {
            d.temperature
                .map_or_else(String::new, |v| format!(" 温度 {v:.0}℃"))
        };
        let _ = writeln!(
            o,
            "   ディスク: {} ({} / {} / {}GB){temp}",
            d.name,
            d.media_type,
            d.bus_type,
            d.size_gb.map_or("-".into(), |v| format!("{v:.0}")),
        );
    }
    if f.battery.present {
        let source = if f.battery.source.is_empty() {
            "-"
        } else {
            &f.battery.source
        };
        let n = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.0}"));
        if f.os == Os::Macos {
            let pct = f
                .battery
                .max_capacity_pct
                .map_or_else(|| "取得不可".into(), |v| format!("{v}%"));
            let _ = writeln!(
                o,
                "   バッテリー: 最大容量 {pct} / サイクル {} / 状態 {} （取得元: {source}）",
                n(f.battery.cycle_count),
                f.battery.condition.as_deref().unwrap_or("-"),
            );
        } else {
            let _ = writeln!(
                o,
                "   バッテリー: 設計 {} mWh / 満充電 {} mWh / サイクル {} （取得元: {source}）",
                n(f.battery.design_mwh),
                n(f.battery.full_charge_mwh),
                n(f.battery.cycle_count),
            );
        }
    } else {
        let _ = writeln!(o, "   バッテリー: なし（評価から除外）");
    }
    if let Some(d) = f.last_patch_date {
        let _ = writeln!(
            o,
            "   最終パッチ: {} ({})",
            d,
            f.last_patch_kb.as_deref().unwrap_or("-")
        );
    }
    // 以下は Windows のイベントログに関する項目
    if f.os == Os::Windows {
        if let Some(n) = f.events.get("unexpected_stop_6008").copied().flatten() {
            let _ = writeln!(o, "   予期しない停止(6008): {n} 件（参考値・採点対象外）");
        }
        if let Some(d) = f.system_log_coverage_days {
            let _ = writeln!(o, "   システムログ保存期間: 約 {d:.0} 日分");
        }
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
        " ランク: A=良好  B=軽い注意点  C=劣化  D=貸出不可  -=取得不可"
    );
    let _ = writeln!(
        o,
        "         総合は対象指標の最低ランク（B が {} 件以上なら C）",
        cfg.rank.b_count_for_c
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
        "ランクの理由",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (_, label) in CATEGORIES {
        h.push(label.to_string());
    }
    for m in &cfg.metrics {
        h.push(m.label.clone());
        h.push(format!("{}_ランク", m.label));
    }
    h.push("貸出前の対応事項".into());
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
        grade_str(e.rank).to_string(),
        e.reasons.join(" / "),
    ];
    for c in &e.categories {
        r.push(grade_str(c.grade).to_string());
    }
    for m in &e.metrics {
        r.push(num(m.value));
        r.push(grade_str(m.grade).to_string());
    }
    r.push(e.actions.join(" / "));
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

    // Excel 用に UTF-8 BOM と CRLF を付ける
    let csv = format!("\u{feff}{header}\r\n{row}\r\n");
    write_pair(dir, &base, json.as_bytes(), csv.as_bytes())
}

/// 両方を新規作成できる連番を使う。片方だけ残っている場合も上書きしない。
fn write_pair(dir: &Path, base: &str, json: &[u8], csv: &[u8]) -> Result<Written, String> {
    use std::fs::File;
    use std::io::ErrorKind;

    for n in 1u64.. {
        let stem = if n == 1 {
            base.to_owned()
        } else {
            format!("{base}_{n}")
        };
        let paths = Written {
            json: dir.join(format!("{stem}.json")),
            csv: dir.join(format!("{stem}.csv")),
        };
        let mut json_file = match File::create_new(&paths.json) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("{} を作成できません: {err}", paths.json.display())),
        };
        let mut csv_file = match File::create_new(&paths.csv) {
            Ok(file) => file,
            Err(err) => {
                drop(json_file);
                cleanup_after_csv_create_error(&paths, err)?;
                continue;
            }
        };
        let result = json_file
            .write_all(json)
            .map_err(|err| (&paths.json, err))
            .and_then(|_| csv_file.write_all(csv).map_err(|err| (&paths.csv, err)));
        if let Err((path, err)) = result {
            drop((json_file, csv_file));
            let message = format!("{} に書き込めません: {err}", path.display());
            return Err(cleanup_failed_pair(&paths, message));
        }
        return Ok(paths);
    }
    unreachable!()
}

/// 今回作成した JSON だけを削除し、CSV の名前が重複した場合のみ次の連番へ進む。
fn cleanup_after_csv_create_error(paths: &Written, err: std::io::Error) -> Result<(), String> {
    let message = format!("{} を作成できません: {err}", paths.csv.display());
    if let Err(cleanup_err) = std::fs::remove_file(&paths.json) {
        return Err(format!(
            "{message}\n{} を削除できません: {cleanup_err}",
            paths.json.display()
        ));
    }
    if err.kind() == std::io::ErrorKind::AlreadyExists {
        Ok(())
    } else {
        Err(message)
    }
}

fn cleanup_failed_pair(paths: &Written, mut message: String) -> String {
    for path in [&paths.json, &paths.csv] {
        if let Err(err) = std::fs::remove_file(path) {
            let _ = write!(message, "\n{} を削除できません: {err}", path.display());
        }
    }
    message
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
    fn each_run_writes_one_matching_pair_with_actions() {
        let dir = temp_dir("report_pairs");
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        for (os, stem) in [
            (Os::Windows, "TEST_20261225"),
            (Os::Macos, "TEST_20261225_2"),
        ] {
            let mut cfg = Config::default_embedded();
            cfg.retain_os(os);
            let f = Facts {
                os,
                serial: Some("TEST".into()),
                last_patch_date: today.checked_sub_days(chrono::Days::new(72)),
                ..Default::default()
            };
            let e = evaluate(&cfg, &f.to_values(&cfg.os_support, today));
            let w = write_files(&dir, &cfg, "embedded", &f, &e, today).unwrap();
            assert_eq!(w.json, dir.join(format!("{stem}.json")));
            assert_eq!(w.csv, dir.join(format!("{stem}.csv")));
            assert_eq!(csv_header(&cfg).len(), csv_row(&f, &e).len());
            let csv = std::fs::read_to_string(w.csv).unwrap();
            assert!(csv.starts_with('\u{feff}'));
            assert_eq!(csv.lines().count(), 2);
            assert!(csv.contains("貸出前の対応事項"));
            let console = render_console(&cfg, &f, &e);
            assert!(console.contains("総合評価の対象外"));
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(w.json).unwrap()).unwrap();
            let action = json["evaluation"]["actions"][0].as_str().unwrap();
            assert!(action.contains("72日"));
            assert!(csv.contains(action) && console.contains(action));
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn csv_create_error_survives_json_cleanup_failure() {
        let dir = temp_dir("csv_create_error");
        let paths = Written {
            json: dir.join("test.json"),
            csv: dir.join("test.csv"),
        };
        std::fs::create_dir_all(&paths.json).unwrap();
        let cleanup_err = std::fs::remove_file(&paths.json).unwrap_err();
        let create_err = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "CSV 作成拒否");
        let message = cleanup_after_csv_create_error(&paths, create_err).unwrap_err();
        assert_eq!(
            message,
            format!(
                "{} を作成できません: CSV 作成拒否\n{} を削除できません: {cleanup_err}",
                paths.csv.display(),
                paths.json.display()
            )
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cleanup_reports_each_failure_and_still_removes_the_other_file() {
        let dir = temp_dir("failed_pair");
        let paths = Written {
            json: dir.join("test.json"),
            csv: dir.join("test.csv"),
        };
        // ディレクトリを使い、実行ユーザーの権限に依存せず remove_file を失敗させる。
        std::fs::create_dir_all(&paths.json).unwrap();
        std::fs::create_dir(&paths.csv).unwrap();
        let original = "書き込み失敗";
        let message = cleanup_failed_pair(&paths, original.into());
        assert!(message.starts_with(original));
        for path in [&paths.json, &paths.csv] {
            let err = std::fs::remove_file(path).unwrap_err();
            assert!(message.contains(&format!("{} を削除できません: {err}", path.display())));
        }

        std::fs::remove_dir(&paths.csv).unwrap();
        std::fs::write(&paths.csv, "partial").unwrap();
        let message = cleanup_failed_pair(&paths, original.into());
        assert!(message.contains("test.json"));
        assert!(!message.contains("test.csv"));
        assert!(!paths.csv.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn existing_single_files_are_preserved() {
        let dir = temp_dir("partial_pair");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("test.csv"), "old csv").unwrap();
        std::fs::write(dir.join("test_2.json"), "old json").unwrap();
        let w = write_pair(&dir, "test", b"new json", b"new csv").unwrap();
        assert_eq!(w.json, dir.join("test_3.json"));
        assert_eq!(w.csv, dir.join("test_3.csv"));
        assert_eq!(
            std::fs::read_to_string(dir.join("test.csv")).unwrap(),
            "old csv"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("test_2.json")).unwrap(),
            "old json"
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        let _ = std::fs::remove_dir_all(dir);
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

    #[test]
    fn macos_console_has_no_windows_lines() {
        let mut cfg = Config::default_embedded();
        cfg.retain_os(Os::Macos);
        let mut f = Facts {
            os: Os::Macos,
            os_caption: Some("macOS 27.2.1 (26B131)".into()),
            ..Default::default()
        };
        f.battery = BatteryInfo {
            present: true,
            max_capacity_pct: Some(77.0),
            cycle_count: Some(1146.0),
            condition: Some("Check Battery".into()),
            source: "system_profiler".into(),
            ..Default::default()
        };
        f.events.insert("unexpected_stop_6008".into(), Some(2));
        let e = evaluate(
            &cfg,
            &f.to_values(&cfg.os_support, chrono::Local::now().date_naive()),
        );
        let text = render_console(&cfg, &f, &e);
        assert!(text.contains(" OS       : macOS 27.2.1 (26B131)\n"));
        assert!(text.contains("最大容量 77% / サイクル 1146 / 状態 Check Battery"));
        assert!(text.contains("カーネルパニック"));
        assert!(!text.contains("起動記録"));
        assert!(!text.contains("6008"));
        assert!(!text.contains("BSOD"));
    }
}
