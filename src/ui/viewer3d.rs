//! Quick Look's live 3D view: the compositor draws the open model on the GPU into an offscreen
//! picture (4× multisampled, with depth) and paints it at the `El::effect` slot the stage
//! leaves for it. Every other frame is Rune's own, untouched.

use std::sync::{Arc, Mutex};

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::gpu as g;

use crate::model3d::{Camera, Lights, Mesh, Vertex};

/// The stage's effect slot.
pub const SLOT: u32 = 0x3D;

/// What the slot shows, set by the view each frame it has the slot.
#[derive(Clone, Default)]
pub struct Scene {
    pub mesh: Option<Arc<Mesh>>,
    pub cam: Camera,
    pub wire: bool,
}

static SCENE: Mutex<Option<Scene>> = Mutex::new(None);

/// Called by the view while the slot is on screen.
pub fn show(scene: Scene) {
    *SCENE.lock().unwrap_or_else(|e| e.into_inner()) = Some(scene);
}

/// Reads the model in `path`, keeping the last few so stepping back and forth in Quick Look
/// doesn't read them again.
pub fn load(path: &std::path::Path, ext: &str) -> Result<Arc<Mesh>, String> {
    static CACHE: Mutex<Vec<(std::path::PathBuf, Arc<Mesh>)>> = Mutex::new(Vec::new());
    if let Some((_, m)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == path) {
        return Ok(m.clone());
    }
    let mesh = Arc::new(crate::model3d::load(path, ext)?);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    c.retain(|(p, _)| p != path);
    c.insert(0, (path.to_path_buf(), mesh.clone()));
    c.truncate(3);
    Ok(mesh)
}

/// Lets the cached models go, with the window.
pub fn forget() {
    *SCENE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

const SAMPLES: u32 = 4;
const COLOR: g::TextureFormat = g::TextureFormat::Rgba8Unorm;
const DEPTH: g::TextureFormat = g::TextureFormat::Depth32Float;

const SHADER: &str = r#"
struct Frame {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    key: vec4<f32>,
    fill: vec4<f32>,
    rim: vec4<f32>,
}
struct Part { metallic: f32, roughness: f32, textured: f32, lines: f32 }
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> part: Part;
@group(1) @binding(1) var base_tex: texture_2d<f32>;
@group(1) @binding(2) var base_smp: sampler;

struct In {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}
fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

@vertex
fn vs(v: In) -> Out {
    var o: Out;
    o.clip = frame.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.nrm = v.nrm;
    o.uv = v.uv;
    o.color = v.color;
    return o;
}

@fragment
fn fs(i: Out, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if part.lines > 0.5 {
        return vec4<f32>(0.62, 0.78, 1.0, 1.0) * 0.85;
    }
    var base = vec4<f32>(to_linear(i.color.rgb), i.color.a);
    if part.textured > 0.5 {
        let t = textureSample(base_tex, base_smp, i.uv);
        base = vec4<f32>(base.rgb * t.rgb, base.a * t.a);
    }
    if base.a < 0.5 { discard; }
    let v = normalize(frame.eye.xyz - i.world);
    var n = normalize(i.nrm);
    // Both sides are lit: models often have flipped or one-sided faces.
    if dot(n, v) < 0.0 { n = -n; }
    let hemi = 0.5 + 0.5 * n.y;
    let ambient = 0.20 + 0.16 * hemi;
    let diffuse_w = 1.0 - part.metallic * 0.85;
    let gloss = clamp(1.0 - part.roughness, 0.0, 1.0);
    let power = 8.0 + gloss * gloss * 120.0;
    let spec_k = 0.04 + part.metallic * 0.5 + gloss * 0.12;
    let tint = vec3<f32>(1.0 - part.metallic) + part.metallic * base.rgb;
    var c = base.rgb * ambient;
    let ls = array<vec4<f32>, 3>(frame.key, frame.fill, frame.rim);
    for (var k = 0; k < 3; k++) {
        let l = ls[k].xyz;
        let strength = ls[k].w;
        let nl = max(dot(n, l), 0.0);
        let h = normalize(l + v);
        let s = pow(max(dot(n, h), 0.0), power) * spec_k * strength * sqrt(nl);
        c += base.rgb * nl * strength * diffuse_w * 0.9 + s * tint;
    }
    c = c / (1.0 + c * 0.35) * 1.18;
    return vec4<f32>(to_srgb(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}
"#;

const PAINT: &str = r#"
// Where the slot is in the pass's target, in pixels, and whether to write sRGB-encoded colours.
struct Place { rect: vec4<f32>, viewport: vec2<f32>, encoded: f32, opacity: f32 }
var<immediate> place: Place;
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let at = (place.rect.xy + corner * place.rect.zw) / place.viewport * 2.0 - 1.0;
    return Out(vec4<f32>(at.x, -at.y, 0.0, 1.0), corner);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // Premultiplied and sRGB-encoded; a linear target encodes on write.
    let c = textureSample(image, filtering, in.uv);
    var rgb = c.rgb;
    if place.encoded < 0.5 && c.a > 0.0 {
        rgb = pow(c.rgb / c.a, vec3<f32>(2.2)) * c.a;
    }
    return vec4<f32>(rgb, c.a) * place.opacity;
}
"#;

/// Pipelines and layouts, made once per device.
struct Engine {
    key: DeviceKey,
    part_layout: g::BindGroupLayout,
    solid: g::RenderPipeline,
    lines: g::RenderPipeline,
    frame_buf: g::Buffer,
    frame_group: g::BindGroup,
    sampler: g::Sampler,
    white: g::TextureView,
    paint_layout: g::BindGroupLayout,
    paint_module: g::ShaderModule,
    paint: std::collections::HashMap<g::TextureFormat, g::RenderPipeline>,
}

/// One model on the GPU.
struct GpuMesh {
    /// Which `Arc<Mesh>` this is.
    of: usize,
    vertices: g::Buffer,
    indices: g::Buffer,
    parts: Vec<(u32, u32, g::BindGroup)>,
    /// Every edge once, for the wireframe; made the first time it's asked for.
    edges: Option<(g::Buffer, u32)>,
    line_group: g::BindGroup,
    _textures: Vec<g::Texture>,
}

/// The offscreen picture at the slot's size.
struct Targets {
    size: [u32; 2],
    msaa: g::TextureView,
    depth: g::TextureView,
    resolved: g::TextureView,
    paint_group: g::BindGroup,
}

#[derive(Default)]
pub struct Viewer {
    engine: Option<Engine>,
    mesh: Option<GpuMesh>,
    targets: Option<Targets>,
    drew: bool,
}

impl Viewer {
    pub fn new() -> Viewer {
        Viewer::default()
    }
}

fn uniform_entry(binding: u32, vis: g::ShaderStages) -> g::BindGroupLayoutEntry {
    g::BindGroupLayoutEntry { binding, visibility: vis, count: None, ty: g::BindingType::Buffer { ty: g::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None } }
}
fn texture_entry(binding: u32) -> g::BindGroupLayoutEntry {
    g::BindGroupLayoutEntry {
        binding,
        visibility: g::ShaderStages::FRAGMENT,
        count: None,
        ty: g::BindingType::Texture { sample_type: g::TextureSampleType::Float { filterable: true }, view_dimension: g::TextureViewDimension::D2, multisampled: false },
    }
}
fn sampler_entry(binding: u32) -> g::BindGroupLayoutEntry {
    g::BindGroupLayoutEntry { binding, visibility: g::ShaderStages::FRAGMENT, count: None, ty: g::BindingType::Sampler(g::SamplerBindingType::Filtering) }
}

fn buffer_init(device: &g::Device, queue: &g::Queue, data: &[u8], usage: g::BufferUsages) -> g::Buffer {
    // Sizes a multiple of 4, as copies want.
    let size = (data.len() as u64).div_ceil(4) * 4;
    let b = device.create_buffer(&g::BufferDescriptor { label: Some("kept-3d"), size: size.max(4), usage: usage | g::BufferUsages::COPY_DST, mapped_at_creation: false });
    if data.len() % 4 == 0 {
        queue.write_buffer(&b, 0, data);
    } else {
        let mut v = data.to_vec();
        v.resize(size as usize, 0);
        queue.write_buffer(&b, 0, &v);
    }
    b
}

fn texture_init(device: &g::Device, queue: &g::Queue, w: u32, h: u32, rgba: &[u8]) -> g::Texture {
    let t = device.create_texture(&g::TextureDescriptor {
        label: Some("kept-3d-tex"),
        size: g::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: g::TextureDimension::D2,
        format: g::TextureFormat::Rgba8UnormSrgb,
        usage: g::TextureUsages::TEXTURE_BINDING | g::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        g::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: g::Origin3d::ZERO, aspect: g::TextureAspect::All },
        rgba,
        g::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        g::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    t
}

impl Engine {
    fn new(device: &g::Device, queue: &g::Queue, key: DeviceKey) -> Engine {
        rune::gpu::register_wgsl_compiler();
        let module = device.create_shader_module(g::ShaderModuleDescriptor { label: Some("kept-3d"), source: g::ShaderSource::Wgsl(SHADER.into()) });
        let vf = g::ShaderStages::VERTEX | g::ShaderStages::FRAGMENT;
        let frame_layout = device.create_bind_group_layout(&g::BindGroupLayoutDescriptor { label: Some("kept-3d-frame"), entries: &[uniform_entry(0, vf)] });
        let part_layout = device.create_bind_group_layout(&g::BindGroupLayoutDescriptor {
            label: Some("kept-3d-part"),
            entries: &[uniform_entry(0, g::ShaderStages::FRAGMENT), texture_entry(1), sampler_entry(2)],
        });
        let layout = device.create_pipeline_layout(&g::PipelineLayoutDescriptor { label: Some("kept-3d"), bind_group_layouts: &[Some(&frame_layout), Some(&part_layout)], immediate_size: 0 });
        let attrs = [
            g::VertexAttribute { format: g::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            g::VertexAttribute { format: g::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
            g::VertexAttribute { format: g::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
            g::VertexAttribute { format: g::VertexFormat::Unorm8x4, offset: 32, shader_location: 3 },
        ];
        let buffers = [Some(g::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: g::VertexStepMode::Vertex, attributes: &attrs })];
        let pipeline = |topology, bias: i32, write: bool| {
            device.create_render_pipeline(&g::RenderPipelineDescriptor {
                label: Some("kept-3d"),
                layout: Some(&layout),
                vertex: g::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &buffers },
                fragment: Some(g::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(COLOR.into())] }),
                primitive: g::PrimitiveState { topology, cull_mode: None, ..Default::default() },
                depth_stencil: Some(g::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(g::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: g::DepthBiasState { constant: bias, slope_scale: if bias != 0 { -1.0 } else { 0.0 }, clamp: 0.0 },
                }),
                multisample: g::MultisampleState { count: SAMPLES, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };
        let solid = pipeline(g::PrimitiveTopology::TriangleList, 0, true);
        // Lines sit a hair in front of the faces they edge.
        let lines = pipeline(g::PrimitiveTopology::LineList, -2, false);
        let frame_buf = device.create_buffer(&g::BufferDescriptor { label: Some("kept-3d-frame"), size: 128, usage: g::BufferUsages::UNIFORM | g::BufferUsages::COPY_DST, mapped_at_creation: false });
        let frame_group = device.create_bind_group(&g::BindGroupDescriptor { label: None, layout: &frame_layout, entries: &[g::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() }] });
        let sampler = device.create_sampler(&g::SamplerDescriptor {
            address_mode_u: g::AddressMode::Repeat,
            address_mode_v: g::AddressMode::Repeat,
            mag_filter: g::FilterMode::Linear,
            min_filter: g::FilterMode::Linear,
            ..Default::default()
        });
        let white = texture_init(device, queue, 1, 1, &[255, 255, 255, 255]).create_view(&Default::default());
        let paint_layout = device.create_bind_group_layout(&g::BindGroupLayoutDescriptor { label: Some("kept-3d-paint"), entries: &[texture_entry(0), sampler_entry(1)] });
        let paint_module = device.create_shader_module(g::ShaderModuleDescriptor { label: Some("kept-3d-paint"), source: g::ShaderSource::Wgsl(PAINT.into()) });
        Engine { key, part_layout, solid, lines, frame_buf, frame_group, sampler, white, paint_layout, paint_module, paint: Default::default() }
    }

    fn paint_for(&mut self, device: &g::Device, format: g::TextureFormat) -> &g::RenderPipeline {
        let (module, bgl) = (&self.paint_module, &self.paint_layout);
        self.paint.entry(format).or_insert_with(|| {
            let layout = device.create_pipeline_layout(&g::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(bgl)], immediate_size: 32 });
            device.create_render_pipeline(&g::RenderPipelineDescriptor {
                label: Some("kept-3d-paint"),
                layout: Some(&layout),
                vertex: g::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(g::FragmentState {
                    module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(g::ColorTargetState { format, blend: Some(g::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: g::ColorWrites::ALL })],
                }),
                primitive: g::PrimitiveState { topology: g::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    fn part_group(&self, device: &g::Device, queue: &g::Queue, params: [f32; 4], view: Option<&g::TextureView>) -> g::BindGroup {
        let buf = buffer_init(device, queue, bytemuck::cast_slice(&params), g::BufferUsages::UNIFORM);
        device.create_bind_group(&g::BindGroupDescriptor {
            label: None,
            layout: &self.part_layout,
            entries: &[
                g::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                g::BindGroupEntry { binding: 1, resource: g::BindingResource::TextureView(view.unwrap_or(&self.white)) },
                g::BindGroupEntry { binding: 2, resource: g::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn upload(&self, device: &g::Device, queue: &g::Queue, mesh: &Arc<Mesh>) -> GpuMesh {
        let textures: Vec<g::Texture> = mesh.textures.iter().map(|t| texture_init(device, queue, t.width, t.height, &t.rgba)).collect();
        let views: Vec<g::TextureView> = textures.iter().map(|t| t.create_view(&Default::default())).collect();
        let parts = mesh
            .parts
            .iter()
            .map(|p| {
                let view = p.texture.and_then(|i| views.get(i));
                let params = [p.metallic, p.roughness, if view.is_some() { 1.0 } else { 0.0 }, 0.0];
                (p.first, p.count, self.part_group(device, queue, params, view))
            })
            .collect();
        GpuMesh {
            of: Arc::as_ptr(mesh) as usize,
            vertices: buffer_init(device, queue, bytemuck::cast_slice(&mesh.vertices), g::BufferUsages::VERTEX),
            indices: buffer_init(device, queue, bytemuck::cast_slice(&mesh.indices), g::BufferUsages::INDEX),
            parts,
            edges: None,
            line_group: self.part_group(device, queue, [0.0, 1.0, 0.0, 1.0], None),
            _textures: textures,
        }
    }
}

/// Every edge of the mesh's triangles once.
fn edges_of(mesh: &Mesh) -> Vec<u32> {
    let mut seen = std::collections::HashSet::with_capacity(mesh.indices.len());
    let mut out = Vec::with_capacity(mesh.indices.len() * 2);
    for t in mesh.indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = if a < b { (a, b) } else { (b, a) };
            if seen.insert(k) {
                out.extend([a, b]);
            }
        }
    }
    out
}

fn targets(device: &g::Device, engine: &Engine, size: [u32; 2]) -> Targets {
    let tex = |format, samples, usage| {
        device
            .create_texture(&g::TextureDescriptor {
                label: Some("kept-3d-target"),
                size: g::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: g::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let msaa = tex(COLOR, SAMPLES, g::TextureUsages::RENDER_ATTACHMENT);
    let depth = tex(DEPTH, SAMPLES, g::TextureUsages::RENDER_ATTACHMENT);
    let resolved = tex(COLOR, 1, g::TextureUsages::RENDER_ATTACHMENT | g::TextureUsages::TEXTURE_BINDING);
    let paint_group = device.create_bind_group(&g::BindGroupDescriptor {
        label: None,
        layout: &engine.paint_layout,
        entries: &[g::BindGroupEntry { binding: 0, resource: g::BindingResource::TextureView(&resolved) }, g::BindGroupEntry { binding: 1, resource: g::BindingResource::Sampler(&engine.sampler) }],
    });
    Targets { size, msaa, depth, resolved, paint_group }
}

impl<S: 'static> Compositor<S> for Viewer {
    fn features(&self) -> g::Features {
        g::Features::IMMEDIATES
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        let slot = f.effect_slot(SLOT).map(|s| (s.rect, s.opacity));
        let scene = SCENE.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (Some((rect, _)), Some(scene)) = (slot, scene) else {
            self.drew = false;
            // Out of Quick Look: let the model and the pictures go, keep the pipelines.
            self.mesh = None;
            self.targets = None;
            return f.draw_ui();
        };
        let Some(mesh) = scene.mesh.clone() else {
            self.drew = false;
            return f.draw_ui();
        };
        let (device, queue) = (f.device, f.queue);
        if self.engine.as_ref().map(|e| e.key) != Some(f.device_key()) {
            self.engine = Some(Engine::new(device, queue, f.device_key()));
            self.mesh = None;
            self.targets = None;
        }
        let engine = self.engine.as_mut().expect("made above");
        if self.mesh.as_ref().map(|m| m.of) != Some(Arc::as_ptr(&mesh) as usize) {
            self.mesh = Some(engine.upload(device, queue, &mesh));
        }
        let gm = self.mesh.as_mut().expect("uploaded above");
        if scene.wire && gm.edges.is_none() {
            let e = edges_of(&mesh);
            gm.edges = Some((buffer_init(device, queue, bytemuck::cast_slice(&e), g::BufferUsages::INDEX), e.len() as u32));
        }
        let size = [rect[2].round().max(1.0) as u32, rect[3].round().max(1.0) as u32];
        if size[0] < 2 || size[1] < 2 || size[0] > 8192 || size[1] > 8192 {
            self.drew = false;
            return f.draw_ui();
        }
        if self.targets.as_ref().map(|t| t.size) != Some(size) {
            self.targets = Some(targets(device, engine, size));
        }
        let t = self.targets.as_ref().expect("made above");

        // The frame's camera and lights.
        let (center, r) = (mesh.center(), mesh.radius());
        let vp = scene.cam.view_proj(center, r, size[0] as f32 / size[1] as f32);
        let (eye, _, _) = scene.cam.frame(center, r);
        let l = Lights::for_camera(&scene.cam);
        let mut u = [0f32; 32];
        for c in 0..4 {
            for row in 0..4 {
                u[c * 4 + row] = vp[c][row];
            }
        }
        u[16..19].copy_from_slice(&eye);
        for (k, (d, s)) in [(l.key, 1.0f32), (l.fill, 0.42), (l.rim, 0.55)].into_iter().enumerate() {
            let o = 20 + k * 4;
            u[o..o + 3].copy_from_slice(&d);
            u[o + 3] = s;
        }
        f.write_buffer(&engine.frame_buf, 0, bytemuck::cast_slice(&u));
        {
            let mut pass = f.encoder.begin_render_pass(&g::RenderPassDescriptor {
                label: Some("kept-3d"),
                color_attachments: &[Some(g::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(&t.resolved),
                    ops: g::Operations { load: g::LoadOp::Clear(g::Color::TRANSPARENT), store: g::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(g::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(g::Operations { load: g::LoadOp::Clear(1.0), store: g::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&engine.solid);
            pass.set_bind_group(0, &engine.frame_group, &[]);
            pass.set_vertex_buffer(0, gm.vertices.slice(..));
            pass.set_index_buffer(gm.indices.slice(..), g::IndexFormat::Uint32);
            for (first, count, group) in &gm.parts {
                pass.set_bind_group(1, group, &[]);
                pass.draw_indexed(*first..first + count, 0, 0..1);
            }
            if scene.wire && let Some((edges, n)) = &gm.edges {
                pass.set_pipeline(&engine.lines);
                pass.set_bind_group(1, &gm.line_group, &[]);
                pass.set_index_buffer(edges.slice(..), g::IndexFormat::Uint32);
                pass.draw_indexed(0..*n, 0, 0..1);
            }
        }
        self.drew = true;
        let clear = f.rt.clear_color();
        f.prepare_ui();
        let paint_group = &t.paint_group;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark != SLOT {
                return;
            }
            let [x, y, w, h] = site.instance.rect;
            let place = [x - site.origin[0], y - site.origin[1], w, h, site.size[0] as f32, site.size[1] as f32, if site.srgb_blend { 1.0 } else { 0.0 }, site.opacity];
            pass.set_pipeline(engine.paint_for(device, site.format));
            pass.set_bind_group(0, paint_group, &[]);
            pass.set_immediates(0, bytemuck::cast_slice(&place));
            pass.draw(0..4, 0..1);
        });
    }

    fn release_gpu(&mut self) {
        self.engine = None;
        self.mesh = None;
        self.targets = None;
    }

    fn trim_caches(&mut self, trim: rune::compose::CacheTrim) -> bool {
        // Hidden or under memory pressure, outside Quick Look: give back the model and picture.
        let all = matches!(trim, rune::compose::CacheTrim::Rest { all: true } | rune::compose::CacheTrim::MemoryWarning { all: true });
        if all && !self.drew && (self.mesh.is_some() || self.targets.is_some()) {
            self.mesh = None;
            self.targets = None;
            return true;
        }
        false
    }

    fn draws_own(&self) -> bool {
        self.drew
    }

    fn partial_frames(&self) -> bool {
        true
    }
}
