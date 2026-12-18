# 文庫本規模（1p・100p・300p・500p）の EPUB 読み込みと章生成の計測

## 概要

文庫本（1 ページあたり約 600 字の縦組み相当）を模した 1p、100p、300p、500p の合成 EPUB 3.3 を `megillah profile` で各 31 回計測した。
六段階の合計時間の中央値は、1p が 106.707 µs、100p が 747.290 µs、300p が 1,691.958 µs、500p が 2,426.375 µs であり、500p 規模でも約 2.4 ms で第 1 章の描画文書まで生成できた。
ページ数の増加に伴って最も比率が高まった段階は全章を UTF-8 へ復号する `decode_spine` であり、500p では合計の約半数（1,225.041 µs）を占めた。

## 測定経路

```mermaid
flowchart LR
  read["read_file（ファイル読み取り）"] --> archive["archive（ZIP 検査・展開）"]
  archive --> package["package（パッケージ・目次解析）"]
  package --> decode["decode_spine（spine デコード）"]
  decode --> hash["sha256（SHA-256 計算）"]
  hash --> render["render_chapter（第 1 章の文書生成）"]
```

## 環境と方法

Apple M1 Max（64 GB メモリ）、macOS 27.0（26A428, arm64）、Rust `1.100.1`（`20ddd0171`）で計測した。
Megillah の対象コミットは `dca181d` とし、`CARGO_INCREMENTAL=0 cargo +stable build --release --locked` でデスクトップ機能なしの release バイナリを作成した。

文庫本の組版密度を 1 ページあたり約 600 字（40 字 × 15 行相当）と仮置きし、ルビを含む約 60 字の日本語段落を 1 ページあたり 10 段落配置した合成 EPUB 3.3 を 4 件作成した。
各試料は `writing-mode: vertical-rl` のスタイルシートと `page-progression-direction="rtl"` を持つ。
章構成は 1p（1 章 × 1p）、100p（10 章 × 10p）、300p（20 章 × 15p）、500p（25 章 × 20p）とした。

各試料に対し `target/release/megillah profile <EPUB> --spine 0 --runs 31 --format json` を実行し、各段階の 31 回の中央値と、試行ごとの六段階合計の中央値および P95（小さい方から 30 番目の値）を算出した。
OS のファイルキャッシュは消去せず、初回試行も集計に含めた。

## 結果

すべての時間の単位は µs（マイクロ秒）である。`入力バイト` は ZIP 圧縮後の EPUB ファイルサイズを示す。

| 試料 | 章数 × 頁/章 | 入力バイト | read_file | archive | package | decode_spine | sha256 | render_chapter | 合計中央値 | 合計 P95 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1p（10 段落） | 1 × 1p | 1,978 | 26.709 | 23.042 | 13.708 | 2.625 | 7.167 | 31.959 | 106.707 | 349.666 |
| 100p（1,000 段落） | 10 × 10p | 10,424 | 35.208 | 139.750 | 27.875 | 245.375 | 35.750 | 260.125 | 747.290 | 1,315.499 |
| 300p（3,000 段落） | 20 × 15p | 22,982 | 55.042 | 306.291 | 64.666 | 742.666 | 78.667 | 398.000 | 1,691.958 | 2,537.459 |
| 500p（5,000 段落） | 25 × 20p | 32,867 | 62.833 | 431.000 | 66.625 | 1,225.041 | 112.250 | 517.083 | 2,426.375 | 4,217.625 |

## 観察と限界

1p から 500p まで、全段階の合計中央値はページ数にほぼ比例して増加し、500p でも 2.426 ms、P95 でも 4.218 ms に収まった。
`decode_spine` は書籍全体の spine を走査するため、ページ数に応じて 2.625 µs（1p）から 1,225.041 µs（500p）まで線形に増え、500p では最も時間を要する段階となった。
一方、`render_chapter` は指定した 1 章（`spine 0`）のみを対象とするため、1 章あたりのページ数（1p → 10p → 15p → 20p）に応じて 31.959 µs から 517.083 µs へ増加した。

今回の試料は同一段落の繰り返しで構成したため ZIP 圧縮率が高く、500p でも圧縮後サイズが 32,867 バイトにとどまった。
実際の商業文庫 EPUB のように語彙が多様で圧縮率が低い本文や、挿絵・埋め込みフォントを含む書籍では、`read_file`、`archive`（ZIP 展開）、`sha256` の時間が今回より増える。
また、本計測にはプロセス起動時間、WebView による画面描画、本棚の保存・一覧処理は含まれない。

## 再現条件

- 1p: SHA-256 `add03271163954cc1bdac9b28fe2e6b6a1c9c5626fd0c23f38625e5dd6e6c3ec`
- 100p: SHA-256 `07fe6d18ae75ef51d9299a4581eae1df840ac09800b0ab204713eb29ae781261`
- 300p: SHA-256 `84972a18bd169f7c8e3645f19a1b62d1100d6965268d8cd038d23f10283cbe3a`
- 500p: SHA-256 `b82efaf6c1476ef6ad5a8a601be69d36f9a6ca50d0791dec959c27eef79c582d`

```sh
CARGO_INCREMENTAL=0 cargo +stable build --release --locked
for name in bunko-001p bunko-100p bunko-300p bunko-500p; do
  target/release/megillah profile "${name}.epub" --spine 0 --runs 31 --format json > "${name}.json"
done
```

## 参考文献

- [P1] Megillah 仕様書（EPUB profiling 節）、コミット `dca181d`、[specifications.md](../specifications.md)
- [P2] EPUB の処理段階プロファイル設計、[ADR 0006](../adr/0006-profile-epub-processing.md)
- [P3] ベースライン計測記録、[2026-12-13-epub-profile.md](../benchmarks/2026-12-13-epub-profile.md)
