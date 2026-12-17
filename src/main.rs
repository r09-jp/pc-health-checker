//! pc-health: Windows 11 / macOS の PC の状態を定量評価して総合ランクを出す
//!
//! 使い方: pc-health [オプション]
//!   --config <path>        評価設定ファイル（省略時は実行ファイルと同じフォルダの pc_health.toml、なければ内蔵設定）
//!   --out <dir>            結果の出力先（省略時は実行ファイルと同じフォルダの results）
//!   --no-file              ファイルを出力しない
//!   --no-pause             終了時に Enter 待ちをしない（一斉実行用）
//!   --write-config <path>  内蔵の設定ファイルを書き出して終了
//!   --help                 ヘルプを表示

mod collect;
mod config;
mod facts;
mod report;
mod scoring;

use config::Config;
use std::path::PathBuf;

struct Args {
    config: Option<PathBuf>,
    out: Option<PathBuf>,
    no_file: bool,
    no_pause: bool,
    write_config: Option<PathBuf>,
    help: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        config: None,
        out: None,
        no_file: false,
        no_pause: false,
        write_config: None,
        help: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .map(PathBuf::from)
                .ok_or(format!("{name} には値が必要です"))
        };
        match arg.as_str() {
            "--config" | "-c" => a.config = Some(value("--config")?),
            "--out" | "-o" => a.out = Some(value("--out")?),
            "--no-file" => a.no_file = true,
            "--no-pause" => a.no_pause = true,
            "--write-config" => a.write_config = Some(value("--write-config")?),
            "--help" | "-h" | "/?" => a.help = true,
            other => return Err(format!("不明なオプションです: {other}")),
        }
    }
    Ok(a)
}

const HELP: &str = "\
pc-health - PC の状態を定量評価します

使い方: pc-health [オプション]
  --config <path>        評価設定ファイル（省略時は実行ファイルと同じフォルダの pc_health.toml、なければ内蔵設定）
  --out <dir>            結果の出力先フォルダ（省略時は実行ファイルと同じフォルダの results）
  --no-file              JSON / CSV を出力しない
  --no-pause             終了時に Enter 待ちをしない（一斉実行・タスク実行用）
  --write-config <path>  内蔵の設定ファイルを書き出して終了
  --help                 このヘルプを表示
";

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn pause(enabled: bool) {
    if enabled {
        eprintln!();
        eprintln!("Enter キーを押すと終了します...");
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
    }
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("エラー: {e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    if args.help {
        println!("{HELP}");
        return;
    }
    if let Some(p) = &args.write_config {
        match std::fs::write(p, config::DEFAULT_CONFIG) {
            Ok(_) => println!("設定ファイルを書き出しました: {}", p.display()),
            Err(e) => {
                eprintln!("エラー: {} に書き込めません: {e}", p.display());
                std::process::exit(1);
            }
        }
        return;
    }

    let code = run(&args);
    pause(!args.no_pause);
    std::process::exit(code);
}

fn run(args: &Args) -> i32 {
    // 設定の決定
    let (mut cfg, source) = match &args.config {
        Some(p) => match Config::load(p) {
            Ok(c) => (c, p.display().to_string()),
            Err(e) => {
                eprintln!("エラー: {e}");
                return 1;
            }
        },
        None => {
            let p = exe_dir().join("pc_health.toml");
            if p.exists() {
                match Config::load(&p) {
                    Ok(c) => (c, p.display().to_string()),
                    Err(e) => {
                        eprintln!("エラー: {e}");
                        return 1;
                    }
                }
            } else {
                (Config::default_embedded(), "内蔵設定".to_string())
            }
        }
    };

    // 実行中の OS で使わない指標は、以降の処理から外す
    cfg.retain_os(config::Os::CURRENT);

    eprintln!("PC の状態を確認しています（設定: {source}）");
    let mut facts = collect::collect(&cfg);
    if config::Os::CURRENT == config::Os::Macos && cfg.os_support.macos.is_none() {
        facts.warnings.push(
            "設定ファイルに [os_support.macos] がないため、OS サポート状況を判定できません。新しい pc_health.toml に置き換えてください".into(),
        );
    }
    let today = chrono::Local::now().date_naive();
    let values = facts.to_values(&cfg.os_support, today);
    let eval = scoring::evaluate(&cfg, &values);

    println!();
    print!("{}", report::render_console(&cfg, &facts, &eval));

    if !args.no_file {
        let dir = args
            .out
            .clone()
            .unwrap_or_else(|| exe_dir().join("results"));
        match report::write_files(&dir, &cfg, &source, &facts, &eval, today) {
            Ok(w) => {
                println!(" 結果を保存しました:");
                println!("   {}", w.json.display());
                println!("   {}", w.csv.display());
            }
            Err(e) => {
                eprintln!(" 結果ファイルを保存できませんでした: {e}");
                return 1;
            }
        }
    }
    0
}
