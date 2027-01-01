//! A PNG writer with stored (uncompressed) blocks, to keep an image library out.

use std::io::{self, Write};

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        c
    })
}

fn chunk(out: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let length = u32::try_from(data.len()).map_err(io::Error::other)?;
    out.write_all(&length.to_be_bytes())?;
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.write_all(&body)?;
    out.write_all(&crc(&body).to_be_bytes())
}

/// `rgba` holds `width * height` opaque pixels, top row first. Saved without alpha.
pub fn write(path: &str, width: u32, height: u32, rgba: &[u8]) -> io::Result<()> {
    let mut raw = Vec::new();
    for row in rgba.chunks_exact(width.max(1) as usize * 4) {
        raw.push(0);
        raw.extend(row.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    let (mut low, mut high) = (1u32, 0u32);
    for &b in &raw {
        low = (low + u32::from(b)) % 65_521;
        high = (high + low) % 65_521;
    }
    let mut data = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        data.push(u8::from(blocks.peek().is_none()));
        data.extend(length.to_le_bytes());
        data.extend((!length).to_le_bytes());
        data.extend(block);
    }
    data.extend((high << 16 | low).to_be_bytes());

    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut out = io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(b"\x89PNG\r\n\x1a\n")?;
    chunk(&mut out, b"IHDR", &header)?;
    chunk(&mut out, b"IDAT", &data)?;
    chunk(&mut out, b"IEND", &[])?;
    out.flush()
}
