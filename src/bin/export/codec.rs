use super::{BASE64, Format};
use base64::Engine;
use flate2::{Compression, write::ZlibEncoder};
use serde::Serialize;
use std::io::{self, Write};

const TILE_SIZE: u32 = 512;
const BYTES_PER_PIXEL: usize = 4;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Header<'a> {
    version: u32,
    sha256: &'a str,
    spine_index: u32,
    anchor: Option<&'a str>,
    width: u32,
    height: u32,
    scale: u32,
}

impl<'a> Header<'a> {
    pub(super) fn new(
        sha256: &'a str,
        spine_index: u32,
        anchor: Option<&'a str>,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Self {
        Self {
            version: 1,
            sha256,
            spine_index,
            anchor,
            width,
            height,
            scale,
        }
    }

    fn tiles(&self) -> impl Iterator<Item = Region> {
        (0..self.height)
            .step_by(TILE_SIZE as usize)
            .flat_map(move |y| {
                (0..self.width)
                    .step_by(TILE_SIZE as usize)
                    .map(move |x| Region {
                        x,
                        y,
                        width: TILE_SIZE.min(self.width - x),
                        height: TILE_SIZE.min(self.height - y),
                    })
            })
    }
}

#[derive(Serialize)]
struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    fn rows<'a>(&self, rgba: &'a [u8], stride: u32) -> impl Iterator<Item = &'a [u8]> {
        let first = ((self.y * stride + self.x) as usize) * BYTES_PER_PIXEL;
        let width = self.width as usize * BYTES_PER_PIXEL;
        let stride = stride as usize * BYTES_PER_PIXEL;
        (0..self.height as usize).map(move |row| {
            let start = first + row * stride;
            &rgba[start..start + width]
        })
    }
}

#[derive(Serialize)]
struct JsonTile {
    #[serde(flatten)]
    region: Region,
    png: String,
}

pub(super) fn write(
    out: &mut impl Write,
    format: Format,
    stream: bool,
    header: &Header<'_>,
    rgba: &[u8],
) -> io::Result<()> {
    let size = header.width as usize * header.height as usize * BYTES_PER_PIXEL;
    if size != rgba.len() {
        return Err(io::Error::other("unexpected snapshot size"));
    }
    match format {
        Format::Png => png(
            out,
            &Region {
                x: 0,
                y: 0,
                width: header.width,
                height: header.height,
            },
            rgba,
            header.width,
        ),
        Format::Json => json(out, header, rgba),
        Format::Cbor => cbor(out, header, rgba, stream),
    }
}

fn json(out: &mut impl Write, header: &Header<'_>, rgba: &[u8]) -> io::Result<()> {
    let mut prefix = serde_json::to_vec(header)?;
    prefix.pop();
    out.write_all(&prefix)?;
    out.write_all(b",\"tiles\":[")?;
    for (i, region) in header.tiles().enumerate() {
        if i != 0 {
            out.write_all(b",")?;
        }
        let mut image = Vec::new();
        png(&mut image, &region, rgba, header.width)?;
        let tile = JsonTile {
            region,
            png: BASE64.encode(image),
        };
        serde_json::to_writer(&mut *out, &tile)?;
    }
    out.write_all(b"]}")
}

fn cbor(out: &mut impl Write, header: &Header<'_>, rgba: &[u8], stream: bool) -> io::Result<()> {
    let count = header.width.div_ceil(TILE_SIZE) * header.height.div_ceil(TILE_SIZE);
    let mut writer = Cbor(out);
    if stream {
        writer.record("header")?;
        writer.head(5, 7)?;
    } else {
        writer.head(5, 8)?;
    }
    writer.number_field("version", header.version)?;
    writer.text("sha256")?;
    writer.text(header.sha256)?;
    writer.number_field("spineIndex", header.spine_index)?;
    writer.text("anchor")?;
    match header.anchor {
        Some(anchor) => writer.text(anchor)?,
        None => writer.0.write_all(&[0xf6])?,
    }
    writer.number_field("width", header.width)?;
    writer.number_field("height", header.height)?;
    writer.number_field("scale", header.scale)?;
    if stream {
        writer.0.flush()?;
    } else {
        writer.text("tiles")?;
        writer.head(4, count)?;
    }
    let mut encoded = Vec::new();
    for region in header.tiles() {
        encoded.clear();
        png(&mut encoded, &region, rgba, header.width)?;
        if stream {
            writer.record("tile")?;
        }
        writer.head(5, 5)?;
        writer.number_field("x", region.x)?;
        writer.number_field("y", region.y)?;
        writer.number_field("width", region.width)?;
        writer.number_field("height", region.height)?;
        writer.text("png")?;
        writer.head(2, encoded.len() as u32)?;
        writer.0.write_all(&encoded)?;
        if stream {
            writer.0.flush()?;
        }
    }
    if stream {
        writer.record("end")?;
        writer.head(0, count)?;
        writer.0.flush()?;
    }
    Ok(())
}

// Only the CBOR types used by CanvasExport are written here.
struct Cbor<W>(W);

impl<W: Write> Cbor<W> {
    fn head(&mut self, major: u8, value: u32) -> io::Result<()> {
        let prefix = major << 5;
        match value {
            0..=23 => self.0.write_all(&[prefix | value as u8]),
            24..=0xff => self.0.write_all(&[prefix | 24, value as u8]),
            0x100..=0xffff => {
                self.0.write_all(&[prefix | 25])?;
                self.0.write_all(&(value as u16).to_be_bytes())
            }
            _ => {
                self.0.write_all(&[prefix | 26])?;
                self.0.write_all(&value.to_be_bytes())
            }
        }
    }

    fn text(&mut self, text: &str) -> io::Result<()> {
        self.head(3, text.len() as u32)?;
        self.0.write_all(text.as_bytes())
    }

    fn number_field(&mut self, key: &str, value: u32) -> io::Result<()> {
        self.text(key)?;
        self.head(0, value)
    }

    fn record(&mut self, kind: &str) -> io::Result<()> {
        self.head(4, 2)?;
        self.text(kind)
    }
}

fn png(out: &mut impl Write, region: &Region, rgba: &[u8], stride: u32) -> io::Result<()> {
    out.write_all(b"\x89PNG\r\n\x1a\n")?;
    let mut ihdr = [0; 13];
    ihdr[..4].copy_from_slice(&region.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&region.height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    chunk(out, b"IHDR", &ihdr)?;
    chunk(out, b"sRGB", &[0])?;

    let target = Idat {
        out,
        buffer: Vec::with_capacity(64 * 1024),
    };
    let mut zlib = ZlibEncoder::new(target, Compression::fast());
    let mut sub = vec![0; 1 + region.width as usize * BYTES_PER_PIXEL];
    sub[0] = 1;
    for row in region.rows(rgba, stride) {
        sub[1..=BYTES_PER_PIXEL].copy_from_slice(&row[..BYTES_PER_PIXEL]);
        for (i, &pixel) in row.iter().enumerate().skip(BYTES_PER_PIXEL) {
            sub[i + 1] = pixel.wrapping_sub(row[i - BYTES_PER_PIXEL]);
        }
        zlib.write_all(&sub)?;
    }
    let mut idat = zlib.finish()?;
    idat.flush()?;
    chunk(idat.out, b"IEND", &[])
}

struct Idat<'a, W> {
    out: &'a mut W,
    buffer: Vec<u8>,
}

impl<W: Write> Write for Idat<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let length = data.len().min(self.buffer.capacity() - self.buffer.len());
        self.buffer.extend_from_slice(&data[..length]);
        if self.buffer.len() == self.buffer.capacity() {
            self.flush()?;
        }
        Ok(length)
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buffer.is_empty() {
            chunk(self.out, b"IDAT", &self.buffer)?;
            self.buffer.clear();
        }
        Ok(())
    }
}

fn chunk(out: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.write_all(&(data.len() as u32).to_be_bytes())?;
    out.write_all(kind)?;
    out.write_all(data)?;
    out.write_all(&crc.finalize().to_be_bytes())
}
