//! Alnilam Image — decodes PNG, JPEG, WebP and SVG into straight-alpha RGBA8.
//!
//! * SVG is rasterized with resvg (no text, no external resources) at 2× its intrinsic size
//!
//! * Format sniffed from magic bytes, never from the file extension
//! * `decode_batch` decodes every image of a page in parallel on the rayon pool
//! * Hard pixel-count cap so a hostile header cannot make us allocate gigabytes
#![forbid(unsafe_code)]

use rayon::prelude::*;
use std::fmt;
use std::io::Cursor;

/// Largest image we agree to decode (≈ 8K × 8K).
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA8, row-major.
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        match self.rgba.get(i..i + 4) {
            Some(p) => [p[0], p[1], p[2], p[3]],
            None => [0; 4],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ImageError {
    UnknownFormat,
    TooLarge,
    Decode(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::UnknownFormat => write!(f, "unknown image format"),
            ImageError::TooLarge => write!(f, "image exceeds pixel budget"),
            ImageError::Decode(e) => write!(f, "decode error: {e}"),
        }
    }
}

impl std::error::Error for ImageError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    Svg,
}

/// A decoded image plus its intrinsic (CSS pixel) size. For raster formats the
/// intrinsic size equals the pixel size; SVG is rasterized at a higher density.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub image: Image,
    pub intrinsic: (f32, f32),
}

/// Largest edge (in pixels) an SVG is rasterized to.
pub const SVG_MAX_EDGE: f32 = 2048.0;

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let head = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
    let start = head.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(head.len());
    let head = &head[start..];
    head.starts_with(b"<") && head.windows(4).any(|w| w == b"<svg")
}

pub fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(Format::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(Format::WebP)
    } else if looks_like_svg(bytes) {
        Some(Format::Svg)
    } else {
        None
    }
}

fn check_size(w: u32, h: u32) -> Result<(), ImageError> {
    if w == 0 || h == 0 || w as u64 * h as u64 > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<Image, ImageError> {
    decode_sized(bytes).map(|d| d.image)
}

/// Decode and report the intrinsic size (differs from the pixel size for SVG).
pub fn decode_sized(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let raster = |image: Image| {
        let intrinsic = (image.width as f32, image.height as f32);
        Decoded { image, intrinsic }
    };
    match sniff(bytes) {
        Some(Format::Png) => decode_png(bytes).map(raster),
        Some(Format::Jpeg) => decode_jpeg(bytes).map(raster),
        Some(Format::WebP) => decode_webp(bytes).map(raster),
        Some(Format::Svg) => decode_svg(bytes, 2.0),
        None => Err(ImageError::UnknownFormat),
    }
}

fn decode_webp(bytes: &[u8]) -> Result<Image, ImageError> {
    let err = |e: image_webp::DecodingError| ImageError::Decode(e.to_string());
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(err)?;
    let (w, h) = dec.dimensions();
    check_size(w, h)?;
    let size = dec.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut buf = vec![0u8; size];
    dec.read_image(&mut buf).map_err(err)?;
    let rgba = if dec.has_alpha() {
        buf
    } else {
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        buf.as_chunks::<3>().0.iter().for_each(|p| out.extend_from_slice(&[p[0], p[1], p[2], 255]));
        out
    };
    if rgba.len() != w as usize * h as usize * 4 {
        return Err(ImageError::Decode("truncated pixel data".into()));
    }
    Ok(Image { width: w, height: h, rgba })
}

/// Rasterize an SVG document at `density` × its intrinsic size (capped at [`SVG_MAX_EDGE`]).
pub fn decode_svg(bytes: &[u8], density: f32) -> Result<Decoded, ImageError> {
    use resvg::{tiny_skia, usvg};
    let opts = usvg::Options::default();
    let tree = usvg::Tree::from_data(bytes, &opts).map_err(|e| ImageError::Decode(e.to_string()))?;
    let size = tree.size();
    let (iw, ih) = (size.width(), size.height());
    if !(iw > 0.0 && ih > 0.0) {
        return Err(ImageError::Decode("svg has no size".into()));
    }
    let scale = density.min(SVG_MAX_EDGE / iw.max(ih)).max(1e-3);
    let (pw, ph) = (((iw * scale).ceil() as u32).max(1), ((ih * scale).ceil() as u32).max(1));
    check_size(pw, ph)?;
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or(ImageError::TooLarge)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; convert back to straight alpha
    let mut rgba = pixmap.take();
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(Decoded {
        image: Image { width: pw, height: ph, rgba },
        intrinsic: (iw, ih),
    })
}

fn decode_png(bytes: &[u8]) -> Result<Image, ImageError> {
    let err = |e: png::DecodingError| ImageError::Decode(e.to_string());
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(err)?;
    {
        let info = reader.info();
        check_size(info.width, info.height)?;
    }
    let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut buf = vec![0u8; size];
    let frame = reader.next_frame(&mut buf).map_err(err)?;
    let (w, h) = (frame.width, frame.height);
    let line = frame.line_size;
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for row in buf.chunks(line).take(h as usize) {
        match frame.color_type {
            png::ColorType::Rgba => rgba.extend_from_slice(&row[..w as usize * 4]),
            png::ColorType::Rgb => row[..w as usize * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .for_each(|p| rgba.extend_from_slice(&[p[0], p[1], p[2], 255])),
            png::ColorType::GrayscaleAlpha => row[..w as usize * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .for_each(|p| rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]])),
            png::ColorType::Grayscale => row[..w as usize].iter().for_each(|&g| rgba.extend_from_slice(&[g, g, g, 255])),
            png::ColorType::Indexed => return Err(ImageError::Decode("palette not expanded".into())),
        }
    }
    Ok(Image { width: w, height: h, rgba })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Image, ImageError> {
    let mut dec = jpeg_decoder::Decoder::new(bytes);
    dec.read_info().map_err(|e| ImageError::Decode(e.to_string()))?;
    let info = dec.info().ok_or_else(|| ImageError::Decode("missing header".into()))?;
    check_size(info.width as u32, info.height as u32)?;
    let px = dec.decode().map_err(|e| ImageError::Decode(e.to_string()))?;
    let n = info.width as usize * info.height as usize;
    let mut rgba = Vec::with_capacity(n * 4);
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px.as_chunks::<3>().0.iter().for_each(|p| rgba.extend_from_slice(&[p[0], p[1], p[2], 255])),
        jpeg_decoder::PixelFormat::L8 => px.iter().for_each(|&g| rgba.extend_from_slice(&[g, g, g, 255])),
        jpeg_decoder::PixelFormat::L16 => px.as_chunks::<2>().0.iter().for_each(|p| rgba.extend_from_slice(&[p[0], p[0], p[0], 255])),
        jpeg_decoder::PixelFormat::CMYK32 => px.as_chunks::<4>().0.iter().for_each(|p| {
            // Adobe CMYK JPEGs are stored inverted
            let k = p[3] as u32;
            let c = |v: u8| ((v as u32 * k) / 255) as u8;
            rgba.extend_from_slice(&[c(p[0]), c(p[1]), c(p[2]), 255])
        }),
    }
    if rgba.len() != n * 4 {
        return Err(ImageError::Decode("truncated pixel data".into()));
    }
    Ok(Image {
        width: info.width as u32,
        height: info.height as u32,
        rgba,
    })
}

/// Decode many images in parallel. Order of results matches the input order.
pub fn decode_batch<K: Send>(inputs: Vec<(K, Vec<u8>)>) -> Vec<(K, Result<Decoded, ImageError>)> {
    inputs.into_par_iter().map(|(k, bytes)| (k, decode_sized(&bytes))).collect()
}

/// Pick the best candidate from a `srcset` attribute for a slot `slot_w` CSS pixels wide
/// at device pixel ratio `dpr`. Supports `x` and `w` descriptors; returns `None` if empty.
pub fn pick_srcset(srcset: &str, slot_w: f32, dpr: f32) -> Option<String> {
    let mut cands: Vec<(String, f32)> = Vec::new();
    for part in srcset.split(',') {
        let mut it = part.split_whitespace();
        let Some(url) = it.next() else { continue };
        let density = match it.next() {
            Some(d) if d.ends_with('x') => d.trim_end_matches('x').parse::<f32>().ok(),
            Some(d) if d.ends_with('w') => d.trim_end_matches('w').parse::<f32>().ok().map(|w| w / slot_w.max(1.0)),
            Some(_) => None,
            None => Some(1.0),
        };
        if let Some(d) = density.filter(|d| d.is_finite() && *d > 0.0) {
            cands.push((url.to_owned(), d));
        }
    }
    // smallest density that still covers dpr, else the densest available
    let best_cover = cands.iter().filter(|c| c.1 >= dpr - 1e-3).min_by(|a, b| a.1.total_cmp(&b.1));
    best_cover.or_else(|| cands.iter().max_by(|a, b| a.1.total_cmp(&b.1))).map(|c| c.0.clone())
}

/// Resolve a `sizes` attribute to a slot width: the first entry whose media condition
/// (`max-width`/`min-width` only) matches, else the last entry; defaults to the viewport.
pub fn resolve_sizes(sizes: &str, viewport_w: f32) -> f32 {
    let len = |v: &str| -> Option<f32> {
        let v = v.trim();
        if let Some(n) = v.strip_suffix("vw") {
            n.trim().parse::<f32>().ok().map(|n| n * viewport_w / 100.0)
        } else if let Some(n) = v.strip_suffix("px") {
            n.trim().parse().ok()
        } else if let Some(n) = v.strip_suffix("em") {
            n.trim().parse::<f32>().ok().map(|n| n * 16.0)
        } else {
            None
        }
    };
    for entry in sizes.split(',') {
        let entry = entry.trim();
        if let Some(rest) = entry.strip_prefix('(') {
            let Some((cond, value)) = rest.split_once(')') else { continue };
            let Some((feat, v)) = cond.split_once(':') else { continue };
            let Some(v) = len(v) else { continue };
            let ok = match feat.trim() {
                "max-width" => viewport_w <= v,
                "min-width" => viewport_w >= v,
                _ => false,
            };
            if ok {
                if let Some(w) = len(value) {
                    return w;
                }
            }
        } else if let Some(w) = len(entry) {
            return w;
        }
    }
    viewport_w
}

/// Decode the payload of a `data:` URL (base64 or percent-encoded). Returns `None` if malformed.
pub fn data_url_bytes(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if meta.ends_with(";base64") {
        base64_decode(payload)
    } else {
        Some(percent_decode(payload))
    }
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(color);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().expect("header");
            wr.write_image_data(data).expect("data");
        }
        out
    }

    #[test]
    fn png_rgb_and_gray() {
        let rgb = png_bytes(2, 1, png::ColorType::Rgb, &[255, 0, 0, 0, 0, 255]);
        let img = decode(&rgb).expect("decode");
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(img.pixel(1, 0), [0, 0, 255, 255]);
        let g = png_bytes(1, 2, png::ColorType::GrayscaleAlpha, &[10, 20, 30, 40]);
        assert_eq!(decode(&g).expect("gray").pixel(0, 1), [30, 30, 30, 40]);
    }

    #[test]
    fn jpeg_baseline() {
        let img = decode(include_bytes!("../tests/fixtures/tiny.jpg")).expect("jpeg");
        assert_eq!((img.width, img.height), (16, 8));
        let [r, g, b, a] = img.pixel(1, 0);
        assert!(r > 200 && g > 100 && b < 120 && a == 255, "top of the sunset is orange: {r},{g},{b}");
    }

    #[test]
    fn batch_is_parallel_and_ordered() {
        let inputs: Vec<(usize, Vec<u8>)> = (0..16u8)
            .map(|i| (i as usize, png_bytes(1, 1, png::ColorType::Rgba, &[i, 0, 0, 255])))
            .collect();
        let out = decode_batch(inputs);
        for (i, (k, r)) in out.iter().enumerate() {
            assert_eq!(*k, i);
            assert_eq!(r.as_ref().expect("ok").image.pixel(0, 0)[0], i as u8);
        }
        assert_eq!(decode(b"GIF89a").unwrap_err(), ImageError::UnknownFormat);
    }

    #[test]
    fn svg_rasterizes_at_double_density() {
        let svg = br##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect x="0" y="0" width="10" height="10" fill="#ff0000"/><rect x="10" y="0" width="10" height="10" fill="#0000ff" fill-opacity="0.5"/></svg>"##;
        assert_eq!(sniff(svg), Some(Format::Svg));
        let d = decode_sized(svg).expect("svg");
        assert_eq!(d.intrinsic, (20.0, 10.0));
        assert_eq!((d.image.width, d.image.height), (40, 20));
        assert_eq!(d.image.pixel(5, 5), [255, 0, 0, 255]);
        let [r, g, b, a] = d.image.pixel(30, 10);
        assert!(r < 5 && g < 5 && b > 250 && (120..=135).contains(&a), "straight alpha blue: {r},{g},{b},{a}");
        assert!(decode(b"<html><body>no</body></html>").is_err());
    }

    #[test]
    fn webp_lossless_with_alpha() {
        let bytes = include_bytes!("../tests/fixtures/tiny.webp");
        assert_eq!(sniff(bytes), Some(Format::WebP));
        let img = decode(bytes).expect("webp");
        assert_eq!((img.width, img.height), (4, 2));
        assert_eq!(img.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(img.pixel(3, 1), [0, 0, 255, 128]);
    }

    #[test]
    fn srcset_and_sizes() {
        assert_eq!(pick_srcset("a.png 1x, b.png 2x", 100.0, 1.0).as_deref(), Some("a.png"));
        assert_eq!(pick_srcset("a.png 1x, b.png 2x", 100.0, 2.0).as_deref(), Some("b.png"));
        assert_eq!(pick_srcset("s.jpg 320w, m.jpg 800w, l.jpg 1600w", 640.0, 1.0).as_deref(), Some("m.jpg"));
        assert_eq!(pick_srcset("s.jpg 320w", 640.0, 1.0).as_deref(), Some("s.jpg"));
        assert_eq!(pick_srcset("", 640.0, 1.0), None);
        assert_eq!(resolve_sizes("(max-width: 600px) 100vw, 50vw", 1280.0), 640.0);
        assert_eq!(resolve_sizes("(max-width: 600px) 100vw, 50vw", 400.0), 400.0);
        assert_eq!(resolve_sizes("300px", 1280.0), 300.0);
        assert_eq!(resolve_sizes("", 1280.0), 1280.0);
    }

    #[test]
    fn data_urls() {
        assert_eq!(base64_decode("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(data_url_bytes("data:text/plain,a%20b").as_deref(), Some(&b"a b"[..]));
        let png = png_bytes(1, 1, png::ColorType::Rgba, &[1, 2, 3, 4]);
        let b64 = encode_b64(&png);
        let back = data_url_bytes(&format!("data:image/png;base64,{b64}")).expect("data url");
        assert_eq!(decode(&back).expect("png").pixel(0, 0), [1, 2, 3, 4]);
    }

    fn encode_b64(d: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in d.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }
}
