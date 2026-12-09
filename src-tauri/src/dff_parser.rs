//! Minimal RenderWare DFF geometry extractor (positions, indices, optional UV).
use serde::Serialize;

const ID_STRUCT: u32 = 0x01;
#[allow(dead_code)]
const ID_STRING: u32 = 0x02;
const ID_EXTENSION: u32 = 0x03;
#[allow(dead_code)]
const ID_CAMERA: u32 = 0x05;
#[allow(dead_code)]
const ID_TEXTURE: u32 = 0x06;
#[allow(dead_code)]
const ID_MATERIAL: u32 = 0x07;
const ID_MATLIST: u32 = 0x08;
const ID_ATOMIC: u32 = 0x14;
const ID_GEOMETRY: u32 = 0x0F;
const ID_CLUMP: u32 = 0x10;
#[allow(dead_code)]
const ID_LIGHT: u32 = 0x12;
const ID_FRAMELIST: u32 = 0x0E;
const ID_GEOMETRYLIST: u32 = 0x1A;
#[allow(dead_code)]
const ID_BINMESH: u32 = 0x50E;

#[derive(Debug, Clone, Serialize)]
pub struct DffMesh {
    pub name: String,
    pub positions: Vec<f32>, // xyz xyz ...
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>, // uv uv ...
    pub indices: Vec<u32>,
}

/// Модель = геометрия + имена текстур из материалов (для поиска в TXD)
#[derive(Debug, Clone, Serialize)]
pub struct DffModel {
    pub mesh: DffMesh,
    pub texture_names: Vec<String>,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    fn u32(&mut self) -> Option<u32> {
        if self.remaining() < 4 {
            return None;
        }
        let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().ok()?);
        self.pos += 4;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        if self.remaining() < 2 {
            return None;
        }
        let v = u16::from_le_bytes(self.data[self.pos..self.pos + 2].try_into().ok()?);
        self.pos += 2;
        Some(v)
    }
    fn f32(&mut self) -> Option<f32> {
        if self.remaining() < 4 {
            return None;
        }
        let v = f32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().ok()?);
        self.pos += 4;
        Some(v)
    }
    fn skip(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.data.len());
    }
    #[allow(dead_code)]
    fn slice(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.remaining() < n {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn chunk_header(&mut self) -> Option<(u32, u32, u32)> {
        let id = self.u32()?;
        let size = self.u32()?;
        let version = self.u32()?;
        Some((id, size, version))
    }
}

fn parse_geometry_body(data: &[u8]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>, Vec<u32>)> {
    let mut r = Reader::new(data);
    // Geometry struct often starts with flags, numTris, numVerts, numMorphTargets
    let flags = r.u32()?;
    let num_tris = r.u32()? as usize;
    let num_verts = r.u32()? as usize;
    let _num_morph = r.u32()?;

    if num_verts == 0 || num_verts > 200_000 || num_tris > 400_000 {
        return None;
    }

    let mut positions = Vec::with_capacity(num_verts * 3);
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    // Skip optional sphere / unknown depending on version — try heuristic
    // Many SA DFFs: after header come triangles (uint32 each: 2 idx + 2 idx + 2 idx + 2 flags) then colors then UV then verts

    // SA typical layout after struct header inside geometry:
    // - if not native: color (optional), UV, verts, then morph
    // We'll scan child chunks outside; here parse STRUCT payload carefully.

    // For RW 3.6 (SA): after 16-byte header in struct:
    // triangles: num_tris * 8 bytes (3xu16 indices + u16 flags)
    // if prelit: num_verts * 4
    // tex coords sets...

    let has_verts = true;

    // RW 3.6 (GTA SA) flags:
    // bit 0: normals present
    // bit 1: prelit colors present
    // bit 2: texturing (UVs)
    // bits 16-23: number of UV sets
    let has_normals = (flags & 0x01) != 0;
    let has_prelit = (flags & 0x02) != 0;
    let has_tex = (flags & 0x04) != 0;
    let tex_sets = ((flags >> 16) & 0xFF) as usize;

    let has_prelit = (flags & 0x08) != 0;
    let tex_sets = ((flags >> 16) & 0xFF) as usize;
    let has_tex = tex_sets > 0 || (flags & 0x04) != 0;

    // triangles
    for _ in 0..num_tris {
        let a = r.u16()? as u32;
        let b = r.u16()? as u32;
        let c = r.u16()? as u32;
        let _flags = r.u16()?;
        indices.push(a);
        indices.push(b);
        indices.push(c);
    }

    if has_prelit {
        r.skip(num_verts * 4);
    }

    if has_tex || tex_sets > 0 {
        let sets = if tex_sets > 0 { tex_sets } else { 1 };
        for s in 0..sets {
            for _ in 0..num_verts {
                let u = r.f32()?;
                let v = r.f32()?;
                if s == 0 {
                    uvs.push(u);
                    uvs.push(v);
                }
            }
        }
    }

    // vertices
    if has_verts {
        for _ in 0..num_verts {
            positions.push(r.f32()?);
            positions.push(r.f32()?);
            positions.push(r.f32()?);
        }
    }

    // normals optional after verts
    if has_normals && r.remaining() >= num_verts * 12 {
        for _ in 0..num_verts {
            normals.push(r.f32()?);
            normals.push(r.f32()?);
            normals.push(r.f32()?);
        }
    }

    if positions.len() < 9 || indices.is_empty() {
        return None;
    }
    Some((positions, normals, uvs, indices))
}

fn walk(data: &[u8], depth: usize, out: &mut Vec<DffMesh>, name: &str) {
    if depth > 24 {
        return;
    }
    let mut r = Reader::new(data);
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let payload_len = size as usize;
        if r.remaining() < payload_len {
            break;
        }
        let payload = &r.data[r.pos..r.pos + payload_len];
        r.pos += payload_len;

        match id {
            ID_CLUMP | ID_GEOMETRYLIST | ID_ATOMIC | ID_FRAMELIST | ID_MATLIST | ID_EXTENSION => {
                walk(payload, depth + 1, out, name);
            }
            ID_GEOMETRY => {
                // geometry contains STRUCT + material list + morph etc.
                let mut gr = Reader::new(payload);
                while gr.remaining() >= 12 {
                    let Some((cid, csize, _)) = gr.chunk_header() else {
                        break;
                    };
                    let plen = csize as usize;
                    if gr.remaining() < plen {
                        break;
                    }
                    let chunk = &gr.data[gr.pos..gr.pos + plen];
                    gr.pos += plen;
                    if cid == ID_STRUCT {
                        if let Some((pos, norm, uv, idx)) = parse_geometry_body(chunk) {
                            out.push(DffMesh {
                                name: name.to_string(),
                                positions: pos,
                                normals: norm,
                                uvs: uv,
                                indices: idx,
                            });
                        }
                    } else if cid == ID_EXTENSION || cid == ID_MATLIST {
                        walk(chunk, depth + 1, out, name);
                    }
                }
            }
            _ => {}
        }
        if start == r.pos {
            break;
        }
    }
}

/// Рекурсивно собираем имена текстур: чанк 0x06 (Texture) → Extension 0x03 → String 0x02
fn collect_texture_names(data: &[u8], out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }
    let mut r = Reader::new(data);
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let plen = size as usize;
        if r.remaining() < plen {
            break;
        }
        let payload = &r.data[r.pos..r.pos + plen];
        r.pos += plen;
        if id == ID_TEXTURE {
            // Texture STRUCT = 16 байт, затем Extension с именем
            let mut tr = Reader::new(payload);
            if tr.remaining() >= 16 {
                tr.skip(16);
            }
            collect_names_from_extension(&mut tr, out, depth + 1);
        } else if id == ID_MATLIST
            || id == ID_EXTENSION
            || id == ID_CLUMP
            || id == ID_GEOMETRYLIST
            || id == ID_ATOMIC
            || id == ID_GEOMETRY
        {
            collect_texture_names(payload, out, depth + 1);
        }
        if start == r.pos {
            break;
        }
    }
}

/// В Extension ищем чанки 0x02 (String) — это имена текстур/материалов
fn collect_names_from_extension(r: &mut Reader, out: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    while r.remaining() >= 12 {
        let start = r.pos;
        let Some((id, size, _ver)) = r.chunk_header() else {
            break;
        };
        let plen = size as usize;
        if r.remaining() < plen {
            break;
        }
        let payload = &r.data[r.pos..r.pos + plen];
        r.pos += plen;
        if id == ID_STRING {
            // RW string: u32 len + bytes
            if payload.len() >= 4 {
                let len = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                if len > 0 && len < 64 && payload.len() >= 4 + len {
                    let s = String::from_utf8_lossy(&payload[4..4 + len])
                        .trim()
                        .to_string();
                    if !s.is_empty() {
                        out.push(s);
                    }
                }
            }
        } else if id == ID_EXTENSION {
            let mut sub = Reader::new(payload);
            collect_names_from_extension(&mut sub, out, depth + 1);
        }
        if start == r.pos {
            break;
        }
    }
}

pub fn parse_dff_model(data: &[u8], name: &str) -> Result<DffModel, String> {
    let mut meshes = vec![];
    walk(data, 0, &mut meshes, name);
    meshes.sort_by_key(|m| std::cmp::Reverse(m.indices.len()));
    let mesh = meshes
        .into_iter()
        .next()
        .ok_or_else(|| format!("No geometry in DFF: {name}"))?;
    let mut texture_names = vec![];
    collect_texture_names(data, &mut texture_names, 0);
    // дедупликация
    let mut seen = std::collections::HashSet::new();
    texture_names.retain(|t| seen.insert(t.to_lowercase()));
    Ok(DffModel {
        mesh,
        texture_names,
    })
}

/// Старый API для совместимости (используется командой load_gta_dff_mesh)
pub fn parse_dff(data: &[u8], name: &str) -> Result<DffMesh, String> {
    Ok(parse_dff_model(data, name)?.mesh)
}

/// Read DFF bytes from IMG by entry name (e.g. "aircon.dff")
pub fn extract_from_img(img_path: &std::path::Path, entry_name: &str) -> Result<Vec<u8>, String> {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    let mut f = File::open(img_path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).map_err(|e| e.to_string())?;
    let mut num_buf = [0u8; 4];
    f.read_exact(&mut num_buf).map_err(|e| e.to_string())?;
    let num = u32::from_le_bytes(num_buf) as usize;
    let target = entry_name.to_lowercase();
    let target_dff = if target.ends_with(".dff") {
        target.clone()
    } else {
        format!("{target}.dff")
    };

    for _ in 0..num {
        let mut rec = [0u8; 32];
        f.read_exact(&mut rec).map_err(|e| e.to_string())?;
        let offset = u32::from_le_bytes(rec[0..4].try_into().unwrap());
        let size = u32::from_le_bytes(rec[4..8].try_into().unwrap());
        // size is in sectors of 2048 for some IMG versions; SA VER2 uses bytes in streamingSize
        // Common: size field is size in bytes rounded — try both
        let name_bytes = &rec[8..32];
        let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(24);
        let name = String::from_utf8_lossy(&name_bytes[..end]).to_lowercase();
        if name == target_dff || name == target {
            // offset is in sectors * 2048 for VER2
            let byte_offset = offset as u64 * 2048;
            // VER2: size is in 2048-byte sectors
            let mut sz = (size as usize) * 2048;
            if sz == 0 {
                sz = 64 * 2048;
            }
            sz = sz.min(16 * 1024 * 1024);
            f.seek(SeekFrom::Start(byte_offset))
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; sz.min(32 * 1024 * 1024)];
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            buf.truncate(n);
            // trim trailing zeros loosely by finding end of last RW chunk if possible
            return Ok(buf);
        }
    }
    Err(format!("Entry not found in IMG: {entry_name}"))
}

/// Загрузка модели (геометрия + имена текстур) из loose-файла или IMG
pub fn load_dff_model(gta_root: &std::path::Path, model_name: &str) -> Result<DffModel, String> {
    let models = gta_root.join("models");
    let clean = model_name.trim_end_matches(".dff").to_string();
    let loose = models.join(format!("{}.dff", clean));
    if loose.exists() {
        let data = std::fs::read(&loose).map_err(|e| e.to_string())?;
        return parse_dff_model(&data, model_name);
    }
    let mut imgs = vec![
        models.join("gta3.img"),
        models.join("gta_int.img"),
        models.join("player.img"),
    ];
    if let Ok(rd) = std::fs::read_dir(&models) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("img"))
                == Some(true)
            {
                imgs.push(p);
            }
        }
    }
    let mut last_err = String::from("no img");
    for img in imgs {
        if !img.exists() {
            continue;
        }
        match extract_from_img(&img, model_name) {
            Ok(data) => match parse_dff_model(&data, model_name) {
                Ok(m) => return Ok(m),
                Err(e) => last_err = e,
            },
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Старая сигнатура — только геометрия
pub fn load_dff_mesh(gta_root: &std::path::Path, model_name: &str) -> Result<DffMesh, String> {
    Ok(load_dff_model(gta_root, model_name)?.mesh)
}
