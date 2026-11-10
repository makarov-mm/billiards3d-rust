//! Draws the scene into the window: shadows, the lit scene in high dynamic range with multisampling, then bloom
//! and tone mapping. The interface is drawn on top afterwards.

use std::mem::{offset_of, size_of};

use crate::Result;
use crate::gfx::{self, Attribute, Buffer, Framebuffer, Program, Sampler, Stage, Texture, VertexArray};
use crate::math::{Mat4, Vec3, Vec4, vec2, vec3, vec4};
use crate::physics::{MAX_BALLS, TableKind, TableSpec};
use crate::shaders;
use crate::table_model::{self as model, Mesh, Vertex};
use crate::text::{self, FontLibrary};
use crate::themes::Theme;

#[derive(Clone, Copy)]
pub struct BallDraw {
    pub model: Mat4, // with the radius as its scale
    pub number: usize,
    pub russian: bool,
    pub opacity: f32,   // below 1, seen through: where the struck ball will meet another
    pub highlight: f32, // a glow at the rim
    pub ground: f32,    // the height of the cloth or the pocket under it
}

/// A rectangle of the screen behind which the scene is blurred, in pixels from the top left.
#[derive(Clone, Copy)]
pub struct FrostedPanel {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub opacity: f32,
}

pub struct Scene {
    pub view: Mat4,
    pub projection: Mat4,
    pub eye: Vec3,
    pub time: f32,
    pub balls: Vec<BallDraw>,
    pub cue: Option<Mat4>,
    /// Segments on the cloth: from xz, to xz.
    pub guides: Vec<Vec4>,
    pub guide_strength: f32,
    pub show_kitchen: bool,
    /// A ring round a pocket: xz, radius, strength.
    pub pocket_mark: Vec4,
    pub panels: Vec<FrostedPanel>,
}

const SHADOW_SIZE: i32 = 2048;
const ENVIRONMENT_SIZE: i32 = 512;
const IRRADIANCE_SIZE: i32 = 32;
const PREFILTERED_SIZE: i32 = 256;
const PREFILTERED_LEVELS: i32 = 6;
const BRDF_SIZE: i32 = 128;
const NUMBER_CELL: i32 = 128; // of the 4 × 4 cells with the numbers of the balls
const MAX_INSTANCES: usize = MAX_BALLS * 2; // the balls, and those shown where they will be
const MAX_PANELS: usize = 8; // the lit panels of the room, in environment.comp
const MAX_FROSTED: usize = 4; // the panels of the interface, in composite.frag
const MAX_GUIDES: usize = 16; // in table.frag, as the two below
const MAX_SIGHTS: usize = 24;
const MAX_SHADES: usize = 16;
const BLOOM_LEVELS: usize = 6;

/// The std140 layout of the per-frame uniform block in common.glsl.
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameBlock {
    view_projection: Mat4,
    inverse_view_projection: Mat4,
    light_view_projection: Mat4,
    camera_position: Vec4,
    light_direction: Vec4,
    light_color: Vec4,
    shadow_params: Vec4,
    viewport: Vec4,
    environment: Vec4,
    accent: Vec4,
    fog: Vec4,
}

/// The std140 layout of the per-pass uniform block.
#[repr(C)]
#[derive(Clone, Copy)]
struct PassBlock {
    eye: Vec4,
}

/// A ball in the std430 buffer of ball.vert.
#[repr(C)]
#[derive(Clone, Copy)]
struct BallInstance {
    model: Mat4,
    params: Vec4, // number, 1 for the Russian set, opacity, highlight
    extra: Vec4,  // the height of the ground under it
}

impl BallInstance {
    fn of(ball: &BallDraw) -> BallInstance {
        BallInstance {
            model: ball.model,
            params: vec4(ball.number as f32, f32::from(u8::from(ball.russian)), ball.opacity, ball.highlight),
            extra: vec4(ball.ground, 0.0, 0.0, 0.0),
        }
    }
}

fn levels_for(size: i32) -> i32 {
    (size.max(1).ilog2() + 1) as i32
}

struct GpuMesh {
    vertex_array: VertexArray,
    _vertices: Buffer,
    _indices: Buffer,
    count: i32,
}

impl GpuMesh {
    fn new(mesh: &Mesh) -> GpuMesh {
        let attributes = [
            Attribute { size: 3, kind: gl::FLOAT, offset: offset_of!(Vertex, position) },
            Attribute { size: 3, kind: gl::FLOAT, offset: offset_of!(Vertex, normal) },
            Attribute { size: 2, kind: gl::FLOAT, offset: offset_of!(Vertex, uv) },
        ];
        let vertices = Buffer::with_data(gfx::bytes_of(&mesh.vertices));
        let indices = Buffer::with_data(gfx::bytes_of(&mesh.indices));
        let vertex_array = VertexArray::new(&vertices, size_of::<Vertex>(), &attributes, Some(&indices));
        GpuMesh { vertex_array, _vertices: vertices, _indices: indices, count: mesh.indices.len() as i32 }
    }

    fn draw(&self) {
        self.vertex_array.bind();
        gfx::draw_indexed_triangles(self.count);
    }

    fn draw_instances(&self, instances: usize) {
        if instances > 0 {
            self.vertex_array.bind();
            gfx::draw_indexed_triangles_instanced(self.count, instances as i32);
        }
    }
}

/// The parts of a table, and the floor it stands on.
struct TableMeshes {
    bed: GpuMesh,
    cushions: GpuMesh,
    rails: GpuMesh,
    frame: GpuMesh,
    corner_pocket: GpuMesh,
    middle_pocket: GpuMesh,
    floor: GpuMesh,
}

impl TableMeshes {
    fn new(table: &TableSpec) -> TableMeshes {
        let meshes = model::build_table(table);
        let top = table.rail_height as f32;
        let pocket = |index: usize| GpuMesh::new(&model::build_pocket(table.pockets[index].cup_radius as f32, top, table.pockets[index].depth as f32));
        TableMeshes {
            bed: GpuMesh::new(&meshes.bed),
            cushions: GpuMesh::new(&meshes.cushions),
            rails: GpuMesh::new(&meshes.rails),
            frame: GpuMesh::new(&meshes.frame),
            corner_pocket: pocket(0),
            middle_pocket: pocket(1),
            floor: GpuMesh::new(&model::build_floor(40.0, meshes.floor_height)),
        }
    }
}

/// A level of the bloom: the image at half the size of the level before.
#[derive(Default)]
struct BloomLevel {
    texture: Texture,
    framebuffer: Framebuffer,
    width: i32,
    height: i32,
}

pub struct Renderer {
    width: i32,
    height: i32,
    samples: i32,
    theme: Theme,
    table: &'static TableSpec,
    light_view_projection: Mat4,
    shadow_radius: f32, // of the box round the table that the key light sees
    shadow_range: f32,

    ball: GpuMesh,
    simple_ball: GpuMesh, // for the shadows
    cue: GpuMesh,
    meshes: TableMeshes,
    empty_vertex_array: VertexArray,

    ball_program: Program,
    table_program: Program,
    shadow_program: Program,
    background_program: Program,
    resolve_program: Program,
    bloom_down_program: Program,
    bloom_up_program: Program,
    composite_program: Program,
    environment_program: Program,
    irradiance_program: Program,
    prefilter_program: Program,

    frame_data: Buffer,
    pass_data: Buffer,
    ball_buffer: Buffer,
    opaque_balls: usize, // in the ball buffer, before those seen through
    clear_balls: usize,

    shadow_map: Texture,
    shadow_framebuffer: Framebuffer,
    shadow_compare_sampler: Sampler,
    shadow_depth_sampler: Sampler,
    environment: Texture,
    irradiance: Texture,
    prefiltered: Texture,
    brdf: Texture,
    numbers: Texture,

    scene_color: Texture,
    scene_depth: Texture,
    resolved: Texture,
    scene_framebuffer: Framebuffer,
    resolved_framebuffer: Framebuffer,
    bloom: [BloomLevel; BLOOM_LEVELS],
}

impl Renderer {
    pub fn new(theme: &Theme, table: &'static TableSpec, fonts: &mut FontLibrary) -> Result<Renderer> {
        let scene = |name, vertex, fragment| {
            Program::new(
                name,
                &[
                    Stage { kind: gl::VERTEX_SHADER, sources: &[shaders::COMMON, vertex] },
                    Stage { kind: gl::FRAGMENT_SHADER, sources: &[shaders::COMMON, shaders::LIGHTING, fragment] },
                ],
            )
        };
        let screen = |name, fragment| {
            Program::new(
                name,
                &[
                    Stage { kind: gl::VERTEX_SHADER, sources: &[shaders::FULLSCREEN_VERT] },
                    Stage { kind: gl::FRAGMENT_SHADER, sources: &[shaders::COMMON, fragment] },
                ],
            )
        };
        let compute = |name, source| Program::new(name, &[Stage { kind: gl::COMPUTE_SHADER, sources: &[shaders::IBL_COMMON, source] }]);

        let ball_program = scene("ball", shaders::BALL_VERT, shaders::BALL_FRAG)?;
        let table_program = scene("table", shaders::TABLE_VERT, shaders::TABLE_FRAG)?;
        let shadow_program = Program::new(
            "shadow",
            &[
                Stage { kind: gl::VERTEX_SHADER, sources: &[shaders::COMMON, shaders::SHADOW_VERT] },
                Stage { kind: gl::FRAGMENT_SHADER, sources: &[shaders::COMMON, shaders::SHADOW_FRAG] },
            ],
        )?;
        let background_program = screen("background", shaders::BACKGROUND_FRAG)?;
        let resolve_program = screen("resolve", shaders::RESOLVE_FRAG)?;
        let bloom_down_program = screen("bloom", shaders::BLOOM_DOWN_FRAG)?;
        let bloom_up_program = screen("bloom", shaders::BLOOM_UP_FRAG)?;
        let composite_program = screen("composite", shaders::COMPOSITE_FRAG)?;
        let environment_program = compute("environment", shaders::ENVIRONMENT_COMP)?;
        let irradiance_program = compute("irradiance", shaders::IRRADIANCE_COMP)?;
        let prefilter_program = compute("prefilter", shaders::PREFILTER_COMP)?;
        let brdf_program = compute("brdf", shaders::BRDF_COMP)?;

        let frame_data = Buffer::with_size(size_of::<FrameBlock>());
        let pass_data = Buffer::with_size(size_of::<PassBlock>());
        let ball_buffer = Buffer::with_size(size_of::<BallInstance>() * MAX_INSTANCES);
        frame_data.bind_uniform_block(0);
        pass_data.bind_uniform_block(1);
        ball_buffer.bind_storage_block(0);

        // The shadow map, read both with comparison (for filtering) and without (to find the casters).
        let shadow_map = Texture::new(gl::TEXTURE_2D);
        shadow_map.storage(1, gl::DEPTH_COMPONENT32F, SHADOW_SIZE, SHADOW_SIZE);
        let shadow_framebuffer = Framebuffer::new();
        shadow_framebuffer.attach(gl::DEPTH_ATTACHMENT, &shadow_map);
        shadow_framebuffer.without_color();
        shadow_framebuffer.check("shadow")?;
        let (shadow_compare_sampler, shadow_depth_sampler) = (Sampler::new(), Sampler::new());
        for sampler in [&shadow_compare_sampler, &shadow_depth_sampler] {
            sampler.parameter(gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
            sampler.parameter(gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
        }
        shadow_compare_sampler.parameter(gl::TEXTURE_MIN_FILTER, gl::LINEAR);
        shadow_compare_sampler.parameter(gl::TEXTURE_MAG_FILTER, gl::LINEAR);
        shadow_compare_sampler.parameter(gl::TEXTURE_COMPARE_MODE, gl::COMPARE_REF_TO_TEXTURE);
        shadow_compare_sampler.parameter(gl::TEXTURE_COMPARE_FUNC, gl::LEQUAL);
        shadow_depth_sampler.parameter(gl::TEXTURE_MIN_FILTER, gl::NEAREST);
        shadow_depth_sampler.parameter(gl::TEXTURE_MAG_FILTER, gl::NEAREST);

        // The light probes, baked when the theme is set, and the table of the reflectance, baked here once.
        gfx::enable(gl::TEXTURE_CUBE_MAP_SEAMLESS);
        let cube = |size, levels| {
            let texture = Texture::new(gl::TEXTURE_CUBE_MAP);
            texture.storage(levels, gl::RGBA16F, size, size);
            texture.set_filter(if levels > 1 { gl::LINEAR_MIPMAP_LINEAR } else { gl::LINEAR }, gl::LINEAR, gl::CLAMP_TO_EDGE);
            texture
        };
        let environment = cube(ENVIRONMENT_SIZE, levels_for(ENVIRONMENT_SIZE));
        let irradiance = cube(IRRADIANCE_SIZE, 1);
        let prefiltered = cube(PREFILTERED_SIZE, PREFILTERED_LEVELS);
        let brdf = Texture::new(gl::TEXTURE_2D);
        brdf.storage(1, gl::RG16F, BRDF_SIZE, BRDF_SIZE);
        brdf.set_filter(gl::LINEAR, gl::LINEAR, gl::CLAMP_TO_EDGE);
        brdf_program.bind();
        brdf.bind_image(0, 0, false, gl::RG16F);
        gfx::dispatch_compute(BRDF_SIZE, BRDF_SIZE, 1);

        // The numbers on the balls.
        let numbers = Texture::new(gl::TEXTURE_2D);
        numbers.storage(levels_for(NUMBER_CELL * 4), gl::R8, NUMBER_CELL * 4, NUMBER_CELL * 4);
        numbers.upload_r8(NUMBER_CELL * 4, NUMBER_CELL * 4, &text::render_number_atlas(fonts, NUMBER_CELL));
        numbers.generate_mipmap();
        numbers.set_filter(gl::LINEAR_MIPMAP_LINEAR, gl::LINEAR, gl::CLAMP_TO_EDGE);
        numbers.parameter_f32(gfx::TEXTURE_MAX_ANISOTROPY, gfx::max_anisotropy().min(8.0));

        let samples =
            [gl::MAX_SAMPLES, gl::MAX_COLOR_TEXTURE_SAMPLES, gl::MAX_DEPTH_TEXTURE_SAMPLES].into_iter().map(gfx::get_integer).fold(4, i32::min).max(1);

        let mut renderer = Renderer {
            width: 0,
            height: 0,
            samples,
            theme: theme.clone(),
            table,
            light_view_projection: Mat4::IDENTITY,
            shadow_radius: 1.0,
            shadow_range: 1.0,
            ball: GpuMesh::new(&model::build_ball(32, 64)),
            simple_ball: GpuMesh::new(&model::build_ball(10, 20)),
            cue: GpuMesh::new(&model::build_cue()),
            meshes: TableMeshes::new(table),
            empty_vertex_array: VertexArray::empty(),
            ball_program,
            table_program,
            shadow_program,
            background_program,
            resolve_program,
            bloom_down_program,
            bloom_up_program,
            composite_program,
            environment_program,
            irradiance_program,
            prefilter_program,
            frame_data,
            pass_data,
            ball_buffer,
            opaque_balls: 0,
            clear_balls: 0,
            shadow_map,
            shadow_framebuffer,
            shadow_compare_sampler,
            shadow_depth_sampler,
            environment,
            irradiance,
            prefiltered,
            brdf,
            numbers,
            scene_color: Texture::default(),
            scene_depth: Texture::default(),
            resolved: Texture::default(),
            scene_framebuffer: Framebuffer::default(),
            resolved_framebuffer: Framebuffer::default(),
            bloom: Default::default(),
        };
        renderer.set_theme(theme);
        Ok(renderer)
    }

    pub fn set_theme(&mut self, theme: &Theme) {
        self.theme = theme.clone();
        self.update_light_view();
        self.bake_environment();
    }

    pub fn set_table(&mut self, table: &'static TableSpec) {
        self.table = table;
        self.meshes = TableMeshes::new(table);
        self.update_light_view();
    }

    /// The key light's view: a box round the table and the floor about it.
    fn update_light_view(&mut self) {
        let table = self.table;
        self.shadow_radius = (table.length / 2.0 + table.cushion_width + table.rail_width) as f32 * 1.25 + 0.4;
        self.shadow_range = 2.0 * self.shadow_radius + 6.0;
        let radius = self.shadow_radius;
        let to_light = self.theme.key_direction.normalized();
        let up = if to_light.y.abs() > 0.99 { vec3(0.0, 0.0, 1.0) } else { Vec3::Y };
        let center = vec3(0.0, -0.2, 0.0);
        let view = Mat4::look_at(center + to_light * (radius + 3.0), center, up);
        let projection = Mat4::orthographic(-radius, radius, -radius, radius, 0.5, 0.5 + self.shadow_range);
        self.light_view_projection = projection * view;
    }

    /// The room and its lamp, baked into the light probes.
    fn bake_environment(&self) {
        let theme = &self.theme;
        let environment = &self.environment_program;
        environment.set("uCeiling", theme.ceiling);
        environment.set("uHorizon", theme.horizon);
        environment.set("uFloor", theme.ground);
        let (mut directions, mut shapes, mut colors) = ([Vec4::default(); MAX_PANELS], [Vec4::default(); MAX_PANELS], [Vec4::default(); MAX_PANELS]);
        let count = theme.panels.len().min(MAX_PANELS);
        for (i, panel) in theme.panels.iter().take(count).enumerate() {
            directions[i] = panel.direction.extend(panel.roll);
            shapes[i] = vec4(panel.half_size.x, panel.half_size.y, panel.corner, panel.softness);
            colors[i] = panel.radiance.extend(panel.falloff);
        }
        environment.set("uPanelDirection", &directions[..]);
        environment.set("uPanelShape", &shapes[..]);
        environment.set("uPanelColor", &colors[..]);
        environment.set("uPanelCount", count as i32);
        environment.bind();
        self.environment.bind_image(0, 0, true, gl::RGBA16F);
        gfx::dispatch_compute(ENVIRONMENT_SIZE, ENVIRONMENT_SIZE, 6);
        self.environment.generate_mipmap();

        self.environment.bind(0);
        self.irradiance_program.set("uSourceLod", 4.0f32);
        self.irradiance_program.bind();
        self.irradiance.bind_image(0, 0, true, gl::RGBA16F);
        gfx::dispatch_compute(IRRADIANCE_SIZE, IRRADIANCE_SIZE, 6);

        self.prefilter_program.set("uSourceSize", ENVIRONMENT_SIZE as f32);
        self.prefilter_program.bind();
        for level in 0..PREFILTERED_LEVELS {
            let size = PREFILTERED_SIZE >> level;
            self.prefilter_program.set("uRoughness", level as f32 / (PREFILTERED_LEVELS - 1) as f32);
            self.prefiltered.bind_image(0, level, true, gl::RGBA16F);
            gfx::dispatch_compute(size, size, 6);
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        let (width, height) = (width.max(1), height.max(1));
        if width == self.width && height == self.height {
            return Ok(());
        }
        self.width = width;
        self.height = height;
        self.create_screen_targets()
    }

    fn create_screen_targets(&mut self) -> Result<()> {
        let (width, height) = (self.width, self.height);
        self.scene_color = Texture::new(gl::TEXTURE_2D_MULTISAMPLE);
        self.scene_color.storage_multisample(self.samples, gl::RGBA16F, width, height);
        self.scene_depth = Texture::new(gl::TEXTURE_2D_MULTISAMPLE);
        self.scene_depth.storage_multisample(self.samples, gl::DEPTH_COMPONENT32F, width, height);
        self.scene_framebuffer = Framebuffer::new();
        self.scene_framebuffer.attach(gl::COLOR_ATTACHMENT0, &self.scene_color);
        self.scene_framebuffer.attach(gl::DEPTH_ATTACHMENT, &self.scene_depth);
        self.scene_framebuffer.check("scene")?;

        self.resolved = Texture::new(gl::TEXTURE_2D);
        self.resolved.storage(1, gl::RGBA16F, width, height);
        self.resolved.set_filter(gl::LINEAR, gl::LINEAR, gl::CLAMP_TO_EDGE);
        self.resolved_framebuffer = Framebuffer::new();
        self.resolved_framebuffer.attach(gl::COLOR_ATTACHMENT0, &self.resolved);
        self.resolved_framebuffer.check("resolve")?;

        for (level, bloom) in self.bloom.iter_mut().enumerate() {
            bloom.width = (width >> (level + 1)).max(1);
            bloom.height = (height >> (level + 1)).max(1);
            bloom.texture = Texture::new(gl::TEXTURE_2D);
            bloom.texture.storage(1, gl::R11F_G11F_B10F, bloom.width, bloom.height);
            bloom.texture.set_filter(gl::LINEAR, gl::LINEAR, gl::CLAMP_TO_EDGE);
            bloom.framebuffer = Framebuffer::new();
            bloom.framebuffer.attach(gl::COLOR_ATTACHMENT0, &bloom.texture);
            bloom.framebuffer.check("bloom")?;
        }
        Ok(())
    }

    pub fn render(&mut self, scene: &Scene) {
        self.update_frame_data(scene);
        self.upload_balls(scene);
        self.draw_shadow_map(scene);
        self.draw_main_pass(scene);
        self.post_process(scene);
    }

    fn update_frame_data(&self, scene: &Scene) {
        let theme = &self.theme;
        let view_projection = scene.projection * scene.view;
        let (width, height) = (self.width as f32, self.height as f32);
        // The depth bias, in world units the same whatever the shadow's range; the fog begins well beyond the table.
        let fog_start = scene.eye.length() + self.table.length as f32 * 0.9;
        let block = FrameBlock {
            view_projection,
            inverse_view_projection: view_projection.inverse(),
            light_view_projection: self.light_view_projection,
            camera_position: scene.eye.extend(scene.time),
            light_direction: theme.key_direction.normalized().extend(2.0 * self.shadow_radius / SHADOW_SIZE as f32),
            light_color: theme.key_radiance.extend(theme.key_softness),
            shadow_params: vec4(self.shadow_range, 0.004 / self.shadow_range, fog_start, 0.0),
            viewport: vec4(width, height, 1.0 / width, 1.0 / height),
            environment: vec4(theme.diffuse_light, theme.reflected_light, (PREFILTERED_LEVELS - 1) as f32, theme.background),
            accent: theme.accent.extend(1.0),
            fog: theme.fog.extend(0.08),
        };
        self.frame_data.write(gfx::bytes_of(&[block]));
    }

    /// The balls into the instance buffer: the solid ones first, then those seen through.
    fn upload_balls(&mut self, scene: &Scene) {
        let solid = |ball: &&BallDraw| ball.opacity >= 1.0;
        let instances: Vec<BallInstance> =
            scene.balls.iter().filter(solid).chain(scene.balls.iter().filter(|ball| !solid(ball))).take(MAX_INSTANCES).map(BallInstance::of).collect();
        self.opaque_balls = scene.balls.iter().filter(solid).count().min(instances.len());
        self.clear_balls = instances.len() - self.opaque_balls;
        if !instances.is_empty() {
            self.ball_buffer.write(gfx::bytes_of(&instances));
        }
        self.ball_buffer.bind_storage_block(0);
    }

    fn set_pass(&self, eye: Vec3, shadows: bool) {
        let block = PassBlock { eye: eye.extend(if shadows { 0.0 } else { 1.0 }) };
        self.pass_data.write(gfx::bytes_of(&[block]));
    }

    fn bind_lighting(&self) {
        self.shadow_map.bind(0);
        self.shadow_compare_sampler.bind(0);
        self.shadow_map.bind(1);
        self.shadow_depth_sampler.bind(1);
        self.irradiance.bind(2);
        self.prefiltered.bind(3);
        self.brdf.bind(4);
        self.numbers.bind(6);
    }

    fn draw_pockets(&self, program: &Program) {
        for pocket in &self.table.pockets {
            let mesh = if pocket.corner { &self.meshes.corner_pocket } else { &self.meshes.middle_pocket };
            program.set("uModel", Mat4::translation(vec3(pocket.hole.x as f32, 0.0, pocket.hole.z as f32)));
            mesh.draw();
        }
    }

    fn draw_shadow_map(&self, scene: &Scene) {
        self.shadow_framebuffer.bind();
        gfx::viewport(SHADOW_SIZE, SHADOW_SIZE);
        self.shadow_framebuffer.clear_depth(1.0);
        gfx::enable(gl::DEPTH_TEST);
        gfx::depth_func(gl::LESS);
        gfx::depth_mask(true);
        gfx::disable(gl::CULL_FACE);
        gfx::enable(gl::POLYGON_OFFSET_FILL);
        gfx::polygon_offset(1.5, 3.0);

        let program = &self.shadow_program;
        program.bind();
        program.set("uInstanced", 0);
        program.set("uModel", Mat4::IDENTITY);
        self.meshes.cushions.draw();
        self.meshes.rails.draw();
        self.meshes.frame.draw();
        if let Some(cue) = scene.cue {
            program.set("uModel", cue);
            self.cue.draw();
        }
        program.set("uInstanced", 1);
        program.set("uFirst", 0);
        self.simple_ball.draw_instances(self.opaque_balls);
        gfx::disable(gl::POLYGON_OFFSET_FILL);
    }

    fn set_table_material(&self, scene: &Scene) {
        let p = &self.table_program;
        let t = &self.theme;
        let table = self.table;
        let russian = table.kind == TableKind::Pyramid;
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        p.set("uCloth", t.cloth);
        p.set("uClothStyle", vec4(t.cloth_roughness, t.cloth_nap, t.cloth_sheen, t.cloth_wear));
        p.set("uRailColor", t.rail);
        p.set("uRailStyle", vec4(t.rail_roughness, t.rail_clearcoat, t.rail_pattern, t.rail_seed));
        p.set("uFrameColor", t.frame);
        p.set("uFrameStyle", vec4(t.frame_roughness, t.frame_clearcoat, t.frame_pattern, t.frame_seed));
        // The Russian table has nets of cord for pockets, darker on a lacquered table.
        let net = vec3(0.32, 0.26, 0.18) * if t.rail_pattern > 0.5 { 0.3 } else { 1.0 };
        p.set("uPocketColor", if russian { net } else { t.pocket });
        p.set("uPocketStyle", vec4(t.pocket_roughness, flag(russian), 0.0, 0.0));
        p.set("uFloorColor", t.floor);
        p.set("uFloorStyle", vec4(t.floor_roughness, t.floor_pattern, 0.0, 0.0));
        p.set("uSightColor", t.sight);
        p.set("uSightStyle", vec4(t.sight_metallic, t.sight_roughness, if russian { 1.0 } else { t.sight_shape }, t.sight_glow));
        let (length, width) = (table.length as f32, table.width as f32);
        p.set("uTable", vec4(length, width, table.ball_radius as f32, table.head_string() as f32));
        p.set("uMarks", vec4(flag(scene.show_kitchen), flag(russian), 0.0, 0.0));
        let holes = table.pockets.map(|pocket| vec4(pocket.hole.x as f32, pocket.hole.z as f32, pocket.hole_radius as f32, 0.0));
        let cups = table.pockets.map(|pocket| vec4(pocket.hole.x as f32, pocket.hole.z as f32, pocket.cup_radius as f32, 0.0));
        p.set("uHoles", &holes[..]);
        p.set("uCups", &cups[..]);

        // The sights: three between the pockets along each rail, in the middle of the rail.
        let mut sights = Vec::with_capacity(MAX_SIGHTS);
        let middle = (table.cushion_width + table.rail_width * 0.45) as f32;
        let size = if russian { 0.0065 } else { 0.009 };
        for side in [-1.0, 1.0] {
            for k in (1..8).filter(|&k| k != 4) {
                sights.push(vec4(-length / 2.0 + length * k as f32 / 8.0, side * (width / 2.0 + middle), size, 0.0));
            }
            for k in 1..4 {
                sights.push(vec4(side * (length / 2.0 + middle), -width / 2.0 + width * k as f32 / 4.0, size, 0.0));
            }
        }
        p.set("uSights", &sights[..]);
        p.set("uSightCount", sights.len() as i32);

        let guides = &scene.guides[..scene.guides.len().min(MAX_GUIDES)];
        p.set("uGuides", guides);
        p.set("uGuideCount", guides.len() as i32);
        p.set("uGuideColor", t.accent.extend(scene.guide_strength));
        p.set("uPocketMark", scene.pocket_mark);

        // The balls lying on the cloth, for the shade under them.
        let on_cloth = |ball: &BallDraw| {
            let radius = vec3(ball.model.at(0, 0), ball.model.at(1, 0), ball.model.at(2, 0)).length();
            let lies = ball.opacity > 0.5 && ball.ground == 0.0 && (ball.model.at(1, 3) - radius).abs() < 0.25 * radius;
            lies.then(|| vec4(ball.model.at(0, 3), ball.model.at(2, 3), radius, ball.opacity))
        };
        let shades: Vec<Vec4> = scene.balls.iter().filter_map(on_cloth).take(MAX_SHADES).collect();
        p.set("uBalls", &shades[..]);
        p.set("uBallCount", shades.len() as i32);
    }

    fn draw_main_pass(&self, scene: &Scene) {
        let fog = self.theme.fog;
        self.scene_framebuffer.bind();
        gfx::viewport(self.width, self.height);
        self.scene_framebuffer.clear_color([fog.x, fog.y, fog.z, 1.0]);
        self.scene_framebuffer.clear_depth(1.0);

        self.set_pass(scene.eye, true);
        self.bind_lighting();
        gfx::enable(gl::DEPTH_TEST);
        gfx::depth_func(gl::LESS);
        gfx::depth_mask(true);
        gfx::enable(gl::CULL_FACE);
        gfx::cull_face(gl::BACK);

        let (table, meshes) = (&self.table_program, &self.meshes);
        self.set_table_material(scene);
        table.bind();
        table.set("uModel", Mat4::IDENTITY);
        table.set("uKind", 5);
        meshes.floor.draw();
        table.set("uKind", 3);
        meshes.frame.draw();
        table.set("uKind", 1);
        meshes.cushions.draw();
        // The cloth, the rails and the nets have holes cut in them, smoothed over the samples of each pixel.
        gfx::enable(gl::SAMPLE_ALPHA_TO_COVERAGE);
        gfx::disable(gl::CULL_FACE);
        table.set("uKind", 4);
        self.draw_pockets(table);
        gfx::enable(gl::CULL_FACE);
        table.set("uModel", Mat4::IDENTITY);
        table.set("uKind", 2);
        meshes.rails.draw();
        table.set("uKind", 0);
        meshes.bed.draw();
        gfx::disable(gl::SAMPLE_ALPHA_TO_COVERAGE);

        let ball = &self.ball_program;
        ball.bind();
        ball.set("uBallSurface", vec4(self.theme.ball_roughness, self.theme.ball_coat_roughness, 1.0, 0.0));
        ball.set("uFirst", 0);
        self.ball.draw_instances(self.opaque_balls);

        if let Some(cue) = scene.cue {
            table.bind();
            table.set("uKind", 6);
            table.set("uModel", cue);
            self.cue.draw();
        }

        gfx::depth_func(gl::LEQUAL);
        gfx::depth_mask(false);
        self.background_program.bind();
        self.empty_vertex_array.bind();
        gfx::draw_triangles(3);

        // The balls seen through, over the rest.
        if self.clear_balls > 0 {
            gfx::depth_func(gl::LESS);
            gfx::enable(gl::BLEND);
            gfx::blend_func(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            ball.bind();
            ball.set("uFirst", self.opaque_balls as i32);
            self.ball.draw_instances(self.clear_balls);
            gfx::disable(gl::BLEND);
        }

        gfx::depth_mask(true);
        gfx::depth_func(gl::LESS);
    }

    fn post_process(&self, scene: &Scene) {
        gfx::disable(gl::DEPTH_TEST);
        gfx::disable(gl::CULL_FACE);
        self.empty_vertex_array.bind();
        self.resolved_framebuffer.bind();
        gfx::viewport(self.width, self.height);
        self.resolve_program.set("uSamples", self.samples);
        self.resolve_program.bind();
        self.scene_color.bind(0);
        gfx::draw_triangles(3);

        // Bloom: halve down to a small image, then add the levels back up.
        self.bloom_down_program.bind();
        let (mut source, mut source_width, mut source_height) = (&self.resolved, self.width, self.height);
        for (level, bloom) in self.bloom.iter().enumerate() {
            bloom.framebuffer.bind();
            gfx::viewport(bloom.width, bloom.height);
            source.bind(0);
            self.bloom_down_program.set("uSourceTexel", vec2(1.0 / source_width as f32, 1.0 / source_height as f32));
            self.bloom_down_program.set("uFirst", i32::from(level == 0));
            gfx::draw_triangles(3);
            (source, source_width, source_height) = (&bloom.texture, bloom.width, bloom.height);
        }

        self.bloom_up_program.bind();
        gfx::enable(gl::BLEND);
        gfx::blend_func(gl::ONE, gl::ONE);
        for level in (0..BLOOM_LEVELS - 1).rev() {
            let (target, smaller) = (&self.bloom[level], &self.bloom[level + 1]);
            target.framebuffer.bind();
            gfx::viewport(target.width, target.height);
            smaller.texture.bind(0);
            self.bloom_up_program.set("uSourceTexel", vec2(1.0 / smaller.width as f32, 1.0 / smaller.height as f32));
            gfx::draw_triangles(3);
        }
        gfx::disable(gl::BLEND);

        gfx::bind_window_framebuffer();
        gfx::viewport(self.width, self.height);
        let composite = &self.composite_program;
        composite.set("uExposure", self.theme.exposure);
        composite.set("uBloomStrength", self.theme.bloom);
        composite.set("uVignette", self.theme.vignette);
        let (mut panels, mut styles) = ([Vec4::default(); MAX_FROSTED], [Vec4::default(); MAX_FROSTED]);
        let count = scene.panels.len().min(MAX_FROSTED);
        for (i, panel) in scene.panels.iter().take(count).enumerate() {
            panels[i] = vec4(panel.x + panel.width / 2.0, panel.y + panel.height / 2.0, panel.width / 2.0, panel.height / 2.0);
            styles[i] = vec4(panel.radius, panel.opacity, 0.0, 0.0);
        }
        composite.set("uPanels", &panels[..]);
        composite.set("uPanelStyle", &styles[..]);
        composite.set("uPanelCount", count as i32);
        composite.bind();
        self.resolved.bind(0);
        self.bloom[0].texture.bind(1);
        self.bloom[2].texture.bind(2);
        gfx::draw_triangles(3);
    }
}
