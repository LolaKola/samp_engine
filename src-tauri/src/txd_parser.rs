//! Парсер TXD (RenderWare Texture Dictionary) из GTA SA.
//! Поддержка: DXT1/DXT3/DXT5 (распаковка в RGBA8 на CPU) + uncompressed 8888/888/1555/565/4444.
//! Поддержка IMG: VER2 (offset=sectors, size=bytes), VER3 (оба в bytes), и другие варианты.
use anyhow::{anyhow, Result};

#[derive(Debug, Clone)]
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
    fn u8(&mut self) -> Option<u8> {
        let v = *self.d.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        if self.left() < 2 {
            return None;
        }
        let v = u16::from_le_bytes(self.d[self.p..self.p + 2].try_into().ok()?);
        self.p += 2;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        if self.left() < 4 {
            return None;
        }
        let v = u32::from_le_bytes(self.d[self.p..self.p + 4].try_into().ok()?);
        self.p += 4;
        Some(v)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.left() < n {
            return None;
        }
        let s = &self.d[self.p..self.p + n];
        self.p += n;
        Some(s)
    }
    fn str32(&mut self) -> Option<String> {
        let b = self.bytes(32)?;
        let e = b.iter().position(|&c| c == 0).unwrap_or(32);
        Some(String::from_utf8_lossy(&b[..e]).into_owned())
    }
    fn chunk(&mut self) -> Option<(u32, u32)> {
        let id = self.u32()?;
        let size = self.u32()?;
        let _ver = self.u32()?;
        Some((id, size))
    }
}

/// Разбор TXD. Дерево: 0x16 → [0x01 info] → (0x15 → 0x01 данные) × N.
/// Данные текстуры лежат ВНУТРИ чанка 0x15 во вложенном STRUCT-чанке 0x01!
pub fn parse_txd(data: &[u8]) -> Result<Vec<TxdRaster>> {
    let mut r = R::new(data);
    let (id, size) = r.chunk().ok_or_else(|| anyhow!("не RW-чанк"))?;
    if id != 0x16 {
        return Err(anyhow!("это не TXD (id {:#x})", id));
    }
    let end = (r.p + size as usize).min(data.len());
    let mut out = Vec::new();

    while r.p + 12 <= end {
        let (cid, csize) = match r.chunk() {
            Some(c) => c,
            None => break,
        };
        let cend = (r.p + csize as usize).min(end);
        if cid == 0x15 {
            // TXDTexture — контейнер, обходим вложенные чанки
            let mut ir = R::new(&data[r.p..cend]);
            while ir.p + 12 <= ir.d.len() {
                let (icid, isize) = match ir.chunk() {
                    Some(c) => c,
                    None => break,
                };
                let iend = (ir.p + isize as usize).min(ir.d.len());
                if icid == 0x01 {
                    if let Some(rast) = parse_texture_data(&ir.d[ir.p..iend]) {
                        out.push(rast);
                    }
                }
                ir.p = iend;
            }
        }
        r.p = cend;
    }
    eprintln!("[txd] parse_txd: найдено растеров = {}", out.len());
    Ok(out)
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
    } // PC D3D9 / D3D8
    let name = str32_at(d, 8)?;
    let d3d = u32_at(d, 76)?;
    let width = u16_at(d, 80)? as u32;
    let height = u16_at(d, 82)? as u32;
    let depth = d[84];
    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return None;
    }

    let mut p = 88usize;
    let mut palette: Vec<u8> = Vec::new();
    if depth == 8 {
        if p + 1024 > d.len() {
            return None;
        }
        palette = d[p..p + 1024].to_vec();
        p += 1024;
    }
    let data_size = (u32_at(d, p)? as usize).min(d.len().saturating_sub(p + 4));
    p += 4;
    let data = d.get(p..p + data_size)?;

    let rgba = decode_texture(d3d, depth, &palette, data, width, height)?;
    if rgba.len() != (width * height * 4) as usize {
        return None;
    }
    eprintln!(
        "[txd]   raster: {} {}x{} d3d={:#x} depth={}",
        name, width, height, d3d, depth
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
    match depth {
        32 => Some(bgra8888(data, w, h)),
        16 => Some(bgr565(data, w, h)),
        8 => Some(pal8(palette, data, w, h)),
        4 => Some(bgr4444(data, w, h)),
        _ => None,
    }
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
/// Парсинг одного растра TextureNative
fn parse_one_raster(r: &mut R) -> Option<TxdRaster> {
    let platform = r.u16()?;
    if platform != 9 && platform != 4 {
        return None;
    }
    let _filter = r.u16()?;
    let _wu = r.u8()?;
    let _wv = r.u8()?;
    let name = r.str32()?;
    let _mask = r.str32()?;
    let format = r.u32()?;
    let fourcc = if platform == 9 { r.u32()? } else { 0 };
    let w = r.u16()? as u32;
    let h = r.u16()? as u32;
    let bpp = r.u8()?;
    let _mips = r.u8()?;
    let _rtype = r.u8()?;
    let _comp = r.u8()?;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    if fourcc == 0 && bpp == 8 {
        return None;
    }
    let msize = r.u32()? as usize;
    let mdata = r.bytes(msize.min(r.left()))?;
    let rgba = if fourcc == u32::from_le_bytes(*b"DXT1") {
        dxt1(mdata, w, h)
    } else if fourcc == u32::from_le_bytes(*b"DXT3") {
        dxt3(mdata, w, h)
    } else if fourcc == u32::from_le_bytes(*b"DXT4") || fourcc == u32::from_le_bytes(*b"DXT5") {
        dxt5(mdata, w, h)
    } else {
        match format & 0x0F {
            5 => bgra8888(mdata, w, h),
            6 => bgr888(mdata, w, h),
            1 => bgr1555(mdata, w, h),
            2 => bgr565(mdata, w, h),
            3 => bgr4444(mdata, w, h),
            _ => return None,
        }
    };
    if rgba.len() != (w * h * 4) as usize {
        return None;
    }
    Some(TxdRaster {
        name,
        width: w,
        height: h,
        rgba,
    })
}

fn peek_chunk(d: &[u8]) -> Option<(u32, u32)> {
    if d.len() < 12 {
        return None;
    }
    Some((
        u32::from_le_bytes(d[0..4].try_into().ok()?),
        u32::from_le_bytes(d[4..8].try_into().ok()?),
    ))
}

/// TextureNative (platform 9 = D3D9): заголовок + mip-данные
fn parse_native(d: &[u8]) -> Option<TxdRaster> {
    let mut r = R::new(d);
    let platform = r.u16()?;
    if platform != 9 && platform != 4 {
        return None;
    }
    let _filter = r.u16()?;
    let _wu = r.u8()?;
    let _wv = r.u8()?;
    let name = r.str32()?;
    let _mask = r.str32()?;
    let format = r.u32()?;
    let fourcc = if platform == 9 { r.u32()? } else { 0 };
    let w = r.u16()? as u32;
    let h = r.u16()? as u32;
    let bpp = r.u8()?;
    let _mips = r.u8()?;
    let _rtype = r.u8()?;
    let _comp = r.u8()?;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    if fourcc == 0 && bpp == 8 {
        return None;
    } // PAL8 (палитра) пока не поддерживаем
      // mip 0: u32 размер + данные; размер страхуем остатком чанка
    let msize = r.u32()? as usize;
    let mdata = r.bytes(msize.min(r.left()))?;
    let rgba = if fourcc == u32::from_le_bytes(*b"DXT1") {
        dxt1(mdata, w, h)
    } else if fourcc == u32::from_le_bytes(*b"DXT3") {
        dxt3(mdata, w, h)
    } else if fourcc == u32::from_le_bytes(*b"DXT4") || fourcc == u32::from_le_bytes(*b"DXT5") {
        dxt5(mdata, w, h)
    } else {
        match format & 0x0F {
            5 => bgra8888(mdata, w, h),
            6 => bgr888(mdata, w, h),
            1 => bgr1555(mdata, w, h),
            2 => bgr565(mdata, w, h),
            3 => bgr4444(mdata, w, h),
            _ => return None,
        }
    };
    if rgba.len() != (w * h * 4) as usize {
        return None;
    }
    Some(TxdRaster {
        name,
        width: w,
        height: h,
        rgba,
    })
}

/// Найти TXD в models/*.img (или loose-файл) и распарсить
pub fn load_txd_rasters(gta_root: &str, txd: &str) -> Result<Vec<TxdRaster>> {
    let models = std::path::Path::new(gta_root).join("models");
    eprintln!("[txd] gta_root={gta_root}, models={}", models.display());

    let t = txd.to_lowercase();
    let targets: Vec<String> = if t.ends_with(".txd") {
        vec![t.clone(), t.trim_end_matches(".txd").to_string()]
    } else {
        vec![format!("{t}.txd"), t.clone()]
    };

    // 1. Пробуем loose-файл рядом с models (пропускаем директории!)
    for target in &targets {
        let loose = models.join(target);
        if loose.exists() && loose.is_file() {
            eprintln!("[txd] found loose: {}", loose.display());
            match std::fs::read(&loose) {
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
                            if let Ok(r) = parse_txd(&data) {
                                if !r.is_empty() {
                                    eprintln!("[txd] parsed {} rasters", r.len());
                                    return Ok(r);
                                }
                            } else {
                                eprintln!("[txd] ✗ parse_txd failed");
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

    // 2. Собираем все IMG-файлы
    let mut imgs = vec![models.join("gta3.img"), models.join("gta_int.img")];
    if let Ok(rd) = std::fs::read_dir(&models) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("img"))
                == Some(true)
            {
                if !imgs.contains(&p) {
                    imgs.push(p);
                }
            }
        }
    }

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
                                if let Ok(r) = parse_txd(&data) {
                                    if !r.is_empty() {
                                        eprintln!(
                                            "[txd] parsed {} rasters from {}",
                                            r.len(),
                                            entry.name
                                        );
                                        return Ok(r);
                                    }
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

#[derive(Debug, Clone)]
struct ImgEntry {
    name: String,
    offset: u32,
    size: u32,
}

fn list_img_entries(img: &std::path::Path) -> Result<Vec<ImgEntry>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(img)?;
    let mut hdr = [0u8; 8];
    f.read_exact(&mut hdr)?;
    let num = u32::from_le_bytes(hdr[4..8].try_into()?) as usize;

    let mut entries = Vec::new();
    for _ in 0..num.min(100_000) {
        let mut rec = [0u8; 32];
        if f.read_exact(&mut rec).is_err() {
            break;
        }
        let offset = u32::from_le_bytes(rec[0..4].try_into().unwrap_or([0; 4]));
        let size = u32::from_le_bytes(rec[4..8].try_into().unwrap_or([0; 4]));
        let nb = &rec[8..32];
        let e = nb.iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&nb[..e]).to_string();
        if !name.is_empty() {
            entries.push(ImgEntry { name, offset, size });
        }
    }
    Ok(entries)
}

fn extract_by_entry(img: &std::path::Path, entry: &ImgEntry) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    const CAP: u64 = 32 * 1024 * 1024;
    let mut f = std::fs::File::open(img)?;

    // Пробуем все возможные трактовки offset/size
    let variants = [
        (entry.offset as u64 * 2048, entry.size as u64), // VER2: offset sectors, size bytes
        (entry.offset as u64, entry.size as u64),        // VER3: оба в bytes
        (entry.offset as u64 * 2048, entry.size as u64 * 2048), // VER1: оба в sectors
    ];

    for (i, (off, len)) in variants.iter().enumerate() {
        let len = (*len).min(CAP) as usize;
        if len == 0 {
            continue;
        }

        if f.seek(SeekFrom::Start(*off)).is_err() {
            continue;
        }
        let mut buf = vec![0u8; len];
        let n = f.read(&mut buf).unwrap_or(0);
        buf.truncate(n);

        // Проверяем, начинается ли с RW chunk ID 0x16 (TXD)
        if n >= 12 {
            let id = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            eprintln!(
                "[txd] variant {}: off={}, len={}, read={}, id={:#x}",
                i, off, len, n, id
            );
            if id == 0x16 {
                eprintln!("[txd] ✓ variant {} OK", i);
                return Ok(buf);
            }
        }
    }

    Err(anyhow!("Не удалось извлечь данные для {}", entry.name))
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
