# clip2xdts

CLIP STUDIO PAINT の `.clip` から、タイムシート `.xdts` / `.tdts` をまとめて書き出します。
クリスタ本体は不要で、PRO 版のファイルでも変換できます。CLI と GUI の両方があります。

## ビルド

    cargo build --release

できるもの:

- `target/release/clip2xdts`（CLI）
- `target/release/clip2xdts-gui`（GUI）

GUI だけ要らない場合は `cargo build --release -p clip2xdts` で CLI だけ作れます。

Windows 向けの exe は GitHub Actions の `Release` でも作れます。手で走らせると
`clip2xdts-windows-x64.zip`（CLI・GUI・README）が成果物として置かれ、`v` から
始まるタグを push すると、そのタグの Release に同じ zip が貼られます。どちらも
テストを通してからビルドします。

## GUI

    clip2xdts-gui

`.clip` ファイルかフォルダを窓に落として、形式を選んで「変換」を押すだけです。
フォルダはサブフォルダまで辿ります。出力先は既定で `.clip` と同じ場所、
ボタンから別のフォルダも選べます。日本語の表示には OS に入っているフォント
（Windows なら游ゴシック→メイリオ→MS ゴシックの順）を使います。

## CLI

    clip2xdts カット/*.clip            # 各 .clip の隣に .xdts を作る
    clip2xdts -o xdts/ カット/          # フォルダ内（サブフォルダ含む）の .clip を一括変換
    clip2xdts -f tdts カット/*.clip     # 東映 DTS 形式 (.tdts) で書き出す
    clip2xdts -f both カット/*.clip     # 両方の形式を書き出す
    clip2xdts --current-timeline a.clip  # 選択中のタイムラインだけを書き出す（既定は全部）
    clip2xdts -f tdts --tdts-one-file a.clip  # 兼用カットを 1 つの .tdts にまとめる
    clip2xdts --paper a.clip           # 紙のタイムシート（PNG）も書き出す
    clip2xdts --labels a.clip          # 中割ラベルから原画・中割参考・中割指示を付ける（p1）
    clip2xdts -j 4 ...                 # 同時に処理するファイル数を指定

## 出力形式

| 形式 | 中身 |
|---|---|
| `.xdts` | 汎用デジタルタイムシート version 5。CLIP STUDIO PAINT EX の標準書き出しと同じ |
| `.tdts` | 東映アニメーション デジタルタイムシート version 10 |

読み込みにも対応していて、書き出した `.xdts` / `.tdts` をそのまま読み返せます。

`--paper`（GUI では「紙のタイムシート」）を付けると、タイムシートの隣に紙のタイムシートの形の
PNG（A4・150dpi）も書き出します。セルの列が 5 本までは 1 枚 6 秒の A〜E、6 本以上は 1 枚 3 秒の
A〜J で、複数枚になると `a_1.png`・`a_2.png` … と分かれます。原画欄（ACTION）にはセルの切り替えを
丸囲みで、p1 の印があれば中割参考を三角囲みで、中割指示（`SYMBOL_TICK_1` / `_2`）を ・ と小さい ○ で
描きます。文字は OS の日本語フォントで描きます。

`--labels`（GUI では「中割ラベル」）を付けると、クリスタのトラックに付けた ○ ● のラベルから
xdts の p1 拡張の印を付けます。ラベルの無いセルの切り替えは原画（`OPTION_KEYFRAME`）、ラベルの
あるセルの切り替えは中割参考（`OPTION_REFERENCEFRAME`）、セルが切り替わらないコマのラベルは
中割指示（○ は `SYMBOL_TICK_1`、● は `SYMBOL_TICK_2`）になります。`.xdts` は `subversion: "p1"`
付きになるので、p1 を知らない読み手に渡すときは付けないでください。`--paper` と一緒に使うと、
紙のタイムシートの原画欄にもこれらが出ます。ライブラリからは `clip::Options { labels: true, .. }`、
ラベルの載せ方そのものは `clip2xdts_core::labels` にあります。

`.tdts` は `.xdts` と同系統の JSON（1 行目にマジック行）ですが、字下げは 4 スペースで、全体を
`timeSheets[]` で包み、セルに `fontColorId` が付き、文字色表・作業伝票の枠を持ちます。
`.clip` には作業伝票・作業者名・話数の情報が無いので、そこは東映 DTS の既定値（空）で埋めます。
改行はどちらの形式も LF です。以前は `.tdts` を version 7・CRLF で書いていましたが、
これは仕様書からの推測でした。東映 DTS が実際に保存したシートが見つかり、version 10・LF・
字下げ 4 スペースだと分かったので、共有クレート側で直っています。

## 出力の仕様（CLIP STUDIO PAINT EX の標準書き出しに合わせています）

- 親フォルダも含めて表示中のアニメーションフォルダだけを、レイヤーパレットの順に並べる
- 対象は全タイムライン。クリスタでは兼用カットはタイムラインごとに分かれるので、兼用の数だけ
  タイムシートが出る（どちらの形式も 1 カット 1 ファイル。カット番号・シーン番号は各タイムラインのもの）。
  選択中の 1 本だけにするには `--current-timeline`（GUI では「選択中のタイムラインだけ」）。
  以前の版の `--all-timelines` は今の既定なので、付けても何もしない
- `--tdts-one-file`（GUI では「TDTS を 1 ファイルに」）を付けると、兼用カットを 1 つの `.tdts`
  （`a.tdts`）にまとめる。東映 DTS が兼用カットを保存する形で、カットごとに `timeSheets[]` の要素が
  1 つ、カット番号もカットごと。`.xdts` は形式が 1 ファイル 1 カットなので、カットごとのまま
- タイムライン 1 本につき 1 ファイル。複数書き出すときは `a_sheet1.xdts` `a_sheet2.xdts` … と連番を付け、
  1 本だけのときは `a.xdts` のまま
- 最後のセルのあと、クリップの終端に空セル（SYMBOL_NULL_CELL）を置く

## 未対応

- 中割り・逆シートの記号、カメラフォルダ、サウンド欄（S0〜S9）
- `.tdts` の台詞欄（fieldId 3）・カメラ欄（fieldId 5）は空のまま出力する
- TDTS は公式仕様が非公開。共有クレートが東映 DTS の保存したシートに合わせて書く
- 途中に入る空セルの判定は推測による実装（未検証）
- `.clip` に無い項目（作業伝票・作業者名・話数・文字色）は東映 DTS の既定値で埋める

## 実ファイルでの確認

1 カット（タイムライン 1 本、セル欄 2 列）で、クリスタ EX が書き出した `.xdts` と
本ツールの出力が **バイト単位で完全に一致**した（どちらも 5,393 バイト、SHA-256 も同一）。
キーの並びや字下げまで同じものが出ます。

`.tdts` も、同じカットを東映 DTS 側で保存したファイルと突き合わせました。18,588 バイトが
**`cut` と `scene` の 2 か所以外すべて一致**します。この 2 つは `.clip` から取った値（どちらも
"1"）が入り、相手は空でした。アプリ側で誰も入力しなかった欄なので、`.clip` から
拾えるこの 2 つは入れたままにしています。頭 24 コマ・尻 48 コマのダミーコマも実機の値に合わせています。

出力した `.tdts` は東映 DTS 実機で開けることを確認済みです。

## 構成

4 つの crate のワークスペースです。変換の中身は `core` だけにあり、CLI と GUI は
その薄い皮です。XDTS / TDTS 自体の読み書きは共有クレート
[xdts](https://crates.io/crates/xdts)（[SehataKuro/xdts](https://github.com/SehataKuro/xdts)）
にあり、`core` の依存はこれ 1 つだけ
（xdts 側は依存ゼロなので、依存ツリーはこれで終わり）。GUI の依存（egui / rfd）は
`gui` の中だけに閉じています。

| crate | 内容 |
|---|---|
| `crates/core` | .clip の読み取りと XDTS / TDTS の組み立て。依存は `xdts` のみ |
| `crates/cli`  | `clip2xdts` コマンド |
| `crates/gui`  | `clip2xdts-gui`（egui / rfd） |
| `crates/paper` | タイムシート（`xdts::Sheet`）を紙のタイムシートの形の画像にする（image / ab_glyph）。CLI・GUI の `--paper` が使う。`core` は依存しない |

`crates/core` の中身:

| ファイル | 内容 |
|---|---|
| `clip.rs`    | .clip のチャンク読み取り、タイムラインから XDTS への変換 |
| `sqlite.rs`  | 読み取り専用の最小 SQLite リーダー |
| `inflate.rs` | zlib 展開 |
| `cmt.rs`     | TrackActionMixer（`cmt 0110 binc` 形式）のパーサー |
| `sheet.rs`   | 共有クレート `xdts` への薄い皮（書き出し・読み込み）と形式のテスト |
| `job.rs`     | 入力の収集と、ファイル単位の並列変換（CLI と GUI が共用） |
