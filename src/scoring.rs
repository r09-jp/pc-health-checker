//! 採点ロジック（OS に依存しない部分）

use crate::config::{Config, Direction, MetricDef};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct MetricResult {
    pub key: String,
    pub label: String,
    pub category: String,
    pub value: Option<f64>,
    pub display: String,
    pub score: Option<f64>,
    pub ko: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryResult {
    pub key: String,
    pub label: String,
    pub score: Option<f64>,
    pub available: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evaluation {
    pub total: Option<f64>,
    pub rank: String,
    pub ko_reasons: Vec<String>,
    pub categories: Vec<CategoryResult>,
    pub metrics: Vec<MetricResult>,
}

/// 1 指標の点数を求める
pub fn score_value(def: &MetricDef, v: f64) -> f64 {
    for b in &def.bands {
        let hit = match def.direction {
            Direction::Lower => b.below.is_some_and(|t| v < t),
            Direction::Higher => b.at_least.is_some_and(|t| v >= t),
        };
        if hit {
            return b.score;
        }
    }
    def.else_score
}

pub fn is_ko(def: &MetricDef, v: f64) -> bool {
    def.ko_at_least.is_some_and(|t| v >= t) || def.ko_below.is_some_and(|t| v < t)
}

pub fn format_value(def: &MetricDef, v: Option<f64>) -> String {
    let Some(v) = v else {
        return "取得不可".to_string();
    };
    if v.fract() == 0.0 {
        if let Some(l) = def.value_labels.get(&format!("{}", v as i64)) {
            return l.clone();
        }
    }
    let num = if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v:.1}")
    };
    if def.unit.is_empty() {
        num
    } else {
        format!("{num}{}", def.unit)
    }
}

pub fn evaluate(cfg: &Config, values: &BTreeMap<String, Option<f64>>) -> Evaluation {
    let mut metrics = Vec::new();
    let mut ko_reasons = Vec::new();

    for def in &cfg.metrics {
        let value = values
            .get(&def.key)
            .copied()
            .flatten()
            .filter(|v| v.is_finite());
        let score = value.map(|v| score_value(def, v));
        let ko = value.is_some_and(|v| is_ko(def, v));
        let display = format_value(def, value);
        if ko {
            ko_reasons.push(format!("{}: {}", def.label, display));
        }
        metrics.push(MetricResult {
            key: def.key.clone(),
            label: def.label.clone(),
            category: def.category.clone(),
            value,
            display,
            score,
            ko,
        });
    }

    // カテゴリごとの加重平均（取得できた指標だけで計算）
    let mut categories = Vec::new();
    for cat in cfg.weights.keys() {
        let mut wsum = 0.0;
        let mut ssum = 0.0;
        let mut available = 0;
        let mut total = 0;
        for (def, m) in cfg.metrics.iter().zip(&metrics) {
            if &def.category != cat {
                continue;
            }
            total += 1;
            if let Some(s) = m.score {
                available += 1;
                wsum += def.weight;
                ssum += def.weight * s;
            }
        }
        let score = (wsum > 0.0).then(|| ssum / wsum);
        categories.push(CategoryResult {
            key: cat.clone(),
            label: Config::category_label(cat).to_string(),
            score,
            available,
            total,
        });
    }
    // 表示順を 健全性 → 快適性 → 保守状態 に固定（それ以外は後ろ）
    let order = |k: &str| match k {
        "health" => 0,
        "comfort" => 1,
        "maintenance" => 2,
        _ => 3,
    };
    categories.sort_by_key(|c| order(&c.key));

    // 総合スコア（スコアが出たカテゴリだけで重みを配分し直す）
    let mut wsum = 0.0;
    let mut ssum = 0.0;
    for c in &categories {
        if let Some(s) = c.score {
            let w = cfg.weights[&c.key];
            wsum += w;
            ssum += w * s;
        }
    }
    let total = (wsum > 0.0).then(|| ssum / wsum);

    let rank = if !ko_reasons.is_empty() {
        "D".to_string()
    } else {
        match total {
            None => "-".to_string(),
            Some(t) if t >= cfg.rank.a => "A".to_string(),
            Some(t) if t >= cfg.rank.b => "B".to_string(),
            Some(t) if t >= cfg.rank.c => "C".to_string(),
            Some(_) => "D".to_string(),
        }
    };

    Evaluation {
        total,
        rank,
        ko_reasons,
        categories,
        metrics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default_embedded()
    }

    fn def<'a>(c: &'a Config, key: &str) -> &'a MetricDef {
        c.metrics.iter().find(|m| m.key == key).unwrap()
    }

    #[test]
    fn lower_bands_follow_table() {
        let c = cfg();
        let d = def(&c, "disk_wear");
        assert_eq!(score_value(d, 0.0), 100.0);
        assert_eq!(score_value(d, 19.0), 100.0);
        assert_eq!(score_value(d, 20.0), 70.0);
        assert_eq!(score_value(d, 49.0), 70.0);
        assert_eq!(score_value(d, 50.0), 40.0);
        assert_eq!(score_value(d, 79.0), 40.0);
        assert_eq!(score_value(d, 80.0), 0.0);

        let u = def(&c, "unexpected_shutdown");
        assert_eq!(score_value(u, 0.0), 100.0);
        assert_eq!(score_value(u, 1.0), 70.0);
        assert_eq!(score_value(u, 3.0), 40.0);
        assert_eq!(score_value(u, 4.0), 0.0);

        let p = def(&c, "days_since_patch");
        assert_eq!(score_value(p, 30.0), 100.0);
        assert_eq!(score_value(p, 31.0), 70.0);
        assert_eq!(score_value(p, 90.0), 40.0);
        assert_eq!(score_value(p, 91.0), 0.0);
    }

    #[test]
    fn higher_bands_follow_table() {
        let c = cfg();
        let m = def(&c, "memory_gb");
        assert_eq!(score_value(m, 32.0), 100.0);
        assert_eq!(score_value(m, 16.0), 100.0);
        assert_eq!(score_value(m, 8.0), 40.0);
        assert_eq!(score_value(m, 4.0), 0.0);
        let s = def(&c, "stability_index");
        assert_eq!(score_value(s, 10.0), 100.0);
        assert_eq!(score_value(s, 7.9), 70.0);
        assert_eq!(score_value(s, 3.9), 0.0);
    }

    #[test]
    fn ko_rules() {
        let c = cfg();
        assert!(is_ko(def(&c, "battery_health"), 49.9));
        assert!(!is_ko(def(&c, "battery_health"), 50.0));
        assert!(is_ko(def(&c, "whea_fatal"), 1.0));
        assert!(is_ko(def(&c, "disk_health"), 2.0));
        assert!(!is_ko(def(&c, "disk_health"), 1.0));
    }

    fn perfect(c: &Config) -> BTreeMap<String, Option<f64>> {
        let mut v = BTreeMap::new();
        for m in &c.metrics {
            let best = match m.direction {
                Direction::Lower => 0.0,
                Direction::Higher => 100.0,
            };
            v.insert(m.key.clone(), Some(best));
        }
        v
    }

    #[test]
    fn perfect_machine_is_a() {
        let c = cfg();
        let e = evaluate(&c, &perfect(&c));
        assert_eq!(e.total, Some(100.0));
        assert_eq!(e.rank, "A");
    }

    #[test]
    fn ko_forces_d() {
        let c = cfg();
        let mut v = perfect(&c);
        v.insert("battery_health".into(), Some(45.0));
        let e = evaluate(&c, &v);
        assert_eq!(e.rank, "D");
        assert_eq!(e.ko_reasons.len(), 1);
        assert!(e.total.unwrap() > 90.0);
    }

    #[test]
    fn missing_metrics_are_reweighted() {
        let c = cfg();
        let mut v = perfect(&c);
        // デスクトップ（バッテリーなし）
        v.insert("battery_health".into(), None);
        let e = evaluate(&c, &v);
        assert_eq!(e.total, Some(100.0));
        let h = e.categories.iter().find(|c| c.key == "health").unwrap();
        assert_eq!(h.available, h.total - 1);
    }

    #[test]
    fn category_weighting() {
        let c = cfg();
        let mut v = perfect(&c);
        // 保守状態を全部 0 点にする → 総合は 90
        v.insert("days_since_patch".into(), Some(365.0));
        v.insert("wu_failures".into(), Some(50.0));
        v.insert("os_supported".into(), Some(0.0));
        let e = evaluate(&c, &v);
        assert!((e.total.unwrap() - 90.0).abs() < 1e-9);
        assert_eq!(e.rank, "A");
    }

    #[test]
    fn display_uses_labels_and_units() {
        let c = cfg();
        assert_eq!(format_value(def(&c, "disk_health"), Some(0.0)), "Healthy");
        assert_eq!(
            format_value(def(&c, "os_supported"), Some(0.0)),
            "サポート終了"
        );
        assert_eq!(format_value(def(&c, "memory_gb"), Some(15.8)), "15.8GB");
        assert_eq!(format_value(def(&c, "bsod"), Some(2.0)), "2件");
        assert_eq!(format_value(def(&c, "bsod"), None), "取得不可");
    }
}
