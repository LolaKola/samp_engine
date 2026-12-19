//! Парсер TXD (RenderWare Texture Dictionary) из GTA SA.
//! Поддержка: DXT1/DXT3/DXT5 (распаковка в RGBA8 на CPU) + uncompressed 8888/888/1555/565/4444.
//! Поддержка IMG VER2: смещения и размеры записей задаются в блоках по 2048 байт.
use anyhow::{anyhow, Result};
use bincode::Options;
use serde::{Deserialize, Serialize};

use crate::filesystem::{canonical_directory, resolve_directory_path, resolve_file_path};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

const IMG_SECTOR_SIZE: u64 = 2048;
const MAX_IMG_ENTRIES: usize = 100_000;
const MAX_TXD_ENTRY_SIZE: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxdRaster {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>, // RGBA8, mip 0
}

struct R<'a> {
    d: &'a [u8],
    p: usize,
}
impl<'a> R<'a> {
    fn new(d: &'a [u8]) -> Self {
        R { d, p: 0 }
    }
    fn left(&self) -> usize {
        self.d.len().saturating_sub(self.p)
    }
    fn u32(&mut self) -> Option<u32> {
        if self.left() < 4 {
            return None;
        }
        let v = u32::from_le_bytes(self.d[self.p..self.p + 4].try_into().ok()?);
        self.p += 4;
        Some(v)
    }
    fn chunk(&mut self) -> Result<(u32, &'a [u8])> {
        if self.left() < 12 {
            return Err(anyhow!("Обрезанный заголовок RenderWare chunk"));
        }

        let id = self
            .u32()
            .ok_or_else(|| anyhow!("Обрезанный RenderWare chunk ID"))?;

        let size = self
            .u32()
            .ok_or_else(|| anyhow!("Обрезанный RenderWare chunk size"))?;

        let _version = self
            .u32()
            .ok_or_else(|| anyhow!("Обрезанный RenderWare chunk version"))?;

        let payload_len = usize::try_from(size)
            .map_err(|_| anyhow!("Размер RenderWare chunk не помещается в память"))?;

        let end = self
            .p
            .checked_add(payload_len)
            .ok_or_else(|| anyhow!("Переполнение границ RenderWare chunk"))?;

        let payload = self
            .d
            .get(self.p..end)
            .ok_or_else(|| anyhow!("RenderWare chunk выходит за границы родительского чанка"))?;

        self.p = end;

        Ok((id, payload))
    }
}

/// Разбор TXD. Дерево: 0x16 → [0x01 info] → (0x15 → 0x01 данные) × N.
/// Данные текстуры лежат ВНУТРИ чанка 0x15 во вложенном STRUCT-чанке 0x01!
pub fn parse_txd(data: &[u8]) -> Result<Vec<TxdRaster>> {
    parse_txd_filtered(data, None)
}

/// Разбирает только запрошенные растры, не тратя CPU на декодирование остальных.
fn parse_txd_filtered(
    data: &[u8],
    wanted: Option<&HashSet<String>>,
) -> Result<Vec<TxdRaster>> {
    let mut file = R::new(data);
    let (id, root_data) = file.chunk()?;
    if id != 0x16 {
        return Err(anyhow!("это не TXD (id {:#x})", id));
    }
    if file.left() != 0 {
        return Err(anyhow!("Лишние данные после корневого TXD-чанка"));
    }

    let mut root = R::new(root_data);
    let mut out = Vec::new();
    let mut native_texture_count = 0usize;
    let mut rejected_platforms = std::collections::BTreeMap::<u32, usize>::new();
    let mut rejected_payloads = 0usize;
    let mut diagnostics = Vec::<String>::new();

    while root.left() > 0 {
        let (cid, child_data) = root.chunk()?;
        if cid != 0x15 {
            continue;
        }
        native_texture_count = native_texture_count.saturating_add(1);

        // NativeTexture — контейнер вложенных RenderWare chunks.
        let mut texture = R::new(child_data);
        let mut has_struct = false;
        while texture.left() > 0 {
            let (icid, inner_data) = texture.chunk()?;
            if icid != 0x01 {
                continue;
            }
            if has_struct {
                return Err(anyhow!("NativeTexture содержит несколько STRUCT-чанков"));
            }
            has_struct = true;

            // Имя находится в фиксированном 32-байтном поле NativeTexture.
            // Ненужные растры пропускаем до DXT-декомпрессии и выделения RGBA.
            if wanted.is_some_and(|names| {
                !names.contains(&str32_at(inner_data, 8).unwrap_or_default().to_ascii_lowercase())
            }) {
                continue;
            }

            if let Some(raster) = parse_texture_data(inner_data) {
                out.push(raster);
            } else if inner_data.len() < 92 {
                rejected_payloads = rejected_payloads.saturating_add(1);
                if diagnostics.len() < 8 {
                    diagnostics.push(format!("STRUCT слишком короткий: {} байт (минимум 92)", inner_data.len()));
                }
            } else {
                let platform = u32_at(inner_data, 0).unwrap_or(u32::MAX);
                if platform != 8 && platform != 9 {
                    *rejected_platforms.entry(platform).or_default() += 1;
                    if diagnostics.len() < 8 {
                        diagnostics.push(format!(
                            "неподдерживаемая платформа {platform} (texture={})",
                            str32_at(inner_data, 8).unwrap_or_default()
                        ));
                    }
                } else {
                    rejected_payloads = rejected_payloads.saturating_add(1);
                    if diagnostics.len() < 8 {
                        diagnostics.push(format!(
                            "неверный layout/формат/размер mip-данных (texture={}, platform={platform}, d3d={:#x})",
                            str32_at(inner_data, 8).unwrap_or_default(),
                            u32_at(inner_data, 76).unwrap_or(u32::MAX)
                        ));
                    }
                }
            }
        }
        if !has_struct {
            return Err(anyhow!("NativeTexture не содержит обязательный STRUCT-чанк"));
        }
    }

    if out.is_empty() && wanted.is_some() {
        // Пустой результат означает, что этот TXD не содержит нужных имён.
        return Ok(out);
    }

    if out.is_empty() {
        let platform_summary = rejected_platforms.iter()
            .map(|(platform, count)| format!("{platform}x{count}"))
            .collect::<Vec<_>>().join(", ");
        let details = if diagnostics.is_empty() {
            "в TXD отсутствуют NativeTexture STRUCT".to_string()
        } else {
            diagnostics.join("; ")
        };
        return Err(anyhow!(
            "TXD не содержит декодируемых растров: NativeTexture={}, отклонено payload={}, неподдерживаемые платформы=[{}]. Причины: {}",
            native_texture_count, rejected_payloads, platform_summary, details
        ));
    }

    eprintln!(
        "[txd] parse_txd: растров={}, NativeTexture={}, отклонено payload={}, неподдерживаемые платформы={:?}",
        out.len(), native_texture_count, rejected_payloads, rejected_platforms
    );
    Ok(out)
}

fn expected_texture_data_size(d3d: u32, depth: u8, width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }

    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;

    let pixels = w.checked_mul(h)?;

    let size = match d3d {
        value if value == fourcc(b"DXT1") => {
            let blocks_x = w.checked_add(3)? / 4;
            let blocks_y = h.checked_add(3)? / 4;
            blocks_x.checked_mul(blocks_y)?.checked_mul(8)?
        }
        value
            if value == fourcc(b"DXT3") || value == fourcc(b"DXT4") || value == fourcc(b"DXT5") =>
        {
            let blocks_x = w.checked_add(3)? / 4;
            let blocks_y = h.checked_add(3)? / 4;
            blocks_x.checked_mul(blocks_y)?.checked_mul(16)?
        }
        // Явные D3DFORMAT важнее общей глубины: A8 не является палитрой,
        // а 32-битные форматы могут хранить каналы в разном порядке.
        20 => pixels.checked_mul(3)?,
        21 | 22 | 32 | 33 => pixels.checked_mul(4)?,
        23..=26 | 30 => pixels.checked_mul(2)?,
        27 | 28 | 41 => pixels,
        29 => pixels.checked_mul(2)?,
        _ => match depth {
            32 => pixels.checked_mul(4)?,
            16 => pixels.checked_mul(2)?,
            8 => pixels,
            4 => pixels.checked_add(1)? / 2,
            _ => return None,
        },
    };

    Some(size)
}

/// rwTextureNative (PC, 88-байтный заголовок) из вложенного STRUCT.
/// Layout: platform(4) filter(4) name(32) mask(32) rasterFormat(4) d3dFormat(4)
///         width(2) height(2) depth(1) numLevels(1) rasterType(1) flags(1)
fn parse_texture_data(d: &[u8]) -> Option<TxdRaster> {
    if d.len() < 92 {
        return None;
    }

    let platform = u32_at(d, 0)?;

    if platform != 9 && platform != 8 {
        return None;
    }

    let name = str32_at(d, 8)?;
    let d3d = u32_at(d, 76)?;
    let width = u16_at(d, 80)? as u32;
    let height = u16_at(d, 82)? as u32;
    let depth = d[84];
    let num_levels = d[85];

    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return None;
    }

    // Mipmap chain must contain the base texture.
    if num_levels == 0 {
        return None;
    }

    // Reject more levels than the dimensions can represent.
    let max_levels = u32::BITS - width.max(height).leading_zeros();

    if u32::from(num_levels) > max_levels {
        return None;
    }

    let mut p = 88usize;
    let mut palette: Vec<u8> = Vec::new();

    if depth == 8 && !matches!(d3d, 20 | 25 | 28 | 29) {
        let palette_end = p.checked_add(1024)?;

        palette = d.get(p..palette_end)?.to_vec();
        p = palette_end;
    }

    let mut mip_width = width;
    let mut mip_height = height;
    let mut base_data: Option<&[u8]> = None;

    for level in 0..num_levels {
        let declared_size = usize::try_from(u32_at(d, p)?).ok()?;

        p = p.checked_add(4)?;

        let expected_size = expected_texture_data_size(d3d, depth, mip_width, mip_height)?;

        if declared_size != expected_size {
            return None;
        }

        let data_end = p.checked_add(declared_size)?;
        let level_data = d.get(p..data_end)?;

        if level == 0 {
            base_data = Some(level_data);
        }

        p = data_end;

        // Next mip level dimensions.
        mip_width = (mip_width / 2).max(1);
        mip_height = (mip_height / 2).max(1);
    }

    // Reject trailing or unexplained bytes.
    if p != d.len() {
        return None;
    }

    // Renderer currently uses only mip level zero.
    let data = base_data?;

    let rgba = decode_texture(d3d, depth, &palette, data, width, height)?;

    if rgba.len() != (width * height * 4) as usize {
        return None;
    }

    eprintln!(
        "[txd]   raster: {} {}x{} d3d={:#x} depth={} mips={}",
        name, width, height, d3d, depth, num_levels
    );

    Some(TxdRaster {
        name,
        width,
        height,
        rgba,
    })
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    if d.len() < o + 4 {
        return None;
    }
    Some(u32::from_le_bytes(d[o..o + 4].try_into().ok()?))
}
fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    if d.len() < o + 2 {
        return None;
    }
    Some(u16::from_le_bytes(d[o..o + 2].try_into().ok()?))
}
fn str32_at(d: &[u8], o: usize) -> Option<String> {
    if d.len() < o + 32 {
        return None;
    }
    let b = &d[o..o + 32];
    let e = b.iter().position(|&c| c == 0).unwrap_or(32);
    Some(String::from_utf8_lossy(&b[..e]).into_owned())
}
fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

/// Декод по D3D-format: сначала FOURCC (DXT), иначе по bit depth.
fn decode_texture(
    d3d: u32,
    depth: u8,
    palette: &[u8],
    data: &[u8],
    w: u32,
    h: u32,
) -> Option<Vec<u8>> {
    if d3d == fourcc(b"DXT1") {
        return Some(dxt1(data, w, h));
    }
    if d3d == fourcc(b"DXT3") {
        return Some(dxt3(data, w, h));
    }
    if d3d == fourcc(b"DXT4") || d3d == fourcc(b"DXT5") {
        return Some(dxt5(data, w, h));
    }
    match d3d {
        20 => Some(bgr888(data, w, h)), // R8G8B8
        21 => Some(bgra8888(data, w, h)), // A8R8G8B8
        22 => Some(bgrx8888(data, w, h)), // X8R8G8B8
        23 => Some(bgr565(data, w, h)), // R5G6B5
        24 => Some(bgrx1555(data, w, h)), // X1R5G5B5
        25 => Some(bgr1555(data, w, h)), // A1R5G5B5
        26 => Some(bgr4444(data, w, h)), // A4R4G4B4
        27 => Some(rgb332(data, w, h)), // R3G3B2
        28 => Some(alpha8(data, w, h)), // A8
        29 => Some(argb332(data, w, h)), // A8R3G3B2
        30 => Some(bgrx4444(data, w, h)), // X4R4G4B4
        32 => Some(rgba8888(data, w, h)), // A8B8G8R8
        33 => Some(rgbx8888(data, w, h)), // X8B8G8R8
        41 => Some(pal8(palette, data, w, h)), // P8
        _ => match depth {
            32 => Some(bgra8888(data, w, h)),
            16 => Some(bgr565(data, w, h)),
            8 => Some(pal8(palette, data, w, h)),
            4 => Some(bgr4444(data, w, h)),
            _ => None,
        },
    }
}

/// XRGB32: альфа-байт не используется.
fn bgrx8888(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut rgba = bgra8888(d, w, h);
    for pixel in rgba.chunks_exact_mut(4) { pixel[3] = 255; }
    rgba
}

/// Форматы A8B8G8R8 хранят каналы в порядке RGBA.
fn rgba8888(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let count = (w * h) as usize;
    let mut rgba = vec![255u8; count * 4];
    for (index, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let offset = index * 4;
        if let Some(source) = d.get(offset..offset + 4) { pixel.copy_from_slice(source); }
    }
    rgba
}

/// X8B8G8R8: RGB в прямом порядке, альфа принудительно непрозрачная.
fn rgbx8888(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut rgba = rgba8888(d, w, h);
    for pixel in rgba.chunks_exact_mut(4) { pixel[3] = 255; }
    rgba
}

/// X1R5G5B5: RGB без альфа-канала.
fn bgrx1555(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut rgba = bgr1555(d, w, h);
    for pixel in rgba.chunks_exact_mut(4) { pixel[3] = 255; }
    rgba
}

/// X4R4G4B4: RGB без альфа-канала.
fn bgrx4444(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut rgba = bgr4444(d, w, h);
    for pixel in rgba.chunks_exact_mut(4) { pixel[3] = 255; }
    rgba
}

/// Безопасно переводит канал с исходной разрядностью в диапазон 0..=255.
fn scale_channel(value: u8, maximum: u8) -> u8 {
    if maximum == 0 {
        return 0;
    }

    ((u16::from(value) * 255) / u16::from(maximum)).min(255) as u8
}

/// R3G3B2: упакованный непрозрачный RGB.
fn rgb332(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let count = (w * h) as usize;
    let mut rgba = vec![255u8; count * 4];
    for (index, value) in d.iter().take(count).enumerate() {
        // Расширяем каналы в u16: умножение u8 на 255 переполняется в debug-сборках.
        rgba[index * 4] = scale_channel((value >> 5) & 7, 7);
        rgba[index * 4 + 1] = scale_channel((value >> 2) & 7, 7);
        rgba[index * 4 + 2] = scale_channel(value & 3, 3);
    }
    rgba
}

/// A8: альфа-маска с белым цветом.
fn alpha8(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let count = (w * h) as usize;
    let mut rgba = vec![255u8; count * 4];
    for (index, alpha) in d.iter().take(count).enumerate() {
        rgba[index * 4 + 3] = *alpha;
    }
    rgba
}

/// A8R3G3B2: младший байт содержит RGB332, старший — alpha.
fn argb332(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let count = (w * h) as usize;
    let mut rgba = vec![255u8; count * 4];
    for index in 0..count {
        let offset = index * 2;
        let (Some(&packed), Some(&alpha)) = (d.get(offset), d.get(offset + 1)) else { break; };
        // Каналы RGB332 масштабируются без арифметического переполнения.
        rgba[index * 4] = scale_channel((packed >> 5) & 7, 7);
        rgba[index * 4 + 1] = scale_channel((packed >> 2) & 7, 7);
        rgba[index * 4 + 2] = scale_channel(packed & 3, 3);
        rgba[index * 4 + 3] = alpha;
    }
    rgba
}

/// 8-bit палитровая текстура: BGRA-палитра 256×4
fn pal8(pal: &[u8], data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i >= data.len() {
            break;
        }
        let e = data[i] as usize * 4;
        if e + 3 < pal.len() {
            o[i * 4] = pal[e + 2];
            o[i * 4 + 1] = pal[e + 1];
            o[i * 4 + 2] = pal[e];
            o[i * 4 + 3] = pal[e + 3];
        }
    }
    o
}

fn normalize_txd_stem(txd: &str) -> Result<String, String> {
    let name = txd;
    let lower = name.to_ascii_lowercase();

    let stem = if lower.ends_with(".txd") {
        &name[..name.len() - 4]
    } else {
        name
    };

    let mut components = Path::new(stem).components();

    let is_single_component =
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();

    let reserved_name = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );

    let invalid = name != name.trim()
        || stem.is_empty()
        || stem.len() > 128
        || stem == "."
        || stem == ".."
        || stem.contains('/')
        || stem.contains('\\')
        || stem.contains(':')
        || stem.ends_with('.')
        || stem.ends_with(' ')
        || reserved_name
        || stem
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '"' | '|' | '?' | '*'))
        || !is_single_component;

    if invalid {
        return Err(format!("Недопустимое имя TXD: {txd}"));
    }

    Ok(stem.to_ascii_lowercase())
}

/// Публичная проверка имени TXD для командной границы.
pub fn validate_txd_name(txd: &str) -> Result<(), String> {
    normalize_txd_stem(txd).map(|_| ())
}

/// Безопасно читает отдельный TXD-файл из models/.
fn read_loose_txd(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;

    let metadata = std::fs::symlink_metadata(path)?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(anyhow!("TXD должен быть обычным файлом"));
    }

    let file_size = metadata.len();

    if !(12..=MAX_TXD_ENTRY_SIZE).contains(&file_size) {
        return Err(anyhow!("Недопустимый размер loose TXD: {file_size} байт"));
    }

    let mut file = std::fs::File::open(path)?;
    let opened_metadata = file.metadata()?;

    if !opened_metadata.is_file() || opened_metadata.len() != file_size {
        return Err(anyhow!("TXD изменился во время открытия"));
    }

    let buffer_size =
        usize::try_from(file_size).map_err(|_| anyhow!("Размер TXD не помещается в память"))?;

    let mut data = vec![0u8; buffer_size];
    file.read_exact(&mut data)?;

    let mut extra = [0u8; 1];

    if file.read(&mut extra)? != 0 {
        return Err(anyhow!("TXD изменился во время чтения"));
    }

    let id = u32::from_le_bytes(data[0..4].try_into()?);

    if id != 0x16 {
        return Err(anyhow!("Некорректная сигнатура RenderWare TXD"));
    }

    let payload_size = u32::from_le_bytes(data[4..8].try_into()?) as u64;
    let chunk_size = 12u64
        .checked_add(payload_size)
        .ok_or_else(|| anyhow!("Переполнение размера TXD chunk"))?;

    if chunk_size > file_size {
        return Err(anyhow!("Корневой TXD chunk выходит за границы файла"));
    }

    let chunk_size = usize::try_from(chunk_size)
        .map_err(|_| anyhow!("Размер TXD chunk не помещается в память"))?;

    data.truncate(chunk_size);

    Ok(data)
}

fn collect_model_img_files(root: &Path, models: &Path) -> Vec<PathBuf> {
    let mut imgs = Vec::new();

    // Основные архивы GTA SA имеют приоритет.
    for name in ["gta3.img", "gta_int.img"] {
        let relative = format!("models/{name}");

        if let Ok(path) = resolve_file_path(root, &relative, false) {
            if !imgs.contains(&path) {
                imgs.push(path);
            }
        }
    }

    let Ok(rd) = std::fs::read_dir(models) else {
        return imgs;
    };

    for entry in rd.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }

        let path = entry.path();

        let is_img = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("img"));

        if !is_img {
            continue;
        }

        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };

        let Some(relative) = relative.to_str() else {
            continue;
        };

        if let Ok(safe_path) = resolve_file_path(root, relative, false) {
            if !imgs.contains(&safe_path) {
                imgs.push(safe_path);
            }
        }
    }

    imgs
}

/// Найти TXD в models/*.img (или loose-файл) и распарсить
fn load_txd_rasters_uncached(gta_root: &str, txd: &str) -> Result<Vec<TxdRaster>> {
    let root = canonical_directory(Path::new(gta_root)).map_err(anyhow::Error::msg)?;

    let models = resolve_directory_path(&root, "models", false).map_err(anyhow::Error::msg)?;

    let stem = normalize_txd_stem(txd).map_err(anyhow::Error::msg)?;

    let targets = [format!("{stem}.txd"), stem.clone()];

    eprintln!(
        "[txd] gta_root={}, models={}",
        root.display(),
        models.display()
    );

    // 1. Пробуем loose-файл рядом с models (пропускаем директории!)
    for target in &targets {
        let relative = format!("models/{target}");

        let Ok(loose) = resolve_file_path(&root, &relative, false) else {
            continue;
        };

        if loose.is_file() {
            eprintln!("[txd] found loose: {}", loose.display());
            match read_loose_txd(&loose) {
                Ok(data) => {
                    eprintln!("[txd] loose size: {} bytes", data.len());
                    if data.len() >= 12 {
                        let id = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                        eprintln!("[txd] first 4 bytes: {:#x}", id);
                        if id == 0x16 {
                            eprintln!("[txd] ✓ valid TXD signature");
                            eprintln!(
                                "[txd] hex[0..48]: {}",
                                hex_dump(&data[..48.min(data.len())])
                            );
                            match parse_txd(&data) {
                                Ok(rasters) if !rasters.is_empty() => {
                                    eprintln!("[txd] parsed {} rasters", rasters.len());
                                    return Ok(rasters);
                                }
                                Ok(_) => eprintln!("[txd] TXD не содержит растров после разбора"),
                                Err(error) => eprintln!("[txd] ✗ parse_txd failed: {error:#}"),
                            }
                        } else {
                            eprintln!("[txd] ✗ not a TXD file (expected 0x16)");
                        }
                    }
                }
                Err(e) => eprintln!("[txd] ✗ read error: {}", e),
            }
        }
    }

    // 2. Собираем только безопасные IMG-файлы из models.
    let imgs = collect_model_img_files(&root, &models);

    for img in &imgs {
        if !img.exists() {
            continue;
        }
        eprintln!("[txd] scanning IMG: {}", img.display());

        // Получаем список записей для отладки
        if let Ok(entries) = list_img_entries(img) {
            eprintln!("[txd] {} entries in IMG", entries.len());
            // Проверяем, есть ли искомый файл
            for target in &targets {
                if let Some(entry) = entries.iter().find(|e| e.name.to_lowercase() == *target) {
                    eprintln!(
                        "[txd] found entry: {} (offset={}, size={})",
                        entry.name, entry.offset, entry.size
                    );
                    if let Ok(data) = extract_by_entry(img, entry) {
                        eprintln!("[txd] extracted {} bytes", data.len());
                        if data.len() >= 12 {
                            let id = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                            eprintln!("[txd] first 4 bytes: {:#x}", id);
                            if id == 0x16 {
                                match parse_txd(&data) {
                                    Ok(rasters) if !rasters.is_empty() => {
                                        eprintln!(
                                            "[txd] parsed {} rasters from {}",
                                            rasters.len(),
                                            entry.name
                                        );
                                        return Ok(rasters);
                                    }
                                    Ok(_) => eprintln!("[txd] {} не содержит декодируемых растров", entry.name),
                                    Err(error) => eprintln!("[txd] ошибка разбора {}: {error:#}", entry.name),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Err(anyhow!("TXD не найден: {txd} (искали: {:?})", targets))
}


/// Загружает TXD через ограниченный CPU-кеш декодированных RGBA-растров.
pub fn load_txd_rasters(gta_root: &str, txd: &str) -> Result<Vec<TxdRaster>> {
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<crate::asset_cache::WeightedLruCache<String, Vec<TxdRaster>>>> = OnceLock::new();
    const CACHE_BUDGET: usize = 256 * 1024 * 1024;

    let root = canonical_directory(Path::new(gta_root)).map_err(anyhow::Error::msg)?;
    let stem = normalize_txd_stem(txd).map_err(anyhow::Error::msg)?;
    let fingerprint = crate::asset_cache::model_sources_fingerprint(&root);
    let key = format!("{}:{}:{}", root.to_string_lossy().to_ascii_lowercase(), stem, fingerprint);
    let cache = CACHE.get_or_init(|| Mutex::new(crate::asset_cache::WeightedLruCache::new(CACHE_BUDGET)));

    if let Ok(mut guard) = cache.lock() {
        if let Some(rasters) = guard.get(&key) {
            return Ok(rasters);
        }
    }

    const DISK_BUDGET: u64 = 512 * 1024 * 1024;
    if let Some(bytes) = crate::asset_cache::read_disk_cache("textures", &key, DISK_BUDGET) {
        use bincode::Options;
        if let Ok(rasters) = bincode::DefaultOptions::new()
            .with_limit(DISK_BUDGET)
            .deserialize::<Vec<TxdRaster>>(&bytes)
        {
            let weight = rasters.iter().fold(0usize, |total, raster| {
                total.saturating_add(raster.rgba.len()).saturating_add(raster.name.len())
            });
            if let Ok(mut guard) = cache.lock() {
                guard.insert(key.clone(), rasters.clone(), weight);
            }
            return Ok(rasters);
        }
    }

    let rasters = load_txd_rasters_uncached(&root.to_string_lossy(), &stem)?;
    let weight = rasters.iter().fold(0usize, |total, raster| {
        total.saturating_add(raster.rgba.len()).saturating_add(raster.name.len())
    });

    if let Ok(mut guard) = cache.lock() {
        guard.insert(key.clone(), rasters.clone(), weight);
    }

    // На диск сохраняются уже декодированные RGBA-данные без повторной DXT-декомпрессии.
    if let Ok(bytes) = bincode::DefaultOptions::new()
        .with_limit(512 * 1024 * 1024)
        .serialize(&rasters)
    {
        crate::asset_cache::write_disk_cache("textures", &key, &bytes, 512 * 1024 * 1024);
    }

    Ok(rasters)
}


/// Ищет конкретные имена растров во всех TXD внутри IMG-архивов GTA.
///
/// В отличие от load_txd_rasters(), поиск не требует заранее знать имя словаря.
/// Парсер проверяет имена NativeTexture и декодирует только совпавшие растры.
pub fn load_txd_rasters_for_textures(
    gta_root: &str,
    wanted: &HashSet<String>,
) -> Result<HashMap<String, (String, TxdRaster)>> {
    use std::sync::{Mutex, OnceLock};

    if wanted.is_empty() {
        return Ok(HashMap::new());
    }

    static CACHE: OnceLock<
        Mutex<crate::asset_cache::WeightedLruCache<
            String,
            HashMap<String, (String, TxdRaster)>,
        >>,
    > = OnceLock::new();
    const CACHE_BUDGET: usize = 192 * 1024 * 1024;

    let root = canonical_directory(Path::new(gta_root)).map_err(anyhow::Error::msg)?;
    let fingerprint = crate::asset_cache::model_sources_fingerprint(&root);
    let mut sorted_names = wanted.iter().cloned().collect::<Vec<_>>();
    sorted_names.sort_unstable();
    let key = format!(
        "txd-texture-index:{}:{}:{}",
        root.to_string_lossy().to_ascii_lowercase(),
        fingerprint,
        sorted_names.join(",")
    );
    let cache = CACHE.get_or_init(|| {
        Mutex::new(crate::asset_cache::WeightedLruCache::new(CACHE_BUDGET))
    });

    if let Ok(mut guard) = cache.lock() {
        if let Some(found) = guard.get(&key) {
            return Ok(found);
        }
    }

    // Между запусками приложения сохраняем результат поиска растров:
    // повторное открытие той же модели не должно заново обходить тысячи TXD.
    const DISK_BUDGET: u64 = 512 * 1024 * 1024;
    if let Some(bytes) = crate::asset_cache::read_disk_cache("textures", &key, DISK_BUDGET) {
        if let Ok(found) = bincode::DefaultOptions::new()
            .with_limit(DISK_BUDGET)
            .deserialize::<HashMap<String, (String, TxdRaster)>>(&bytes)
        {
            let weight = found.values().fold(0usize, |total, (_, raster)| {
                total
                    .saturating_add(raster.rgba.len())
                    .saturating_add(raster.name.len())
                    .saturating_add(64)
            });
            if let Ok(mut guard) = cache.lock() {
                guard.insert(key.clone(), found.clone(), weight);
            }
            eprintln!(
                "[txd-index] disk cache hit: найдено растров={}, ключ источников актуален",
                found.len()
            );
            return Ok(found);
        }
    }

    let models = resolve_directory_path(&root, "models", false)
        .map_err(anyhow::Error::msg)?;
    let imgs = collect_model_img_files(&root, &models);
    let mut found = HashMap::<String, (String, TxdRaster)>::new();
    let mut scanned_dictionaries = 0usize;

    for img in imgs {
        let entries = match list_img_entries(&img) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("[txd-index] пропущен IMG {}: {error:#}", img.display());
                continue;
            }
        };

        for entry in entries {
            if !Path::new(&entry.name)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("txd"))
            {
                continue;
            }

            // Не читаем словари после того, как все требуемые растры найдены.
            if wanted.iter().all(|name| found.contains_key(name)) {
                break;
            }

            scanned_dictionaries = scanned_dictionaries.saturating_add(1);
            let data = match extract_by_entry(&img, &entry) {
                Ok(data) => data,
                Err(error) => {
                    eprintln!(
                        "[txd-index] не удалось извлечь {} из {}: {error:#}",
                        entry.name,
                        img.display()
                    );
                    continue;
                }
            };

            let rasters = match parse_txd_filtered(&data, Some(wanted)) {
                Ok(rasters) => rasters,
                Err(error) => {
                    eprintln!(
                        "[txd-index] пропущен TXD {} из {}: {error:#}",
                        entry.name,
                        img.display()
                    );
                    continue;
                }
            };

            let dictionary = Path::new(&entry.name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(&entry.name)
                .to_string();

            for raster in rasters {
                let name = raster.name.to_ascii_lowercase();
                if wanted.contains(&name) {
                    found.entry(name).or_insert_with(|| (dictionary.clone(), raster));
                }
            }
        }

        if wanted.iter().all(|name| found.contains_key(name)) {
            break;
        }
    }

    let missing = wanted
        .iter()
        .filter(|name| !found.contains_key(*name))
        .cloned()
        .collect::<Vec<_>>();
    eprintln!(
        "[txd-index] просмотрено TXD={}, найдено растров={}, отсутствуют={:?}",
        scanned_dictionaries,
        found.len(),
        missing
    );

    let weight = found.values().fold(0usize, |total, (_, raster)| {
        total
            .saturating_add(raster.rgba.len())
            .saturating_add(raster.name.len())
            .saturating_add(64)
    });
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key.clone(), found.clone(), weight);
    }

    // Кешируем только успешно разобранный результат; ошибка дискового кеша
    // не влияет на найденные текстуры и продолжение загрузки сцены.
    if let Ok(bytes) = bincode::DefaultOptions::new()
        .with_limit(DISK_BUDGET)
        .serialize(&found)
    {
        crate::asset_cache::write_disk_cache("textures", &key, &bytes, DISK_BUDGET as usize);
    }

    Ok(found)
}

#[derive(Debug, Clone)]
struct ImgEntry {
    name: String,
    offset: u32,
    size: u32,
}

/// Читает и проверяет заголовок GTA SA IMG VER2.
fn read_img_header(file: &mut std::fs::File, file_len: u64) -> Result<(usize, u64)> {
    use std::io::Read;

    if file_len < 8 {
        return Err(anyhow!("Некорректный IMG: заголовок слишком маленький"));
    }

    let mut header = [0u8; 8];
    file.read_exact(&mut header)?;

    if &header[0..4] != b"VER2" {
        return Err(anyhow!("Неподдерживаемый формат IMG: ожидался VER2"));
    }

    let count = u32::from_le_bytes(header[4..8].try_into()?) as usize;

    if count > MAX_IMG_ENTRIES {
        return Err(anyhow!("IMG содержит слишком много записей: {count}"));
    }

    let table_size = (count as u64)
        .checked_mul(32)
        .ok_or_else(|| anyhow!("Переполнение размера таблицы IMG"))?;

    let data_start = 8u64
        .checked_add(table_size)
        .ok_or_else(|| anyhow!("Переполнение границ таблицы IMG"))?;

    if data_start > file_len {
        return Err(anyhow!("Таблица записей IMG выходит за пределы архива"));
    }

    Ok((count, data_start))
}

fn list_img_entries(img: &std::path::Path) -> Result<Vec<ImgEntry>> {
    use std::io::Read;

    let metadata = std::fs::symlink_metadata(img)?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(anyhow!("IMG должен быть обычным файлом"));
    }

    let file_len = metadata.len();
    let mut file = std::fs::File::open(img)?;

    let (count, data_start) = read_img_header(&mut file, file_len)?;

    let mut entries = Vec::with_capacity(count);

    for _ in 0..count {
        let mut record = [0u8; 32];
        file.read_exact(&mut record)
            .map_err(|e| anyhow!("Повреждённая таблица IMG: {e}"))?;

        let offset = u32::from_le_bytes(record[0..4].try_into()?) as u64;
        // В IMG V2 поля +4/+6 — два WORD в секторах, а не один DWORD.
        let streaming_size = u16::from_le_bytes(record[4..6].try_into()?);
        let archive_size = u16::from_le_bytes(record[6..8].try_into()?);
        let size = u64::from(if streaming_size != 0 { streaming_size } else { archive_size });

        let byte_offset = offset
            .checked_mul(IMG_SECTOR_SIZE)
            .ok_or_else(|| anyhow!("Переполнение IMG offset"))?;

        let byte_size = size
            .checked_mul(IMG_SECTOR_SIZE)
            .ok_or_else(|| anyhow!("Переполнение IMG size"))?;

        let byte_end = byte_offset
            .checked_add(byte_size)
            .ok_or_else(|| anyhow!("Переполнение границ IMG entry"))?;

        if byte_size == 0 || byte_offset < data_start || byte_end > file_len {
            return Err(anyhow!(
                "Запись IMG выходит за допустимые границы: offset={byte_offset}, size={byte_size}"
            ));
        }

        let name_bytes = &record[8..32];
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&name_bytes[..name_end]).to_string();

        if !name.is_empty() {
            entries.push(ImgEntry {
                name,
                offset: offset as u32,
                size: size as u32,
            });
        }
    }

    Ok(entries)
}

/// Проверяет размер корневого RenderWare TXD-чанка.
fn txd_chunk_length(data: &[u8]) -> Option<usize> {
    if data.len() < 12 {
        return None;
    }

    let id = u32::from_le_bytes(data[0..4].try_into().ok()?);

    if id != 0x16 {
        return None;
    }

    let payload_size = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    let total_size = 12usize.checked_add(payload_size)?;

    if total_size > data.len() || total_size as u64 > MAX_TXD_ENTRY_SIZE {
        return None;
    }

    Some(total_size)
}

fn extract_by_entry(img: &std::path::Path, entry: &ImgEntry) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};

    let metadata = std::fs::symlink_metadata(img)?;

    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(anyhow!("IMG должен быть обычным файлом"));
    }

    let file_len = metadata.len();
    let mut file = std::fs::File::open(img)?;

    // Повторно проверяем заголовок непосредственно перед чтением данных.
    let (_, data_start) = read_img_header(&mut file, file_len)?;

    // В GTA SA VER2 оба значения задаются в блоках по 2048 байт.
    let byte_offset = (entry.offset as u64)
        .checked_mul(IMG_SECTOR_SIZE)
        .ok_or_else(|| anyhow!("Переполнение IMG offset"))?;

    let byte_size = (entry.size as u64)
        .checked_mul(IMG_SECTOR_SIZE)
        .ok_or_else(|| anyhow!("Переполнение IMG size"))?;

    if byte_size == 0 || byte_size > MAX_TXD_ENTRY_SIZE {
        return Err(anyhow!("Недопустимый размер TXD в IMG: {byte_size} байт"));
    }

    let byte_end = byte_offset
        .checked_add(byte_size)
        .ok_or_else(|| anyhow!("Переполнение границ TXD в IMG"))?;

    if byte_offset < data_start || byte_end > file_len {
        return Err(anyhow!(
            "TXD выходит за границы IMG: offset={byte_offset}, size={byte_size}"
        ));
    }

    let buffer_size =
        usize::try_from(byte_size).map_err(|_| anyhow!("Размер TXD не помещается в память"))?;

    file.seek(SeekFrom::Start(byte_offset))?;

    let mut buffer = vec![0u8; buffer_size];

    // Частичное чтение больше не считается успешным извлечением.
    file.read_exact(&mut buffer)
        .map_err(|e| anyhow!("Не удалось полностью прочитать TXD из IMG: {e}"))?;

    let logical_size = txd_chunk_length(&buffer)
        .ok_or_else(|| anyhow!("Повреждённый или обрезанный TXD в IMG: {}", entry.name))?;

    buffer.truncate(logical_size);

    Ok(buffer)
}

// ===== DXT-декомпрессия =====
fn blocks(w: u32, h: u32) -> (usize, usize) {
    (((w + 3) / 4) as usize, ((h + 3) / 4) as usize)
}

fn rgb565(c: u16) -> [u8; 3] {
    let r = (c >> 11) & 31;
    let g = (c >> 5) & 63;
    let b = c & 31;
    [
        ((r << 3 | r >> 2) as u8),
        ((g << 2 | g >> 4) as u8),
        ((b << 3 | b >> 2) as u8),
    ]
}

fn color_block(blk: &[u8], pal: &mut [[u8; 4]; 4]) {
    let c0 = u16::from_le_bytes([blk[0], blk[1]]);
    let c1 = u16::from_le_bytes([blk[2], blk[3]]);
    let a = rgb565(c0);
    let b = rgb565(c1);
    pal[0] = [a[0], a[1], a[2], 255];
    pal[1] = [b[0], b[1], b[2], 255];
    if c0 > c1 {
        pal[2] = [
            ((2 * a[0] as u16 + b[0] as u16) / 3) as u8,
            ((2 * a[1] as u16 + b[1] as u16) / 3) as u8,
            ((2 * a[2] as u16 + b[2] as u16) / 3) as u8,
            255,
        ];
        pal[3] = [
            ((a[0] as u16 + 2 * b[0] as u16) / 3) as u8,
            ((a[1] as u16 + 2 * b[1] as u16) / 3) as u8,
            ((a[2] as u16 + 2 * b[2] as u16) / 3) as u8,
            255,
        ];
    } else {
        pal[2] = [
            ((a[0] as u16 + b[0] as u16) / 2) as u8,
            ((a[1] as u16 + b[1] as u16) / 2) as u8,
            ((a[2] as u16 + b[2] as u16) / 2) as u8,
            255,
        ];
        pal[3] = [0, 0, 0, 0];
    }
}

fn put(out: &mut [u8], w: u32, h: u32, bx: usize, by: usize, px: usize, py: usize, c: [u8; 4]) {
    let x = bx * 4 + px;
    let y = by * 4 + py;
    if x < w as usize && y < h as usize {
        let o = (y * w as usize + x) * 4;
        out[o..o + 4].copy_from_slice(&c);
    }
}

fn dxt1(data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (bw, bh) = blocks(w, h);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 8;
            if off + 8 > data.len() {
                continue;
            }
            let blk = &data[off..off + 8];
            let mut pal = [[0u8; 4]; 4];
            color_block(blk, &mut pal);
            let idx = u32::from_le_bytes([blk[4], blk[5], blk[6], blk[7]]);
            for py in 0..4 {
                for px in 0..4 {
                    let c = pal[((idx >> ((py * 4 + px) * 2)) & 3) as usize];
                    put(&mut out, w, h, bx, by, px, py, c);
                }
            }
        }
    }
    out
}

fn dxt3(data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (bw, bh) = blocks(w, h);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 16;
            if off + 16 > data.len() {
                continue;
            }
            let blk = &data[off..off + 16];
            let alpha = u64::from_le_bytes(blk[0..8].try_into().unwrap());
            let mut pal = [[0u8; 4]; 4];
            color_block(&blk[8..16], &mut pal);
            let idx = u32::from_le_bytes([blk[12], blk[13], blk[14], blk[15]]);
            for py in 0..4 {
                for px in 0..4 {
                    let i = py * 4 + px;
                    let a = (((alpha >> (i * 4)) & 0xF) as u8) * 17;
                    let mut c = pal[((idx >> (i * 2)) & 3) as usize];
                    c[3] = a;
                    put(&mut out, w, h, bx, by, px, py, c);
                }
            }
        }
    }
    out
}

fn dxt5(data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (bw, bh) = blocks(w, h);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 16;
            if off + 16 > data.len() {
                continue;
            }
            let blk = &data[off..off + 16];
            let a0 = blk[0] as u16;
            let a1 = blk[1] as u16;
            let mut bits = 0u64;
            for i in 0..6 {
                bits |= (blk[2 + i] as u64) << (8 * i);
            }
            let mut al = [0u16; 8];
            al[0] = a0;
            al[1] = a1;
            if a0 > a1 {
                for i in 1..7 {
                    al[i + 1] = ((7 - i) as u16 * a0 + i as u16 * a1) / 7;
                }
            } else {
                for i in 1..5 {
                    al[i + 1] = ((5 - i) as u16 * a0 + i as u16 * a1) / 5;
                }
                al[6] = 0;
                al[7] = 255;
            }
            let mut pal = [[0u8; 4]; 4];
            color_block(&blk[8..16], &mut pal);
            let idx = u32::from_le_bytes([blk[12], blk[13], blk[14], blk[15]]);
            for py in 0..4 {
                for px in 0..4 {
                    let i = py * 4 + px;
                    let ac = ((bits >> (i * 3)) & 7) as usize;
                    let mut c = pal[((idx >> (i * 2)) & 3) as usize];
                    c[3] = al[ac].min(255) as u8;
                    put(&mut out, w, h, bx, by, px, py, c);
                }
            }
        }
    }
    out
}

// ===== Uncompressed форматы =====
fn bgra8888(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i * 4 + 3 >= d.len() {
            break;
        }
        o[i * 4] = d[i * 4 + 2];
        o[i * 4 + 1] = d[i * 4 + 1];
        o[i * 4 + 2] = d[i * 4];
        o[i * 4 + 3] = d[i * 4 + 3];
    }
    o
}
fn bgr888(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i * 3 + 2 >= d.len() {
            break;
        }
        o[i * 4] = d[i * 3 + 2];
        o[i * 4 + 1] = d[i * 3 + 1];
        o[i * 4 + 2] = d[i * 3];
    }
    o
}
fn bgr565(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i * 2 + 1 >= d.len() {
            break;
        }
        let c = rgb565(u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]));
        o[i * 4] = c[0];
        o[i * 4 + 1] = c[1];
        o[i * 4 + 2] = c[2];
    }
    o
}
fn bgr1555(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i * 2 + 1 >= d.len() {
            break;
        }
        let v = u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]);
        let e = |x: u16| (x << 3 | x >> 2) as u8;
        o[i * 4] = e((v >> 10) & 31);
        o[i * 4 + 1] = e((v >> 5) & 31);
        o[i * 4 + 2] = e(v & 31);
        o[i * 4 + 3] = if v & 0x8000 != 0 { 255 } else { 0 };
    }
    o
}
fn bgr4444(d: &[u8], w: u32, h: u32) -> Vec<u8> {
    let n = (w * h) as usize;
    let mut o = vec![255u8; n * 4];
    for i in 0..n {
        if i * 2 + 1 >= d.len() {
            break;
        }
        let v = u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]);
        let e = |x: u16| (x << 4 | x) as u8;
        o[i * 4] = e((v >> 8) & 15);
        o[i * 4 + 1] = e((v >> 4) & 15);
        o[i * 4 + 2] = e(v & 15);
        o[i * 4 + 3] = e((v >> 12) & 15);
    }
    o
}

/// Hex-дамп для диагностики структуры файла
fn hex_dump(d: &[u8]) -> String {
    d.iter()
        .map(|b| format!("{:02x}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
fn create_temp_img(data: &[u8]) -> PathBuf {
    use std::time::{SystemTime, UNIX_EPOCH};

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();

    let path = std::env::temp_dir().join(format!(
        "samp_engine_txd_img_{}_{}.img",
        std::process::id(),
        timestamp
    ));

    std::fs::write(&path, data).unwrap();
    path
}

#[cfg(test)]
fn make_img_entry(offset: u32, size: u32, name: &str) -> [u8; 32] {
    let mut record = [0u8; 32];

    record[0..4].copy_from_slice(&offset.to_le_bytes());
    record[4..8].copy_from_slice(&size.to_le_bytes());

    let name_bytes = name.as_bytes();
    let name_len = name_bytes.len().min(24);
    record[8..8 + name_len].copy_from_slice(&name_bytes[..name_len]);

    record
}

#[test]
fn rejects_unsupported_img_signature() {
    let path = create_temp_img(b"BAD!\0\0\0\0");

    let result = list_img_entries(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn rejects_truncated_img_directory() {
    let mut data = b"VER2".to_vec();
    data.extend_from_slice(&1u32.to_le_bytes());

    let path = create_temp_img(&data);

    let result = list_img_entries(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn rejects_excessive_img_entry_count() {
    let mut data = b"VER2".to_vec();
    data.extend_from_slice(&((MAX_IMG_ENTRIES as u32) + 1).to_le_bytes());

    let path = create_temp_img(&data);

    let result = list_img_entries(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn rejects_img_entry_outside_archive() {
    let mut data = b"VER2".to_vec();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&make_img_entry(1, 2, "generic.txd"));

    let path = create_temp_img(&data);

    let result = list_img_entries(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn extracts_ver2_txd_and_trims_sector_padding() {
    let mut data = b"VER2".to_vec();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&make_img_entry(1, 1, "generic.txd"));

    data.resize(IMG_SECTOR_SIZE as usize * 2, 0);

    let payload_offset = IMG_SECTOR_SIZE as usize;
    data[payload_offset..payload_offset + 4].copy_from_slice(&0x16u32.to_le_bytes());
    data[payload_offset + 4..payload_offset + 8].copy_from_slice(&0u32.to_le_bytes());
    data[payload_offset + 8..payload_offset + 12].copy_from_slice(&0u32.to_le_bytes());

    let path = create_temp_img(&data);

    let entries = list_img_entries(&path).unwrap();
    let entry = entries
        .iter()
        .find(|entry| entry.name == "generic.txd")
        .unwrap();

    let extracted = extract_by_entry(&path, entry).unwrap();

    std::fs::remove_file(&path).unwrap();

    assert_eq!(extracted.len(), 12);
    assert_eq!(
        u32::from_le_bytes(extracted[0..4].try_into().unwrap()),
        0x16
    );
}

#[test]
fn rejects_txd_chunk_larger_than_archive_entry() {
    let mut data = b"VER2".to_vec();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&make_img_entry(1, 1, "generic.txd"));

    data.resize(IMG_SECTOR_SIZE as usize * 2, 0);

    let payload_offset = IMG_SECTOR_SIZE as usize;
    data[payload_offset..payload_offset + 4].copy_from_slice(&0x16u32.to_le_bytes());
    data[payload_offset + 4..payload_offset + 8].copy_from_slice(&4096u32.to_le_bytes());

    let path = create_temp_img(&data);

    let entries = list_img_entries(&path).unwrap();
    let result = extract_by_entry(&path, &entries[0]);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_txd_names() {
        assert_eq!(normalize_txd_stem("generic").unwrap(), "generic");

        assert_eq!(normalize_txd_stem("Generic.TXD").unwrap(), "generic");

        assert_eq!(normalize_txd_stem("vehicle_test").unwrap(), "vehicle_test");
    }

    #[test]
    fn rejects_unsafe_txd_names() {
        let invalid = [
            "",
            ".",
            "..",
            "../outside",
            "../../models/gta3",
            "folder/texture",
            r"folder\texture",
            r"C:\models\texture",
            "texture:stream",
            " model",
            "model ",
            "CON",
            "NUL.TXD",
            "COM1",
            "LPT1",
        ];

        for name in invalid {
            assert!(
                normalize_txd_stem(name).is_err(),
                "Имя должно быть отклонено: {name}"
            );
        }
    }
}

#[test]
fn rejects_loose_txd_with_invalid_signature() {
    let path = create_temp_img(b"BAD!\0\0\0\0\0\0\0\0");

    let result = read_loose_txd(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn rejects_loose_txd_with_truncated_root_chunk() {
    let mut data = vec![0u8; 12];

    data[0..4].copy_from_slice(&0x16u32.to_le_bytes());
    data[4..8].copy_from_slice(&1024u32.to_le_bytes());

    let path = create_temp_img(&data);

    let result = read_loose_txd(&path);

    std::fs::remove_file(&path).unwrap();

    assert!(result.is_err());
}

#[test]
fn accepts_valid_loose_txd() {
    let mut data = vec![0u8; 12];

    data[0..4].copy_from_slice(&0x16u32.to_le_bytes());
    data[4..8].copy_from_slice(&0u32.to_le_bytes());

    let path = create_temp_img(&data);

    let result = read_loose_txd(&path);

    std::fs::remove_file(&path).unwrap();

    assert_eq!(result.unwrap().len(), 12);
}

#[cfg(test)]
mod strict_rw_chunk_tests {
    use super::*;

    fn make_rw_chunk(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut chunk = Vec::new();

        chunk.extend_from_slice(&id.to_le_bytes());
        chunk.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        chunk.extend_from_slice(&0u32.to_le_bytes());
        chunk.extend_from_slice(payload);

        chunk
    }

    fn make_texture_data(
        d3d: u32,
        depth: u8,
        width: u16,
        height: u16,
        mipmaps: &[&[u8]],
    ) -> Vec<u8> {
        let mut data = vec![0u8; 88];

        data[0..4].copy_from_slice(&9u32.to_le_bytes());
        data[8..14].copy_from_slice(b"mipmap");
        data[76..80].copy_from_slice(&d3d.to_le_bytes());
        data[80..82].copy_from_slice(&width.to_le_bytes());
        data[82..84].copy_from_slice(&height.to_le_bytes());
        data[84] = depth;
        data[85] = u8::try_from(mipmaps.len()).unwrap();

        for mipmap in mipmaps {
            data.extend_from_slice(&u32::try_from(mipmap.len()).unwrap().to_le_bytes());
            data.extend_from_slice(mipmap);
        }

        data
    }

    #[test]
    fn rejects_txd_with_truncated_root_chunk() {
        let mut txd = make_rw_chunk(0x16, &[]);

        txd[4..8].copy_from_slice(&1u32.to_le_bytes());

        assert!(parse_txd(&txd).is_err());
    }

    #[test]
    fn rejects_txd_with_truncated_child_chunk() {
        let child = make_rw_chunk(0x01, &[0; 4]);
        let mut txd = make_rw_chunk(0x16, &child);

        // Child объявляет больше данных, чем содержит родитель.
        txd[16..20].copy_from_slice(&5u32.to_le_bytes());

        assert!(parse_txd(&txd).is_err());
    }

    #[test]
    fn rejects_txd_with_truncated_texture_struct() {
        let structure = make_rw_chunk(0x01, &[]);
        let texture = make_rw_chunk(0x15, &structure);
        let mut txd = make_rw_chunk(0x16, &texture);

        // Повреждаем размер вложенного STRUCT.
        txd[28..32].copy_from_slice(&1u32.to_le_bytes());

        assert!(parse_txd(&txd).is_err());
    }

    #[test]
    fn reports_unsupported_native_texture_platform_instead_of_silent_empty_result() {
        let mut native_struct = make_texture_data(fourcc(b"DXT1"), 4, 4, 4, &[&[0u8; 8]]);
        native_struct[0..4].copy_from_slice(&7u32.to_le_bytes());
        let structure = make_rw_chunk(0x01, &native_struct);
        let native_texture = make_rw_chunk(0x15, &structure);
        let txd = make_rw_chunk(0x16, &native_texture);

        let error = parse_txd(&txd).expect_err("неподдерживаемая платформа должна дать диагностику");
        assert!(error.to_string().contains("неподдерживаемые платформы"));
        assert!(error.to_string().contains("7x1"));
    }

    #[test]
    fn rejects_txd_without_decodable_rasters() {
        let native_struct = make_texture_data(fourcc(b"DXT1"), 4, 4, 4, &[&[0u8; 7]]);
        let structure = make_rw_chunk(0x01, &native_struct);
        let native_texture = make_rw_chunk(0x15, &structure);
        let txd = make_rw_chunk(0x16, &native_texture);

        let error = parse_txd(&txd).expect_err("повреждённый raster не должен считаться пустым успешным TXD");
        assert!(error.to_string().contains("TXD не содержит декодируемых растров"));
        assert!(error.to_string().contains("layout/формат/размер"));
    }

    #[test]
    fn rejects_truncated_dxt1_texture_data() {
        assert_eq!(
            expected_texture_data_size(fourcc(b"DXT1"), 4, 4, 4),
            Some(8)
        );

        assert_ne!(
            expected_texture_data_size(fourcc(b"DXT1"), 4, 4, 4),
            Some(7)
        );
    }

    #[test]
    fn rejects_invalid_texture_data_size_overflow() {
        assert_eq!(
            expected_texture_data_size(fourcc(b"DXT5"), 32, u32::MAX, u32::MAX),
            None
        );
    }

    #[test]
    fn validates_explicit_d3d_format_sizes() {
        assert_eq!(expected_texture_data_size(21, 32, 2, 2), Some(16));
        assert_eq!(expected_texture_data_size(22, 32, 2, 2), Some(16));
        assert_eq!(expected_texture_data_size(23, 16, 2, 2), Some(8));
        assert_eq!(expected_texture_data_size(24, 16, 2, 2), Some(8));
        assert_eq!(expected_texture_data_size(26, 16, 2, 2), Some(8));
        assert_eq!(expected_texture_data_size(28, 8, 2, 2), Some(4));
        assert_eq!(expected_texture_data_size(29, 16, 2, 2), Some(8));
        assert_eq!(expected_texture_data_size(41, 8, 2, 2), Some(4));
    }

    #[test]
    fn decodes_alpha_and_xrgb_formats_without_channel_confusion() {
        assert_eq!(decode_texture(21, 32, &[], &[10, 20, 30, 40], 1, 1), Some(vec![30, 20, 10, 40]));
        assert_eq!(decode_texture(22, 32, &[], &[10, 20, 30, 0], 1, 1), Some(vec![30, 20, 10, 255]));
        assert_eq!(decode_texture(28, 8, &[], &[64], 1, 1), Some(vec![255, 255, 255, 64]));
        assert_eq!(decode_texture(29, 16, &[], &[0b111_111_00, 128], 1, 1), Some(vec![255, 255, 0, 128]));
        assert_eq!(decode_texture(32, 32, &[], &[10, 20, 30, 40], 1, 1), Some(vec![10, 20, 30, 40]));
        assert_eq!(decode_texture(33, 32, &[], &[10, 20, 30, 0], 1, 1), Some(vec![10, 20, 30, 255]));
    }

    #[test]
    fn decodes_rgb332_channels_without_u8_overflow() {
        assert_eq!(
            decode_texture(27, 8, &[], &[0b111_111_11], 1, 1),
            Some(vec![255, 255, 255, 255])
        );
        assert_eq!(
            decode_texture(27, 8, &[], &[0], 1, 1),
            Some(vec![0, 0, 0, 255])
        );
    }

    #[test]
    fn decodes_argb332_maximum_channels_without_u8_overflow() {
        assert_eq!(
            decode_texture(29, 16, &[], &[0b111_111_11, 128], 1, 1),
            Some(vec![255, 255, 255, 128])
        );
    }

    #[test]
    fn decodes_opaque_16_bit_formats_with_forced_alpha() {
        let pixel = 0xFFFFu16.to_le_bytes();
        assert_eq!(decode_texture(24, 16, &[], &pixel, 1, 1).as_ref().map(|rgba| rgba[3]), Some(255));
        assert_eq!(decode_texture(30, 16, &[], &pixel, 1, 1).as_ref().map(|rgba| rgba[3]), Some(255));
    }

    #[test]
    fn validates_uncompressed_texture_data_size() {
        assert_eq!(expected_texture_data_size(20, 24, 4, 4), Some(48));

        assert_eq!(expected_texture_data_size(25, 16, 4, 4), Some(32));

        assert_eq!(expected_texture_data_size(0, 32, 4, 4), Some(64));
    }

    #[test]
    fn accepts_valid_mipmap_chain() {
        let mip0 = vec![0u8; 16]; // 8x4 DXT1
        let mip1 = vec![0u8; 8]; // 4x2 DXT1
        let mip2 = vec![0u8; 8]; // 2x1 DXT1

        let data = make_texture_data(fourcc(b"DXT1"), 4, 8, 4, &[&mip0, &mip1, &mip2]);

        assert!(parse_texture_data(&data).is_some());
    }

    #[test]
    fn rejects_truncated_mipmap_payload() {
        let mip0 = vec![0u8; 16];

        let mut data = make_texture_data(fourcc(b"DXT1"), 4, 8, 4, &[&mip0]);

        // Объявляем второй mip-уровень.
        data[85] = 2;

        // Для DXT1 4x2 нужно 8 байт, но фактически есть только 7.
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&[0u8; 7]);

        assert!(parse_texture_data(&data).is_none());
    }

    #[test]
    fn rejects_excessive_mipmap_level_count() {
        let mip0 = vec![0u8; 8];

        let mut data = make_texture_data(fourcc(b"DXT1"), 4, 4, 4, &[&mip0]);

        // Для 4x4 допустимо максимум три уровня.
        data[85] = 4;

        assert!(parse_texture_data(&data).is_none());
    }

    #[test]
    fn rejects_trailing_texture_data() {
        let mip0 = vec![0u8; 8];

        let mut data = make_texture_data(fourcc(b"DXT1"), 4, 4, 4, &[&mip0]);

        data.push(0xFF);

        assert!(parse_texture_data(&data).is_none());
    }
}
