use super::*;
use base64::Engine;
use std::io::{Cursor, Write};

fn image(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, (x ^ y) as u8, 255]))
        .collect()
}

fn header(width: u32, height: u32) -> codec::Header<'static> {
    codec::Header::new(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        2,
        Some("note"),
        width,
        height,
        1,
    )
}

#[test]
fn adr0003_i1_same_tiles() {
    let rgba = image(513, 512);
    let header = header(513, 512);
    let mut json = Vec::new();
    let mut cbor = Vec::new();
    codec::write(&mut json, Format::Json, false, &header, &rgba).unwrap();
    codec::write(&mut cbor, Format::Cbor, false, &header, &rgba).unwrap();
    let mut input = Cbor::new(&cbor);
    let cbor = input.item();
    assert!(input.rest.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json, cbor);
    let tiles = json["tiles"].as_array().unwrap();
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles[0]["width"], 512);
    assert_eq!(tiles[1]["x"], 512);
    assert_eq!(tiles[1]["width"], 1);
    assert_eq!(json["anchor"], "note");
    assert_eq!(json["spineIndex"], 2);
}

#[test]
fn adr0003_i2_replayed_pixels() {
    let (width, height) = (513, 514);
    let rgba = image(width, height);
    let header = header(width, height);
    let mut png = Vec::new();
    let mut json = Vec::new();
    codec::write(&mut png, Format::Png, false, &header, &rgba).unwrap();
    codec::write(&mut json, Format::Json, false, &header, &rgba).unwrap();

    let mut restored = vec![0; rgba.len()];
    let mut seen = vec![false; (width * height) as usize];
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let tiles = json["tiles"].as_array().unwrap();
    assert_eq!(
        tiles
            .iter()
            .map(|tile| (number(tile, "x"), number(tile, "y")))
            .collect::<Vec<_>>(),
        [(0, 0), (512, 0), (0, 512), (512, 512)]
    );
    for tile in tiles {
        let x = number(tile, "x");
        let y = number(tile, "y");
        let w = number(tile, "width");
        let h = number(tile, "height");
        let bytes = BASE64.decode(tile["png"].as_str().unwrap()).unwrap();
        let (png_width, png_height, pixels) = decode_png(&bytes);
        assert_eq!((png_width, png_height), (w as u32, h as u32));
        for row in 0..h {
            for column in 0..w {
                let pixel = (y + row) * width as usize + x + column;
                assert!(!seen[pixel]);
                seen[pixel] = true;
            }
            let output = ((y + row) * width as usize + x) * 4;
            restored[output..output + w * 4]
                .copy_from_slice(&pixels[row * w * 4..(row + 1) * w * 4]);
        }
    }
    assert!(seen.into_iter().all(|seen| seen));
    assert_eq!(decode_png(&png), (width, height, restored));
    assert_eq!(decode_png(&png).2, rgba);
}

#[test]
fn adr0003_i3_failed_export() {
    fn args(extra: &[&str]) -> Vec<OsString> {
        ["book.epub", "--format", "png", "--output", "-"]
            .into_iter()
            .chain(extra.iter().copied())
            .map(OsString::from)
            .collect()
    }
    assert!(parse(args(&["--width", "4096", "--height", "4096"]).into_iter()).is_ok());
    assert!(parse(args(&["--width", "4096", "--height", "4097"]).into_iter()).is_err());
    assert!(
        parse(args(&["--width", "4097", "--height", "1", "--scale", "2"]).into_iter()).is_err()
    );
    assert!(parse(args(&["--width", "0"]).into_iter()).is_err());
    assert!(parse(args(&["--stream"]).into_iter()).is_err());
    assert!(parse(args(&["--scale", "3"]).into_iter()).is_err());

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    fs::write(
        &input,
        include_bytes!("../../../fuzz/seeds/open_epub/minimal.epub"),
    )
    .unwrap();
    let source = fs::canonicalize(&input).unwrap();
    let input_metadata = fs::metadata(&source).unwrap();
    assert!(reject_same_file(&source, &input_metadata, &input).is_err());
    let link = dir.path().join("hardlink");
    fs::hard_link(&input, &link).unwrap();
    #[cfg(unix)]
    assert!(reject_same_file(&source, &input_metadata, &link).is_err());
    #[cfg(unix)]
    {
        let symbolic = dir.path().join("symlink");
        std::os::unix::fs::symlink(&input, &symbolic).unwrap();
        assert!(reject_same_file(&source, &input_metadata, &symbolic).is_err());
    }

    let mut command = match parse(args(&[]).into_iter()).unwrap() {
        Action::Export(options) => options,
        Action::Help => panic!("expected export"),
    };
    command.input = input.clone();
    command.spine_index = 1;
    assert!(
        prepare(&command)
            .unwrap_err()
            .to_string()
            .contains("chapter")
    );
    command.spine_index = 0;
    command.anchor = Some("missing-anchor".to_owned());
    assert!(
        prepare(&command)
            .unwrap_err()
            .to_string()
            .contains("anchor")
    );
    command.anchor = None;
    assert!(prepare(&command).is_ok());

    let output = dir.path().join("result.png");
    fs::write(&output, b"old image").unwrap();
    let failed = atomic_write(&output, &source, &input_metadata, |file| {
        file.write_all(b"partial data")?;
        Err(io::Error::other("simulated failure").into())
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(&output).unwrap(), b"old image");
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        if cfg!(unix) { 4 } else { 3 }
    );
}

#[test]
fn adr0003_i4_stream() {
    let header = header(513, 512);
    let rgba = image(513, 512);
    let mut sequence = RecordSink::default();
    let mut cbor = Vec::new();
    codec::write(&mut cbor, Format::Cbor, false, &header, &rgba).unwrap();
    codec::write(&mut sequence, Format::Cbor, true, &header, &rgba).unwrap();
    assert_eq!(sequence.records.len(), 4);
    let mut standard = Cbor::new(&cbor);
    let standard = standard.item();
    assert!(completed(&sequence.records));
    assert_eq!(
        sequence.first_tile,
        Some(serde_json::json!(["tile", standard["tiles"][0]]))
    );
    assert_eq!(
        Cbor::new(&sequence.records[2]).item(),
        serde_json::json!(["tile", standard["tiles"][1]])
    );
    assert!(!completed(&sequence.records[..2]));
    let mut wrong_count = sequence.records.clone();
    *wrong_count.last_mut().unwrap().last_mut().unwrap() = 3;
    assert!(!completed(&wrong_count));

    let mut interrupted = RecordSink {
        fail_after: Some(2),
        ..Default::default()
    };
    assert!(codec::write(&mut interrupted, Format::Cbor, true, &header, &rgba).is_err());
    assert_eq!(interrupted.records, sequence.records[..2]);
    assert!(!completed(&interrupted.records));
}

#[derive(Default)]
struct RecordSink {
    pending: Vec<u8>,
    records: Vec<Vec<u8>>,
    fail_after: Option<usize>,
    first_tile: Option<serde_json::Value>,
}

impl Write for RecordSink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.fail_after == Some(self.records.len()) {
            return Err(io::Error::other("simulated failure"));
        }
        self.pending.extend(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.records.len() == 1 {
            // Deliver the first tile before the sender can write the next record.
            let mut decoder = Cbor::new(&self.pending);
            self.first_tile = Some(decoder.item());
            assert!(decoder.rest.is_empty());
        }
        self.records.push(std::mem::take(&mut self.pending));
        Ok(())
    }
}

fn completed(records: &[Vec<u8>]) -> bool {
    let Some((first, remaining)) = records.split_first() else {
        return false;
    };
    let Some((last, middle)) = remaining.split_last() else {
        return false;
    };
    Cbor::new(first).item()[0] == "header"
        && middle
            .iter()
            .all(|record| Cbor::new(record).item()[0] == "tile")
        && Cbor::new(last).item() == serde_json::json!(["end", middle.len()])
}

fn number(value: &serde_json::Value, key: &str) -> usize {
    value[key].as_u64().unwrap().try_into().unwrap()
}

fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut output = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut output).unwrap();
    output.truncate(info.buffer_size());
    (info.width, info.height, output)
}

// A reader for the independently decoded subset present in the fixtures.
struct Cbor<'a> {
    rest: &'a [u8],
}
impl<'a> Cbor<'a> {
    fn new(rest: &'a [u8]) -> Self {
        Self { rest }
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        head
    }
    fn item(&mut self) -> serde_json::Value {
        use serde_json::Value;
        let first = self.take(1)[0];
        if first == 0xf6 {
            return Value::Null;
        }
        let n = match first & 31 {
            small @ 0..=23 => small as usize,
            24 => self.take(1)[0] as usize,
            25 => u16::from_be_bytes(self.take(2).try_into().unwrap()) as usize,
            26 => u32::from_be_bytes(self.take(4).try_into().unwrap()) as usize,
            _ => panic!("unexpected CBOR item width"),
        };
        match first >> 5 {
            0 => Value::from(n),
            2 => Value::from(BASE64.encode(self.take(n))),
            3 => Value::from(std::str::from_utf8(self.take(n)).unwrap()),
            4 => Value::Array((0..n).map(|_| self.item()).collect()),
            5 => Value::Object(
                (0..n)
                    .map(|_| (self.item().as_str().unwrap().into(), self.item()))
                    .collect(),
            ),
            _ => panic!("unexpected CBOR major type"),
        }
    }
}
