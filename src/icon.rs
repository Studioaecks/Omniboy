//! Omniboy's own icon: the O of its name on a dark tile.
//!
//! It is drawn here, pixel by pixel, so no picture file has to be kept or
//! shipped. The window shows it while Omniboy runs, and on Windows the
//! build script puts it into the program file, which is why this file
//! stands alone: the build script reads it too.

/// The icon is this many pixels wide and high before it is enlarged.
pub const SIDE: usize = 16;

/// One letter a pixel: `.` shows what is behind the icon, `#` is the dark
/// tile, `y` the yellow of the name, `c` its light and `s` its shade.
const ART: [&str; SIDE] = [
    "..############..",
    ".##############.",
    "################",
    "####cyyyyyyy####",
    "###cyyyyyyyyy###",
    "###yyy####yyy###",
    "###yy######yy###",
    "###yy######yy###",
    "###yy######yy###",
    "###yy######yy###",
    "###yyy####yys###",
    "###yyyyyyyyys###",
    "####yyyyyyss####",
    "################",
    ".##############.",
    "..############..",
];

/// Red, green, blue and how solid, for one letter of the drawing.
fn colour(letter: u8) -> [u8; 4] {
    match letter {
        b'#' => [0x1C, 0x1A, 0x14, 0xFF],
        b'y' => [0xF8, 0xD0, 0x30, 0xFF],
        b'c' => [0xFF, 0xF6, 0xD5, 0xFF],
        b's' => [0x8A, 0x6F, 0x1E, 0xFF],
        _ => [0, 0, 0, 0],
    }
}

/// The icon enlarged `times` times, as rows of pixels from the top, four
/// bytes a pixel: red, green, blue, and how solid it is.
pub fn rgba(times: usize) -> Vec<u8> {
    let times = times.max(1);
    let mut pixels = Vec::with_capacity(SIDE * SIDE * times * times * 4);
    for row in ART {
        for _ in 0..times {
            for &letter in row.as_bytes() {
                for _ in 0..times {
                    pixels.extend_from_slice(&colour(letter));
                }
            }
        }
    }
    pixels
}

/// How many times its own size the icon is kept in the program file, for
/// the sizes Windows asks for: 16, 32, 48 and 256 pixels.
const TIMES: [usize; 4] = [1, 2, 3, 16];

/// One size of the icon the way an icon file holds it: the large one as a
/// PNG picture, the small ones as plain bitmaps, which every version of
/// Windows reads.
fn image(times: usize) -> Vec<u8> {
    let side = SIDE * times;
    let pixels = rgba(times);
    if side >= 256 {
        return png(side, &pixels);
    }
    let mut out = Vec::new();
    // The bitmap's header. Its height counts the picture and the mask
    // that follows it.
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(side as i32).to_le_bytes());
    out.extend_from_slice(&(2 * side as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    // The picture, bottom row first, as blue, green, red and solidness.
    for row in pixels.chunks_exact(side * 4).rev() {
        for p in row.chunks_exact(4) {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    // The mask: a set bit lets the background through. Rows are padded to
    // a multiple of four bytes.
    let width = side.div_ceil(32) * 4;
    for row in pixels.chunks_exact(side * 4).rev() {
        let mut bits = vec![0u8; width];
        for (x, p) in row.chunks_exact(4).enumerate() {
            if p[3] == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&bits);
    }
    out
}

/// A PNG picture of `side` by `side` pixels.
fn png(side: usize, pixels: &[u8]) -> Vec<u8> {
    use std::io::Write;

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        // The checksum every PNG chunk ends with.
        let mut sum = 0xFFFF_FFFFu32;
        for &byte in &out[from..] {
            sum ^= byte as u32;
            for _ in 0..8 {
                sum = if sum & 1 != 0 {
                    (sum >> 1) ^ 0xEDB8_8320
                } else {
                    sum >> 1
                };
            }
        }
        out.extend_from_slice(&(!sum).to_be_bytes());
    }

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend_from_slice(&(side as u32).to_be_bytes());
    head.extend_from_slice(&(side as u32).to_be_bytes());
    // Eight bits each of red, green, blue and solidness; nothing special.
    head.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    let mut rows = Vec::with_capacity((side * 4 + 1) * side);
    for row in pixels.chunks_exact(side * 4) {
        rows.push(0);
        rows.extend_from_slice(row);
    }
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    // Writing into memory cannot fail.
    let _ = packer.write_all(&rows);
    chunk(&mut out, b"IDAT", &packer.finish().unwrap_or_default());
    chunk(&mut out, b"IEND", &[]);
    out
}

/// What an icon file and a program file both say about one size: its
/// width and height (0 stands for 256), then colours, planes, bits a
/// pixel and the length of the image.
fn entry(times: usize, length: usize) -> Vec<u8> {
    let side = (SIDE * times % 256) as u8;
    let mut out = vec![side, side, 0, 0];
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&(length as u32).to_le_bytes());
    out
}

/// The icon as a Windows icon file.
pub fn ico() -> Vec<u8> {
    let images: Vec<Vec<u8>> = TIMES.iter().map(|&times| image(times)).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * images.len();
    for (&times, image) in TIMES.iter().zip(&images) {
        out.extend_from_slice(&entry(times, image.len()));
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += image.len();
    }
    for image in &images {
        out.extend_from_slice(image);
    }
    out
}

/// What the program file tells Windows about the program, in the form
/// Windows asks for (a "manifest"). It says one thing: file names handed
/// to the old kind of system call are in UTF-8.
///
/// Omniboy itself speaks to Windows in Unicode, and hands cores the names
/// of the game and of the saves folder in UTF-8, as on every other
/// system. The three cores Omniboy is packaged with turn those into
/// Unicode themselves: a game in a folder named with accents and
/// Japanese letters started on Windows before this was added. Any part
/// of a core that does not, and opens a file with the C library's
/// `fopen`, would have Windows read the name letter by letter in the
/// system's own alphabet and not find "Pokémon". With this said, Windows
/// (10 from 2019 on, and 11) reads such a name as UTF-8 too.
pub const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
  <assemblyIdentity type="win32" name="Omniboy" version="1.0.0.0"/>
  <application>
    <windowsSettings>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
"#;

/// The icon and the manifest as a compiled Windows resource file, the
/// kind the linker puts into a program file: each size of the icon as an
/// icon resource numbered from 1, a group resource, number 1, that lists
/// them, and the manifest as number 1 of its kind. Windows shows a
/// program's first icon group in its file lists, and reads manifest
/// number 1 when it starts the program.
pub fn res() -> Vec<u8> {
    /// One resource: a header naming its kind and number, then the data,
    /// each padded to a multiple of four bytes.
    fn resource(out: &mut Vec<u8>, kind: u16, number: u16, flags: u16, data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes());
        for id in [kind, number] {
            out.extend_from_slice(&0xFFFFu16.to_le_bytes());
            out.extend_from_slice(&id.to_le_bytes());
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        // The language: United States English, as resource compilers put
        // it by default.
        out.extend_from_slice(&0x0409u16.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    const ICON: u16 = 3;
    const GROUP: u16 = 14;
    const MANIFEST_KIND: u16 = 24;

    let mut out = Vec::new();
    // Every resource file of this kind begins with an empty resource.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend_from_slice(&[0u8; 16]);

    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&(TIMES.len() as u16).to_le_bytes());
    for (n, &times) in TIMES.iter().enumerate() {
        let number = n as u16 + 1;
        let image = image(times);
        resource(&mut out, ICON, number, 0x1010, &image);
        group.extend_from_slice(&entry(times, image.len()));
        group.extend_from_slice(&number.to_le_bytes());
    }
    resource(&mut out, GROUP, 1, 0x1030, &group);
    resource(&mut out, MANIFEST_KIND, 1, 0x0030, MANIFEST.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawing_is_square_and_enlarges_whole_pixels() {
        for row in ART {
            assert_eq!(row.len(), SIDE, "{row}");
            assert!(row.bytes().all(|b| b".#ycs".contains(&b)), "{row}");
        }
        let small = rgba(1);
        assert_eq!(small.len(), SIDE * SIDE * 4);
        assert_eq!(&small[..4], [0, 0, 0, 0], "the corner is see-through");
        let large = rgba(3);
        assert_eq!(large.len(), small.len() * 9);
        // Each pixel becomes a block of three by three.
        let at = |pixels: &[u8], side: usize, x: usize, y: usize| {
            pixels[(y * side + x) * 4..][..4].to_vec()
        };
        for (x, y) in [(0, 0), (4, 3), (8, 8), (12, 11), (15, 15)] {
            let want = at(&small, SIDE, x, y);
            for (dx, dy) in [(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)] {
                assert_eq!(at(&large, SIDE * 3, x * 3 + dx, y * 3 + dy), want);
            }
        }
    }

    #[test]
    fn the_icon_file_lists_its_sizes_where_they_are() {
        let file = ico();
        assert_eq!(&file[..6], [0, 0, 1, 0, 4, 0]);
        let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let mut end = 6 + 16 * 4;
        for (n, side) in [16usize, 32, 48, 256].into_iter().enumerate() {
            let entry = &file[6 + 16 * n..][..16];
            assert_eq!(entry[0] as usize, side % 256);
            assert_eq!(entry[1] as usize, side % 256);
            let (length, at) = (u32_at(6 + 16 * n + 8), u32_at(6 + 16 * n + 12));
            assert_eq!(at, end, "images follow each other");
            end += length;
            let image = &file[at..at + length];
            if side == 256 {
                assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert!(image.ends_with(b"IEND\xAE\x42\x60\x82"), "the end, summed");
            } else {
                // Header, picture, and a mask of rows padded to 4 bytes.
                assert_eq!(length, 40 + side * side * 4 + side * side.div_ceil(32) * 4);
                assert_eq!(u32_at(at + 4), side);
                assert_eq!(u32_at(at + 8), side * 2);
                // The bottom left pixel is see-through and masked out.
                assert_eq!(&image[40..44], [0, 0, 0, 0]);
                assert_eq!(image[40 + side * side * 4] & 0x80, 0x80);
            }
        }
        assert_eq!(end, file.len());
    }

    #[test]
    fn the_resource_file_holds_each_size_and_one_group() {
        let file = res();
        assert_eq!(file.len() % 4, 0);
        let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let u16_at = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap());
        let mut at = 0;
        let mut found = Vec::new();
        while at < file.len() {
            let (data, header) = (u32_at(at), u32_at(at + 4));
            assert_eq!(header, 32);
            assert_eq!((u16_at(at + 8), u16_at(at + 12)), (0xFFFF, 0xFFFF));
            found.push((u16_at(at + 10), u16_at(at + 14), data));
            at += header + data.div_ceil(4) * 4;
        }
        assert_eq!(at, file.len());
        let kinds: Vec<(u16, u16)> = found.iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(
            kinds,
            [(0, 0), (3, 1), (3, 2), (3, 3), (3, 4), (14, 1), (24, 1)]
        );
        assert_eq!(found[5].2, 6 + 14 * 4, "a group of four");
        assert_eq!(found[6].2, MANIFEST.len());
        assert!(
            file.windows(MANIFEST.len())
                .any(|part| part == MANIFEST.as_bytes())
        );
    }
}
