# EPUB の読み込みから章生成までのベースライン

## 概要

共有 Rust コアの現行の処理を、合成 EPUB 5 件で各31回計測した。短い4件では六段階の合計時間の中央値が 66.748〜89.749 µs、64章の試料では 6.147 ms だった。64章の試料では、ZIP の検査と展開が各段階のうち最も長かった。これは本棚を実装する前のベースラインである。

## 測定経路

~~~mermaid
flowchart LR
  read["ファイル読み取り"] --> archive["ZIP 検査・展開"]
  archive --> package["パッケージ・目次解析"]
  package --> decode["spine デコード"]
  decode --> hash["SHA-256 計算"]
  hash --> render["章文書の生成"]
~~~

Mac Studio の Apple M1 Max（10コア、64 GB）で計測した。OS は macOS 27.0（26A428）、アーキテクチャーは arm64、Rust は stable 1.100.1。Megillah のコミットは `0a7799e`。`cargo +stable build --release --locked --offline` でデスクトップ機能なしの release ビルドを作った。

試料を表の順で処理し、それぞれ同じ CLI プロセスで spine 0 を31回計測した。描画設定は横組み、18 CSS px。各試行では EPUB を読み直した。OS のファイルキャッシュは消去せず、初回も集計に含めた。各段階の値は31回の中央値。合計は試行ごとに六段階の時間を足してから中央値と P95 を求めた。P95 は小さい方から30番目の値とした。

## 結果

すべての時間の単位は µs。入力バイト数は圧縮済み EPUB のサイズを示す。

| 試料 | 入力バイト | read_file | archive | package | decode_spine | sha256 | render_chapter | 合計中央値 | 合計 P95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 縦組み小説の試料 | 1,941 | 29.625 | 23.292 | 14.125 | 0.250 | 7.583 | 5.667 | 81.542 | 290.793 |
| 技術書の試料 | 1,944 | 28.583 | 25.958 | 15.375 | 0.250 | 7.708 | 6.333 | 87.999 | 223.623 |
| MathML 論文 | 1,944 | 25.250 | 19.500 | 10.500 | 0.167 | 6.958 | 4.583 | 66.748 | 108.583 |
| 画像を含む図録 | 2,202 | 31.417 | 26.750 | 15.584 | 0.250 | 7.875 | 8.084 | 89.749 | 656.126 |
| 64章の合成 EPUB | 355,808 | 143.791 | 3,465.042 | 187.708 | 618.416 | 1,338.167 | 152.417 | 6,146.959 | 9,120.459 |

短い試料は合計時間の P95 が中央値の約1.6〜7.3倍だった。この規模では、段階別の小さな差を一回の計測で比較しにくい。64章の試料では ZIP の検査と展開、SHA-256 計算、spine デコードの順に時間を使った。[全155試行の JSON](2026-12-13-epub-profile-samples.json)

## 再現条件

短い4件は[閲覧の再検証](../research/2026-12-13-epub-reader-recheck.md)で使った合成 EPUB と同じファイルである。64章の試料は、日本語の本文とルビを含む128段落を各章に置き、章番号と段落番号から生成した SHA-256 の16進文字列を各段落に付けた。ZIP 内は68件、展開サイズは1,312,922バイト、入力の SHA-256 は `b5896d1851bec71f9d2dfd67939e31660ec56d12d5281429220937b67c564934`。Ruby と Info-ZIP を使った試料の生成手順を末尾に記す。

~~~sh
cargo +stable build --release --locked --offline
for name in 01-vertical 02-technical 03-paper 04-catalog 64-chapters; do
  target/release/megillah profile "$name.epub" --spine 0 --runs 31 --format json > "$name.json"
done
~~~

## 測定範囲

対象はファイル読み取りと共有コアによる一章の生成である。プロセス起動、EPUBCheck、WebView の画面描画と書き出し、本棚の保存・一覧・再開はこの数値に含まれない。本棚の計測手順は [本棚計測の提案](../adr/0012-profile-bookshelf-operations.md) に記載した。

## 64章の試料の生成

空の作業ディレクトリで次を実行する。圧縮ツールや版が異なる場合、ZIP のバイト列が変わることがある。

~~~sh
mkdir -p fixture/META-INF fixture/EPUB
(
  cd fixture
  ruby <<'RUBY'
require "digest"
File.write("mimetype", "application/epub+zip")
File.write("META-INF/container.xml", <<~XML)
  <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
  <rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles>
  </container>
XML
manifest, spine, navigation = [], [], []
64.times do |chapter|
  id = format("c%02d", chapter)
  name = "#{id}.xhtml"
  manifest << %(<item id="#{id}" href="#{name}" media-type="application/xhtml+xml"/>)
  spine << %(<itemref idref="#{id}"/>)
  navigation << %(<li><a href="#{name}">第#{chapter + 1}章</a></li>)
  paragraphs = 128.times.map do |paragraph|
    value = Digest::SHA256.hexdigest("#{chapter}/#{paragraph}")
    "<p>本文のサンプルです。<ruby>読書<rt>どくしょ</rt></ruby>を続ける。 #{value}</p>"
  end
  File.write("EPUB/#{name}", <<~XML)
    <html xmlns="http://www.w3.org/1999/xhtml" lang="ja" xml:lang="ja">
    <head><title>第#{chapter + 1}章</title></head><body><h1>第#{chapter + 1}章</h1>
    #{paragraphs.join("\n")}
    </body></html>
  XML
end
File.write("EPUB/book.opf", <<~XML)
  <package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:identifier id="id">urn:megillah:profile:64-chapters</dc:identifier>
  <dc:title>読書計測試料</dc:title><dc:language>ja</dc:language>
  <meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>
  </metadata><manifest>
  <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  #{manifest.join("\n")}
  </manifest><spine>
  #{spine.join("\n")}
  </spine></package>
XML
File.write("EPUB/nav.xhtml", <<~XML)
  <html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <head><title>目次</title></head><body><nav epub:type="toc"><ol>
  #{navigation.join("\n")}
  </ol></nav></body></html>
XML
Dir.glob("{mimetype,META-INF/*,EPUB/*}").each do |path|
  timestamp = Time.utc(2026, 1, 1)
  File.utime(timestamp, timestamp, path)
end
RUBY
  export TZ=UTC LC_ALL=C
  zip -q -X -0 ../64-chapters.epub mimetype
  find META-INF EPUB -type f | sort | zip -q -X -9 ../64-chapters.epub -@
)
~~~

## 参考文献

- [共有 Rust コアのプロファイラ](../adr/0006-profile-epub-processing.md)
- [実測した Megillah のコミット](https://github.com/tett23/megillah/tree/0a7799e)
