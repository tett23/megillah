# ADR 0003: EPUB の表示を PNG と Canvas 用データに書き出す

Status: accepted-pending

## 文脈

EPUB の章を画像として比較したり、別のアプリケーションの Canvas 2D で同じ位置に描画したりしたい。
書き出しの入力は EPUB、spine の位置、表示領域、組み方向とする。
Canvas 用データには、Canvas に描く画像とその配置を格納する。

## 調査した事項

[ADR 0001](0001-epub-reader.md) の実装は、共通の Rust コアで書籍内の参照を解決し、隔離した WebView に章を表示する。
現行の公開 API は表示用 HTML と CSS を返す。
macOS の単体版バイナリはファイルを開いてウィンドウを表示する。
WebKit の公開 API には、表示領域の画像を得るスナップショットがある。
Canvas 2D はデコードした画像を指定した位置へ描ける。 [実装](https://github.com/tett23/megillah/tree/128e337d2860d80a08711965f5f500c2b7d764c8/src)・[WebKit のスナップショット API](https://developer.apple.com/documentation/webkit/wkwebview/takesnapshot(with:completionhandler:))・[Canvas 2D の画像描画](https://html.spec.whatwg.org/multipage/canvas.html#drawing-images)

## 実装すること

`megillah export` は選んだ章の一つの表示領域を書き出す。
章は 0 始まりの spine のインデックスで選ぶ。
`--anchor` があれば、その ID の要素が組み方向に沿った表示領域の開始側にくるようにスクロールする。
文書末尾に近い場合はスクロール可能な範囲に収める。
`--anchor` を省いた場合は章の先頭を使う。

書き出しでは共有レンダラーの章文書を使う。
指定した幅、高さ、組み方向、文字サイズで、ツールバーを含まない表示領域を用意する。
書籍内の画像とフォントの読み込みが完了した時点の表示を、ライトモードと白背景でキャプチャする。
スクリプトと外部通信の制限は [ADR 0001](0001-epub-reader.md) の表示部と共通とする。
初版は macOS で、アプリの読書ウィンドウやファイル選択ダイアログを出さずに実行する。
実行環境でスナップショットを取得できなければ診断を返す。

PNG と Canvas 用データは、一回の書き出しで得た同じ sRGB の画像から生成する。
PNG は表示領域全体の画像とする。
出力寸法は CSS ピクセルで指定した寸法に `--scale` を掛けて求め、ホスト画面の倍率からは求めない。
Canvas 用データには画像を最大 512 × 512 出力ピクセルの PNG タイルに分け、左上を原点とする出力ピクセル座標を付ける。
呼び出し側は Canvas の描画バッファを指定の大きさに初期化し、タイルを等倍で配置する。
JSON と CBOR は同じデータを持ち、JSON は PNG バイト列を Base64、CBOR はバイト文字列で表す。

CBOR は一つの文書にまとめる形式と、`--stream` で CBOR Sequence にする形式を用意する。
`--stream` は `--format cbor` で指定でき、標準出力とファイルの両方に対応する。
ストリームはヘッダー、タイル列、終了レコードの順とし、準備できたタイルから出力する。
呼び出し側は EOF を待たずにタイルを描画できる。
標準出力はヘッダーとタイルの各レコードの後でフラッシュする。
キャプチャ後の処理ではタイルごとに PNG をエンコードし、ストリーム全体をメモリに組み立てない。
終了レコードとタイル数が揃ったときに書き出しが確定し、途中で切れた出力は未完了として扱う。 [RFC 8742](https://www.rfc-editor.org/rfc/rfc8742.html#section-2)

入力の上限は共有コアの上限を使う。
出力の幅と高さはそれぞれ 1 以上 8192 出力ピクセル以下とし、総画素数を 16777216 以下とする。
出力先が入力 EPUB と同じファイルを指す場合はエラーにする。
引数、章、アンカー、画素数を確かめ、スナップショットの取得が成功してから出力を始める。
ファイルへの出力はエンコードと書き込みが完了してから、同じディレクトリの一時ファイルを公開先へ置き換える。
標準出力の CBOR ストリームでは、途中で失敗した場合は終了レコードを書かずに終了する。
失敗時は標準エラーに診断を出し、終了コードを非ゼロにする。

## 実装しないこと

版 1 の Canvas 用データは、固定した表示領域を再生するためのタイル形式とする。
ベクター描画命令、字形の再配置、テキスト選択、章全体の自動改ページは別の形式で扱う。

## 型とデータ構造

Canvas 用データの `version` は初版で 1 とする。
`width` と `height` は Canvas の描画バッファの寸法であり、タイルの座標と寸法も出力ピクセルで表す。
タイルは上から下、同じ行では左から右の順に並べる。
右端と下端では表示領域に収まる寸法までタイルを切り詰める。
整数は非負の 32 ビット整数の範囲とし、SHA-256 は小文字の 16 進数 64 桁とする。

```text
CanvasExport = {
  version: 1,
  sha256: Hex64,
  spineIndex: UInt32,
  anchor: Text | null,
  width: UInt32,
  height: UInt32,
  scale: 1 | 2,
  tiles: [Tile, ...]
}
Tile = { x: UInt32, y: UInt32, width: UInt32, height: UInt32, png: Bytes }
Header = CanvasExport のうち tiles 以外の全フィールド
StreamRecord = ["header", Header]
             | ["tile", Tile]
             | ["end", UInt32]  # 書き出したタイル数
```

各レコードは独立した CBOR データ項目とする。
ストリームを読む側は、ヘッダー一つ、宣言した寸法を覆うタイル、タイル数が一致する終了レコード一つをこの順で受け取ったときに完了とする。

## CLI の呼び出しとヘルプ

```sh
megillah export book.epub --format png --spine 0 --width 1200 --height 900 --output page.png
megillah export book.epub --format json --spine 2 --anchor note --output chapter.canvas.json
megillah export book.epub --format cbor --writing-mode vertical --scale 2 --output - > chapter.canvas.cbor
megillah export book.epub --format cbor --stream --output - > chapter.canvas.cborseq
megillah export --help
```

```text
Usage: megillah export <EPUB> --format <png|json|cbor> --output <FILE|->

Options:
  --spine <INDEX>                Zero-based spine index [default: 0]
  --anchor <ID>                  Start near an element in the selected chapter
  --width <PX>                   Viewport width in CSS pixels [default: 1200]
  --height <PX>                  Viewport height in CSS pixels [default: 900]
  --scale <1|2>                  Output pixels per CSS pixel [default: 1]
  --font-size <PX>                Text size in CSS pixels [default: 18, range: 10–48]
  --writing-mode <horizontal|vertical>
                                 Reading direction [default: horizontal]
  --stream                       Write a CBOR Sequence [requires --format cbor]
  -h, --help                     Show this help
```

## 不変条件

- I1: 同じスナップショットから作った JSON と CBOR を復号すると、タイルの座標、寸法と PNG バイト列が一致する。
- I2: タイルは出力領域を隙間や重複なしで覆い、等倍で描画した画素は同じスナップショットを PNG として書き出した画素と一致する。
- I3: 存在しない章やアンカー、上限を超える入力、入力と同じ出力先を拒み、ファイルを変更せず標準出力に成果物を書かない。
- I4: ストリームの各タイルは受信順にデコードでき、終了レコードまで受け取った結果は通常の CBOR と同じタイル列になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 513 × 512 出力ピクセル | 幅 512 と幅 1 のタイルで覆う | I1, I2 |
| 4096 × 4096 と 4096 × 4097 出力ピクセル | 前者を受け付け、後者は上限超過を返す | I3 |
| 章が一つの本に spine 0 と 1 を指定 | 0 は書き出し、1 は章が見つからない旨を返す | I3 |
| 存在しないアンカー | アンカーが見つからない旨を返す | I3 |
| 出力パスが入力 EPUB を指す | エラーを返し、入力の SHA-256 が一致する | I3 |
| CBOR ストリームを途中まで受信 | 届いたタイルは再生でき、書き出しは未完了として扱う | I4 |
| 終了レコードのタイル数が実数と異なる | 未完了として扱う | I4 |
| `--format json --stream` | 引数のエラーを返し、出力を始めない | I3 |

## 受けいれ条件

- A1: 同じ縦組み EPUB の指定アンカーを PNG、JSON、CBOR に書き出せる。
- A2: ブラウザーで JSON と CBOR をそれぞれ復号して Canvas 2D に描き、論文の式と図録の画像を PNG と同じ位置に表示できる。
- A3: 複数タイルを含む章を `--stream --output -` で書き出し、終了レコードを読む前に最初のタイルを描画できる。

## テスト設計

I1 から I4 は、`adr0003_i1_same_tiles`、`adr0003_i2_replayed_pixels`、`adr0003_i3_failed_export`、`adr0003_i4_stream` で確かめる。
画素の比較では一つの入力画像から三形式を作り、PNG のデコード後の画素を比較する。
ストリームのテストでは送信側がまだ終了レコードを出していない間に受信側で最初のタイルを復号し、途中終了と正常終了を照合する。
CLI のテストは実機で縦組み EPUB を三形式に書き出し、寸法とアンカーの表示を照合する。
ブラウザーのテストは論文と図録のタイルを別々にデコードして描画し、画素を照合する。
異なる OS や WebKit 版をまたぐ結果の比較では、出力条件とその環境を記録する。

## トレードオフ

タイルは共通レンダラーの縦組み、ルビ、数式と画像を Canvas に持ち込める。
JSON の Base64 とタイルのメタデータには、単一の PNG より追加の容量がかかる。
ベクターとして拡大や編集をする用途では、レイアウト済みの字形や図形を扱う別のデータ形式が必要になる。

## 参考文献

- [ADR 0001](0001-epub-reader.md)
- [Apple WebKit のスナップショット API](https://developer.apple.com/documentation/webkit/wkwebview/takesnapshot(with:completionhandler:))
- [WHATWG HTML Standard の Canvas 2D](https://html.spec.whatwg.org/multipage/canvas.html#drawing-images)
- [RFC 8949 の CBOR](https://www.rfc-editor.org/rfc/rfc8949.html)
- [RFC 8742 の CBOR Sequence](https://www.rfc-editor.org/rfc/rfc8742.html)
