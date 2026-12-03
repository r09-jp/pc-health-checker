//! 評価設定（TOML）の読み込みと検証

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// exe に埋め込む既定の設定
pub const DEFAULT_CONFIG: &str = include_str!("../config/pc_health.toml");

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub period_days: u32,
    pub weights: BTreeMap<String, f64>,
    pub rank: RankConfig,
    pub os_support: OsSupportConfig,
    pub metrics: Vec<MetricDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RankConfig {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OsSupportConfig {
    #[serde(default)]
    pub unknown_newer_build_is_supported: bool,
    #[serde(default)]
    pub builds: Vec<OsBuild>,
    #[serde(default)]
    pub macos: MacOsSupport,
}

/// macOS のサポート判定。Apple は終了日を公表しないため、サポート中とみなす最も古いメジャーバージョンで判定する
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MacOsSupport {
    pub min_supported_major: Option<u32>,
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
    pub score: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetricDef {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub unit: String,
    pub category: String,
    #[serde(default = "one")]
    pub weight: f64,
    pub direction: Direction,
    pub bands: Vec<Band>,
    #[serde(default)]
    pub else_score: f64,
    pub ko_at_least: Option<f64>,
    pub ko_below: Option<f64>,
    #[serde(default)]
    pub value_labels: BTreeMap<String, String>,
    /// 対象 OS（"windows" / "macos"）。省略時はすべての OS で使う
    pub os: Option<String>,
}

/// 指標の `os` に書ける値
pub const PLATFORMS: &[&str] = &["windows", "macos"];

fn one() -> f64 {
    1.0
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

    /// 指定した OS で使う指標だけを残す
    pub fn for_platform(mut self, platform: &str) -> Self {
        self.metrics
            .retain(|m| m.os.as_deref().is_none_or(|o| o == platform));
        self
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
            if !self.weights.contains_key(&m.category) {
                return Err(format!(
                    "指標 {} のカテゴリ {} が [weights] にありません",
                    m.key, m.category
                ));
            }
            if let Some(os) = &m.os
                && !PLATFORMS.contains(&os.as_str())
            {
                return Err(format!(
                    "指標 {} の os は {} のどれかにしてください",
                    m.key,
                    PLATFORMS.join(" / ")
                ));
            }
            if m.weight < 0.0 {
                return Err(format!("指標 {} の weight が負の値です", m.key));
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

    pub fn category_label(cat: &str) -> &str {
        match cat {
            "health" => "健全性",
            "comfort" => "快適性",
            "maintenance" => "保守状態",
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_config_is_valid() {
        let c = Config::default_embedded();
        assert_eq!(c.period_days, 30);
        assert_eq!(c.weights["health"], 60.0);
        assert_eq!(c.metrics.len(), 22);
    }

    #[test]
    fn filters_metrics_by_platform() {
        let win = Config::default_embedded().for_platform("windows");
        let mac = Config::default_embedded().for_platform("macos");
        let keys = |c: &Config| c.metrics.iter().map(|m| m.key.clone()).collect::<Vec<_>>();
        assert!(keys(&win).contains(&"bsod".to_string()));
        assert!(!keys(&win).contains(&"kernel_panic".to_string()));
        assert!(keys(&mac).contains(&"kernel_panic".to_string()));
        assert!(!keys(&mac).contains(&"bsod".to_string()));
        // 共通の指標は両方に残る
        for k in ["disk_health", "battery_health", "memory_gb", "os_supported"] {
            assert!(keys(&win).contains(&k.to_string()), "{k}");
            assert!(keys(&mac).contains(&k.to_string()), "{k}");
        }
    }

    #[test]
    fn rejects_unknown_os() {
        let s = DEFAULT_CONFIG.replacen("os = \"windows\"", "os = \"linux\"", 1);
        assert!(Config::from_str(&s).is_err());
    }

    #[test]
    fn rejects_wrong_band_kind() {
        let s = DEFAULT_CONFIG.replacen(
            "{ below = 20, score = 100 }",
            "{ at_least = 20, score = 100 }",
            1,
        );
        assert!(Config::from_str(&s).is_err());
    }
}
