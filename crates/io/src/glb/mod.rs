//! GLB/glTF. See the crate documentation for the structure of the result.

mod anim;
mod material;
mod mesh;
mod scene;

use crate::{Loaded, Warnings, folder, inside, key_path, read};
use gltf::accessor::{DataType, sparse::IndexType};
use gltf::{Accessor, Document, buffer};
use panggung_core::glam::{Affine3A, Mat4, Quat, Vec3, Vec4};
use panggung_core::{Assets, Dom, Error, Result};
use std::path::{Path, PathBuf};

/// Limit on the number of elements in one accessor and on the number of vertices in the whole
/// result.
const MAX_COUNT: usize = 20_000_000;

const KNOWN_EXTENSIONS: [&str; 3] = [
    "KHR_materials_emissive_strength",
    "KHR_materials_unlit",
    "KHR_texture_transform",
];

pub fn load(path: &Path, dom: &mut Dom, assets: &mut Assets) -> Result<Loaded> {
    let at = |e: Error| Error::new(format!("{}: {e}", path.display()));
    let source = Source::open(path).map_err(at)?;
    let mut warn = Warnings::default();
    // Lights have their own warning, and quantized accessors are in fact supported.
    let quiet = ["KHR_lights_punctual", "KHR_mesh_quantization"];
    let ignored: Vec<&str> = source
        .doc
        .extensions_used()
        .filter(|e| !KNOWN_EXTENSIONS.contains(e) && !quiet.contains(e))
        .collect();
    if !ignored.is_empty() {
        warn.once("extensions", || {
            format!(
                "Unsupported glTF extensions are ignored: {}",
                ignored.join(", ")
            )
        });
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let model = dom.create("Model");
    scene::rename(dom, model, &name);
    if let Err(e) = scene::build(&source, model, dom, assets, &mut warn) {
        dom.destroy(model);
        return Err(at(e));
    }
    Ok(Loaded {
        roots: vec![model],
        warnings: warn.list,
    })
}

pub struct Source {
    pub doc: Document,
    buffers: Vec<Vec<u8>>,
    folder: PathBuf,
    /// Asset key prefix, `glb:<path>`.
    pub key: String,
    /// Studs per meter.
    pub scale: f32,
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        let broken = |e: gltf::Error| Error::new(format!("not a valid glTF 2.0 file ({e})"));
        let file = gltf::Gltf::from_slice_without_validation(&read(path)?).map_err(broken)?;
        let mut json = file.document.into_json();
        // Quantized accessors are read directly by `Source::read`.
        json.extensions_required
            .retain(|e| e != "KHR_mesh_quantization");
        if let Some(e) = json
            .extensions_required
            .iter()
            .find(|e| !KNOWN_EXTENSIONS.contains(&e.as_str()))
        {
            return Err(Error::new(format!(
                "this file requires the extension {e}, which is not supported yet. Export it again without mesh compression (Draco/meshopt) and with png or jpg textures"
            )));
        }
        let doc = Document::from_json(json).map_err(broken)?;
        let mut source = Self {
            doc,
            buffers: vec![],
            folder: folder(path).into(),
            key: format!("glb:{}", key_path(path)),
            scale: 1.0,
        };
        let mut blob = file.blob;
        let mut buffers = vec![];
        for b in source.doc.buffers() {
            let data = match b.source() {
                buffer::Source::Bin => blob
                    .take()
                    .ok_or_else(|| Error::new("the binary data chunk (BIN) is missing"))?,
                buffer::Source::Uri(uri) => source.fetch(uri)?,
            };
            if data.len() < b.length() {
                return Err(Error::new(format!(
                    "buffer {} is truncated: {} of {} bytes",
                    b.index(),
                    data.len(),
                    b.length()
                )));
            }
            buffers.push(data);
        }
        source.buffers = buffers;
        let json = source.doc.as_json();
        let scene = source.scene().map(|s| s.extras().clone());
        for extras in [json.asset.extras.clone(), scene.flatten()] {
            let value = attributes(&extras).find_map(|(k, v)| (k == "StudsPerMeter").then_some(v));
            if let Some(v) = value {
                source.scale = v
                    .as_f64()
                    .map(|v| v as f32)
                    .filter(|v| (1e-4..=1e4).contains(v))
                    .ok_or_else(|| {
                        Error::new("StudsPerMeter must be a number between 0.0001 and 10000")
                    })?;
            }
        }
        Ok(source)
    }

    pub fn scene(&self) -> Option<gltf::Scene<'_>> {
        self.doc
            .default_scene()
            .or_else(|| self.doc.scenes().next())
    }

    /// The content of a URI: embedded data or a file in the same folder.
    pub fn fetch(&self, uri: &str) -> Result<Vec<u8>> {
        if let Some(data) = uri.strip_prefix("data:") {
            return data
                .split_once(";base64,")
                .and_then(|(_, text)| base64::decode(text).ok())
                .ok_or_else(|| Error::new("the data URI is corrupt or not base64"));
        }
        let name = urlencoding::decode(uri)
            .map_err(|_| Error::new(format!("The path \"{uri}\" is not UTF-8 text")))?;
        read(&inside(&self.folder, &name)?)
    }

    pub fn view(&self, view: &buffer::View) -> Result<&[u8]> {
        let end = view.offset().checked_add(view.length());
        self.buffers
            .get(view.buffer().index())
            .and_then(|b| b.get(view.offset()..end?))
            .ok_or_else(|| {
                Error::new(format!(
                    "bufferView {} leaves the buffer bounds",
                    view.index()
                ))
            })
    }

    /// All accessor components in order; `dims` = the valid numbers of components per element.
    pub fn read(&self, a: &Accessor, dims: &[usize]) -> Result<Vec<f32>> {
        self.decode(a, dims, |v| v as f32)
    }

    pub fn indices(&self, a: &Accessor) -> Result<Vec<u32>> {
        self.decode(a, &[1], |v| v as u32)
    }

    fn decode<T: Clone>(
        &self,
        a: &Accessor,
        dims: &[usize],
        make: impl Fn(f64) -> T,
    ) -> Result<Vec<T>> {
        let broken = |why: &str| Error::new(format!("accessor {} {why}", a.index()));
        let width = a.dimensions().multiplicity();
        if !dims.contains(&width) {
            return Err(broken("uses the wrong number of components"));
        }
        if a.count() > MAX_COUNT {
            return Err(broken("is too large"));
        }
        let (ty, one) = (a.data_type(), a.data_type().size());
        let size = width * one;
        let value = |b: &[u8]| make(component(b, ty, a.normalized()));
        let outside = || broken("leaves the buffer bounds");
        let slice = |view: &buffer::View, offset: usize, stride: usize, size: usize, n: usize| {
            let at = offset.checked_add(stride.checked_mul(n)?)?;
            self.view(view).ok()?.get(at..at.checked_add(size)?)
        };
        let mut out;
        if let Some(view) = a.view() {
            let stride = view.stride().unwrap_or(size);
            out = Vec::with_capacity(a.count().min(view.length()) * width);
            for i in 0..a.count() {
                let item = slice(&view, a.offset(), stride, size, i).ok_or_else(outside)?;
                out.extend(item.chunks_exact(one).map(value));
            }
        } else {
            out = vec![make(0.0); a.count() * width];
        }
        if let Some(sparse) = a.sparse() {
            let (at, values) = (sparse.indices(), sparse.values());
            let (index_type, wide) = match at.index_type() {
                IndexType::U8 => (DataType::U8, 1),
                IndexType::U16 => (DataType::U16, 2),
                IndexType::U32 => (DataType::U32, 4),
            };
            for i in 0..sparse.count() {
                let index = slice(&at.view(), at.offset(), wide, wide, i).ok_or_else(outside)?;
                let index = component(index, index_type, false) as usize;
                let item = slice(&values.view(), values.offset(), size, size, i);
                let item = item.ok_or_else(outside)?;
                let target = out.get_mut(index * width..(index + 1) * width);
                let target = target.ok_or_else(outside)?;
                for (t, b) in target.iter_mut().zip(item.chunks_exact(one)) {
                    *t = value(b);
                }
            }
        }
        Ok(out)
    }

    // glTF space -> scene space: turn 180 degrees around Y, then multiply by the unit.

    pub fn point(&self, p: Vec3) -> Vec3 {
        direction(p) * self.scale
    }

    /// The same transform expressed in scene space.
    pub fn matrix(&self, m: &Mat4) -> Result<Affine3A> {
        let turn = Affine3A::from_scale(Vec3::new(-self.scale, self.scale, -self.scale));
        let m = turn * Affine3A::from_mat4(*m) * turn.inverse();
        if m.is_finite() {
            Ok(m)
        } else {
            Err(Error::new("a matrix contains invalid numbers"))
        }
    }
}

pub fn direction(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, -v.z)
}

pub fn rotation(v: Vec4) -> Quat {
    Quat::from_vec4(Vec4::new(-v.x, v.y, -v.z, v.w).normalize_or(Vec4::W))
}

fn component(b: &[u8], ty: DataType, normalized: bool) -> f64 {
    let (value, full) = match ty {
        DataType::I8 => (f64::from(b[0] as i8), 127.0),
        DataType::U8 => (f64::from(b[0]), 255.0),
        DataType::I16 => (f64::from(i16::from_le_bytes([b[0], b[1]])), 32767.0),
        DataType::U16 => (f64::from(u16::from_le_bytes([b[0], b[1]])), 65535.0),
        DataType::U32 => {
            let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            (f64::from(v), f64::from(u32::MAX))
        }
        DataType::F32 => {
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return f64::from(v);
        }
    };
    if normalized {
        (value / full).max(-1.0)
    } else {
        value
    }
}

/// `extras` as a JSON object, for example Custom Properties from Blender.
pub fn attributes(
    extras: &gltf::json::Extras,
) -> impl Iterator<Item = (String, serde_json::Value)> + use<> {
    let map: serde_json::Map<String, serde_json::Value> = extras
        .as_ref()
        .and_then(|e| serde_json::from_str(e.get()).ok())
        .unwrap_or_default();
    map.into_iter()
}
