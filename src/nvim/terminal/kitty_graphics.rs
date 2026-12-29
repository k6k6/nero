//! Kitty graphics protocol Unicode placeholder (`U=1`) state and encoding.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::grid::{Schar, schar_from_buf};
use crate::os::ghostty_vt::{
    GhosttyTerminal, KittyImageData, KittyImageFormat, RenderImagePlacement,
    VirtualPlacementTarget, abi,
};

/// Codepoint for the Kitty graphics Unicode placeholder character.
pub const PLACEHOLDER_CHAR: char = '\u{10EEEE}';

/// High byte reserved for Nero terminal-forwarded host image IDs.
/// Disjoint from `vim.ui.img`'s 24-bit space (`0x0000_0000..=0x00FF_FFFF`)
/// and the TUI probe ID (`0x4E52_4B51`).
pub const HOST_IMAGE_ID_MSB: u8 = 0x4F;

const BASE64_CHUNK_SIZE: usize = 4096;
#[cfg(unix)]
const TEMP_FILE_THRESHOLD_BYTES: usize = 16 * 1024;

#[cfg(unix)]
thread_local! {
    static NEXT_TEMP_FILE_SEQ: Cell<u64> = const { Cell::new(1) };
}

/// Official 297-entry Kitty row/column/MSB diacritic table (`rowcolumn-diacritics.txt`).
pub const DIACRITICS: [char; 297] = [
    '\u{0305}',
    '\u{030D}',
    '\u{030E}',
    '\u{0310}',
    '\u{0312}',
    '\u{033D}',
    '\u{033E}',
    '\u{033F}',
    '\u{0346}',
    '\u{034A}',
    '\u{034B}',
    '\u{034C}',
    '\u{0350}',
    '\u{0351}',
    '\u{0352}',
    '\u{0357}',
    '\u{035B}',
    '\u{0363}',
    '\u{0364}',
    '\u{0365}',
    '\u{0366}',
    '\u{0367}',
    '\u{0368}',
    '\u{0369}',
    '\u{036A}',
    '\u{036B}',
    '\u{036C}',
    '\u{036D}',
    '\u{036E}',
    '\u{036F}',
    '\u{0483}',
    '\u{0484}',
    '\u{0485}',
    '\u{0486}',
    '\u{0487}',
    '\u{0592}',
    '\u{0593}',
    '\u{0594}',
    '\u{0595}',
    '\u{0597}',
    '\u{0598}',
    '\u{0599}',
    '\u{059C}',
    '\u{059D}',
    '\u{059E}',
    '\u{059F}',
    '\u{05A0}',
    '\u{05A1}',
    '\u{05A8}',
    '\u{05A9}',
    '\u{05AB}',
    '\u{05AC}',
    '\u{05AF}',
    '\u{05C4}',
    '\u{0610}',
    '\u{0611}',
    '\u{0612}',
    '\u{0613}',
    '\u{0614}',
    '\u{0615}',
    '\u{0616}',
    '\u{0617}',
    '\u{0657}',
    '\u{0658}',
    '\u{0659}',
    '\u{065A}',
    '\u{065B}',
    '\u{065D}',
    '\u{065E}',
    '\u{06D6}',
    '\u{06D7}',
    '\u{06D8}',
    '\u{06D9}',
    '\u{06DA}',
    '\u{06DB}',
    '\u{06DC}',
    '\u{06DF}',
    '\u{06E0}',
    '\u{06E1}',
    '\u{06E2}',
    '\u{06E4}',
    '\u{06E7}',
    '\u{06E8}',
    '\u{06EB}',
    '\u{06EC}',
    '\u{0730}',
    '\u{0732}',
    '\u{0733}',
    '\u{0735}',
    '\u{0736}',
    '\u{073A}',
    '\u{073D}',
    '\u{073F}',
    '\u{0740}',
    '\u{0741}',
    '\u{0743}',
    '\u{0745}',
    '\u{0747}',
    '\u{0749}',
    '\u{074A}',
    '\u{07EB}',
    '\u{07EC}',
    '\u{07ED}',
    '\u{07EE}',
    '\u{07EF}',
    '\u{07F0}',
    '\u{07F1}',
    '\u{07F3}',
    '\u{0816}',
    '\u{0817}',
    '\u{0818}',
    '\u{0819}',
    '\u{081B}',
    '\u{081C}',
    '\u{081D}',
    '\u{081E}',
    '\u{081F}',
    '\u{0820}',
    '\u{0821}',
    '\u{0822}',
    '\u{0823}',
    '\u{0825}',
    '\u{0826}',
    '\u{0827}',
    '\u{0829}',
    '\u{082A}',
    '\u{082B}',
    '\u{082C}',
    '\u{082D}',
    '\u{0951}',
    '\u{0953}',
    '\u{0954}',
    '\u{0F82}',
    '\u{0F83}',
    '\u{0F86}',
    '\u{0F87}',
    '\u{135D}',
    '\u{135E}',
    '\u{135F}',
    '\u{17DD}',
    '\u{193A}',
    '\u{1A17}',
    '\u{1A75}',
    '\u{1A76}',
    '\u{1A77}',
    '\u{1A78}',
    '\u{1A79}',
    '\u{1A7A}',
    '\u{1A7B}',
    '\u{1A7C}',
    '\u{1B6B}',
    '\u{1B6D}',
    '\u{1B6E}',
    '\u{1B6F}',
    '\u{1B70}',
    '\u{1B71}',
    '\u{1B72}',
    '\u{1B73}',
    '\u{1CD0}',
    '\u{1CD1}',
    '\u{1CD2}',
    '\u{1CDA}',
    '\u{1CDB}',
    '\u{1CE0}',
    '\u{1DC0}',
    '\u{1DC1}',
    '\u{1DC3}',
    '\u{1DC4}',
    '\u{1DC5}',
    '\u{1DC6}',
    '\u{1DC7}',
    '\u{1DC8}',
    '\u{1DC9}',
    '\u{1DCB}',
    '\u{1DCC}',
    '\u{1DD1}',
    '\u{1DD2}',
    '\u{1DD3}',
    '\u{1DD4}',
    '\u{1DD5}',
    '\u{1DD6}',
    '\u{1DD7}',
    '\u{1DD8}',
    '\u{1DD9}',
    '\u{1DDA}',
    '\u{1DDB}',
    '\u{1DDC}',
    '\u{1DDD}',
    '\u{1DDE}',
    '\u{1DDF}',
    '\u{1DE0}',
    '\u{1DE1}',
    '\u{1DE2}',
    '\u{1DE3}',
    '\u{1DE4}',
    '\u{1DE5}',
    '\u{1DE6}',
    '\u{1DFE}',
    '\u{20D0}',
    '\u{20D1}',
    '\u{20D4}',
    '\u{20D5}',
    '\u{20D6}',
    '\u{20D7}',
    '\u{20DB}',
    '\u{20DC}',
    '\u{20E1}',
    '\u{20E7}',
    '\u{20E9}',
    '\u{20F0}',
    '\u{2CEF}',
    '\u{2CF0}',
    '\u{2CF1}',
    '\u{2DE0}',
    '\u{2DE1}',
    '\u{2DE2}',
    '\u{2DE3}',
    '\u{2DE4}',
    '\u{2DE5}',
    '\u{2DE6}',
    '\u{2DE7}',
    '\u{2DE8}',
    '\u{2DE9}',
    '\u{2DEA}',
    '\u{2DEB}',
    '\u{2DEC}',
    '\u{2DED}',
    '\u{2DEE}',
    '\u{2DEF}',
    '\u{2DF0}',
    '\u{2DF1}',
    '\u{2DF2}',
    '\u{2DF3}',
    '\u{2DF4}',
    '\u{2DF5}',
    '\u{2DF6}',
    '\u{2DF7}',
    '\u{2DF8}',
    '\u{2DF9}',
    '\u{2DFA}',
    '\u{2DFB}',
    '\u{2DFC}',
    '\u{2DFD}',
    '\u{2DFE}',
    '\u{2DFF}',
    '\u{A66F}',
    '\u{A67C}',
    '\u{A67D}',
    '\u{A6F0}',
    '\u{A6F1}',
    '\u{A8E0}',
    '\u{A8E1}',
    '\u{A8E2}',
    '\u{A8E3}',
    '\u{A8E4}',
    '\u{A8E5}',
    '\u{A8E6}',
    '\u{A8E7}',
    '\u{A8E8}',
    '\u{A8E9}',
    '\u{A8EA}',
    '\u{A8EB}',
    '\u{A8EC}',
    '\u{A8ED}',
    '\u{A8EE}',
    '\u{A8EF}',
    '\u{A8F0}',
    '\u{A8F1}',
    '\u{AAB0}',
    '\u{AAB2}',
    '\u{AAB3}',
    '\u{AAB7}',
    '\u{AAB8}',
    '\u{AABE}',
    '\u{AABF}',
    '\u{AAC1}',
    '\u{FE20}',
    '\u{FE21}',
    '\u{FE22}',
    '\u{FE23}',
    '\u{FE24}',
    '\u{FE25}',
    '\u{FE26}',
    '\u{10A0F}',
    '\u{10A38}',
    '\u{1D185}',
    '\u{1D186}',
    '\u{1D187}',
    '\u{1D188}',
    '\u{1D189}',
    '\u{1D1AA}',
    '\u{1D1AB}',
    '\u{1D1AC}',
    '\u{1D1AD}',
    '\u{1D242}',
    '\u{1D243}',
    '\u{1D244}',
];

thread_local! {
    static NEXT_HOST_IMAGE_ID: Cell<u32> = const { Cell::new(1) };
}

fn alloc_host_image_id() -> u32 {
    NEXT_HOST_IMAGE_ID.with(|cell| {
        let low = cell.get();
        let next = if low >= 0x00FF_FFFF { 1 } else { low + 1 };
        cell.set(next);
        (u32::from(HOST_IMAGE_ID_MSB) << 24) | low
    })
}

/// Encode `U+10EEEE` + row, col, and MSB diacritics as UTF-8.
pub fn encode_placeholder_utf8(
    row: usize,
    col: usize,
    host_image_id: u32,
    buf: &mut [u8; 16],
) -> Option<usize> {
    let row_d = *DIACRITICS.get(row)?;
    let col_d = *DIACRITICS.get(col)?;
    let msb_d = *DIACRITICS.get((host_image_id >> 24) as usize)?;
    let mut len = 0;
    for ch in [PLACEHOLDER_CHAR, row_d, col_d, msb_d] {
        len += ch.encode_utf8(&mut buf[len..]).len();
    }
    Some(len)
}

/// Encode a Kitty Unicode placeholder cell into Neovim's screen-grid `Schar`.
pub fn encode_placeholder_schar(row: usize, col: usize, host_image_id: u32) -> Option<Schar> {
    let mut buf = [0u8; 16];
    let len = encode_placeholder_utf8(row, col, host_image_id, &mut buf)?;
    Some(schar_from_buf(&buf[..len]))
}

fn encode_base64(input: &[u8]) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize]);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize]);
        out.push(if i + 1 < input.len() {
            TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize]
        } else {
            b'='
        });
        out.push(if i + 2 < input.len() {
            TABLE[(b2 & 0x3F) as usize]
        } else {
            b'='
        });
        i += 3;
    }
    out
}

fn encode_image_region_png(
    img: &KittyImageData,
    sx: u32,
    sy: u32,
    sw: u32,
    sh: u32,
) -> Option<Vec<u8>> {
    if img.width == 0 || img.height == 0 {
        return None;
    }
    let (color_type, bpp): (png::ColorType, usize) = match img.format {
        KittyImageFormat::Rgb => (png::ColorType::Rgb, 3),
        KittyImageFormat::Rgba => (png::ColorType::Rgba, 4),
        KittyImageFormat::GrayAlpha => (png::ColorType::GrayscaleAlpha, 2),
        KittyImageFormat::Gray => (png::ColorType::Grayscale, 1),
    };
    let row_bytes = (img.width as usize).checked_mul(bpp)?;
    let full_bytes = row_bytes.checked_mul(img.height as usize)?;
    if img.pixels.len() < full_bytes {
        return None;
    }

    let (x0, y0, w, h) = if sw == 0 || sh == 0 {
        (0, 0, img.width, img.height)
    } else {
        let x0 = sx.min(img.width);
        let y0 = sy.min(img.height);
        let x1 = sx.saturating_add(sw).min(img.width);
        let y1 = sy.saturating_add(sh).min(img.height);
        (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
    };
    if w == 0 || h == 0 {
        return None;
    }

    let mut cropped;
    let src: &[u8] = if x0 == 0 && y0 == 0 && w == img.width && h == img.height {
        &img.pixels[..full_bytes]
    } else {
        let crop_row_bytes = (w as usize).checked_mul(bpp)?;
        cropped = Vec::with_capacity(crop_row_bytes.checked_mul(h as usize)?);
        let x_off = (x0 as usize).checked_mul(bpp)?;
        for row in y0..y0 + h {
            let start = (row as usize) * row_bytes + x_off;
            cropped.extend_from_slice(&img.pixels[start..start + crop_row_bytes]);
        }
        &cropped
    };

    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color_type);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(src).ok()?;
    }
    Some(out)
}

#[cfg(unix)]
fn write_kitty_temp_file(host_image_id: u32, png_bytes: &[u8]) -> Option<std::path::PathBuf> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let seq = NEXT_TEMP_FILE_SEQ.with(|c| {
        let v = c.get();
        c.set(v.wrapping_add(1));
        v
    });
    let path = std::env::temp_dir().join(format!(
        "tty-graphics-protocol-nero-{}-{host_image_id}-{seq}.png",
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .ok()?;
    if file.write_all(png_bytes).is_err() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(path)
}

fn append_transmit_and_virtual_place(
    out: &mut Vec<u8>,
    host_image_id: u32,
    png_bytes: &[u8],
    grid_cols: u32,
    grid_rows: u32,
    use_temp_file: bool,
) {
    let mut header = String::new();
    #[cfg(unix)]
    let sent_via_temp = if use_temp_file && png_bytes.len() > TEMP_FILE_THRESHOLD_BYTES {
        use std::os::unix::ffi::OsStrExt as _;
        if let Some(path) = write_kitty_temp_file(host_image_id, png_bytes) {
            let b64_path = encode_base64(path.as_os_str().as_bytes());
            let _ = write!(header, "\x1b_Gf=100,a=t,t=t,i={host_image_id},q=2;");
            out.extend_from_slice(header.as_bytes());
            out.extend_from_slice(&b64_path);
            out.extend_from_slice(b"\x1b\\");
            true
        } else {
            false
        }
    } else {
        false
    };
    #[cfg(not(unix))]
    let sent_via_temp = {
        let _ = use_temp_file;
        false
    };

    if !sent_via_temp {
        let b64 = encode_base64(png_bytes);
        if b64.is_empty() {
            let _ = write!(
                header,
                "\x1b_Gf=100,a=t,t=d,i={host_image_id},q=2,m=0;\x1b\\"
            );
            out.extend_from_slice(header.as_bytes());
        } else {
            let mut pos = 0;
            while pos < b64.len() {
                let end = (pos + BASE64_CHUNK_SIZE).min(b64.len());
                let more = u8::from(end < b64.len());
                header.clear();
                if pos == 0 {
                    let _ = write!(
                        header,
                        "\x1b_Gf=100,a=t,t=d,i={host_image_id},q=2,m={more};"
                    );
                } else {
                    let _ = write!(header, "\x1b_Gm={more};");
                }
                out.extend_from_slice(header.as_bytes());
                out.extend_from_slice(&b64[pos..end]);
                out.extend_from_slice(b"\x1b\\");
                pos = end;
            }
        }
    }
    header.clear();
    let _ = write!(
        header,
        "\x1b_Ga=p,U=1,i={host_image_id},c={grid_cols},r={grid_rows},q=2\x1b\\"
    );
    out.extend_from_slice(header.as_bytes());
}

/// Returns `true` if `bytes` contains a Kitty graphics delete-all APC (`a=d` with `d=A`, `d=a`,
/// or omitted `d=`, which defaults to deleting all placements in the Kitty spec).
pub fn contains_delete_all_apc(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] != b"\x1b_G" {
            i += 1;
            continue;
        }
        let start = i + 3;
        let mut end = start;
        let mut next_i = bytes.len();
        while end < bytes.len() {
            if bytes[end] == 0x07 {
                next_i = end + 1;
                break;
            }
            if bytes[end] == 0x1b && end + 1 < bytes.len() && bytes[end + 1] == b'\\' {
                next_i = end + 2;
                break;
            }
            end += 1;
        }
        if next_i == bytes.len() && end == bytes.len() {
            break;
        }
        let payload = &bytes[start..end];
        let header = match payload.iter().position(|&b| b == b';') {
            Some(pos) => &payload[..pos],
            None => payload,
        };
        let mut is_delete = false;
        let mut d_val: Option<&[u8]> = None;
        for field in header.split(|&b| b == b',') {
            if field == b"a=d" {
                is_delete = true;
            } else if let Some(val) = field.strip_prefix(b"d=") {
                d_val = Some(val);
            }
        }
        if is_delete && matches!(d_val, None | Some(b"A") | Some(b"a")) {
            return true;
        }
        i = next_i;
    }
    false
}

fn append_delete_image(out: &mut Vec<u8>, host_image_id: u32) {
    let seq = format!("\x1b_Ga=d,d=I,i={host_image_id},q=2\x1b\\");
    out.extend_from_slice(seq.as_bytes());
}

fn diacritic_index(ch: char) -> Option<u32> {
    DIACRITICS.binary_search(&ch).ok().map(|i| i as u32)
}

/// Decode the optional `(row, col)` diacritic indices from a `U+10EEEE` placeholder cell.
/// Matches Ghostty's `IncompletePlacement::start()`: missing diacritics default to 0.
pub fn decode_placeholder_cell_origin(utf8: &[u8]) -> (u32, u32) {
    let Ok(s) = std::str::from_utf8(utf8) else {
        return (0, 0);
    };
    let mut chars = s.chars();
    if chars.next() != Some(PLACEHOLDER_CHAR) {
        return (0, 0);
    }
    let row = chars.next().and_then(diacritic_index).unwrap_or(0);
    let col = chars.next().and_then(diacritic_index).unwrap_or(0);
    (row, col)
}

fn coalesce_fixed_placements(placements: &mut Vec<RenderImagePlacement>) {
    let fixed_count = placements
        .iter()
        .filter(|p| p.kind == abi::KITTY_PLACEMENT_KIND_FIXED)
        .count();
    if fixed_count < 2 {
        return;
    }

    let mut non_fixed = Vec::with_capacity(placements.len().saturating_sub(fixed_count));
    let mut fixed = Vec::with_capacity(fixed_count);
    for p in placements.drain(..) {
        if p.kind == abi::KITTY_PLACEMENT_KIND_FIXED
            && p.grid_cols > 0
            && p.grid_rows > 0
            && p.source_width > 0
            && p.source_height > 0
        {
            fixed.push(p);
        } else {
            non_fixed.push(p);
        }
    }

    fixed.sort_by_key(|p| {
        (
            p.layer,
            p.z,
            p.image_id,
            p.image_generation,
            p.viewport_row,
            p.viewport_col,
        )
    });

    let mut strips: Vec<RenderImagePlacement> = Vec::new();
    let mut blocks: Vec<RenderImagePlacement> = Vec::new();
    let mut i = 0;
    while i < fixed.len() {
        let group_key = (
            fixed[i].layer,
            fixed[i].z,
            fixed[i].image_id,
            fixed[i].image_generation,
        );
        let mut end = i + 1;
        while end < fixed.len()
            && (
                fixed[end].layer,
                fixed[end].z,
                fixed[end].image_id,
                fixed[end].image_generation,
            ) == group_key
        {
            end += 1;
        }
        let group = &fixed[i..end];
        if group.len() == 1 {
            non_fixed.push(group[0]);
            i = end;
            continue;
        }

        // Pass 1: merge horizontally contiguous tiles on the same row.
        strips.clear();
        for &next in group {
            if let Some(cur) = strips.last_mut()
                && next.viewport_row == cur.viewport_row
                && next.grid_rows == cur.grid_rows
                && next.viewport_col == cur.viewport_col.saturating_add(cur.grid_cols as i32)
                && next.source_y == cur.source_y
                && next.source_height == cur.source_height
                && next.source_x == cur.source_x.saturating_add(cur.source_width)
            {
                cur.grid_cols = cur.grid_cols.saturating_add(next.grid_cols);
                cur.source_width = cur.source_width.saturating_add(next.source_width);
                cur.placement_id = 0;
            } else {
                strips.push(next);
            }
        }

        // Pass 2: merge vertically contiguous row strips with matching column span.
        strips.sort_by_key(|p| (p.viewport_col, p.viewport_row));
        blocks.clear();
        for &next in &strips {
            if let Some(cur) = blocks.last_mut()
                && next.viewport_col == cur.viewport_col
                && next.grid_cols == cur.grid_cols
                && next.viewport_row == cur.viewport_row.saturating_add(cur.grid_rows as i32)
                && next.source_x == cur.source_x
                && next.source_width == cur.source_width
                && next.source_y == cur.source_y.saturating_add(cur.source_height)
            {
                cur.grid_rows = cur.grid_rows.saturating_add(next.grid_rows);
                cur.source_height = cur.source_height.saturating_add(next.source_height);
                cur.placement_id = 0;
            } else {
                blocks.push(next);
            }
        }
        non_fixed.extend_from_slice(&blocks);
        i = end;
    }

    non_fixed.sort_by_key(|p| (p.layer, p.z));
    *placements = non_fixed;
}

fn resolve_virtual_target(
    targets: &[VirtualPlacementTarget],
    image_id: u32,
    placement_id: u32,
) -> Option<VirtualPlacementTarget> {
    if placement_id > 0 {
        return targets
            .iter()
            .copied()
            .find(|t| t.image_id == image_id && t.placement_id == placement_id);
    }
    targets
        .iter()
        .copied()
        .filter(|t| t.image_id == image_id)
        .min_by_key(|t| (t.placement_id != 0, t.placement_id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PlacementKey {
    inner_image_id: u32,
    inner_placement_id: u32,
    is_virtual: bool,
    grid_cols: u32,
    grid_rows: u32,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
}

#[derive(Debug, Clone, Copy)]
struct HostPlacementEntry {
    host_image_id: u32,
    uploaded_generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivePlacement {
    pub host_image_id: u32,
    /// Absolute 0-indexed screen row (`scrollback_rows + viewport_row`).
    pub screen_row: i32,
    pub col: i32,
    pub grid_cols: u32,
    pub grid_rows: u32,
    /// Starting row/col offset into the virtual placement image grid (0 for non-virtual).
    pub src_row: u32,
    pub src_col: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Normal VT refresh: skip if top-level placement, storage, and scrollback state match.
    Normal,
    /// Animation tick: check per-image `image_generation` and re-upload only changed frames.
    CheckFrames,
    /// Re-upload every active placement regardless of cached generation.
    ForceReupload,
}

#[derive(Default)]
pub struct TerminalKittyGraphics {
    pub enabled: bool,
    pub last_placements_generation: u64,
    pub last_storage_generation: u64,
    pub last_scrollback_rows: usize,
    pub has_playing_animation: bool,
    pub anim_check_needed: bool,
    pub next_anim_ms: Option<u64>,
    entries: HashMap<PlacementKey, HostPlacementEntry>,
    pub active: Vec<ActivePlacement>,
}

impl TerminalKittyGraphics {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn has_active(&self) -> bool {
        self.enabled && !self.active.is_empty()
    }

    pub fn sync(
        &mut self,
        gt: &GhosttyTerminal,
        placements_generation: u64,
        scrollback_rows: usize,
        use_temp_file: bool,
        mode: SyncMode,
    ) -> (Vec<u8>, bool) {
        if !self.enabled {
            return (Vec::new(), false);
        }
        let storage_gen = gt.kitty_graphics_generation().unwrap_or(0);
        if mode == SyncMode::Normal
            && placements_generation == self.last_placements_generation
            && storage_gen == self.last_storage_generation
            && scrollback_rows == self.last_scrollback_rows
        {
            return (Vec::new(), false);
        }

        let Ok(mut placements) = gt.render_image_placements() else {
            return (Vec::new(), false);
        };
        let sb_offset = scrollback_rows as i32;
        for p in &mut placements {
            p.viewport_row += sb_offset;
        }
        if scrollback_rows > 0
            && let Ok(scrollback) = gt.scrollback_image_placements()
        {
            placements.extend(scrollback);
            placements.sort_by_key(|p| (p.layer, p.z));
        }
        coalesce_fixed_placements(&mut placements);

        let has_virtual = placements
            .iter()
            .any(|p| p.kind == abi::KITTY_PLACEMENT_KIND_VIRTUAL);
        let virtual_targets = if has_virtual {
            gt.virtual_placement_targets().unwrap_or_default()
        } else {
            Vec::new()
        };
        let (cell_w, cell_h) = if has_virtual {
            gt.cell_pixel_size()
        } else {
            (0, 0)
        };
        let mut virtual_dims_cache: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        let mut cell_utf8_buf = [0u8; 32];

        let mut out = Vec::new();
        let mut seen = HashSet::with_capacity(placements.len());
        let mut new_active = Vec::with_capacity(placements.len());
        let mut grid_changed = false;

        for p in placements {
            if p.grid_cols == 0 || p.grid_rows == 0 {
                continue;
            }
            let (
                key,
                upload_cols,
                upload_rows,
                upload_sx,
                upload_sy,
                upload_sw,
                upload_sh,
                src_row,
                src_col,
            ) = if p.kind == abi::KITTY_PLACEMENT_KIND_VIRTUAL {
                let Some(target) =
                    resolve_virtual_target(&virtual_targets, p.image_id, p.placement_id)
                else {
                    continue;
                };
                let (orig_cols, orig_rows) = *virtual_dims_cache
                    .entry((target.image_id, target.placement_id))
                    .or_insert_with(|| {
                        let mut cols = target.columns;
                        let mut rows = target.rows;
                        if cols == 0 || rows == 0 {
                            if let Ok(Some((img_w, img_h))) = gt.kitty_image_dimensions(p.image_id)
                            {
                                if cols == 0 {
                                    cols = img_w.div_ceil(cell_w.max(1));
                                }
                                if rows == 0 {
                                    rows = img_h.div_ceil(cell_h.max(1));
                                }
                            } else {
                                if cols == 0 {
                                    cols = p.grid_cols;
                                }
                                if rows == 0 {
                                    rows = p.grid_rows;
                                }
                            }
                        }
                        (cols.max(1), rows.max(1))
                    });
                let raw_viewport_row = p.viewport_row - sb_offset;
                let (src_row, src_col) = if raw_viewport_row >= 0 && p.viewport_col >= 0 {
                    match gt.render_cell_grapheme_utf8(
                        raw_viewport_row as u16,
                        p.viewport_col as u16,
                        &mut cell_utf8_buf,
                    ) {
                        Ok(Some(len)) => decode_placeholder_cell_origin(&cell_utf8_buf[..len]),
                        _ => (0, 0),
                    }
                } else {
                    (0, 0)
                };
                let key = PlacementKey {
                    inner_image_id: p.image_id,
                    inner_placement_id: target.placement_id,
                    is_virtual: true,
                    grid_cols: orig_cols,
                    grid_rows: orig_rows,
                    source_x: 0,
                    source_y: 0,
                    source_width: 0,
                    source_height: 0,
                };
                (key, orig_cols, orig_rows, 0, 0, 0, 0, src_row, src_col)
            } else {
                let key = PlacementKey {
                    inner_image_id: p.image_id,
                    inner_placement_id: p.placement_id,
                    is_virtual: false,
                    grid_cols: p.grid_cols,
                    grid_rows: p.grid_rows,
                    source_x: p.source_x,
                    source_y: p.source_y,
                    source_width: p.source_width,
                    source_height: p.source_height,
                };
                (
                    key,
                    p.grid_cols,
                    p.grid_rows,
                    p.source_x,
                    p.source_y,
                    p.source_width,
                    p.source_height,
                    0,
                    0,
                )
            };
            let first_seen = seen.insert(key);

            let entry = self
                .entries
                .entry(key)
                .or_insert_with(|| HostPlacementEntry {
                    host_image_id: alloc_host_image_id(),
                    uploaded_generation: 0,
                });

            if (mode == SyncMode::ForceReupload && first_seen)
                || entry.uploaded_generation != p.image_generation
            {
                if let Ok(Some(img)) = gt.kitty_image_data(p.image_id)
                    && let Some(png_bytes) =
                        encode_image_region_png(&img, upload_sx, upload_sy, upload_sw, upload_sh)
                {
                    append_transmit_and_virtual_place(
                        &mut out,
                        entry.host_image_id,
                        &png_bytes,
                        upload_cols,
                        upload_rows,
                        use_temp_file,
                    );
                    entry.uploaded_generation = p.image_generation;
                    if mode == SyncMode::ForceReupload {
                        grid_changed = true;
                    }
                } else {
                    continue;
                }
            }

            new_active.push(ActivePlacement {
                host_image_id: entry.host_image_id,
                screen_row: p.viewport_row,
                col: p.viewport_col,
                grid_cols: p.grid_cols,
                grid_rows: p.grid_rows,
                src_row,
                src_col,
            });
        }

        let stale_keys: Vec<PlacementKey> = self
            .entries
            .keys()
            .filter(|k| !seen.contains(k))
            .copied()
            .collect();
        for key in stale_keys {
            if let Some(entry) = self.entries.remove(&key) {
                append_delete_image(&mut out, entry.host_image_id);
                grid_changed = true;
            }
        }

        if new_active != self.active {
            grid_changed = true;
        }
        self.active = new_active;
        self.last_placements_generation = placements_generation;
        self.last_storage_generation = storage_gen;
        self.last_scrollback_rows = scrollback_rows;
        (out, grid_changed)
    }

    pub fn clear_all(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        for entry in self.entries.values() {
            append_delete_image(&mut out, entry.host_image_id);
        }
        self.entries.clear();
        self.active.clear();
        self.last_placements_generation = 0;
        self.last_storage_generation = 0;
        self.last_scrollback_rows = 0;
        self.has_playing_animation = false;
        self.anim_check_needed = false;
        self.next_anim_ms = None;
        out
    }

    pub fn invalidate_uploads(&mut self) {
        for entry in self.entries.values_mut() {
            entry.uploaded_generation = 0;
        }
        self.last_placements_generation = 0;
        self.last_storage_generation = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::ghostty_vt::{Event, kitty_graphics_available};

    fn make_rgba_4x4_png() -> Vec<u8> {
        let mut pixels = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u8 {
            for x in 0..4u8 {
                pixels.extend_from_slice(&[x * 64, y * 64, 128, 255]);
            }
        }
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
        }
        buf
    }

    #[test]
    fn diacritics_table_is_exact_and_sorted() {
        assert_eq!(DIACRITICS.len(), 297);
        assert_eq!(DIACRITICS[0], '\u{0305}');
        assert_eq!(DIACRITICS[30], '\u{0483}');
        assert_eq!(DIACRITICS[294], '\u{1D242}');
        assert_eq!(DIACRITICS[296], '\u{1D244}');
        for pair in DIACRITICS.windows(2) {
            assert!(pair[0] < pair[1], "diacritics must be strictly sorted");
        }
    }

    #[test]
    fn ghostty_to_ghostty_unicode_placeholder_round_trip() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(20, 10).unwrap();
        inner.resize(20, 10, 10, 20).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        let png_bytes = make_rgba_4x4_png();
        let b64 = String::from_utf8(encode_base64(&png_bytes)).unwrap();
        let seq = format!("\x1b_Gf=100,a=T,t=d,i=7,c=4,r=2;{b64}\x1b\\");
        inner.write(seq.as_bytes());
        assert_eq!(
            inner.take_events(),
            vec![Event::Output(b"\x1b_Gi=7;OK\x1b\\".to_vec())]
        );

        let update = inner.update_render_state().unwrap();
        assert_ne!(update.image_placements_generation, 0);

        let mut mgr = TerminalKittyGraphics {
            enabled: true,
            ..Default::default()
        };
        let (apc, changed) = mgr.sync(
            &inner,
            update.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(changed);
        assert!(!apc.is_empty());
        assert_eq!(mgr.active.len(), 1);
        let active = mgr.active[0];
        assert_eq!(active.grid_cols, 4);
        assert_eq!(active.grid_rows, 2);
        assert_eq!((active.host_image_id >> 24) as u8, HOST_IMAGE_ID_MSB);

        let mut host = GhosttyTerminal::new(20, 10).unwrap();
        host.resize(20, 10, 10, 20).unwrap();
        host.set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();
        host.write(&apc);

        let rgb = active.host_image_id & 0x00FF_FFFF;
        let r = (rgb >> 16) & 0xFF;
        let g = (rgb >> 8) & 0xFF;
        let b = rgb & 0xFF;
        let mut grid_seq = Vec::new();
        for row in 0..active.grid_rows as usize {
            let sgr = format!(
                "\x1b[{};{}H\x1b[38;2;{r};{g};{b}m",
                active.screen_row as usize + row + 1,
                active.col as usize + 1
            );
            grid_seq.extend_from_slice(sgr.as_bytes());
            for col in 0..active.grid_cols as usize {
                let mut buf = [0u8; 16];
                let len =
                    encode_placeholder_utf8(row, col, active.host_image_id, &mut buf).unwrap();
                grid_seq.extend_from_slice(&buf[..len]);
            }
        }
        host.write(&grid_seq);
        let _ = host.update_render_state().unwrap();

        let host_placements = host.render_image_placements().unwrap();
        assert_eq!(host_placements.len(), 2);
        for (idx, p) in host_placements.iter().enumerate() {
            assert_eq!(p.image_id, active.host_image_id);
            assert_eq!(p.viewport_row, idx as i32);
            assert_eq!(p.viewport_col, 0);
            assert_eq!(p.grid_cols, 4);
            assert_eq!(p.grid_rows, 1);
        }
        let host_img = host
            .kitty_image_data(active.host_image_id)
            .unwrap()
            .unwrap();
        assert_eq!((host_img.width, host_img.height), (4, 4));
    }

    #[test]
    fn cropped_source_rect_round_trips_to_cropped_host_image() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(20, 10).unwrap();
        inner.resize(20, 10, 10, 20).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        let png_bytes = make_rgba_4x4_png();
        let b64 = String::from_utf8(encode_base64(&png_bytes)).unwrap();
        let seq = format!("\x1b_Gf=100,a=T,t=d,i=8,x=1,y=1,w=2,h=2,c=2,r=1;{b64}\x1b\\");
        inner.write(seq.as_bytes());
        assert_eq!(
            inner.take_events(),
            vec![Event::Output(b"\x1b_Gi=8;OK\x1b\\".to_vec())]
        );

        let update = inner.update_render_state().unwrap();
        let mut mgr = TerminalKittyGraphics {
            enabled: true,
            ..Default::default()
        };
        let (apc, changed) = mgr.sync(
            &inner,
            update.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(changed);
        let active = mgr.active[0];

        let mut host = GhosttyTerminal::new(20, 10).unwrap();
        host.resize(20, 10, 10, 20).unwrap();
        host.set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();
        host.write(&apc);
        let host_img = host
            .kitty_image_data(active.host_image_id)
            .unwrap()
            .unwrap();
        assert_eq!((host_img.width, host_img.height), (2, 2));
    }

    #[test]
    fn scrollback_image_stays_active_without_reupload_and_keeps_screen_row() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(20, 6).unwrap();
        inner.resize(20, 6, 10, 20).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        let png_bytes = make_rgba_4x4_png();
        let b64 = String::from_utf8(encode_base64(&png_bytes)).unwrap();
        let seq = format!("\x1b_Gf=100,a=T,t=d,i=11,c=4,r=2;{b64}\x1b\\");
        inner.write(seq.as_bytes());
        assert_eq!(
            inner.take_events(),
            vec![Event::Output(b"\x1b_Gi=11;OK\x1b\\".to_vec())]
        );

        let update1 = inner.update_render_state().unwrap();
        let mut mgr = TerminalKittyGraphics::new(true);
        let (apc1, changed1) = mgr.sync(
            &inner,
            update1.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(changed1);
        assert!(!apc1.is_empty());
        let host_id = mgr.active[0].host_image_id;
        assert_eq!(mgr.active[0].screen_row, 0);

        inner.write(&b"\r\n".repeat(12));
        let update2 = inner.update_render_state().unwrap();
        let sb_rows = inner.scrollback_rows().unwrap();
        assert!(sb_rows > 0);
        assert!(inner.render_image_placements().unwrap().is_empty());
        let sb_placements = inner.scrollback_image_placements().unwrap();
        assert_eq!(sb_placements.len(), 1);
        assert_eq!(sb_placements[0].viewport_row, 0);
        assert_eq!(sb_placements[0].viewport_col, 0);
        assert_eq!(sb_placements[0].grid_cols, 4);
        assert_eq!(sb_placements[0].grid_rows, 2);

        let (apc2, changed2) = mgr.sync(
            &inner,
            update2.image_placements_generation,
            sb_rows,
            false,
            SyncMode::Normal,
        );
        assert!(
            apc2.is_empty(),
            "scrolling into history must not re-upload or delete"
        );
        assert!(!changed2);
        assert_eq!(mgr.active.len(), 1);
        assert_eq!(mgr.active[0].host_image_id, host_id);
        assert_eq!(mgr.active[0].screen_row, 0);
    }

    #[test]
    fn contains_delete_all_apc_matches_only_delete_all_commands() {
        assert!(contains_delete_all_apc(b"\x1b_Ga=d,d=A,q=2\x1b\\"));
        assert!(contains_delete_all_apc(b"\x1b_Ga=d,d=a\x1b\\"));
        assert!(contains_delete_all_apc(b"\x1b_Ga=d,q=2\x1b\\"));
        assert!(contains_delete_all_apc(
            b"prefix\x1b_Ga=d,d=A,q=2\x07suffix"
        ));
        assert!(!contains_delete_all_apc(b"\x1b_Ga=d,d=i,i=7,q=2\x1b\\"));
        assert!(!contains_delete_all_apc(
            b"\x1b_Gf=100,a=t,t=d,i=1;AAAA\x1b\\"
        ));
        assert!(!contains_delete_all_apc(b"plain text"));
    }

    #[cfg(unix)]
    #[test]
    fn temp_file_child_medium_loads_png_from_temp_dir() {
        use std::os::unix::ffi::OsStrExt as _;
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(20, 6).unwrap();
        let tmp_dir = std::env::temp_dir();
        assert!(
            inner
                .set_kitty_image_mediums(false, Some(tmp_dir.as_os_str().as_bytes()), true)
                .unwrap()
        );
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();
        let png_bytes = make_rgba_4x4_png();
        let path = write_kitty_temp_file(0x4F00_9999, &png_bytes).unwrap();
        let b64_path = String::from_utf8(encode_base64(path.as_os_str().as_bytes())).unwrap();
        let seq = format!("\x1b_Gf=100,a=t,t=t,i=12;{b64_path}\x1b\\");
        inner.write(seq.as_bytes());
        let events = inner.take_events();
        let _ = std::fs::remove_file(&path);
        assert_eq!(events, vec![Event::Output(b"\x1b_Gi=12;OK\x1b\\".to_vec())]);
        let img = inner.kitty_image_data(12).unwrap().unwrap();
        assert_eq!((img.width, img.height), (4, 4));
    }

    #[test]
    fn kitty_animation_ticks_in_place_without_reuploading_static_images() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(40, 12).unwrap();
        inner.resize(40, 12, 10, 20).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        let cmds = concat!(
            "\x1b_Ga=T,f=32,i=20,s=1,v=1,c=2,r=1;/wAA/w==\x1b\\",
            "\x1b_Ga=f,f=32,i=20,s=1,v=1,z=40;AAD//w==\x1b\\",
            "\x1b_Ga=a,i=20,r=1,z=30\x1b\\",
            "\x1b_Ga=a,i=20,s=3\x1b\\",
            "\x1b_Ga=T,f=32,i=21,s=1,v=1,c=2,r=1;AP8A/w==\x1b\\",
        );
        inner.write(cmds.as_bytes());

        let update1 = inner.update_render_state().unwrap();
        let mut mgr = TerminalKittyGraphics::new(true);
        let (apc1, grid_changed1) = mgr.sync(
            &inner,
            update1.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(grid_changed1);
        assert_eq!(mgr.active.len(), 2);

        let apc1_str = String::from_utf8(apc1).unwrap();
        let anim_key = PlacementKey {
            inner_image_id: 20,
            inner_placement_id: 0,
            is_virtual: false,
            grid_cols: 2,
            grid_rows: 1,
            source_x: 0,
            source_y: 0,
            source_width: 1,
            source_height: 1,
        };
        let static_key = PlacementKey {
            inner_image_id: 21,
            inner_placement_id: 0,
            is_virtual: false,
            grid_cols: 2,
            grid_rows: 1,
            source_x: 0,
            source_y: 0,
            source_width: 1,
            source_height: 1,
        };
        let host_id_20 = mgr.entries.get(&anim_key).unwrap().host_image_id;
        let host_id_21 = mgr.entries.get(&static_key).unwrap().host_image_id;
        let prefix_20 = format!("\x1b_Gf=100,a=t,t=d,i={host_id_20},q=2,m=0;");
        let prefix_21 = format!("\x1b_Gf=100,a=t,t=d,i={host_id_21},q=2,m=0;");
        assert!(apc1_str.contains(&prefix_20));
        assert!(apc1_str.contains(&prefix_21));
        let frame1_start = apc1_str.find(&prefix_20).unwrap() + prefix_20.len();
        let frame1_end = frame1_start + apc1_str[frame1_start..].find("\x1b\\").unwrap();
        let frame1_b64 = &apc1_str[frame1_start..frame1_end];

        assert_eq!(inner.tick_kitty_animations(1000).unwrap(), Some(1030));
        assert_eq!(inner.tick_kitty_animations(1030).unwrap(), Some(1070));

        let update2 = inner.update_render_state().unwrap();
        let (apc2, grid_changed2) = mgr.sync(
            &inner,
            update2.image_placements_generation,
            0,
            false,
            SyncMode::CheckFrames,
        );
        assert!(!grid_changed2);
        let apc2_str = String::from_utf8(apc2).unwrap();
        assert!(apc2_str.contains(&prefix_20));
        assert!(
            !apc2_str.contains(&format!("i={host_id_21}")),
            "static image must not be re-uploaded on animation tick: {apc2_str}"
        );
        let frame2_start = apc2_str.find(&prefix_20).unwrap() + prefix_20.len();
        let frame2_end = frame2_start + apc2_str[frame2_start..].find("\x1b\\").unwrap();
        let frame2_b64 = &apc2_str[frame2_start..frame2_end];
        assert_ne!(frame1_b64, frame2_b64);

        inner.write(b"\x1b_Ga=a,i=20,s=1\x1b\\");
        assert_eq!(inner.tick_kitty_animations(1070).unwrap(), None);
    }

    #[test]
    fn virtual_u1_placement_merges_rows_into_single_host_upload_without_gaps() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(40, 12).unwrap();
        inner.resize(40, 12, 10, 20).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        // Build a 16x13 RGBA PNG (height not divisible by 4 rows).
        let (img_w, img_h) = (16u32, 13u32);
        let mut pixels = Vec::with_capacity((img_w * img_h * 4) as usize);
        for y in 0..img_h {
            for x in 0..img_w {
                pixels.extend_from_slice(&[(x * 16) as u8, (y * 19) as u8, 200, 255]);
            }
        }
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, img_w, img_h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
        }
        let b64 = String::from_utf8(encode_base64(&png_bytes)).unwrap();

        // Yazi-style virtual placement (`a=T,C=1,U=1,c=8,r=4`).
        let mut seq = format!("\x1b_Gq=2,a=T,C=1,U=1,f=100,i=42,c=8,r=4;{b64}\x1b\\").into_bytes();
        // Write 4x8 placeholder grid with a popup gap on row 1 (cols 3..5 replaced by spaces).
        for row in 0..4usize {
            seq.extend_from_slice(format!("\x1b[{};1H", row + 1).as_bytes());
            for col in 0..8usize {
                if row == 1 && (3..5).contains(&col) {
                    seq.extend_from_slice(b"\x1b[0m ");
                    continue;
                }
                seq.extend_from_slice(b"\x1b[38;2;0;0;42m");
                let mut buf = [0u8; 16];
                let len = encode_placeholder_utf8(row, col, 42, &mut buf).unwrap();
                seq.extend_from_slice(&buf[..len]);
            }
        }
        inner.write(&seq);

        let update = inner.update_render_state().unwrap();
        let mut mgr = TerminalKittyGraphics::new(true);
        let (apc, changed) = mgr.sync(
            &inner,
            update.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(changed);
        let apc_str = String::from_utf8(apc.clone()).unwrap();
        assert_eq!(apc_str.matches("a=t,t=d").count(), 1, "{apc_str}");
        assert_eq!(mgr.active.len(), 5);
        let host_id = mgr.active[0].host_image_id;
        assert!(apc_str.contains(&format!("\x1b_Ga=p,U=1,i={host_id},c=8,r=4,q=2\x1b\\")));
        let got_origins: Vec<(i32, i32, u32, u32, u32)> = mgr
            .active
            .iter()
            .map(|p| {
                assert_eq!(p.host_image_id, host_id);
                (p.screen_row, p.col, p.grid_cols, p.src_row, p.src_col)
            })
            .collect();
        assert_eq!(
            got_origins,
            vec![
                (0, 0, 8, 0, 0),
                (1, 0, 3, 1, 0),
                (1, 5, 3, 1, 5),
                (2, 0, 8, 2, 0),
                (3, 0, 8, 3, 0),
            ]
        );

        // ForceReupload must also emit exactly 1 transmit for the shared virtual placement.
        let (reupload, reupload_changed) = mgr.sync(
            &inner,
            update.image_placements_generation,
            0,
            false,
            SyncMode::ForceReupload,
        );
        assert!(reupload_changed);
        let reupload_str = String::from_utf8(reupload).unwrap();
        assert_eq!(reupload_str.matches("a=t,t=d").count(), 1, "{reupload_str}");

        // Replay into a host GhosttyTerminal and confirm the full 16x13 image is preserved.
        let mut host = GhosttyTerminal::new(40, 12).unwrap();
        host.resize(40, 12, 10, 20).unwrap();
        host.set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();
        host.write(&apc);
        let host_img = host.kitty_image_data(host_id).unwrap().unwrap();
        assert_eq!((host_img.width, host_img.height), (img_w, img_h));
    }

    #[test]
    fn tiled_fixed_kgp_old_placements_coalesce_into_single_host_upload() {
        if kitty_graphics_available() != Some(true) {
            return;
        }
        let mut inner = GhosttyTerminal::new(40, 12).unwrap();
        inner.resize(40, 12, 10, 24).unwrap();
        inner
            .set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();

        let (img_w, img_h) = (40u32, 68u32);
        let mut pixels = Vec::with_capacity((img_w * img_h * 4) as usize);
        for y in 0..img_h {
            for x in 0..img_w {
                pixels.extend_from_slice(&[(x * 6) as u8, (y * 3) as u8, 180, 255]);
            }
        }
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, img_w, img_h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
        }
        let b64 = String::from_utf8(encode_base64(&png_bytes)).unwrap();

        let mut seq = format!("\x1b_Gq=2,a=t,i=55,f=100;{b64}\x1b\\").into_bytes();
        let row_heights = [22u32, 23u32, 23u32];
        let mut pid = 1u32;
        let mut sy = 0u32;
        for (r, &rh) in row_heights.iter().enumerate() {
            for c in 0..4u32 {
                let sx = c * 10;
                seq.extend_from_slice(
                    format!(
                        "\x1b[{};{}H\x1b_Gq=2,a=p,i=55,p={pid},x={sx},y={sy},w=10,h={rh},c=1,r=1,z=-1,C=1\x1b\\",
                        r + 1,
                        c + 1
                    )
                    .as_bytes(),
                );
                pid += 1;
            }
            sy += rh;
        }
        inner.write(&seq);

        let update = inner.update_render_state().unwrap();
        let mut mgr = TerminalKittyGraphics::new(true);
        let (apc, changed) = mgr.sync(
            &inner,
            update.image_placements_generation,
            0,
            false,
            SyncMode::Normal,
        );
        assert!(changed);
        let apc_str = String::from_utf8(apc.clone()).unwrap();
        assert_eq!(apc_str.matches("a=t,t=d").count(), 1, "{apc_str}");
        assert_eq!(mgr.active.len(), 1);
        let active = mgr.active[0];
        assert_eq!(
            (
                active.screen_row,
                active.col,
                active.grid_cols,
                active.grid_rows
            ),
            (0, 0, 4, 3)
        );
        assert!(apc_str.contains(&format!(
            "\x1b_Ga=p,U=1,i={},c=4,r=3,q=2\x1b\\",
            active.host_image_id
        )));

        let mut host = GhosttyTerminal::new(40, 12).unwrap();
        host.resize(40, 12, 10, 24).unwrap();
        host.set_kitty_image_storage_limit(64 * 1024 * 1024)
            .unwrap();
        host.write(&apc);
        let host_img = host
            .kitty_image_data(active.host_image_id)
            .unwrap()
            .unwrap();
        assert_eq!((host_img.width, host_img.height), (img_w, img_h));
    }
}
