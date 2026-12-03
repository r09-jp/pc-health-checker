# pc-health — PC 状態評価ツール（Windows 11 / macOS）

貸出用 PC の状態を定量的に評価し、総合スコアとランク（A〜D）を出すツールです。
対象 PC で `pc-health.exe`（Mac は `pc-health`）を実行するだけで、収集 → 採点 → 結果表示・保存まで行います。

## ダウンロード

[Releases](https://github.com/r09-jp/pc-health-checker/releases/latest) から、OS に合った zip をダウンロードして展開してください。

| OS | ファイル | 中身 |
|---|---|---|
| Windows 11 | `pc-health-checker_vX.Y.Z_win64.zip` | `pc-health.exe`・`pc_health.toml`・`README.md` |
| macOS（Apple シリコン / Intel 共通） | `pc-health-checker_vX.Y.Z_macos.zip` | `pc-health`・`pc_health.toml`・`README.md` |

> **初回実行時の警告について**
> 署名していない exe のため、「Windows によって PC が保護されました」（SmartScreen）と表示されることがあります。
> 「詳細情報」→「実行」で起動できます。
> 毎回表示されないようにするには、展開する**前に** zip ファイルを右クリック →「プロパティ」→「許可する」にチェックを入れてから展開してください。

## 使い方

### Windows

1. `pc-health.exe` と `pc_health.toml` を同じフォルダに置く（USB メモリや共有フォルダでも可）
2. `pc-health.exe` をダブルクリック（UAC で「はい」を選択。管理者権限が必要です）
3. 30 秒〜1 分ほどで結果が表示され、`results` フォルダに保存されます

### macOS

1. `pc-health` と `pc_health.toml` を同じフォルダに置く（USB メモリや共有フォルダでも可）
2. 初回だけ、ダウンロードしたファイルの隔離属性を外す（下の「Mac の初回実行について」）
3. `pc-health` をダブルクリック（ターミナルが開いて実行されます）。管理者権限は不要です
4. 数十秒で結果が表示され、`results` フォルダに保存されます

> **Mac の初回実行について**
> 署名・公証していないため、そのままでは「開発元を検証できないため開けません」と表示されます。
> ターミナルで次のコマンドを実行してから起動してください（フォルダのパスは展開した場所に合わせてください）。
> ```
> xattr -dr com.apple.quarantine ~/Downloads/pc-health-checker_vX.Y.Z_macos
> ```
> または、一度ダブルクリックして警告を閉じたあと、「システム設定」→「プライバシーとセキュリティ」の
> 「このまま開く」から起動することもできます。

> **Mac で SSD の摩耗度・使用時間も評価するには**
> macOS 標準のコマンドでは SSD の摩耗度・訂正不能エラー・通電時間が取れません。
> [Homebrew](https://brew.sh/) で `brew install smartmontools` を実行して smartctl を入れておくと、自動で使います。
> 入っていない場合、これらの指標は採点から除外されます。

### オプション

| オプション | 内容 |
|---|---|
| `--config <path>` | 評価設定ファイルを指定（省略時は実行ファイルと同じフォルダの `pc_health.toml`、なければ内蔵設定） |
| `--out <dir>` | 結果の出力先（省略時は実行ファイルと同じフォルダの `results`） |
| `--no-file` | JSON / CSV を保存しない |
| `--no-pause` | 終了時の Enter 待ちをしない（一斉実行・タスク実行用） |
| `--write-config <path>` | 内蔵の設定ファイルを書き出して終了 |

例: 共有フォルダに結果を集める
```
pc-health.exe --out \\fileserver\it\pc-health\results --no-pause
```
Mac の場合（共有フォルダをマウントした場所を指定）:
```
./pc-health --out /Volumes/it/pc-health/results --no-pause
```

## 出力

- **画面**: 総合ランク・スコア、軸ごとのスコア、各指標の値と点数、注意事項
- **`results/<シリアル番号>_<日付>.json`**: 収集した生データと採点結果のすべて
  （例: `PF3ABCDE_20261203.json`）。同じ日に同じ端末で再実行したときは上書きせず、
  `PF3ABCDE_20261203_2.json`、`_3.json` … と番号を付けます。
  シリアル番号を取得できない端末（BIOS に定型文しか入っていない場合など）は、
  シリアル番号の代わりに端末名を使います。このときは画面の「注意」にも理由を表示します。
- **`results/summary.csv`**: 1 回の実行につき 1 行追記（Excel でそのまま開けます）。
  台帳との突き合わせ用に、シリアル番号・機種も出力します。
  設定を変えて列構成が変わった場合は `summary_1.csv` などの別ファイルに出力します。
  Mac は評価する指標が違うため、`results/summary_mac.csv` に出力します。

終了コード: 0 = 正常、1 = 設定エラーまたはファイル保存失敗、2 = 引数エラー

## 評価の仕組み

- 各指標を 0〜100 点に換算し、軸の中で加重平均 → 軸の重みで総合スコアを算出
- 軸の重み: **健全性 60 / 快適性 30 / 保守状態 10**
- ランク: **A** 80 点以上 / **B** 65〜79 / **C** 50〜64 / **D** 50 未満
- **KO（ノックアウト）**: 次のどれかに該当したら点数に関係なく **D**
  - ディスクの健康状態が Unhealthy（Mac は SMART 状態が Failing）
  - WHEA 致命的エラー（ID 18）が 1 件以上（Windows のみ）
  - バッテリー劣化率が 50% 未満
- 値が取れなかった指標（例: デスクトップのバッテリー）は採点から除外し、残りで重みを配分し直します
- イベント件数（Mac はカーネルパニックの件数）は直近 30 日で集計します
- Windows と Mac では評価する指標が異なります（下の表の「対象」列）。同じ点数でも OS をまたいだ単純比較はできません

### 指標一覧

| 軸 | 指標 | 対象 | 100点 | 70点 | 40点 | 0点 |
|---|---|---|---|---|---|---|
| 健全性 | ディスク健康状態 | 共通 | Healthy | ― | Warning | Unhealthy（KO） |
| | SSD 摩耗度 | 共通 | 20%未満 | 20〜49% | 50〜79% | 80%以上 |
| | ディスク訂正不能エラー | 共通 | 0件 | ― | ― | 1件以上 |
| | ディスク関連イベント（7, 51, 153） | Windows | 0件 | 1〜2件 | 3〜9件 | 10件以上 |
| | BSOD（1001） | Windows | 0件 | 1件 | 2件 | 3件以上 |
| | 予期しない再起動（41） | Windows | 0件 | 1件 | 2〜3件 | 4件以上 |
| | WHEA エラー（17, 19, 47） | Windows | 0件 | 1〜4件 | 5〜19件 | 20件以上 |
| | WHEA 致命的エラー（18） | Windows | 0件 | ― | ― | 1件以上（KO） |
| | NTFS 破損（55, 98 の警告以上） | Windows | 0件 | ― | 1件 | 2件以上 |
| | カーネルパニック | Mac | 0件 | 1件 | 2件 | 3件以上 |
| | システム安定性指数 | Windows | 8以上 | 6〜7.9 | 4〜5.9 | 4未満 |
| | バッテリー劣化率 | 共通 | 80%以上 | 70〜79% | 60〜69% | 60%未満（50%未満で KO） |
| 快適性 | メモリ容量 | 共通 | 16GB以上 | ― | 8GB以上 | 8GB未満 |
| | メモリ不足イベント（2004） | Windows | 0件 | 1〜2件 | 3〜9件 | 10件以上 |
| | CPU 速度制限イベント（37） | Windows | 0件 | 1〜9件 | 10〜49件 | 50件以上 |
| | 起動時間（中央値） | Windows | 60秒未満 | 60〜119秒 | 120〜179秒 | 180秒以上 |
| | システムドライブ空き容量 | 共通 | 20%以上 | 10〜19% | 5〜9% | 5%未満 |
| | GPU ドライバー回復（4101） | Windows | 0件 | 1〜2件 | 3〜9件 | 10件以上 |
| | 使用時間（ディスク通電時間） | 共通 | 1万時間未満 | 1〜2万時間 | 2〜3万時間 | 3万時間以上 |
| 保守状態 | 最終パッチ適用からの日数 | 共通 | 30日以内 | 31〜60日 | 61〜90日 | 91日以上 |
| | Windows Update 失敗（20） | Windows | 0件 | 1〜2件 | 3〜9件 | 10件以上 |
| | OS サポート状況 | 共通 | サポート中 | ― | ― | サポート終了 |

ディスクが複数ある場合は、最も悪い値を採用します（USB 接続・仮想ディスクは対象外）。

**Mac での取得元**

| 指標 | 取得元 |
|---|---|
| ディスク健康状態 | `system_profiler SPStorageDataType` の SMART 状態（Verified = Healthy、Failing = Unhealthy） |
| SSD 摩耗度・訂正不能エラー・使用時間 | `smartctl`（smartmontools が入っている場合のみ） |
| カーネルパニック | `/Library/Logs/DiagnosticReports` のパニックレポートの件数 |
| バッテリー劣化率 | `ioreg` の最大容量（AppleRawMaxCapacity）÷ 設計容量（mAh） |
| メモリ容量 | `sysctl hw.memsize` |
| システムドライブ空き容量 | `df /`（APFS コンテナの空き容量） |
| 最終パッチ適用からの日数 | `system_profiler SPInstallHistoryDataType` の macOS アップデート・セキュリティ対応の最新適用日（XProtect などの定義ファイル更新は除く） |
| OS サポート状況 | `sw_vers` のメジャーバージョンが設定の `min_supported_major` 以上ならサポート中 |

## 評価基準の変更

`pc_health.toml` を編集すると、しきい値・重み・KO 条件を変更できます（再ビルド不要）。
内蔵設定を書き出す場合は `pc-health.exe --write-config pc_health.toml` を実行します。

**OS サポート判定の更新**: `[[os_support.builds]]` に、ビルド番号ごとのサービス終了日を
Home/Pro と Enterprise/Education に分けて登録しています。新しいバージョンが出たときや
終了日が変わったときは、Microsoft の「Windows 11 release information」を確認して更新してください。
一覧より新しい未登録ビルドは「サポート中」として扱います。

**macOS のサポート判定の更新**: Apple はサポート終了日を公表していないため、
「最新を含む直近 3 メジャーバージョンがセキュリティアップデートの対象」という慣例に合わせて
`[os_support.macos]` の `min_supported_major`（サポート中とみなす最も古いメジャーバージョン）で判定します。
新しい macOS が出たら（例年 9 月ごろ）更新してください。

**指標の対象 OS**: 各指標の `os = "windows"` / `os = "macos"` で対象 OS を指定します（省略時は両方）。
エディションは `OperatingSystemSKU` が既知のときは SKU で判定し、未知の SKU や取得できないときは OS 名（Caption）で判定します。
Pro Education と Pro for Workstations は Home/Pro と同じ終了日で判定します。

## 注意事項

- **Windows では管理者権限が必要です**（exe に管理者権限要求のマニフェストを埋め込んでいます）。Mac では不要です
- 機種によっては **摩耗度・エラー件数・バッテリーのサイクル数** が取得できず「取得不可」になります。
  その指標は採点から除外されます
- **システムログの保存期間が 30 日に満たない**場合は、画面の「注意」に表示されます。
  件数が少なめに出るため、グループポリシーなどでシステムログの最大サイズを大きくすることをおすすめします
- **予期しない再起動（41）** は、電源ボタン長押しでの強制終了でも記録されます
- **最終パッチ適用日** は `Win32_QuickFixEngineering`（`Get-HotFix` と同じ情報）から取得しています
- コード署名をしていないため、SmartScreen やウイルス対策ソフトが警告する場合があります。
  社内配布の際は除外設定やコード署名を検討してください

## リリース手順（開発者向け）

1. `Cargo.toml` の `version` を更新して `main` に push する（例: `0.1.0` → `0.2.0`）
2. GitHub Actions が Windows と macOS 上でテスト・ビルドし、`v0.2.0` のリリースを作成して
   Windows 用・Mac 用（Apple シリコン / Intel のユニバーサルバイナリ）の zip を添付します
   （同じバージョンのリリースが既にあれば何もしません。Actions 画面から手動実行も可能です）

## ソースからのビルド

Windows 上で Rust（MSVC ツールチェーン）をインストールし、次を実行します。
```
cargo build --release
```
`target\release\pc-health.exe` が生成されます。採点ロジックのテストは `cargo test` で実行できます。

Mac では Rust をインストールして同じく `cargo build --release` を実行すると `target/release/pc-health` が生成されます。

### ソース構成

| ファイル | 内容 |
|---|---|
| `config/pc_health.toml` | 評価設定（exe に埋め込み） |
| `src/collect/wmi_data.rs` | Windows: WMI からの収集（端末情報・ディスク・バッテリー・メモリ・安定性指数・パッチ） |
| `src/collect/events.rs` | イベントログの集計・起動時間の取得 |
| `src/collect/macos.rs` | macOS からの収集（system_profiler・ioreg・df・smartctl などの出力の解析） |
| `src/facts.rs` | 収集データ → 評価値への変換、OS サポート判定 |
| `src/scoring.rs` | 採点・ランク判定 |
| `src/report.rs` | 画面表示・JSON / CSV 出力 |
