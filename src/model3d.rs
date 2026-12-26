//! 3D models: glTF (.glb, and .gltf with its data inside), OBJ and STL, read into one triangle
//! mesh, with a software renderer for grid thumbnails. Quick Look draws the same mesh live on
//! the GPU (`ui::viewer3d`).

use std::path::Path;

/// The file types Kept reads as 3D models.
pub const EXTS: [&str; 4] = ["glb", "gltf", "obj", "stl"];

pub fn is_model(ext: &str) -> bool {
    EXTS.contains(&ext)
}

/// One vertex as the GPU takes it: position, normal, texture coordinate and an sRGB colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// A run of triangles sharing one material.
#[derive(Clone, Debug)]
pub struct Part {
    /// The first index and how many, in `Mesh::indices`.
    pub first: u32,
    pub count: u32,
    /// The base-colour texture, in `Mesh::textures`.
    pub texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
}

/// An RGBA picture, sRGB-encoded.
#[derive(Clone, Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    pub textures: Vec<Texture>,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// What the file holds, for the inspector.
    pub info: Info,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub vertices: usize,
    pub triangles: usize,
    pub meshes: usize,
    pub materials: usize,
    pub textures: usize,
    pub animations: usize,
}

impl Mesh {
    /// The middle of the bounding box.
    pub fn center(&self) -> [f32; 3] {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5, (self.min[2] + self.max[2]) * 0.5]
    }
    /// Half the bounding box's diagonal: a sphere around the centre holds the whole model.
    pub fn radius(&self) -> f32 {
        let d = [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]];
        (0.5 * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()).max(1e-6)
    }

    fn finish(mut self) -> Result<Mesh, String> {
        if self.indices.len() < 3 || self.vertices.is_empty() {
            return Err("There's no geometry in this file.".into());
        }
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for v in &self.vertices {
            for k in 0..3 {
                if v.pos[k].is_finite() {
                    min[k] = min[k].min(v.pos[k]);
                    max[k] = max[k].max(v.pos[k]);
                }
            }
        }
        if min[0] > max[0] {
            return Err("There's no geometry in this file.".into());
        }
        self.min = min;
        self.max = max;
        self.info.triangles = self.indices.len() / 3;
        if self.info.vertices == 0 {
            self.info.vertices = self.vertices.len();
        }
        self.info.textures = self.textures.len();
        Ok(self)
    }
}

/// Reads the model in `path`, whose type is `ext`.
pub fn load(path: &Path, ext: &str) -> Result<Mesh, String> {
    let mesh = match ext {
        "glb" | "gltf" => load_gltf(path)?,
        "obj" => load_obj(path)?,
        "stl" => load_stl(path)?,
        _ => return Err("Kept can't read this kind of 3D file yet.".into()),
    };
    mesh.finish()
}

// ---------- glTF ----------

type M4 = [[f32; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [[0.0; 4]; 4];
    for (c, col) in r.iter_mut().enumerate() {
        for (row, v) in col.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}
fn apply(m: &M4, p: [f32; 3], w: f32) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0] * w,
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1] * w,
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2] * w,
    ]
}
/// The matrix normals go through: the inverse transpose of the upper 3×3.
fn normal_matrix(m: &M4) -> [[f32; 3]; 3] {
    let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    // Cofactors of a column-major 3×3 are the inverse transpose up to the determinant's scale,
    // which normalising takes away (its sign flips mirrored nodes' normals back).
    let c0 = cross(a[1], a[2]);
    let c1 = cross(a[2], a[0]);
    let c2 = cross(a[0], a[1]);
    let det = dot(a[0], c0);
    let s = if det < 0.0 { -1.0 } else { 1.0 };
    [[c0[0] * s, c0[1] * s, c0[2] * s], [c1[0] * s, c1[1] * s, c1[2] * s], [c2[0] * s, c2[1] * s, c2[2] * s]]
}
fn apply3(m: &[[f32; 3]; 3], n: [f32; 3]) -> [f32; 3] {
    normalize([
        m[0][0] * n[0] + m[1][0] * n[1] + m[2][0] * n[2],
        m[0][1] * n[0] + m[1][1] * n[1] + m[2][1] * n[2],
        m[0][2] * n[0] + m[1][2] * n[1] + m[2][2] * n[2],
    ])
}

fn load_gltf(path: &Path) -> Result<Mesh, String> {
    let (doc, buffers, images) = gltf::import(path).map_err(|e| match e {
        gltf::Error::Io(_) | gltf::Error::UnsupportedScheme | gltf::Error::ExternalReferenceInSliceImport => {
            "This glTF uses files that weren't saved with it. Save it as a .glb to keep everything in one file.".to_string()
        }
        other => format!("Couldn't read this glTF: {other}"),
    })?;
    let mut mesh = Mesh::default();
    // Textures as RGBA, by glTF image index; only the ones a material uses are kept.
    let mut tex_of: Vec<Option<usize>> = vec![None; images.len()];
    let mut seen_meshes = std::collections::HashSet::new();
    let mut seen_materials = std::collections::HashSet::new();

    let identity: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mut stack: Vec<(gltf::Node, M4)> = Vec::new();
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        stack.extend(scene.nodes().map(|n| (n, identity)));
    } else {
        // No scene: every node that is no one's child, as it stands.
        let children: std::collections::HashSet<usize> = doc.nodes().flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>()).collect();
        stack.extend(doc.nodes().filter(|n| !children.contains(&n.index())).map(|n| (n, identity)));
    }
    let mut guard = 0usize;
    while let Some((node, parent)) = stack.pop() {
        guard += 1;
        if guard > 1_000_000 {
            break; // a cycle in a broken file
        }
        let world = mul(&parent, &node.transform().matrix());
        for c in node.children() {
            stack.push((c, world));
        }
        let Some(m) = node.mesh() else { continue };
        seen_meshes.insert(m.index());
        let nm = normal_matrix(&world);
        for prim in m.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = positions.map(|p| apply(&world, p, 1.0)).collect();
            let n = positions.len();
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|it| it.map(|v| apply3(&nm, v)).collect());
            let material = prim.material();
            if let Some(i) = material.index() {
                seen_materials.insert(i);
            }
            let pbr = material.pbr_metallic_roughness();
            let base = pbr.base_color_factor();
            let tex_info = pbr.base_color_texture();
            let uv_set = tex_info.as_ref().map_or(0, |t| t.tex_coord());
            let uvs: Option<Vec<[f32; 2]>> = reader.read_tex_coords(uv_set).map(|t| t.into_f32().collect());
            let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
            let texture = tex_info.and_then(|t| {
                let i = t.texture().source().index();
                if tex_of.get(i).copied().flatten().is_none() {
                    let tex = images.get(i).and_then(rgba_of)?;
                    mesh.textures.push(tex);
                    tex_of[i] = Some(mesh.textures.len() - 1);
                }
                tex_of[i]
            });
            let mut idx: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..n as u32).collect(),
            };
            idx.retain(|&i| (i as usize) < n);
            idx.truncate(idx.len() / 3 * 3);
            if idx.is_empty() {
                continue;
            }
            let normals = normals.filter(|v| v.len() == n).unwrap_or_else(|| smooth_normals(&positions, &idx));
            let start = mesh.vertices.len() as u32;
            let enc = |c: f32| (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
            for i in 0..n {
                let vc = colors.as_ref().and_then(|c| c.get(i)).copied().unwrap_or([1.0; 4]);
                let c = [base[0] * vc[0], base[1] * vc[1], base[2] * vc[2], base[3] * vc[3]];
                mesh.vertices.push(Vertex {
                    pos: positions[i],
                    nrm: normals[i],
                    uv: uvs.as_ref().and_then(|u| u.get(i)).copied().unwrap_or([0.0; 2]),
                    color: [enc(c[0]), enc(c[1]), enc(c[2]), (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8],
                });
            }
            // A mirrored node turns its triangles inside out: wind them back.
            let flip = det3(&world) < 0.0;
            let first = mesh.indices.len() as u32;
            for t in idx.chunks_exact(3) {
                let (a, b, c) = if flip { (t[0], t[2], t[1]) } else { (t[0], t[1], t[2]) };
                mesh.indices.extend([start + a, start + b, start + c]);
            }
            mesh.parts.push(Part {
                first,
                count: mesh.indices.len() as u32 - first,
                texture,
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
            });
        }
    }
    mesh.info.meshes = seen_meshes.len();
    mesh.info.materials = seen_materials.len();
    mesh.info.animations = doc.animations().count();
    Ok(mesh)
}

fn det3(m: &M4) -> f32 {
    dot([m[0][0], m[0][1], m[0][2]], cross([m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]))
}

fn rgba_of(img: &gltf::image::Data) -> Option<Texture> {
    use gltf::image::Format as F;
    let (w, h) = (img.width, img.height);
    let px = &img.pixels;
    let n = (w as usize) * (h as usize);
    let mut out = Vec::with_capacity(n * 4);
    match img.format {
        F::R8G8B8A8 => out.extend_from_slice(px.get(..n * 4)?),
        F::R8G8B8 => {
            for p in px.get(..n * 3)?.chunks_exact(3) {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        F::R8G8 => {
            for p in px.get(..n * 2)?.chunks_exact(2) {
                out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        F::R8 => {
            for &p in px.get(..n)? {
                out.extend_from_slice(&[p, p, p, 255]);
            }
        }
        F::R16G16B16A16 => {
            for p in px.get(..n * 8)?.chunks_exact(8) {
                out.extend_from_slice(&[p[1], p[3], p[5], p[7]]);
            }
        }
        F::R16G16B16 => {
            for p in px.get(..n * 6)?.chunks_exact(6) {
                out.extend_from_slice(&[p[1], p[3], p[5], 255]);
            }
        }
        _ => return None,
    }
    // The GPU takes textures up to 8192 on a side; anything bigger shrinks.
    if w > 4096 || h > 4096 {
        let img = image::RgbaImage::from_raw(w, h, out)?;
        let small = image::imageops::thumbnail(&img, w.min(4096), h.min(4096));
        let (w, h) = small.dimensions();
        return Some(Texture { width: w, height: h, rgba: small.into_raw() });
    }
    Some(Texture { width: w, height: h, rgba: out })
}

// ---------- OBJ ----------

fn load_obj(path: &Path) -> Result<Mesh, String> {
    let opts = tobj::LoadOptions { single_index: true, triangulate: true, ignore_points: true, ignore_lines: true };
    let (models, materials) = tobj::load_obj(path, &opts).map_err(|e| format!("Couldn't read this OBJ: {e}"))?;
    let materials = materials.unwrap_or_default();
    let mut mesh = Mesh::default();
    mesh.info.meshes = models.len();
    mesh.info.materials = materials.len();
    for m in models {
        let g = &m.mesh;
        let n = g.positions.len() / 3;
        if n == 0 || g.indices.len() < 3 {
            continue;
        }
        let positions: Vec<[f32; 3]> = g.positions.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
        let mut idx = g.indices.clone();
        idx.retain(|&i| (i as usize) < n);
        idx.truncate(idx.len() / 3 * 3);
        let normals: Vec<[f32; 3]> = if g.normals.len() == n * 3 {
            g.normals.chunks_exact(3).map(|v| normalize([v[0], v[1], v[2]])).collect()
        } else {
            smooth_normals(&positions, &idx)
        };
        let diffuse = g.material_id.and_then(|i| materials.get(i)).and_then(|m| m.diffuse).unwrap_or([0.8, 0.8, 0.8]);
        let colors = (g.vertex_color.len() == n * 3).then_some(&g.vertex_color);
        let start = mesh.vertices.len() as u32;
        for i in 0..n {
            let vc = colors.map_or([1.0; 3], |c| [c[i * 3], c[i * 3 + 1], c[i * 3 + 2]]);
            let c = [diffuse[0] * vc[0], diffuse[1] * vc[1], diffuse[2] * vc[2]];
            let enc = |c: f32| (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
            mesh.vertices.push(Vertex {
                pos: positions[i],
                nrm: normals[i],
                uv: if g.texcoords.len() == n * 2 { [g.texcoords[i * 2], 1.0 - g.texcoords[i * 2 + 1]] } else { [0.0; 2] },
                color: [enc(c[0]), enc(c[1]), enc(c[2]), 255],
            });
        }
        let first = mesh.indices.len() as u32;
        mesh.indices.extend(idx.iter().map(|i| start + i));
        mesh.parts.push(Part { first, count: mesh.indices.len() as u32 - first, texture: None, metallic: 0.0, roughness: 0.6 });
    }
    Ok(mesh)
}

// ---------- STL ----------

fn load_stl(path: &Path) -> Result<Mesh, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let stl = stl_io::read_stl(&mut f).map_err(|e| format!("Couldn't read this STL: {e}"))?;
    let mut mesh = Mesh::default();
    mesh.info.meshes = 1;
    mesh.info.vertices = stl.vertices.len();
    // STL files are Z-up (3D printing and CAD); turned to Y-up like everything else.
    let up = |v: [f32; 3]| [v[0], v[2], -v[1]];
    let grey = [204, 204, 204, 255];
    mesh.vertices.reserve(stl.faces.len() * 3);
    for face in &stl.faces {
        let p: Vec<[f32; 3]> = face.vertices.iter().filter_map(|&i| stl.vertices.get(i)).map(|v| up([v[0], v[1], v[2]])).collect();
        if p.len() != 3 {
            continue;
        }
        // The stored normal is often missing or wrong; the triangle's own is right.
        let n = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let start = mesh.vertices.len() as u32;
        for q in p {
            mesh.vertices.push(Vertex { pos: q, nrm: n, uv: [0.0; 2], color: grey });
        }
        mesh.indices.extend([start, start + 1, start + 2]);
    }
    mesh.parts.push(Part { first: 0, count: mesh.indices.len() as u32, texture: None, metallic: 0.0, roughness: 0.55 });
    Ok(mesh)
}

// ---------- maths ----------

pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 1e-20 { [a[0] / l, a[1] / l, a[2] / l] } else { [0.0, 1.0, 0.0] }
}

/// Area-weighted vertex normals for a mesh that has none.
fn smooth_normals(p: &[[f32; 3]], idx: &[u32]) -> Vec<[f32; 3]> {
    let mut n = vec![[0.0f32; 3]; p.len()];
    for t in idx.chunks_exact(3) {
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        let f = cross(sub(p[b], p[a]), sub(p[c], p[a]));
        for &i in &[a, b, c] {
            n[i] = [n[i][0] + f[0], n[i][1] + f[1], n[i][2] + f[2]];
        }
    }
    n.into_iter().map(normalize).collect()
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Where the camera looks from: around the model's centre at `yaw` and `pitch` (radians), far
/// enough back that the bounding sphere fills `fill` of the view's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    /// Distance as a multiple of the distance that just fits the model.
    pub zoom: f32,
    /// How far the point looked at sits from the model's centre, in model radii, along the
    /// camera's right and up.
    pub pan: [f32; 2],
}

/// The view vertical field of view.
pub const FOV: f32 = 0.6; // ~34°

impl Default for Camera {
    fn default() -> Camera {
        Camera { yaw: 0.6, pitch: 0.32, zoom: 1.0, pan: [0.0; 2] }
    }
}

impl Camera {
    /// The eye, the point looked at, and the camera's right, up and forward, for a model at
    /// `center` with radius `r`.
    pub fn frame(&self, center: [f32; 3], r: f32) -> ([f32; 3], [f32; 3], [[f32; 3]; 3]) {
        let (cy, sy) = (self.yaw.cos(), self.yaw.sin());
        let (cp, sp) = (self.pitch.cos(), self.pitch.sin());
        // From the target towards the eye.
        let back = [sy * cp, sp, cy * cp];
        let fwd = [-back[0], -back[1], -back[2]];
        let right = normalize(cross(fwd, [0.0, 1.0, 0.0]));
        let up = cross(right, fwd);
        let target = [
            center[0] + (right[0] * self.pan[0] + up[0] * self.pan[1]) * r,
            center[1] + (right[1] * self.pan[0] + up[1] * self.pan[1]) * r,
            center[2] + (right[2] * self.pan[0] + up[2] * self.pan[1]) * r,
        ];
        let fit = r / (FOV * 0.5).sin() * 1.08;
        let d = fit * self.zoom;
        let eye = [target[0] + back[0] * d, target[1] + back[1] * d, target[2] + back[2] * d];
        (eye, target, [right, up, fwd])
    }

    /// Column-major view-projection matrix for a viewport `aspect` wide, with depth 0..1 (near
    /// to far), for a model at `center` with radius `r`.
    pub fn view_proj(&self, center: [f32; 3], r: f32, aspect: f32) -> [[f32; 4]; 4] {
        let (eye, _, [right, up, fwd]) = self.frame(center, r);
        let d = dot(sub(center, eye), fwd);
        let near = (d - r * 1.5).max(r * 0.002).max(d * 0.001);
        let far = d + r * 1.5;
        let f = 1.0 / (FOV * 0.5).tan();
        let view: M4 = [
            [right[0], up[0], -fwd[0], 0.0],
            [right[1], up[1], -fwd[1], 0.0],
            [right[2], up[2], -fwd[2], 0.0],
            [-dot(right, eye), -dot(up, eye), dot(fwd, eye), 1.0],
        ];
        // Right-handed, looking down -z, depth 0 at near and 1 at far.
        let proj: M4 = [
            [f / aspect.max(1e-3), 0.0, 0.0, 0.0],
            [0.0, f, 0.0, 0.0],
            [0.0, 0.0, far / (near - far), -1.0],
            [0.0, 0.0, near * far / (near - far), 0.0],
        ];
        mul(&proj, &view)
    }
}

/// `cam` moved and zoomed so the model, as drawn, is centred and fills most of a view
/// `aspect` wide: a long or flat model isn't lost inside its bounding sphere.
pub fn fit(mesh: &Mesh, mut cam: Camera, aspect: f32) -> Camera {
    let (c, r) = (mesh.center(), mesh.radius());
    let step = (mesh.vertices.len() / 20_000).max(1);
    let tan = (FOV * 0.5).tan();
    let fit = r / (FOV * 0.5).sin() * 1.08;
    for _ in 0..3 {
        let vp = cam.view_proj(c, r, aspect);
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for v in mesh.vertices.iter().step_by(step) {
            let p = v.pos;
            let w = vp[0][3] * p[0] + vp[1][3] * p[1] + vp[2][3] * p[2] + vp[3][3];
            if w <= 1e-6 {
                continue;
            }
            let x = (vp[0][0] * p[0] + vp[1][0] * p[1] + vp[2][0] * p[2] + vp[3][0]) / w;
            let y = (vp[0][1] * p[0] + vp[1][1] * p[1] + vp[2][1] * p[2] + vp[3][1]) / w;
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
        }
        if x0 > x1 {
            break;
        }
        let d = fit * cam.zoom;
        cam.pan[0] += (x0 + x1) * 0.5 * d * tan * aspect / r;
        cam.pan[1] += (y0 + y1) * 0.5 * d * tan / r;
        let ext = ((x1 - x0) * 0.5).max((y1 - y0) * 0.5);
        cam.zoom = (cam.zoom * ext / 0.8).clamp(0.08, 4.0);
    }
    cam
}

// ---------- the software renderer, for thumbnails ----------

/// Renders `mesh` from the default camera into a `size`×`size` picture with a transparent
/// background, smoothed by drawing it at twice the size.
pub fn render(mesh: &Mesh, size: u32, cam: Camera) -> image::RgbaImage {
    let ss = 2u32;
    let (w, h) = (size * ss, size * ss);
    let center = mesh.center();
    let r = mesh.radius();
    let vp = cam.view_proj(center, r, 1.0);
    let (eye, _, _) = cam.frame(center, r);
    let lights = Lights::for_camera(&cam);

    // Every vertex to the screen: x, y in pixels, z depth, and 1/w.
    let screen: Vec<[f32; 4]> = mesh
        .vertices
        .iter()
        .map(|v| {
            let p = v.pos;
            let cx = vp[0][0] * p[0] + vp[1][0] * p[1] + vp[2][0] * p[2] + vp[3][0];
            let cy = vp[0][1] * p[0] + vp[1][1] * p[1] + vp[2][1] * p[2] + vp[3][1];
            let cz = vp[0][2] * p[0] + vp[1][2] * p[1] + vp[2][2] * p[2] + vp[3][2];
            let cw = vp[0][3] * p[0] + vp[1][3] * p[1] + vp[2][3] * p[2] + vp[3][3];
            let iw = if cw.abs() > 1e-12 { 1.0 / cw } else { 0.0 };
            [(cx * iw * 0.5 + 0.5) * w as f32, (0.5 - cy * iw * 0.5) * h as f32, cz * iw, iw]
        })
        .collect();

    let mut depth = vec![f32::INFINITY; (w * h) as usize];
    let mut color = vec![[0.0f32; 4]; (w * h) as usize];
    let tex_lin: Vec<Vec<[f32; 4]>> = mesh.textures.iter().map(linear_texels).collect();
    for part in &mesh.parts {
        let tex = part.texture.and_then(|i| tex_lin.get(i).zip(mesh.textures.get(i)));
        let end = (part.first + part.count) as usize;
        for t in mesh.indices[part.first as usize..end.min(mesh.indices.len())].chunks_exact(3) {
            let ia = [t[0] as usize, t[1] as usize, t[2] as usize];
            let s = [screen[ia[0]], screen[ia[1]], screen[ia[2]]];
            // Behind the camera, or outside the depth range.
            if s.iter().any(|p| p[3] <= 0.0 || p[2] < 0.0 || p[2] > 1.0) {
                continue;
            }
            let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[1][1] - s[0][1]) * (s[2][0] - s[0][0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let x0 = s.iter().map(|p| p[0]).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let x1 = s.iter().map(|p| p[0]).fold(f32::MIN, f32::max).ceil().min(w as f32 - 1.0) as i32;
            let y0 = s.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let y1 = s.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().min(h as f32 - 1.0) as i32;
            if x0 > x1 || y0 > y1 {
                continue;
            }
            let v = [mesh.vertices[ia[0]], mesh.vertices[ia[1]], mesh.vertices[ia[2]]];
            let inv = 1.0 / area;
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                    let mut b = [
                        ((s[1][0] - fx) * (s[2][1] - fy) - (s[1][1] - fy) * (s[2][0] - fx)) * inv,
                        ((s[2][0] - fx) * (s[0][1] - fy) - (s[2][1] - fy) * (s[0][0] - fx)) * inv,
                        0.0,
                    ];
                    b[2] = 1.0 - b[0] - b[1];
                    if b[0] < 0.0 || b[1] < 0.0 || b[2] < 0.0 {
                        continue;
                    }
                    let z = b[0] * s[0][2] + b[1] * s[1][2] + b[2] * s[2][2];
                    let i = (py as u32 * w + px as u32) as usize;
                    if z >= depth[i] {
                        continue;
                    }
                    // Perspective-correct weights.
                    let pw = [b[0] * s[0][3], b[1] * s[1][3], b[2] * s[2][3]];
                    let sum = pw[0] + pw[1] + pw[2];
                    if sum <= 0.0 {
                        continue;
                    }
                    let k = [pw[0] / sum, pw[1] / sum, pw[2] / sum];
                    let lerp3 = |f: &dyn Fn(&Vertex) -> [f32; 3]| {
                        let (a, b2, c) = (f(&v[0]), f(&v[1]), f(&v[2]));
                        [a[0] * k[0] + b2[0] * k[1] + c[0] * k[2], a[1] * k[0] + b2[1] * k[1] + c[1] * k[2], a[2] * k[0] + b2[2] * k[1] + c[2] * k[2]]
                    };
                    let pos = lerp3(&|v| v.pos);
                    let nrm = lerp3(&|v| v.nrm);
                    let mut base = [0.0f32; 4];
                    for (j, vv) in v.iter().enumerate() {
                        for (c, out) in base.iter_mut().enumerate() {
                            let x = vv.color[c] as f32 / 255.0;
                            *out += k[j] * if c < 3 { srgb_to_linear(x) } else { x };
                        }
                    }
                    if let Some((texels, t)) = tex {
                        let uv = [
                            v[0].uv[0] * k[0] + v[1].uv[0] * k[1] + v[2].uv[0] * k[2],
                            v[0].uv[1] * k[0] + v[1].uv[1] * k[1] + v[2].uv[1] * k[2],
                        ];
                        let s = sample(texels, t.width, t.height, uv);
                        for c in 0..4 {
                            base[c] *= s[c];
                        }
                    }
                    if base[3] < 0.5 {
                        continue; // cut-out leaves and fences
                    }
                    depth[i] = z;
                    let view = normalize(sub(eye, pos));
                    let rgb = lights.shade(nrm, view, [base[0], base[1], base[2]], part.metallic, part.roughness);
                    color[i] = [rgb[0], rgb[1], rgb[2], 1.0];
                }
            }
        }
    }

    // Down to the final size: average each 2×2 block, and encode.
    let mut out = image::RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = color[((y * ss + sy) * w + x * ss + sx) as usize];
                    // Premultiplied, so the edges blend with the transparent background.
                    acc[0] += c[0] * c[3];
                    acc[1] += c[1] * c[3];
                    acc[2] += c[2] * c[3];
                    acc[3] += c[3];
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            let px = if a > 0.0 {
                let un = |v: f32| (linear_to_srgb((v / n / a).clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
                [un(acc[0]), un(acc[1]), un(acc[2]), (a * 255.0 + 0.5) as u8]
            } else {
                [0, 0, 0, 0]
            };
            out.put_pixel(x, y, image::Rgba(px));
        }
    }
    out
}

fn linear_texels(t: &Texture) -> Vec<[f32; 4]> {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)));
    t.rgba.chunks_exact(4).map(|p| [lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize], p[3] as f32 / 255.0]).collect()
}

fn sample(texels: &[[f32; 4]], w: u32, h: u32, uv: [f32; 2]) -> [f32; 4] {
    if w == 0 || h == 0 || texels.is_empty() {
        return [1.0; 4];
    }
    let u = (uv[0] - uv[0].floor()) * w as f32 - 0.5;
    let v = (uv[1] - uv[1].floor()) * h as f32 - 0.5;
    let (x0, y0) = (u.floor(), v.floor());
    let (fx, fy) = (u - x0, v - y0);
    let wrap = |a: i64, n: u32| a.rem_euclid(n as i64) as u32;
    let at = |x: i64, y: i64| texels[(wrap(y, h) * w + wrap(x, w)) as usize];
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
    std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
}

/// A soft three-light studio that moves with the camera, so the model is always lit from the
/// front; the GPU viewer's shader does the same sums.
pub struct Lights {
    pub key: [f32; 3],
    pub fill: [f32; 3],
    pub rim: [f32; 3],
}

impl Lights {
    pub fn for_camera(cam: &Camera) -> Lights {
        let (_, _, [right, up, fwd]) = cam.frame([0.0; 3], 1.0);
        let mix = |a: f32, b: f32, c: f32| normalize([right[0] * a + up[0] * b - fwd[0] * c, right[1] * a + up[1] * b - fwd[1] * c, right[2] * a + up[2] * b - fwd[2] * c]);
        Lights { key: mix(-0.55, 0.75, 0.6), fill: mix(0.8, 0.1, 0.5), rim: mix(0.3, 0.5, -0.9) }
    }

    /// The light leaving a point with normal `n` seen from direction `v`, in linear RGB.
    pub fn shade(&self, n: [f32; 3], v: [f32; 3], base: [f32; 3], metallic: f32, roughness: f32) -> [f32; 3] {
        let mut n = normalize(n);
        // Both sides of a surface are lit: models often have flipped or one-sided faces.
        if dot(n, v) < 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
        let hemi = 0.5 + 0.5 * n[1];
        let ambient = 0.20 + 0.16 * hemi;
        let diffuse_w = 1.0 - metallic * 0.85;
        let gloss = (1.0 - roughness).clamp(0.0, 1.0);
        let power = 8.0 + gloss * gloss * 120.0;
        let spec_k = 0.04 + metallic * 0.5 + gloss * 0.12;
        let mut out = [0.0f32; 3];
        for (l, strength) in [(self.key, 1.0f32), (self.fill, 0.42), (self.rim, 0.55)] {
            let nl = dot(n, l).max(0.0);
            let h = normalize([l[0] + v[0], l[1] + v[1], l[2] + v[2]]);
            let s = dot(n, h).max(0.0).powf(power) * spec_k * strength * nl.sqrt();
            for c in 0..3 {
                let tint = 1.0 - metallic + metallic * base[c];
                out[c] += base[c] * nl * strength * diffuse_w * 0.9 + s * tint;
            }
        }
        for c in 0..3 {
            out[c] += base[c] * ambient;
            // A gentle filmic curve, so bright highlights roll off instead of clipping.
            out[c] = out[c] / (1.0 + out[c] * 0.35) * 1.18;
        }
        out
    }
}

/// A thumbnail of the model in `path`, `size` on a side.
pub fn thumbnail(path: &Path, ext: &str, size: u32) -> Option<(image::RgbaImage, Info)> {
    let mesh = load(path, ext).ok()?;
    let img = render(&mesh, size, fit(&mesh, Camera::default(), 1.0));
    Some((img, mesh.info.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube_stl() -> Vec<u8> {
        let mut s = String::from("solid cube\n");
        let v = |x: f32, y: f32, z: f32| format!("vertex {x} {y} {z}\n");
        let quads = [
            [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            [[0., 0., 1.], [0., 1., 1.], [1., 1., 1.], [1., 0., 1.]],
            [[0., 0., 0.], [0., 0., 1.], [1., 0., 1.], [1., 0., 0.]],
            [[0., 1., 0.], [1., 1., 0.], [1., 1., 1.], [0., 1., 1.]],
            [[0., 0., 0.], [0., 1., 0.], [0., 1., 1.], [0., 0., 1.]],
            [[1., 0., 0.], [1., 0., 1.], [1., 1., 1.], [1., 1., 0.]],
        ];
        for q in quads {
            for t in [[0, 1, 2], [0, 2, 3]] {
                s += "facet normal 0 0 0\nouter loop\n";
                for i in t {
                    s += &v(q[i][0], q[i][1], q[i][2]);
                }
                s += "endloop\nendfacet\n";
            }
        }
        s += "endsolid cube\n";
        s.into_bytes()
    }

    #[test]
    fn reads_and_renders_an_stl_cube() {
        let dir = std::env::temp_dir().join(format!("kept-m3d-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cube.stl");
        std::fs::write(&p, cube_stl()).unwrap();
        let mesh = load(&p, "stl").unwrap();
        assert_eq!(mesh.info.triangles, 12);
        assert!((mesh.radius() - 0.866).abs() < 0.01);
        let img = render(&mesh, 64, Camera::default());
        let centre = img.get_pixel(32, 32);
        assert_eq!(centre[3], 255, "the cube covers the middle");
        assert!(centre[0] > 40, "and it's lit");
        assert_eq!(img.get_pixel(0, 0)[3], 0, "the corners are background");
        std::fs::remove_dir_all(dir).ok();
    }

    /// `KEPT_MODELS=<dir>` renders every model in a folder beside it, to look at.
    #[test]
    fn renders_a_folder_of_models() {
        let Some(dir) = std::env::var_os("KEPT_MODELS") else { return };
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !is_model(&ext) {
                continue;
            }
            let t = std::time::Instant::now();
            match load(&p, &ext) {
                Ok(m) => {
                    let loaded = t.elapsed();
                    let img = render(&m, 512, Camera::default());
                    img.save(p.with_extension(format!("{ext}.png"))).unwrap();
                    eprintln!("{}: {:?} load {:?} render {:?}", p.display(), m.info, loaded, t.elapsed() - loaded);
                }
                Err(e) => eprintln!("{}: {e}", p.display()),
            }
        }
    }

    #[test]
    fn reads_an_obj_without_normals() {
        let dir = std::env::temp_dir().join(format!("kept-m3d-obj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tri.obj");
        std::fs::write(&p, "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\nf 1 3 4\n").unwrap();
        let mesh = load(&p, "obj").unwrap();
        assert_eq!(mesh.info.triangles, 2);
        assert!(mesh.vertices.iter().all(|v| (dot(v.nrm, v.nrm) - 1.0).abs() < 1e-3));
        std::fs::remove_dir_all(dir).ok();
    }
}
