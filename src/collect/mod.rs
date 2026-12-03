//! 端末からの情報収集

pub mod events;
#[cfg(windows)]
pub mod flex;
pub mod macos;
#[cfg(windows)]
pub mod wmi_data;

use crate::config::Config;
use crate::facts::Facts;

/// 実行中の OS（設定ファイルの指標の `os` と同じ表記）
pub const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else {
    "windows"
};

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

#[cfg(windows)]
fn step(name: &str, run: impl FnOnce()) {
    eprint!("  {name} を収集中...");
    let t = std::time::Instant::now();
    run();
    eprintln!(" 完了 ({:.1} 秒)", t.elapsed().as_secs_f64());
}

#[cfg(target_os = "macos")]
pub fn collect(cfg: &Config) -> Facts {
    let mut f = base_facts(cfg);
    macos::collect(cfg, &mut f);
    f
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn collect(cfg: &Config) -> Facts {
    let mut f = base_facts(cfg);
    f.warnings.push(
        "このツールは Windows と macOS に対応しています。この OS では値を収集していません".into(),
    );
    f
}

fn base_facts(cfg: &Config) -> Facts {
    Facts {
        collected_at: chrono::Local::now()
            .format("%Y-%m-%dT%H:%M:%S%:z")
            .to_string(),
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        platform: PLATFORM.to_string(),
        hostname: std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "unknown".into()),
        system_drive: if cfg!(windows) {
            std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
        } else {
            "/".into()
        },
        period_days: cfg.period_days,
        ..Default::default()
    }
}
