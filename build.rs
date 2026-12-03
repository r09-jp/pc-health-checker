use embed_manifest::manifest::ExecutionLevel;
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    // Windows 向けビルドのときだけ、管理者権限を要求するマニフェストを埋め込む
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(
            new_manifest("PcHealth")
                .requested_execution_level(ExecutionLevel::RequireAdministrator),
        )
        .expect("マニフェストの埋め込みに失敗しました");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
