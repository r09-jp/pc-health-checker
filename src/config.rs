//! 評価設定（TOML）の読み込みと検証

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// exe に埋め込む既定の設定
pub const DEFAULT_CONFIG: &str = include_str!("../config/pc_health.toml");

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub period_days: u32,
    pub rank: RankConfig,
    pub os_support: OsSupportConfig,
    pub metrics: Vec<MetricDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RankConfig {
    /// B の指標がこの数以上あれば、総合ランクを C にする
    pub b_count_for_c: usize,
}

/// ランク。A が最も良く、D が最も悪い（D は貸出不可）
///
/// 並び順は A < B < C < D なので、`max` が「いちばん悪いランク」になる
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grade {
    A,
    B,
    C,
    D,
}

/// 対応する OS
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    #[default]
    Windows,
    Macos,
}

impl Os {
    /// このバイナリが動いている OS。macOS 以外は Windows として扱う（Linux などでは値を収集しない）
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::Macos
    } else {
        Os::Windows
    };
}

/// 軸（カテゴリ）のキーと表示名。表示はこの順に並べる
pub const CATEGORIES: [(&str, &str); 3] = [
    ("health", "健全性"),
    ("comfort", "快適性"),
    ("maintenance", "保守状態"),
];

#[derive(Debug, Clone, Deserialize)]
pub struct OsSupportConfig {
    #[serde(default)]
    pub unknown_newer_build_is_supported: bool,
    #[serde(default)]
    pub builds: Vec<OsBuild>,
    /// macOS のサポート判定。省略すると macOS では判定しない
    pub macos: Option<MacOsSupport>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MacOsSupport {
    /// この版以上のメジャー版をサポート中とみなす
    pub min_major: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OsBuild {
    pub build: u32,
    #[serde(default)]
    pub version: String,
    pub consumer_end: chrono::NaiveDate,
    pub enterprise_end: Option<chrono::NaiveDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// 値が小さいほど良い
    Lower,
    /// 値が大きいほど良い
    Higher,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Band {
    pub below: Option<f64>,
    pub at_least: Option<f64>,
    pub grade: Grade,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetricDef {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub unit: String,
    pub category: String,
    pub affects_overall: Option<bool>,
    pub direction: Direction,
    pub bands: Vec<Band>,
    pub else_grade: Grade,
    #[serde(default)]
    pub value_labels: BTreeMap<String, String>,
    /// この指標を使う OS。省略すると全 OS で使う
    #[serde(default = "all_os")]
    pub os: Vec<Os>,
}

impl MetricDef {
    pub fn affects_overall(&self) -> bool {
        // 旧版の設定ファイルでも更新関連の指標を参考扱いにする
        self.affects_overall.unwrap_or(!matches!(
            self.key.as_str(),
            "days_since_patch" | "wu_failures"
        ))
    }
}

fn all_os() -> Vec<Os> {
    vec![Os::Windows, Os::Macos]
}

impl Config {
    pub fn from_str(s: &str) -> Result<Self, String> {
        let cfg: Config =
            toml::from_str(s).map_err(|e| format!("設定ファイルの形式が不正です: {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let s = std::fs::read_to_string(path)
            .map_err(|e| format!("設定ファイル {} を読めません: {e}", path.display()))?;
        Self::from_str(s.trim_start_matches('\u{feff}'))
    }

    pub fn default_embedded() -> Self {
        Self::from_str(DEFAULT_CONFIG).expect("埋め込み設定が不正です")
    }

    /// `os` で使わない指標を取り除く
    pub fn retain_os(&mut self, os: Os) {
        self.metrics.retain(|m| m.os.contains(&os));
    }

    fn validate(&self) -> Result<(), String> {
        if self.period_days == 0 {
            return Err("period_days は 1 以上にしてください".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for m in &self.metrics {
            if !seen.insert(m.key.as_str()) {
                return Err(format!("指標 {} が重複しています", m.key));
            }
            if m.os.is_empty() {
                return Err(format!(
                    "指標 {} の os が空です（windows / macos のどちらか、または両方を指定してください）",
                    m.key
                ));
            }
            if !CATEGORIES.iter().any(|(k, _)| *k == m.category) {
                return Err(format!(
                    "指標 {} のカテゴリ {} は使えません（health / comfort / maintenance のどれかにしてください）",
                    m.key, m.category
                ));
            }
            for b in &m.bands {
                let ok = match m.direction {
                    Direction::Lower => b.below.is_some() && b.at_least.is_none(),
                    Direction::Higher => b.at_least.is_some() && b.below.is_none(),
                };
                if !ok {
                    return Err(format!(
                        "指標 {} の bands は direction={} なので {} だけを指定してください",
                        m.key,
                        if m.direction == Direction::Lower {
                            "lower"
                        } else {
                            "higher"
                        },
                        if m.direction == Direction::Lower {
                            "below"
                        } else {
                            "at_least"
                        }
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_config_is_valid() {
        let c = Config::default_embedded();
        assert_eq!(c.period_days, 30);
        assert_eq!(c.rank.b_count_for_c, 3);
        assert_eq!(c.metrics.len(), 23);
    }

    #[test]
    fn retain_os_keeps_metrics_for_each_os() {
        let keys = |os: Os| {
            let mut c = Config::default_embedded();
            c.retain_os(os);
            c.metrics.into_iter().map(|m| m.key).collect::<Vec<_>>()
        };
        let mut mac = keys(Os::Macos);
        mac.sort();
        let mut want = vec![
            "disk_health",
            "disk_wear",
            "disk_uncorrected_errors",
            "power_on_hours",
            "battery_health",
            "memory_gb",
            "system_free_pct",
            "days_since_patch",
            "os_supported",
            "kernel_panic",
            "jetsam_events",
        ];
        want.sort();
        assert_eq!(mac, want);

        let win = keys(Os::Windows);
        assert_eq!(win.len(), 21);
        assert!(
            !win.iter()
                .any(|k| k == "kernel_panic" || k == "jetsam_events")
        );
    }

    #[test]
    fn rejects_empty_os() {
        let s = DEFAULT_CONFIG.replacen("key = \"disk_wear\"", "key = \"disk_wear\"\nos = []", 1);
        assert!(Config::from_str(&s).is_err());
    }

    #[test]
    fn rejects_wrong_band_kind() {
        let s = DEFAULT_CONFIG.replacen(
            "{ below = 20, grade = \"A\" }",
            "{ at_least = 20, grade = \"A\" }",
            1,
        );
        assert!(Config::from_str(&s).is_err());
    }

    #[test]
    fn rejects_unknown_category() {
        let s = DEFAULT_CONFIG.replacen("category = \"health\"", "category = \"other\"", 1);
        assert!(Config::from_str(&s).is_err());
    }

    #[test]
    fn rejects_old_score_format() {
        let s = DEFAULT_CONFIG.replacen("grade = \"A\" }", "score = 100 }", 1);
        assert!(Config::from_str(&s).is_err());
    }
}
