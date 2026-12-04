//! 端末からの情報収集

pub mod events;
#[cfg(windows)]
pub mod flex;
#[cfg(any(target_os = "macos", test))]
pub mod macos;
#[cfg(windows)]
pub mod wmi_data;

use crate::config::{Config, Os};
use crate::facts::Facts;

#[cfg(windows)]
pub fn collect(cfg: &Config) -> Facts {
    let mut f = base_facts(cfg);
    f.is_admin = unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() };
    if !f.is_admin {
        f.warnings.push(
            "管理者権限で実行されていないため、一部の値が取得できない可能性があります".into(),
        );
    }

    step("端末・OS 情報", || wmi_data::collect_cimv2(&mut f));
    step("ディスク", || wmi_data::collect_disks(&mut f));
    step("バッテリー", || wmi_data::collect_battery(&mut f));

    step("イベントログ", || {
        for def in events::EVENT_DEFS {
            match events::count(def, cfg.period_days) {
                Ok(n) => {
                    f.events.insert(def.key.to_string(), Some(n));
                }
                Err(e) => {
                    f.events.insert(def.key.to_string(), None);
                    f.warnings
                        .push(format!("イベント {} を集計できませんでした: {e}", def.key));
                }
            }
        }
        match events::oldest_system_event() {
            Ok(Some(t)) => {
                let days = (chrono::Utc::now() - t).num_minutes() as f64 / 1440.0;
                f.system_log_coverage_days = Some((days * 10.0).round() / 10.0);
                if days + 0.5 < cfg.period_days as f64 {
                    f.warnings.push(format!(
                        "システムログには直近 {:.0} 日分しか残っていません（集計期間 {} 日）。件数が少なめに出ている可能性があります",
                        days, cfg.period_days
                    ));
                }
            }
            Ok(None) => {}
            Err(e) => f
                .warnings
                .push(format!("システムログの保存期間を確認できませんでした: {e}")),
        }
    });

    step("起動時間", || {
        match events::boot_times(cfg.period_days) {
            Ok(v) => {
                if v.is_empty() {
                    f.warnings
                        .push("集計期間内に起動時間の記録がありません".into());
                }
                f.boot_times_sec = v;
            }
            Err(e) => f
                .warnings
                .push(format!("起動時間を取得できませんでした: {e}")),
        }
    });

    f
}

fn step(name: &str, run: impl FnOnce()) {
    eprint!("  {name} を収集中...");
    let t = std::time::Instant::now();
    run();
    eprintln!(" 完了 ({:.1} 秒)", t.elapsed().as_secs_f64());
}

#[cfg(target_os = "macos")]
pub fn collect(cfg: &Config) -> Facts {
    let mut f = base_facts(cfg);
    f.is_admin = macos::is_root();

    step("端末・ディスク・バッテリー", || {
        macos::collect_hardware(&mut f)
    });
    step("OS・メモリ・空き容量", || {
        macos::collect_os(&mut f);
        macos::collect_memory(&mut f);
        macos::collect_system_drive(&mut f);
    });
    step("アップデート履歴", || macos::collect_patch(&mut f));
    step("診断レポート", || {
        macos::collect_reports(&mut f, cfg.period_days)
    });

    f
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn collect(cfg: &Config) -> Facts {
    let mut f = base_facts(cfg);
    f.warnings
        .push("このツールは Windows と macOS に対応しています。値は収集されていません".into());
    f
}

#[cfg(target_os = "macos")]
fn hostname() -> String {
    macos::hostname()
}

#[cfg(not(target_os = "macos"))]
fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into())
}

#[cfg(target_os = "macos")]
fn system_drive() -> String {
    "/".into()
}

#[cfg(not(target_os = "macos"))]
fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

fn base_facts(cfg: &Config) -> Facts {
    Facts {
        collected_at: chrono::Local::now()
            .format("%Y-%m-%dT%H:%M:%S%:z")
            .to_string(),
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        os: Os::CURRENT,
        hostname: hostname(),
        system_drive: system_drive(),
        period_days: cfg.period_days,
        ..Default::default()
    }
}
