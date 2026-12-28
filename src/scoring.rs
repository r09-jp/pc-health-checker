//! 採点ロジック（OS に依存しない部分）

use crate::config::{CATEGORIES, Config, Direction, Grade, MetricDef};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct MetricResult {
    pub key: String,
    pub label: String,
    pub category: String,
    pub affects_overall: bool,
    pub value: Option<f64>,
    pub display: String,
    /// 取得できなかった指標は None
    pub grade: Option<Grade>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryResult {
    pub key: String,
    pub label: String,
    /// 軸の中でいちばん悪いランク（1 つも取得できなければ None）
    pub grade: Option<Grade>,
    pub available: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evaluation {
    /// 総合ランク（1 つも取得できなければ None）
    pub rank: Option<Grade>,
    /// 総合ランクを決めた理由（A のときは空）
    pub reasons: Vec<String>,
    pub actions: Vec<String>,
    pub categories: Vec<CategoryResult>,
    pub metrics: Vec<MetricResult>,
}

/// 1 指標のランクを求める
pub fn grade_value(def: &MetricDef, v: f64) -> Grade {
    for b in &def.bands {
        let hit = match def.direction {
            Direction::Lower => b.below.is_some_and(|t| v < t),
            Direction::Higher => b.at_least.is_some_and(|t| v >= t),
        };
        if hit {
            return b.grade;
        }
    }
    def.else_grade
}

/// ランクの表示用文字列（取得不可は "-"）
pub fn grade_str(g: Option<Grade>) -> &'static str {
    match g {
        Some(Grade::A) => "A",
        Some(Grade::B) => "B",
        Some(Grade::C) => "C",
        Some(Grade::D) => "D",
        None => "-",
    }
}

pub fn format_value(def: &MetricDef, v: Option<f64>) -> String {
    let Some(v) = v else {
        return "取得不可".to_string();
    };
    let num = if v.fract() == 0.0 {
        let key = (v as i64).to_string();
        if let Some(label) = def.value_labels.get(&key) {
            return label.clone();
        }
        key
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
    let metrics: Vec<MetricResult> = cfg
        .metrics
        .iter()
        .map(|def| {
            let value = values
                .get(&def.key)
                .copied()
                .flatten()
                .filter(|v| v.is_finite());
            MetricResult {
                key: def.key.clone(),
                affects_overall: def.affects_overall(),
                label: def.label.clone(),
                category: def.category.clone(),
                value,
                display: format_value(def, value),
                grade: value.map(|v| grade_value(def, v)),
            }
        })
        .collect();

    let categories = CATEGORIES
        .iter()
        .map(|(key, label)| {
            let in_cat: Vec<&MetricResult> =
                metrics.iter().filter(|m| m.category == *key).collect();
            CategoryResult {
                key: key.to_string(),
                label: label.to_string(),
                grade: in_cat.iter().filter_map(|m| m.grade).max(),
                available: in_cat.iter().filter(|m| m.grade.is_some()).count(),
                total: in_cat.len(),
            }
        })
        .collect();

    let (rank, reasons) = overall(cfg, &metrics);
    let actions = metrics
        .iter()
        .filter(|m| matches!(m.grade, Some(Grade::B | Grade::C | Grade::D)))
        .filter_map(|m| {
            let advice = match m.key.as_str() {
                "days_since_patch" => "OS の更新を確認し、適用後に再診断してください",
                "wu_failures" => "Windows Update の履歴を確認し、未解決の更新を再試行してください",
                _ => return None,
            };
            Some(format!("{}: {}。{advice}", m.label, m.display))
        })
        .collect();
    Evaluation {
        actions,
        rank,
        reasons,
        categories,
        metrics,
    }
}

/// 総合ランクと、その理由を求める
fn overall(cfg: &Config, metrics: &[MetricResult]) -> (Option<Grade>, Vec<String>) {
    let eligible = metrics.iter().filter(|m| m.affects_overall);
    let Some(worst) = eligible.clone().filter_map(|m| m.grade).max() else {
        return (None, Vec::new());
    };
    let with = |g: Grade| {
        eligible
            .clone()
            .filter(move |m| m.grade == Some(g))
            .map(|m| format!("{}: {}", m.label, m.display))
    };
    let b_count = with(Grade::B).count();
    if worst == Grade::B && b_count >= cfg.rank.b_count_for_c {
        let list: Vec<String> = with(Grade::B).collect();
        return (
            Some(Grade::C),
            vec![format!(
                "B の指標が {b_count} 件あります（{}）",
                list.join(" / ")
            )],
        );
    }
    if worst == Grade::A {
        return (Some(Grade::A), Vec::new());
    }
    (Some(worst), with(worst).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Grade::{A, B, C, D};

    fn cfg() -> Config {
        Config::default_embedded()
    }

    fn def<'a>(c: &'a Config, key: &str) -> &'a MetricDef {
        c.metrics.iter().find(|m| m.key == key).unwrap()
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

    fn eval_with(changes: &[(&str, Option<f64>)]) -> Evaluation {
        let c = cfg();
        let mut v = perfect(&c);
        for (k, x) in changes {
            assert!(v.contains_key(*k), "unknown metric {k}");
            v.insert(k.to_string(), *x);
        }
        evaluate(&c, &v)
    }

    #[test]
    fn lower_bands_follow_table() {
        let c = cfg();
        let d = def(&c, "disk_wear");
        assert_eq!(grade_value(d, 19.0), A);
        assert_eq!(grade_value(d, 20.0), B);
        assert_eq!(grade_value(d, 50.0), C);
        assert_eq!(grade_value(d, 80.0), D);

        let u = def(&c, "unexpected_shutdown");
        assert_eq!(grade_value(u, 0.0), A);
        assert_eq!(grade_value(u, 1.0), B);
        assert_eq!(grade_value(u, 3.0), C);
        assert_eq!(grade_value(u, 4.0), D);

        // 直せる項目・古いだけの項目は C 止まり
        let p = def(&c, "days_since_patch");
        assert_eq!(grade_value(p, 30.0), A);
        assert_eq!(grade_value(p, 31.0), B);
        assert_eq!(grade_value(p, 61.0), C);
        assert_eq!(grade_value(p, 365.0), C);
        assert_eq!(grade_value(def(&c, "power_on_hours"), 50000.0), C);
        assert_eq!(grade_value(def(&c, "wu_failures"), 50.0), C);
    }

    #[test]
    fn higher_bands_follow_table() {
        let c = cfg();
        let m = def(&c, "memory_gb");
        assert_eq!(grade_value(m, 16.0), A);
        assert_eq!(grade_value(m, 8.0), C);
        assert_eq!(grade_value(m, 4.0), C);
        let s = def(&c, "stability_index");
        assert_eq!(grade_value(s, 8.0), A);
        assert_eq!(grade_value(s, 7.9), B);
        assert_eq!(grade_value(s, 3.9), D);
        assert_eq!(grade_value(def(&c, "system_free_pct"), 1.0), C);
    }

    #[test]
    fn former_ko_rules_are_d() {
        let c = cfg();
        // 旧 KO の境界（バッテリー 50% 未満）を保つ
        assert_eq!(grade_value(def(&c, "battery_health"), 50.0), C);
        assert_eq!(grade_value(def(&c, "battery_health"), 49.9), D);
        assert_eq!(grade_value(def(&c, "whea_fatal"), 1.0), D);
        assert_eq!(grade_value(def(&c, "disk_health"), 1.0), C);
        assert_eq!(grade_value(def(&c, "disk_health"), 2.0), D);
    }

    #[test]
    fn perfect_machine_is_a_without_reasons() {
        let e = eval_with(&[]);
        assert_eq!(e.rank, Some(A));
        assert!(e.reasons.is_empty());
    }

    #[test]
    fn one_bad_metric_is_not_diluted() {
        // 旧方式では平均で薄まり A になっていた
        let e = eval_with(&[("disk_wear", Some(55.0))]);
        assert_eq!(e.rank, Some(C));
        assert_eq!(e.reasons, vec!["SSD摩耗度: 55%"]);
    }

    #[test]
    fn os_end_of_support_is_d() {
        // #8: OS サポート終了は貸出不可
        let e = eval_with(&[("os_supported", Some(0.0))]);
        assert_eq!(e.rank, Some(D));
        assert_eq!(e.reasons, vec!["OSサポート状況: サポート終了"]);
    }

    #[test]
    fn updates_are_actionable_but_do_not_lower_rank() {
        let e = eval_with(&[
            ("days_since_patch", Some(72.0)),
            ("battery_health", Some(75.2)),
        ]);
        assert_eq!(e.rank, Some(B));
        assert_eq!(e.reasons.len(), 1);
        assert!(e.reasons[0].contains("75.2%"));
        assert_eq!(
            e.categories
                .iter()
                .find(|c| c.key == "maintenance")
                .unwrap()
                .grade,
            Some(C)
        );
        assert!(e.actions[0].contains("72日"));

        let e = eval_with(&[
            ("days_since_patch", Some(31.0)),
            ("wu_failures", Some(1.0)),
            ("disk_wear", Some(30.0)),
        ]);
        assert_eq!(e.rank, Some(B));
        assert_eq!(e.reasons.len(), 1);
        assert_eq!(e.actions.len(), 2);

        let e = eval_with(&[("wu_failures", Some(3.0)), ("days_since_patch", Some(61.0))]);
        assert_eq!(e.rank, Some(A));
        assert!(e.reasons.is_empty());
        assert_eq!(e.actions.len(), 2);
        assert!(
            eval_with(&[("days_since_patch", Some(30.0)), ("wu_failures", None)])
                .actions
                .is_empty()
        );
    }

    #[test]
    fn reference_only_metrics_do_not_supply_a_rank_unless_enabled() {
        let old = crate::config::DEFAULT_CONFIG.replace("affects_overall = false", "");
        let mut c = Config::from_str(&old).unwrap();
        let values = BTreeMap::from([("days_since_patch".into(), Some(72.0))]);
        assert_eq!(evaluate(&c, &values).rank, None);
        c.metrics
            .iter_mut()
            .find(|m| m.key == "days_since_patch")
            .unwrap()
            .affects_overall = Some(true);
        assert_eq!(evaluate(&c, &values).rank, Some(C));
    }

    #[test]
    fn many_b_metrics_become_c() {
        let two = eval_with(&[("disk_wear", Some(30.0)), ("battery_health", Some(72.0))]);
        assert_eq!(two.rank, Some(B));
        assert_eq!(two.reasons.len(), 2);

        let three = eval_with(&[
            ("disk_wear", Some(30.0)),
            ("battery_health", Some(72.0)),
            ("bsod", Some(1.0)),
        ]);
        assert_eq!(three.rank, Some(C));
        assert_eq!(three.reasons.len(), 1);
        assert!(three.reasons[0].starts_with("B の指標が 3 件"));
        assert!(three.reasons[0].contains("BSOD(1001): 1件"));
    }

    #[test]
    fn worse_grade_wins_over_b_count() {
        let e = eval_with(&[
            ("disk_wear", Some(30.0)),
            ("battery_health", Some(72.0)),
            ("bsod", Some(1.0)),
            ("whea_fatal", Some(1.0)),
        ]);
        assert_eq!(e.rank, Some(D));
        assert_eq!(e.reasons, vec!["WHEA致命的エラー(18): 1件"]);
    }

    #[test]
    fn issue_1_examples() {
        // ① メモリ 8GB・通電 2.5 万時間・SSD 摩耗 30%・バッテリー 72%
        let one = [
            ("memory_gb", Some(8.0)),
            ("power_on_hours", Some(25000.0)),
            ("disk_wear", Some(30.0)),
            ("battery_health", Some(72.0)),
        ];
        let e1 = eval_with(&one);
        assert_eq!(e1.rank, Some(C));
        assert_eq!(
            e1.reasons,
            vec!["メモリ容量: 8GB", "使用時間(ディスク通電): 25000時間"]
        );

        // ② ①＋OS サポート終了・パッチ 91 日以上未適用
        let mut two = one.to_vec();
        two.push(("os_supported", Some(0.0)));
        two.push(("days_since_patch", Some(91.0)));
        assert_eq!(eval_with(&two).rank, Some(D));
    }

    #[test]
    fn missing_metrics_are_skipped() {
        // デスクトップ（バッテリーなし）
        let e = eval_with(&[("battery_health", None)]);
        assert_eq!(e.rank, Some(A));
        let h = e.categories.iter().find(|c| c.key == "health").unwrap();
        assert_eq!(h.available, h.total - 1);

        let c = cfg();
        let none: BTreeMap<String, Option<f64>> =
            c.metrics.iter().map(|m| (m.key.clone(), None)).collect();
        let e = evaluate(&c, &none);
        assert_eq!(e.rank, None);
        assert_eq!(grade_str(e.rank), "-");
        assert!(e.categories.iter().all(|c| c.grade.is_none()));
    }

    #[test]
    fn category_grade_is_worst_in_category() {
        let e = eval_with(&[("days_since_patch", Some(45.0)), ("memory_gb", Some(8.0))]);
        let g = |k: &str| e.categories.iter().find(|c| c.key == k).unwrap().grade;
        assert_eq!(g("health"), Some(A));
        assert_eq!(g("comfort"), Some(C));
        assert_eq!(g("maintenance"), Some(B));
        assert_eq!(
            e.categories
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>(),
            vec!["health", "comfort", "maintenance"]
        );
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
