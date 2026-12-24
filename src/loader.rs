use crate::config::SortMode;
use eframe::egui::ColorImage;
use image::{AnimationDecoder, ColorType, DynamicImage, ImageFormat, ImageReader};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const SUPPORTED_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tga", "dds", "exr", "hdr", "tif", "tiff", "heic",
    "heif", "ico",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelMask {
    pub r: bool,
    pub g: bool,
    pub b: bool,
    pub a: bool,
}

impl Default for ChannelMask {
    fn default() -> Self {
        Self {
            r: true,
            g: true,
            b: true,
            a: true,
        }
    }
}

impl ChannelMask {
    pub fn active_count(self) -> u8 {
        self.r as u8 + self.g as u8 + self.b as u8 + self.a as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Static,
    AnimatedGif,
    Ico,
}

#[derive(Clone)]
pub struct ImageFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay_ms: u32,
    pub sub_info: Option<String>,
}

#[derive(Clone)]
pub struct LoadedImage {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub extension: String,
    pub bit_depth: u8,
    pub dpi: Option<u32>,
    pub file_size: u64,
    pub kind: MediaKind,
    pub frames: Vec<ImageFrame>,
}

enum MagicHint {
    Dds,
    Heic,
    Ico,
    Gif,
    Other,
}

fn sniff_magic_hint(path: &Path) -> MagicHint {
    let Ok(mut f) = File::open(path) else {
        return MagicHint::Other;
    };
    let mut head = [0u8; 32];
    let Ok(n) = f.read(&mut head) else {
        return MagicHint::Other;
    };
    if n >= 4 && &head[0..4] == b"DDS " {
        return MagicHint::Dds;
    }
    if n >= 4 && head[0..4] == [0x00, 0x00, 0x01, 0x00] {
        return MagicHint::Ico;
    }
    if n >= 6 && (&head[0..6] == b"GIF87a" || &head[0..6] == b"GIF89a") {
        return MagicHint::Gif;
    }
    if n >= 12 && &head[4..8] == b"ftyp" {
        let brand = &head[8..12];
        if matches!(
            brand,
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1"
        ) {
            return MagicHint::Heic;
        }
    }
    MagicHint::Other
}

fn format_display_name(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF",
        ImageFormat::WebP => "WEBP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Tga => "TGA",
        ImageFormat::Dds => "DDS",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Hdr => "HDR",
        ImageFormat::OpenExr => "EXR",
        ImageFormat::Ico => "ICO",
        _ => "IMG",
    }
}

impl LoadedImage {
    pub fn from_clipboard_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        let file_size = rgba.len() as u64;
        Self {
            path: None,
            file_name: "クリップボード画像".to_string(),
            extension: "CLIP".to_string(),
            bit_depth: 8,
            dpi: None,
            file_size,
            kind: MediaKind::Static,
            frames: vec![ImageFrame {
                width,
                height,
                rgba,
                delay_ms: 0,
                sub_info: None,
            }],
        }
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let meta = fs::metadata(path).map_err(|e| format!("ファイル情報の取得に失敗しました: {e}"))?;
        let file_size = meta.len();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        let fallback_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_uppercase();

        match sniff_magic_hint(path) {
            MagicHint::Dds => {
                let (w, h, b, data) = load_dds(path)?;
                Ok(Self {
                    path: Some(path.to_path_buf()),
                    file_name,
                    extension: "DDS".to_string(),
                    bit_depth: b,
                    dpi: None,
                    file_size,
                    kind: MediaKind::Static,
                    frames: vec![ImageFrame {
                        width: w,
                        height: h,
                        rgba: data,
                        delay_ms: 0,
                        sub_info: None,
                    }],
                })
            }
            MagicHint::Heic => {
                let (w, h, b, dpi, data) = load_heic(path)?;
                Ok(Self {
                    path: Some(path.to_path_buf()),
                    file_name,
                    extension: "HEIC".to_string(),
                    bit_depth: b,
                    dpi,
                    file_size,
                    kind: MediaKind::Static,
                    frames: vec![ImageFrame {
                        width: w,
                        height: h,
                        rgba: data,
                        delay_ms: 0,
                        sub_info: None,
                    }],
                })
            }
            MagicHint::Ico => {
                let frames = load_ico_entries(path)?;
                Ok(Self {
                    path: Some(path.to_path_buf()),
                    file_name,
                    extension: "ICO".to_string(),
                    bit_depth: 8,
                    dpi: None,
                    file_size,
                    kind: MediaKind::Ico,
                    frames,
                })
            }
            MagicHint::Gif => {
                let frames = load_gif_frames(path)?;
                let kind = if frames.len() > 1 {
                    MediaKind::AnimatedGif
                } else {
                    MediaKind::Static
                };
                Ok(Self {
                    path: Some(path.to_path_buf()),
                    file_name,
                    extension: "GIF".to_string(),
                    bit_depth: 8,
                    dpi: None,
                    file_size,
                    kind,
                    frames,
                })
            }
            MagicHint::Other => {
                let reader = ImageReader::open(path)
                    .map_err(|e| format!("ファイルを開けません: {e}"))?
                    .with_guessed_format()
                    .map_err(|e| format!("形式の判別に失敗しました: {e}"))?;

                let detected_fmt = reader.format();
                if detected_fmt.is_none() {
                    if fallback_ext.eq_ignore_ascii_case("heic")
                        || fallback_ext.eq_ignore_ascii_case("heif")
                    {
                        let (w, h, b, dpi, data) = load_heic(path)?;
                        return Ok(Self {
                            path: Some(path.to_path_buf()),
                            file_name,
                            extension: "HEIC".to_string(),
                            bit_depth: b,
                            dpi,
                            file_size,
                            kind: MediaKind::Static,
                            frames: vec![ImageFrame {
                                width: w,
                                height: h,
                                rgba: data,
                                delay_ms: 0,
                                sub_info: None,
                            }],
                        });
                    }
                    let ext_note = if fallback_ext.is_empty() {
                        String::new()
                    } else {
                        format!(" (.{})", fallback_ext.to_ascii_lowercase())
                    };
                    return Err(format!("非対応のファイル形式です{ext_note}"));
                }

                let fmt = detected_fmt.unwrap();
                let fmt_label = format_display_name(fmt).to_string();
                let dyn_img = reader.decode().map_err(|e| {
                    if matches!(e, image::ImageError::Unsupported(_)) {
                        format!("非対応のファイル形式です ({fmt_label})")
                    } else {
                        format!("画像の読み込みに失敗しました: {e}")
                    }
                })?;

                let bit_depth = color_type_bits(dyn_img.color());
                let dpi = extract_dpi(path, &fmt_label);
                let is_hdr = matches!(fmt, ImageFormat::Hdr);
                let rgba_img = convert_to_rgba8(dyn_img, is_hdr);
                let (w, h) = rgba_img.dimensions();

                Ok(Self {
                    path: Some(path.to_path_buf()),
                    file_name,
                    extension: if fmt_label.is_empty() {
                        fallback_ext
                    } else {
                        fmt_label
                    },
                    bit_depth,
                    dpi,
                    file_size,
                    kind: MediaKind::Static,
                    frames: vec![ImageFrame {
                        width: w,
                        height: h,
                        rgba: rgba_img.into_raw(),
                        delay_ms: 0,
                        sub_info: None,
                    }],
                })
            }
        }
    }

    pub fn frame(&self, idx: usize) -> &ImageFrame {
        let i = idx.min(self.frames.len().saturating_sub(1));
        &self.frames[i]
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn has_media_bar(&self) -> bool {
        matches!(self.kind, MediaKind::AnimatedGif | MediaKind::Ico)
    }

    pub fn to_color_image(&self, frame_idx: usize, mask: ChannelMask) -> ColorImage {
        let f = self.frame(frame_idx);
        let pixel_count = (f.width as usize) * (f.height as usize);
        let mut out = vec![0u8; pixel_count * 4];
        let active = mask.active_count();

        if active == 1 {
            let ch = if mask.r {
                0
            } else if mask.g {
                1
            } else if mask.b {
                2
            } else {
                3
            };
            for (src, dst) in f.rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                let v = src[ch];
                dst[0] = v;
                dst[1] = v;
                dst[2] = v;
                dst[3] = 255;
            }
        } else if active == 0 {
            for dst in out.chunks_exact_mut(4) {
                dst[3] = 255;
            }
        } else {
            for (src, dst) in f.rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                dst[0] = if mask.r { src[0] } else { 0 };
                dst[1] = if mask.g { src[1] } else { 0 };
                dst[2] = if mask.b { src[2] } else { 0 };
                dst[3] = if mask.a { src[3] } else { 255 };
            }
        }

        ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &out)
    }

    pub fn crop_rgba(&self, frame_idx: usize, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
        let f = self.frame(frame_idx);
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let src_stride = (f.width as usize) * 4;
        let dst_stride = (w as usize) * 4;
        for row in 0..h as usize {
            let src_off = ((y as usize) + row) * src_stride + (x as usize) * 4;
            let dst_off = row * dst_stride;
            buf[dst_off..dst_off + dst_stride]
                .copy_from_slice(&f.rgba[src_off..src_off + dst_stride]);
        }
        buf
    }

    pub fn formatted_size(&self, spaced: bool) -> String {
        format_bytes(self.file_size, spaced)
    }
}

fn load_gif_frames(path: &Path) -> Result<Vec<ImageFrame>, String> {
    let file = File::open(path).map_err(|e| format!("GIFを開けません: {e}"))?;
    let decoder = image::codecs::gif::GifDecoder::new(BufReader::new(file))
        .map_err(|e| format!("GIF解析失敗: {e}"))?;
    let raw_frames = decoder
        .into_frames()
        .collect_frames()
        .map_err(|e| format!("GIFフレーム取得失敗: {e}"))?;

    if raw_frames.is_empty() {
        return Err("GIFにフレームが含まれていません".to_string());
    }

    let mut out = Vec::with_capacity(raw_frames.len());
    for fr in raw_frames {
        let (num, den) = fr.delay().numer_denom_ms();
        let delay_ms = if den == 0 {
            100
        } else {
            ((num as f32) / (den as f32)).round().max(20.0) as u32
        };
        let buf = fr.into_buffer();
        let (w, h) = buf.dimensions();
        out.push(ImageFrame {
            width: w,
            height: h,
            rgba: buf.into_raw(),
            delay_ms,
            sub_info: None,
        });
    }
    Ok(out)
}

/// ICOファイル内の全エントリを個別デコードして取得
fn load_ico_entries(path: &Path) -> Result<Vec<ImageFrame>, String> {
    let data = fs::read(path).map_err(|e| format!("ICO読み込み失敗: {e}"))?;
    if data.len() < 6 {
        return Err("不正なICOファイルです".to_string());
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    if count == 0 || data.len() < 6 + count * 16 {
        return Err("ICOエントリが不正です".to_string());
    }

    let mut frames = Vec::new();
    for i in 0..count {
        let base = 6 + i * 16;
        let bpp_entry = u16::from_le_bytes([data[base + 6], data[base + 7]]);
        let size = u32::from_le_bytes([
            data[base + 8],
            data[base + 9],
            data[base + 10],
            data[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            data[base + 12],
            data[base + 13],
            data[base + 14],
            data[base + 15],
        ]) as usize;

        if offset + size > data.len() || size == 0 {
            continue;
        }
        let payload = &data[offset..offset + size];
        let is_png = payload.len() >= 8 && &payload[0..8] == b"\x89PNG\r\n\x1a\n";

        let decoded = if is_png {
            image::load_from_memory_with_format(payload, ImageFormat::Png)
        } else {
            // 単一エントリのICOをメモリ上で組み立ててデコード
            let mut single = Vec::with_capacity(6 + 16 + size);
            single.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]);
            single.extend_from_slice(&data[base..base + 12]);
            single.extend_from_slice(&22u32.to_le_bytes());
            single.extend_from_slice(payload);
            image::load_from_memory_with_format(&single, ImageFormat::Ico)
        };

        if let Ok(img) = decoded {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let codec_str = if is_png { "PNG" } else { "BMP" };
            let bpp = if !is_png && payload.len() >= 16 {
                let dib_bpp = u16::from_le_bytes([payload[14], payload[15]]);
                if dib_bpp > 0 { dib_bpp } else { bpp_entry }
            } else if is_png {
                if bpp_entry > 0 { bpp_entry } else { 32 }
            } else {
                bpp_entry
            };

            let sub_info = if bpp > 0 {
                format!("{w}×{h} · {codec_str} · {bpp}bit")
            } else {
                format!("{w}×{h} · {codec_str}")
            };

            frames.push(ImageFrame {
                width: w,
                height: h,
                rgba: rgba.into_raw(),
                delay_ms: 0,
                sub_info: Some(sub_info),
            });
        }
    }

    if frames.is_empty() {
        return Err("ICO内の画像をデコードできませんでした".to_string());
    }
    Ok(frames)
}

#[cfg(target_os = "windows")]
fn load_heic(path: &Path) -> Result<(u32, u32, u8, Option<u32>, Vec<u8>), String> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC初期化失敗: {e}"))?;

        let hpath = HSTRING::from(path.as_os_str());
        let decoder = factory
            .CreateDecoderFromFilename(
                &hpath,
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|_| {
                "HEICの読み込みに失敗しました（Windowsの「HEIF画像拡張機能」を確認してください）"
                    .to_string()
            })?;

        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("HEICフレーム取得失敗: {e}"))?;

        let mut w = 0u32;
        let mut h = 0u32;
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("サイズ取得失敗: {e}"))?;

        let mut dpi_x = 0.0f64;
        let mut dpi_y = 0.0f64;
        let dpi = if frame.GetResolution(&mut dpi_x, &mut dpi_y).is_ok() && dpi_x >= 1.0 {
            Some(dpi_x.round() as u32)
        } else {
            None
        };

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("WICコンバータ作成失敗: {e}"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("RGBA変換初期化失敗: {e}"))?;

        let stride = w * 4;
        let mut buf = vec![0u8; (stride as usize) * (h as usize)];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut buf)
            .map_err(|e| format!("ピクセル取得失敗: {e}"))?;

        Ok((w, h, 8, dpi, buf))
    }
}

#[cfg(not(target_os = "windows"))]
fn load_heic(_path: &Path) -> Result<(u32, u32, u8, Option<u32>, Vec<u8>), String> {
    Err("HEICはWindows環境でのみ対応しています".to_string())
}

fn extract_dpi(path: &Path, fmt_label: &str) -> Option<u32> {
    let f = File::open(path).ok()?;
    let mut r = BufReader::new(f);
    match fmt_label {
        "PNG" => parse_png_dpi(&mut r),
        "JPEG" => parse_jpeg_dpi(&mut r),
        "TIFF" => parse_tiff_dpi_seek(&mut r, 0),
        "BMP" => parse_bmp_dpi(&mut r),
        "WEBP" => parse_webp_dpi(&mut r),
        _ => None,
    }
}

fn parse_png_dpi<R: Read + Seek>(r: &mut R) -> Option<u32> {
    let mut sig = [0u8; 8];
    r.read_exact(&mut sig).ok()?;
    if &sig != b"\x89PNG\r\n\x1a\n" {
        return None;
    }

    let mut xmp_dpi = None;
    let mut exif_dpi = None;

    for _ in 0..256 {
        let mut hdr = [0u8; 8];
        if r.read_exact(&mut hdr).is_err() {
            break;
        }
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let ctype = &hdr[4..8];

        if ctype == b"pHYs" && len == 9 {
            let mut payload = [0u8; 9];
            if r.read_exact(&mut payload).is_ok() {
                let ppu_x = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let unit = payload[8];
                if unit == 1 && ppu_x > 0 {
                    return Some(((ppu_x as f64) * 0.0254).round() as u32);
                }
            }
            let _ = r.seek(SeekFrom::Current(4));
            continue;
        }

        if ctype == b"eXIf" && len > 8 && len <= 1024 * 1024 {
            let mut payload = vec![0u8; len as usize];
            if r.read_exact(&mut payload).is_ok() {
                exif_dpi = parse_tiff_dpi_slice(&payload);
            }
            let _ = r.seek(SeekFrom::Current(4));
            continue;
        }

        if (ctype == b"iTXt" || ctype == b"tEXt") && len > 16 && len <= 512 * 1024 {
            let mut payload = vec![0u8; len as usize];
            if r.read_exact(&mut payload).is_ok() {
                if let Some(d) = parse_xmp_dpi(&payload) {
                    xmp_dpi = Some(d);
                }
            }
            let _ = r.seek(SeekFrom::Current(4));
            continue;
        }

        if ctype == b"IEND" {
            break;
        }

        if r.seek(SeekFrom::Current((len + 4) as i64)).is_err() {
            break;
        }
    }

    exif_dpi.or(xmp_dpi)
}

fn parse_jpeg_dpi<R: Read + Seek>(r: &mut R) -> Option<u32> {
    let mut soi = [0u8; 2];
    r.read_exact(&mut soi).ok()?;
    if soi != [0xFF, 0xD8] {
        return None;
    }

    let mut jfif_dpi = None;
    let mut exif_dpi = None;
    let mut xmp_dpi = None;

    for _ in 0..128 {
        let mut b = [0u8; 1];
        loop {
            if r.read_exact(&mut b).is_err() {
                return exif_dpi.or(xmp_dpi).or(jfif_dpi);
            }
            if b[0] == 0xFF {
                break;
            }
        }
        let mut marker = 0xFFu8;
        while marker == 0xFF {
            if r.read_exact(&mut b).is_err() {
                return exif_dpi.or(xmp_dpi).or(jfif_dpi);
            }
            marker = b[0];
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let mut len_b = [0u8; 2];
        if r.read_exact(&mut len_b).is_err() {
            break;
        }
        let seg_len = u16::from_be_bytes(len_b) as usize;
        if seg_len < 2 {
            break;
        }
        let payload_len = seg_len - 2;

        if marker == 0xE0 || marker == 0xE1 {
            let mut seg = vec![0u8; payload_len];
            if r.read_exact(&mut seg).is_err() {
                break;
            }
            if marker == 0xE0 && seg.len() >= 12 && &seg[0..5] == b"JFIF\0" {
                let units = seg[7];
                let x_dens = u16::from_be_bytes([seg[8], seg[9]]);
                if units == 1 && x_dens > 0 {
                    jfif_dpi = Some(x_dens as u32);
                } else if units == 2 && x_dens > 0 {
                    jfif_dpi = Some(((x_dens as f64) * 2.54).round() as u32);
                }
            } else if marker == 0xE1 && seg.len() >= 14 && &seg[0..6] == b"Exif\0\0" {
                if let Some(d) = parse_tiff_dpi_slice(&seg[6..]) {
                    exif_dpi = Some(d);
                }
            } else if marker == 0xE1 && seg.len() >= 32 && seg.starts_with(b"http://ns.adobe.com/xap/") {
                if let Some(d) = parse_xmp_dpi(&seg) {
                    xmp_dpi = Some(d);
                }
            }
        } else if r.seek(SeekFrom::Current(payload_len as i64)).is_err() {
            break;
        }
    }

    exif_dpi.or(xmp_dpi).or(jfif_dpi)
}

fn parse_tiff_dpi_seek<R: Read + Seek>(r: &mut R, base_offset: u64) -> Option<u32> {
    r.seek(SeekFrom::Start(base_offset)).ok()?;
    let mut hdr = [0u8; 8];
    r.read_exact(&mut hdr).ok()?;
    let le = match &hdr[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_of = |b: [u8; 2]| if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
    let u32_of = |b: [u8; 4]| if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) };

    if u16_of([hdr[2], hdr[3]]) != 42 {
        return None;
    }
    let ifd0 = u32_of([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
    r.seek(SeekFrom::Start(base_offset + ifd0)).ok()?;

    let mut cnt_b = [0u8; 2];
    r.read_exact(&mut cnt_b).ok()?;
    let count = u16_of(cnt_b) as usize;
    if count > 512 {
        return None;
    }

    let mut entries = vec![0u8; count * 12];
    r.read_exact(&mut entries).ok()?;

    let mut x_res_off: Option<u64> = None;
    let mut unit: u16 = 2;

    for i in 0..count {
        let e = &entries[i * 12..(i + 1) * 12];
        let tag = u16_of([e[0], e[1]]);
        if tag == 0x011A {
            x_res_off = Some(u32_of([e[8], e[9], e[10], e[11]]) as u64);
        } else if tag == 0x0128 {
            unit = u16_of([e[8], e[9]]);
        }
    }

    let off = x_res_off?;
    r.seek(SeekFrom::Start(base_offset + off)).ok()?;
    let mut rat = [0u8; 8];
    r.read_exact(&mut rat).ok()?;
    let num = u32_of([rat[0], rat[1], rat[2], rat[3]]) as f64;
    let den = u32_of([rat[4], rat[5], rat[6], rat[7]]) as f64;
    if den <= 0.0 {
        return None;
    }
    let val = num / den;
    if val < 1.0 {
        return None;
    }
    match unit {
        3 => Some((val * 2.54).round() as u32),
        _ => Some(val.round() as u32),
    }
}

fn parse_tiff_dpi_slice(tiff: &[u8]) -> Option<u32> {
    let mut cur = std::io::Cursor::new(tiff);
    parse_tiff_dpi_seek(&mut cur, 0)
}

fn parse_bmp_dpi<R: Read + Seek>(r: &mut R) -> Option<u32> {
    let mut buf = [0u8; 46];
    r.read_exact(&mut buf).ok()?;
    if &buf[0..2] != b"BM" {
        return None;
    }
    let ppm = i32::from_le_bytes([buf[38], buf[39], buf[40], buf[41]]);
    if ppm > 0 {
        Some(((ppm as f64) * 0.0254).round() as u32)
    } else {
        None
    }
}

fn parse_webp_dpi<R: Read + Seek>(r: &mut R) -> Option<u32> {
    let mut hdr = [0u8; 12];
    r.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WEBP" {
        return None;
    }
    for _ in 0..64 {
        let mut ch = [0u8; 8];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let fourcc = &ch[0..4];
        let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let pad = size % 2;
        if fourcc == b"EXIF" && size <= 512 * 1024 {
            let mut data = vec![0u8; size as usize];
            if r.read_exact(&mut data).is_ok() {
                let slice = if data.starts_with(b"Exif\0\0") {
                    &data[6..]
                } else {
                    &data[..]
                };
                if let Some(d) = parse_tiff_dpi_slice(slice) {
                    return Some(d);
                }
            }
            if pad > 0 {
                let _ = r.seek(SeekFrom::Current(1));
            }
        } else if fourcc == b"XMP " && size <= 512 * 1024 {
            let mut data = vec![0u8; size as usize];
            if r.read_exact(&mut data).is_ok() {
                if let Some(d) = parse_xmp_dpi(&data) {
                    return Some(d);
                }
            }
            if pad > 0 {
                let _ = r.seek(SeekFrom::Current(1));
            }
        } else if r.seek(SeekFrom::Current((size + pad) as i64)).is_err() {
            break;
        }
    }
    None
}

fn parse_xmp_dpi(data: &[u8]) -> Option<u32> {
    let text = String::from_utf8_lossy(data);
    let idx = text.find("tiff:XResolution")?;
    let tail = &text[idx + "tiff:XResolution".len()..];
    let val_str = if let Some(rest) = tail.strip_prefix("=\"") {
        let end = rest.find('"')?;
        &rest[..end]
    } else if let Some(gt) = tail.find('>') {
        let rest = &tail[gt + 1..];
        let end = rest.find('<')?;
        rest[..end].trim()
    } else {
        return None;
    };

    let val: f64 = if let Some((n, d)) = val_str.split_once('/') {
        let num: f64 = n.trim().parse().ok()?;
        let den: f64 = d.trim().parse().ok()?;
        if den <= 0.0 {
            return None;
        }
        num / den
    } else {
        val_str.trim().parse().ok()?
    };

    if val < 1.0 {
        return None;
    }

    let is_cm = text.contains("tiff:ResolutionUnit=\"3\"")
        || text.contains("<tiff:ResolutionUnit>3</tiff:ResolutionUnit>");
    if is_cm {
        Some((val * 2.54).round() as u32)
    } else {
        Some(val.round() as u32)
    }
}

fn load_dds(path: &Path) -> Result<(u32, u32, u8, Vec<u8>), String> {
    let file = File::open(path).map_err(|e| format!("DDSオープン失敗: {e}"))?;
    let mut reader = BufReader::new(file);
    let dds = image_dds::ddsfile::Dds::read(&mut reader)
        .map_err(|e| format!("DDSヘッダ解析失敗: {e}"))?;
    let img =
        image_dds::image_from_dds(&dds, 0).map_err(|e| format!("DDSデコード失敗: {e}"))?;
    let bits = dds.header.spf.rgb_bit_count.unwrap_or(8).min(32) as u8;
    let bit_depth = if bits >= 32 {
        32
    } else if bits >= 16 {
        16
    } else {
        8
    };
    let (w, h) = img.dimensions();
    Ok((w, h, bit_depth, img.into_raw()))
}

fn color_type_bits(ct: ColorType) -> u8 {
    match ct {
        ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8 => 8,
        ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16 => 16,
        ColorType::Rgb32F | ColorType::Rgba32F => 32,
        _ => 8,
    }
}

fn convert_to_rgba8(img: DynamicImage, tonemap_hdr: bool) -> image::RgbaImage {
    let map_ch = |v: f32| {
        if tonemap_hdr {
            let c = v.max(0.0);
            linear_to_srgb_u8(c / (1.0 + c))
        } else {
            linear_to_srgb_u8(v)
        }
    };

    match img {
        DynamicImage::ImageRgb32F(fimg) => {
            let (w, h) = fimg.dimensions();
            let mut out = image::RgbaImage::new(w, h);
            for (x, y, p) in fimg.enumerate_pixels() {
                out.put_pixel(x, y, image::Rgba([map_ch(p[0]), map_ch(p[1]), map_ch(p[2]), 255]));
            }
            out
        }
        DynamicImage::ImageRgba32F(fimg) => {
            let (w, h) = fimg.dimensions();
            let mut out = image::RgbaImage::new(w, h);
            for (x, y, p) in fimg.enumerate_pixels() {
                out.put_pixel(
                    x,
                    y,
                    image::Rgba([
                        map_ch(p[0]),
                        map_ch(p[1]),
                        map_ch(p[2]),
                        (p[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                    ]),
                );
            }
            out
        }
        other => other.to_rgba8(),
    }
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn format_bytes(bytes: u64, spaced: bool) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let sp = if spaced { " " } else { "" };
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2}{sp}GB", b / GB)
    } else if b >= MB {
        format!("{:.2}{sp}MB", b / MB)
    } else if b >= KB {
        format!("{:.1}{sp}KB", b / KB)
    } else {
        format!("{bytes}{sp}B")
    }
}

pub fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn list_sibling_images(current_path: &Path, sort_mode: SortMode) -> Vec<PathBuf> {
    let Some(dir) = current_path.parent() else {
        return vec![current_path.to_path_buf()];
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![current_path.to_path_buf()];
    };

    let need_mtime = matches!(sort_mode, SortMode::Modified);
    let mut items: Vec<(PathBuf, String, SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !is_supported_image(&path) {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            let modified = if need_mtime {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH)
            } else {
                SystemTime::UNIX_EPOCH
            };
            Some((path, name, modified))
        })
        .collect();

    match sort_mode {
        SortMode::Name => items.sort_by(|a, b| natural_cmp(&a.1, &b.1)),
        SortMode::Modified => {
            items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| natural_cmp(&a.1, &b.1)))
        }
    }

    items.into_iter().map(|(p, _, _)| p).collect()
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let at = an.trim_start_matches('0');
                let bt = bn.trim_start_matches('0');
                let ord = at.len().cmp(&bt.len()).then_with(|| at.cmp(bt));
                if ord != Ordering::Equal {
                    return ord;
                }
                let len_ord = an.len().cmp(&bn.len());
                if len_ord != Ordering::Equal {
                    return len_ord;
                }
            }
            (Some(_), Some(_)) => {
                let ac = ai.next().unwrap().to_lowercase().next().unwrap_or('\0');
                let bc = bi.next().unwrap().to_lowercase().next().unwrap_or('\0');
                let ord = ac.cmp(&bc);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}
