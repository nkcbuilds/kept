//! Photoshop files (PSD and PSB), read the fast way: the flattened picture Photoshop saves after
//! the layers, without parsing any layer. Only the rows a thumbnail needs are read, so a large
//! document costs a fraction of opening it.

use std::fs::File;
use std::path::Path;

use image::RgbaImage;

/// The document's flattened picture, shrunk while reading to at least `min_side` pixels on its
/// longest side (when it is that big), and the document's full size.
pub fn composite(path: &Path, min_side: u32) -> Option<(RgbaImage, (u32, u32))> {
    let f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut at = 0u64;
    let mut head = [0u8; 26];
    read_at(&f, &mut head, at)?;
    at += 26;
    if &head[0..4] != b"8BPS" {
        return None;
    }
    let psb = match be16(&head[4..]) {
        1 => false,
        2 => true,
        _ => return None,
    };
    let channels = be16(&head[12..]) as usize;
    let (h, w) = (be32(&head[14..]), be32(&head[18..]));
    let depth = be16(&head[22..]);
    let mode = be16(&head[24..]);
    if w == 0 || h == 0 || channels == 0 || !matches!(depth, 8 | 16 | 32) {
        return None;
    }
    // Colour mode data (the palette of an indexed document), then image resources.
    let mode_len = u64::from(read_u32(&f, at)?);
    let palette = if mode == 2 && mode_len >= 768 {
        let mut p = vec![0u8; 768];
        read_at(&f, &mut p, at + 4)?;
        Some(p)
    } else {
        None
    };
    at += 4 + mode_len;
    at += 4 + u64::from(read_u32(&f, at)?);
    // Layer and mask information: skipped whole, whatever it holds.
    at += if psb { 8 + read_u64(&f, at)? } else { 4 + u64::from(read_u32(&f, at)?) };
    let mut comp = [0u8; 2];
    read_at(&f, &mut comp, at)?;
    at += 2;
    let compression = be16(&comp);

    // Which channels make the picture: grey, RGB or CMYK, plus transparency as the next channel
    // when there is exactly one more (as the psd crate reads it).
    let (colors, model) = match mode {
        1 | 8 => (1, Model::Grey),
        2 => (1, Model::Indexed),
        3 => (3, Model::Rgb),
        4 => (4, Model::Cmyk),
        _ => return None,
    };
    if channels < colors {
        return None;
    }
    let alpha = channels == colors + 1 && model != Model::Indexed;
    let used = colors + usize::from(alpha);

    // Read every `step`-th row and column: the result stays at least twice `min_side` (or the
    // whole picture), and a proper area-average shrink does the rest.
    let step = (w.max(h) / min_side.max(1) / 2).max(1);
    let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
    let bytes = usize::from(depth / 8);
    let row_bytes = w as usize * bytes;

    // Where each channel's rows start, and how long each is.
    let rows = channels * h as usize;
    let (offsets, lengths): (Vec<u64>, Vec<u32>) = match compression {
        0 => {
            let o = (0..rows).map(|r| at + (r * row_bytes) as u64).collect();
            (o, vec![row_bytes as u32; rows])
        }
        1 => {
            let entry = if psb { 4 } else { 2 };
            let mut table = vec![0u8; rows * entry];
            read_at(&f, &mut table, at)?;
            let lengths: Vec<u32> = table.chunks_exact(entry).map(|c| if psb { be32(c) } else { u32::from(be16(c)) }).collect();
            let mut o = Vec::with_capacity(rows);
            let mut p = at + table.len() as u64;
            for l in &lengths {
                o.push(p);
                p += u64::from(*l);
            }
            (o, lengths)
        }
        // Zip-compressed merged data is rare; let another reader try.
        _ => return None,
    };
    if offsets.last().zip(lengths.last()).is_none_or(|(o, l)| o + u64::from(*l) > len) {
        return None;
    }

    // The sampled rows of each channel, as 8-bit values.
    // Read in 2 MB contiguous chunks rather than one seek_read syscall per row (which would
    // otherwise issue 6,000+ Windows kernel calls on a 3000×2000 RGB document).
    let mut planes = vec![vec![0u8; ow as usize * oh as usize]; used];
    let mut chunk_buf = Vec::new();
    let mut chunk_start = 0u64;
    let mut chunk_end = 0u64;
    let mut row = vec![0u8; row_bytes];
    const CHUNK_SIZE: u64 = 2 * 1024 * 1024;
    for (c, plane) in planes.iter_mut().enumerate() {
        let chan_end = {
            let last_r = c * h as usize + ((oh - 1) * step) as usize;
            offsets[last_r] + u64::from(lengths[last_r])
        };
        for oy in 0..oh {
            let r = c * h as usize + (oy * step) as usize;
            let (o, l) = (offsets[r], lengths[r] as usize);
            let need_end = o + l as u64;
            if o < chunk_start || need_end > chunk_end {
                let to_read = (chan_end.saturating_sub(o)).min(CHUNK_SIZE.max(l as u64)) as usize;
                chunk_buf.resize(to_read, 0);
                read_at(&f, &mut chunk_buf, o)?;
                chunk_start = o;
                chunk_end = o + to_read as u64;
            }
            let rel = (o - chunk_start) as usize;
            let src_slice = &chunk_buf[rel..rel + l];
            let row_slice: &[u8] = if compression == 1 {
                unpack_bits(src_slice, &mut row)?;
                &row
            } else {
                src_slice
            };
            let out = &mut plane[(oy * ow) as usize..((oy + 1) * ow) as usize];
            match depth {
                8 | 16 => {
                    if step == 1 && bytes == 1 {
                        out.copy_from_slice(&row_slice[..ow as usize]);
                    } else {
                        let stride = step as usize * bytes;
                        for (ox, v) in out.iter_mut().enumerate() {
                            *v = row_slice[ox * stride];
                        }
                    }
                }
                _ => {
                    let stride = step as usize * bytes;
                    for (ox, v) in out.iter_mut().enumerate() {
                        let x = ox * stride;
                        // 32-bit documents are linear light: give them a display gamma.
                        let lin = f32::from_be_bytes([row_slice[x], row_slice[x + 1], row_slice[x + 2], row_slice[x + 3]]).clamp(0.0, 1.0);
                        *v = (lin.powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
                    }
                }
            }
        }
    }

    let mut img = RgbaImage::new(ow, oh);
    for (i, px) in img.pixels_mut().enumerate() {
        let a = if alpha { planes[colors][i] } else { 255 };
        px.0 = match model {
            Model::Grey => [planes[0][i], planes[0][i], planes[0][i], a],
            Model::Rgb => [planes[0][i], planes[1][i], planes[2][i], a],
            Model::Indexed => {
                let p = palette.as_deref()?;
                let k = planes[0][i] as usize;
                [p[k], p[256 + k], p[512 + k], 255]
            }
            Model::Cmyk => {
                // Photoshop stores CMYK inverted: 255 is no ink.
                let k = u16::from(planes[3][i]);
                let ch = |v: u8| ((u16::from(v) * k) / 255) as u8;
                [ch(planes[0][i]), ch(planes[1][i]), ch(planes[2][i]), a]
            }
        };
    }
    Some((img, (w, h)))
}

#[derive(Clone, Copy, PartialEq)]
enum Model {
    Grey,
    Indexed,
    Rgb,
    Cmyk,
}

/// PackBits, as Photoshop compresses each row.
fn unpack_bits(src: &[u8], dst: &mut [u8]) -> Option<()> {
    let (mut i, mut o) = (0, 0);
    while o < dst.len() && i < src.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let run = n as usize + 1;
            let end = (o + run).min(dst.len());
            let take = end - o;
            dst[o..end].copy_from_slice(src.get(i..i + take)?);
            i += run;
            o = end;
        } else if n != -128 {
            let run = (1 - n as isize) as usize;
            let v = *src.get(i)?;
            i += 1;
            let end = (o + run).min(dst.len());
            dst[o..end].fill(v);
            o = end;
        }
    }
    // A short row leaves the rest as it was zeroed: better a partial row than no picture.
    dst[o..].fill(0);
    Some(())
}

fn read_at(f: &File, buf: &mut [u8], at: u64) -> Option<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = f.seek_read(&mut buf[done..], at + done as u64).ok()?;
            if n == 0 {
                return None;
            }
            done += n;
        }
        Some(())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::FileExt;
        f.read_exact_at(buf, at).ok()
    }
}

fn read_u32(f: &File, at: u64) -> Option<u32> {
    let mut b = [0u8; 4];
    read_at(f, &mut b, at)?;
    Some(u32::from_be_bytes(b))
}

fn read_u64(f: &File, at: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    read_at(f, &mut b, at)?;
    Some(u64::from_be_bytes(b))
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packbits() {
        let mut out = [0u8; 8];
        // A literal run of 3, then 5 repeats of 9.
        unpack_bits(&[2, 1, 2, 3, 0xFC, 9], &mut out).unwrap();
        assert_eq!(out, [1, 2, 3, 9, 9, 9, 9, 9]);
    }

    /// A small RGB document written by hand: raw and RLE merged data read the same.
    #[test]
    fn reads_merged_image() {
        let (w, h) = (6u32, 4u32);
        let px = |x: u32, y: u32, c: u32| ((x * 40 + y * 7 + c * 60) % 256) as u8;
        for rle in [false, true] {
            let mut f = Vec::new();
            f.extend_from_slice(b"8BPS");
            f.extend_from_slice(&1u16.to_be_bytes());
            f.extend_from_slice(&[0; 6]);
            f.extend_from_slice(&3u16.to_be_bytes());
            f.extend_from_slice(&h.to_be_bytes());
            f.extend_from_slice(&w.to_be_bytes());
            f.extend_from_slice(&8u16.to_be_bytes());
            f.extend_from_slice(&3u16.to_be_bytes());
            f.extend_from_slice(&0u32.to_be_bytes()); // colour mode data
            f.extend_from_slice(&0u32.to_be_bytes()); // image resources
            f.extend_from_slice(&6u32.to_be_bytes()); // layers, skipped
            f.extend_from_slice(&[9; 6]);
            f.extend_from_slice(&u16::from(rle).to_be_bytes());
            let rows: Vec<Vec<u8>> = (0..3).flat_map(|c| (0..h).map(move |y| (0..w).map(|x| px(x, y, c)).collect())).collect();
            if rle {
                // Each row as one literal run.
                for _ in &rows {
                    f.extend_from_slice(&(w as u16 + 1).to_be_bytes());
                }
                for r in &rows {
                    f.push((w - 1) as u8);
                    f.extend_from_slice(r);
                }
            } else {
                for r in &rows {
                    f.extend_from_slice(r);
                }
            }
            let path = std::env::temp_dir().join(format!("kept-psd-test-{rle}.psd"));
            std::fs::write(&path, &f).unwrap();
            let (img, size) = composite(&path, 100).unwrap();
            let _ = std::fs::remove_file(&path);
            assert_eq!(size, (w, h));
            assert_eq!(img.dimensions(), (w, h));
            for (x, y, p) in img.enumerate_pixels() {
                assert_eq!(p.0, [px(x, y, 0), px(x, y, 1), px(x, y, 2), 255], "rle {rle} at {x},{y}");
            }
        }
    }
}
