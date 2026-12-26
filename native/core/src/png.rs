//! A picture as a PNG file, for what is kept or shared of the app.
use flate2::Compression;
use flate2::write::ZlibEncoder;
use std::io::Write;

/// `rgba`, `width` to a line, as a file: opaque, eight bits a colour.
pub fn encode(width: u32, rgba: &[u8]) -> Vec<u8> {
    let height = (rgba.len() / 4) as u32 / width.max(1);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(name);
        out.extend(data);
        let mut crc = flate2::Crc::new();
        crc.update(name);
        crc.update(data);
        out.extend(crc.sum().to_be_bytes());
    };
    // Eight bits, red, green and blue, nothing interlaced.
    chunk(b"IHDR", &[&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat());
    let mut packed = ZlibEncoder::new(vec![], Compression::default());
    for line in rgba.chunks_exact(width.max(1) as usize * 4) {
        // Each line told as it is, without the one before it.
        let line: Vec<u8> = std::iter::once(0).chain(line.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]])).collect();
        packed.write_all(&line).expect("written in memory");
    }
    chunk(b"IDAT", &packed.finish().expect("written in memory"));
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    #[test]
    fn a_picture_reads_back() {
        let file = super::encode(2, &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]);
        assert_eq!((&file[..8], &file[12..16], &file[16..24]), (&b"\x89PNG\r\n\x1a\n"[..], &b"IHDR"[..], &[0, 0, 0, 2, 0, 0, 0, 2][..]));
        let at = file.windows(4).position(|w| w == b"IDAT").unwrap();
        let mut lines = vec![];
        flate2::read::ZlibDecoder::new(&file[at + 4..]).read_to_end(&mut lines).unwrap();
        assert_eq!(lines, [0, 1, 2, 3, 4, 5, 6, 0, 7, 8, 9, 10, 11, 12]);
        // The end's own sum, which every PNG has.
        assert_eq!(file[file.len() - 4..], [0xae, 0x42, 0x60, 0x82]);
    }
}
