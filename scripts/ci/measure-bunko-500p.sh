#!/usr/bin/env sh
set -eu

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)

if [ -n "${MEGILLAH_BIN:-}" ]; then
  bin=$MEGILLAH_BIN
else
  bin="$root/target/release/megillah"
  if [ ! -x "$bin" ]; then
    (
      cd "$root"
      CARGO_INCREMENTAL=0 cargo +stable build --release --locked >&2
    )
  fi
fi

if [ ! -x "$bin" ]; then
  printf 'megillah binary not found or not executable: %s\n' "$bin" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

python3 - "$tmp/bunko-500p.epub" <<'PY'
import sys
import zipfile

out_path = sys.argv[1]
chapters = 25
pages_per_chapter = 20
paras_per_page = 10

paragraph = (
    "<p><ruby>漢<rt>かん</rt></ruby><ruby>字<rt>じ</rt></ruby>と"
    "<ruby>仮名<rt>かな</rt></ruby>が織り成す文庫本の標準的な一行六十文字程度の日本語段落を"
    "ここに配置して五百ページ相当の負荷を再現する。</p>"
)
chapter_body = "\n".join([paragraph] * (pages_per_chapter * paras_per_page))

manifest_items = [
    '<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
    '<item id="css" href="style.css" media-type="text/css"/>',
]
spine_items = []
nav_items = []
for idx in range(1, chapters + 1):
    cid = f"ch{idx:02d}"
    href = f"chapter{idx:02d}.xhtml"
    manifest_items.append(
        f'<item id="{cid}" href="{href}" media-type="application/xhtml+xml"/>'
    )
    spine_items.append(f'<itemref idref="{cid}"/>')
    nav_items.append(f'<li><a href="{href}">第{idx}章</a></li>')

container_xml = """<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/package.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"""

package_opf = f"""<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id" xml:lang="ja">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="pub-id">urn:uuid:00000000-0000-0000-0000-000000000500</dc:identifier>
    <dc:title>Bunko 500p Fixture</dc:title>
    <dc:language>ja</dc:language>
    <meta property="dcterms:modified">2026-12-18T00:00:00Z</meta>
  </metadata>
  <manifest>
    {"".join(manifest_items)}
  </manifest>
  <spine page-progression-direction="rtl">
    {"".join(spine_items)}
  </spine>
</package>
"""

nav_xhtml = f"""<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja">
<head><title>目次</title></head>
<body>
  <nav epub:type="toc">
    <h1>目次</h1>
    <ol>{"".join(nav_items)}</ol>
  </nav>
</body>
</html>
"""

style_css = """html { writing-mode: vertical-rl; }
body { font-family: serif; line-height: 1.75; }
"""

with zipfile.ZipFile(out_path, "w") as zf:
    info = zipfile.ZipInfo("mimetype")
    info.compress_type = zipfile.ZIP_STORED
    zf.writestr(info, "application/epub+zip")
    zf.writestr("META-INF/container.xml", container_xml, zipfile.ZIP_DEFLATED)
    zf.writestr("OEBPS/package.opf", package_opf, zipfile.ZIP_DEFLATED)
    zf.writestr("OEBPS/nav.xhtml", nav_xhtml, zipfile.ZIP_DEFLATED)
    zf.writestr("OEBPS/style.css", style_css, zipfile.ZIP_DEFLATED)
    for idx in range(1, chapters + 1):
        xhtml = f"""<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="ja">
<head>
  <title>第{idx}章</title>
  <link rel="stylesheet" type="text/css" href="style.css"/>
</head>
<body>
  <h1>第{idx}章</h1>
  {chapter_body}
</body>
</html>
"""
        zf.writestr(f"OEBPS/chapter{idx:02d}.xhtml", xhtml, zipfile.ZIP_DEFLATED)
PY

"$bin" profile "$tmp/bunko-500p.epub" --spine 0 --runs 31 --format json > "$tmp/profile.json"

python3 - "$tmp/profile.json" <<'PY'
import json
import sys

with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)

samples = data.get("samples")
if not isinstance(samples, list) or not samples:
    raise SystemExit("missing samples in profile output")

stages = ("read_file", "archive", "package", "decode_spine", "sha256", "render_chapter")
totals = sorted(sum(int(sample[stage]) for stage in stages) for sample in samples)
mid = len(totals) // 2
if len(totals) % 2 == 1:
    med_ns = float(totals[mid])
else:
    med_ns = (totals[mid - 1] + totals[mid]) / 2.0

print(f"{med_ns / 1_000_000.0:.3f}")
PY
