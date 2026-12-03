//! イベントログの集計（wevtapi）

// Windows 以外では使わない（XPath の組み立てなどはテストのため全 OS でコンパイルする）
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use windows::Win32::System::EventLog::*;
#[cfg(windows)]
use windows::core::HSTRING;

/// 集計するイベントの定義
#[allow(dead_code)]
pub struct EventDef {
    pub key: &'static str,
    pub channel: &'static str,
    pub providers: &'static [&'static str],
    pub ids: &'static [u32],
    /// Some(3) なら 重大(1)・エラー(2)・警告(3) だけを数える
    pub max_level: Option<u8>,
}

pub const EVENT_DEFS: &[EventDef] = &[
    EventDef {
        key: "disk_events",
        channel: "System",
        providers: &["disk"],
        ids: &[7, 51, 153],
        max_level: None,
    },
    EventDef {
        key: "bsod",
        channel: "System",
        providers: &["Microsoft-Windows-WER-SystemErrorReporting"],
        ids: &[1001],
        max_level: None,
    },
    EventDef {
        key: "unexpected_shutdown",
        channel: "System",
        providers: &["Microsoft-Windows-Kernel-Power"],
        ids: &[41],
        max_level: None,
    },
    EventDef {
        key: "unexpected_stop_6008",
        channel: "System",
        providers: &["EventLog"],
        ids: &[6008],
        max_level: None,
    },
    EventDef {
        key: "whea_corrected",
        channel: "System",
        providers: &["Microsoft-Windows-WHEA-Logger"],
        ids: &[17, 19, 47],
        max_level: None,
    },
    EventDef {
        key: "whea_fatal",
        channel: "System",
        providers: &["Microsoft-Windows-WHEA-Logger"],
        ids: &[18],
        max_level: None,
    },
    // Ntfs 98 は「ボリュームは正常です」という情報イベントも出るため、警告以上だけを数える
    EventDef {
        key: "ntfs_corruption",
        channel: "System",
        providers: &["Ntfs", "Microsoft-Windows-Ntfs"],
        ids: &[55, 98],
        max_level: Some(3),
    },
    EventDef {
        key: "gpu_recovery",
        channel: "System",
        providers: &["Display"],
        ids: &[4101],
        max_level: None,
    },
    EventDef {
        key: "cpu_throttle",
        channel: "System",
        providers: &["Microsoft-Windows-Kernel-Processor-Power"],
        ids: &[37],
        max_level: None,
    },
    EventDef {
        key: "memory_exhaustion",
        channel: "System",
        providers: &["Microsoft-Windows-Resource-Exhaustion-Detector"],
        ids: &[2004],
        max_level: None,
    },
    EventDef {
        key: "wu_failures",
        channel: "System",
        providers: &["Microsoft-Windows-WindowsUpdateClient"],
        ids: &[20],
        max_level: None,
    },
];

#[cfg(windows)]
const INFINITE: u32 = u32::MAX;

pub fn build_xpath(def: &EventDef, period_ms: u64) -> String {
    let providers = def
        .providers
        .iter()
        .map(|p| format!("@Name='{p}'"))
        .collect::<Vec<_>>()
        .join(" or ");
    let ids = def
        .ids
        .iter()
        .map(|i| format!("EventID={i}"))
        .collect::<Vec<_>>()
        .join(" or ");
    let level = match def.max_level {
        Some(max) => {
            let l = (1..=max)
                .map(|l| format!("Level={l}"))
                .collect::<Vec<_>>()
                .join(" or ");
            format!(" and ({l})")
        }
        None => String::new(),
    };
    format!(
        "*[System[Provider[{providers}] and ({ids}){level} and TimeCreated[timediff(@SystemTime) <= {period_ms}]]]"
    )
}

#[cfg(windows)]
struct Handle(EVT_HANDLE);
#[cfg(windows)]
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = EvtClose(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn query(channel: &str, xpath: &str, reverse: bool) -> windows::core::Result<Handle> {
    let dir = if reverse {
        EvtQueryReverseDirection.0
    } else {
        EvtQueryForwardDirection.0
    };
    let h = unsafe {
        EvtQuery(
            None,
            &HSTRING::from(channel),
            &HSTRING::from(xpath),
            EvtQueryChannelPath.0 | dir,
        )?
    };
    Ok(Handle(h))
}

#[cfg(windows)]
/// 結果セットからイベントを順に取り出し、f に渡す。件数を返す
fn for_each_event(rs: &Handle, limit: Option<usize>, mut f: impl FnMut(EVT_HANDLE)) -> u64 {
    let mut count = 0u64;
    let mut buf = [0isize; 64];
    loop {
        let mut returned = 0u32;
        let ok = unsafe { EvtNext(rs.0, &mut buf, INFINITE, 0, &mut returned) };
        if ok.is_err() || returned == 0 {
            break; // ERROR_NO_MORE_ITEMS など
        }
        for raw in &buf[..returned as usize] {
            let h = Handle(EVT_HANDLE(*raw));
            f(h.0);
            count += 1;
        }
        if limit.is_some_and(|l| count as usize >= l) {
            break;
        }
    }
    count
}

#[cfg(windows)]
/// 指定したイベントの件数を数える。チャネルが開けないなどの失敗は Err
pub fn count(def: &EventDef, period_days: u32) -> Result<u64, String> {
    let ms = period_days as u64 * 86_400_000;
    let rs =
        query(def.channel, &build_xpath(def, ms), false).map_err(|e| e.message().to_string())?;
    Ok(for_each_event(&rs, None, |_| {}))
}

#[cfg(windows)]
fn render_xml(h: EVT_HANDLE) -> Option<String> {
    let mut used = 0u32;
    let mut props = 0u32;
    unsafe {
        let _ = EvtRender(None, h, EvtRenderEventXml.0, 0, None, &mut used, &mut props);
        if used == 0 {
            return None;
        }
        let mut buf = vec![0u16; used as usize / 2 + 1];
        EvtRender(
            None,
            h,
            EvtRenderEventXml.0,
            (buf.len() * 2) as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut used,
            &mut props,
        )
        .ok()?;
        let len = (used as usize / 2).min(buf.len());
        Some(
            String::from_utf16_lossy(&buf[..len])
                .trim_end_matches('\0')
                .to_string(),
        )
    }
}

/// XML から属性 / 要素の値を抜き出す簡易関数
/// 例: extract_after(xml, "Name='BootTime'") → "12345"
pub fn extract_data(xml: &str, name: &str) -> Option<String> {
    for pat in [format!("Name='{name}'>"), format!("Name=\"{name}\">")] {
        if let Some(i) = xml.find(&pat) {
            let rest = &xml[i + pat.len()..];
            let end = rest.find('<')?;
            return Some(rest[..end].trim().to_string());
        }
    }
    None
}

pub fn extract_system_time(xml: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    for pat in ["SystemTime='", "SystemTime=\""] {
        if let Some(i) = xml.find(pat) {
            let rest = &xml[i + pat.len()..];
            let end = rest.find(['\'', '"'])?;
            return chrono::DateTime::parse_from_rfc3339(&rest[..end])
                .ok()
                .map(|d| d.to_utc());
        }
    }
    None
}

#[cfg(windows)]
/// 起動時間（秒）の一覧。Diagnostics-Performance/Operational の ID 100
pub fn boot_times(period_days: u32) -> Result<Vec<f64>, String> {
    let ms = period_days as u64 * 86_400_000;
    let xpath = format!("*[System[(EventID=100) and TimeCreated[timediff(@SystemTime) <= {ms}]]]");
    let rs = query(
        "Microsoft-Windows-Diagnostics-Performance/Operational",
        &xpath,
        false,
    )
    .map_err(|e| e.message().to_string())?;
    let mut out = Vec::new();
    for_each_event(&rs, None, |h| {
        if let Some(xml) = render_xml(h) {
            if let Some(v) = extract_data(&xml, "BootTime").and_then(|s| s.parse::<f64>().ok()) {
                if v > 0.0 {
                    out.push(v / 1000.0);
                }
            }
        }
    });
    Ok(out)
}

#[cfg(windows)]
/// システムログに残っている最古のイベント日時
pub fn oldest_system_event() -> Result<Option<chrono::DateTime<chrono::Utc>>, String> {
    let rs = query("System", "*", false).map_err(|e| e.message().to_string())?;
    let mut t = None;
    for_each_event(&rs, Some(1), |h| {
        if t.is_none() {
            t = render_xml(h).and_then(|x| extract_system_time(&x));
        }
    });
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xpath_shape() {
        let d = &EVENT_DEFS
            .iter()
            .find(|d| d.key == "ntfs_corruption")
            .unwrap();
        let x = build_xpath(d, 1000);
        assert_eq!(
            x,
            "*[System[Provider[@Name='Ntfs' or @Name='Microsoft-Windows-Ntfs'] and (EventID=55 or EventID=98) and (Level=1 or Level=2 or Level=3) and TimeCreated[timediff(@SystemTime) <= 1000]]]"
        );
    }

    #[test]
    fn parse_render_xml() {
        let xml = "<Event><System><TimeCreated SystemTime='2026-11-01T01:02:03.1234567Z'/></System><EventData><Data Name='BootTime'>45210</Data></EventData></Event>";
        assert_eq!(extract_data(xml, "BootTime").as_deref(), Some("45210"));
        assert_eq!(
            extract_system_time(xml).unwrap().to_rfc3339(),
            "2026-11-01T01:02:03.123456700+00:00"
        );
    }
}
