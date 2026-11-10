//! The meshes of the scene: the table (its cloth, cushions, rails, frame, legs and pockets), the floor, the ball
//! and the cue. The cloth is the plane y = 0, and the table's measurements come from its `TableSpec`.

use crate::math::{Mat4, PI, Vec2, Vec3, vec2, vec3};
use crate::physics::{Segment, TableKind, TableSpec, Tip, V2, v2};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
}

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

pub struct TableMeshes {
    pub bed: Mesh,      // the cloth, reaching under the cushions; the shader cuts the holes of the pockets
    pub cushions: Mesh, // cloth over rubber, ending in the jaws of the pockets
    pub rails: Mesh,    // the wooden rails; the shader cuts the openings of the pockets
    pub frame: Mesh,    // the apron below the rails, and the legs
    pub floor_height: f32,
}

pub const CUE_LENGTH: f32 = 1.45;

fn at(p: V2, y: f64) -> Vec3 {
    vec3(p.x as f32, y as f32, p.z as f32)
}

fn uv(p: V2) -> Vec2 {
    vec2(p.x as f32, p.z as f32)
}

/// A vertex on the table at a height, its texture coordinates its place.
fn vertex(p: V2, y: f64, normal: Vec3) -> Vertex {
    Vertex { position: at(p, y), normal, uv: uv(p) }
}

/// Whether a triangle is wound counterclockwise as seen from the side its normals face; a triangle without an
/// area is taken to be.
fn faces_its_normals([a, b, c]: [&Vertex; 3]) -> bool {
    let facing = (b.position - a.position).cross(c.position - a.position);
    facing.dot(a.normal + b.normal + c.normal) >= 0.0
}

/// Adds a triangle, wound counterclockwise as seen from the side its normals face.
fn add_triangle(mesh: &mut Mesh, corners: [Vertex; 3]) {
    let base = mesh.vertices.len() as u32;
    let [a, b, c] = &corners;
    mesh.indices.extend(if faces_its_normals([a, b, c]) { [base, base + 1, base + 2] } else { [base, base + 2, base + 1] });
    mesh.vertices.extend(corners);
}

fn add_quad(mesh: &mut Mesh, [a, b, c, d]: [Vertex; 4]) {
    add_triangle(mesh, [a, b, c]);
    add_triangle(mesh, [a, c, d]);
}

fn append(target: &mut Mesh, source: &Mesh, transform: &Mat4) {
    let base = target.vertices.len() as u32;
    let moved = |vertex: &Vertex| Vertex {
        position: transform.transform_point(vertex.position),
        normal: transform.transform_direction(vertex.normal).normalized(),
        uv: vertex.uv,
    };
    target.vertices.extend(source.vertices.iter().map(moved));
    target.indices.extend(source.indices.iter().map(|index| base + index));
}

/// The winding of every triangle made to follow its normals, whichever way it was given.
fn wind_by_normals(mesh: &mut Mesh) {
    for triangle in mesh.indices.chunks_exact_mut(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|index| &mesh.vertices[index as usize]);
        if !faces_its_normals([a, b, c]) {
            triangle.swap(1, 2);
        }
    }
}

/// An outline of (radius, height) points turned round the y axis; `inside` for a cup seen from within. uv: the
/// turn, and the distance along the outline.
fn lathe(profile: &[(f32, f32)], segments: usize, inside: bool) -> Mesh {
    let mut mesh = Mesh::default();
    let mut along = 0.0;
    for (i, &(radius, height)) in profile.iter().enumerate() {
        let (before, after) = (profile[i.saturating_sub(1)], profile[(i + 1).min(profile.len() - 1)]);
        along += (radius - before.0).hypot(height - before.1);
        let (mut nr, mut ny) = (after.1 - before.1, -(after.0 - before.0));
        let length = nr.hypot(ny).max(1e-6) * if inside { -1.0 } else { 1.0 };
        nr /= length;
        ny /= length;
        for j in 0..=segments {
            let t = j as f32 / segments as f32;
            let (s, c) = (2.0 * PI * t).sin_cos();
            mesh.vertices.push(Vertex { position: vec3(radius * c, height, radius * s), normal: vec3(nr * c, ny, nr * s).normalized(), uv: vec2(t, along) });
        }
    }
    let index = |i: usize, j: usize| (i * (segments + 1) + j) as u32;
    for i in 0..profile.len() - 1 {
        for j in 0..segments {
            let (a, b, c, d) = (index(i, j), index(i, j + 1), index(i + 1, j + 1), index(i + 1, j));
            mesh.indices.extend([a, c, b, a, d, c]);
        }
    }
    wind_by_normals(&mut mesh);
    mesh
}

/// A cushion between two jaws: its outline seen from above (the jaws' facings, the rounded tips and the nose),
/// walls round it, a narrow bevel, and a top rising from the nose to the rail.
fn add_cushion(mesh: &mut Mesh, table: &TableSpec, nose: &Segment) {
    const BEVEL: f64 = 0.004;
    const ARC_STEPS: u32 = 8;
    let out = -nose.normal;
    let (width, low, top) = (table.cushion_width, table.cushion_height, table.rail_height - 0.0015);
    let height = |p: V2| low + (top - low) * (p - nose.a).dot(out).clamp(0.0, width) / width;

    // The jaw at an end of the nose: its tip, and the facing that leads away from it.
    let jaws = &table.segments[..table.segments.len() - 6];
    let jaw_at = |end: V2| {
        let tip = table.tips.iter().rfind(|tip| (tip.center - (end + out * tip.radius)).length() < 1e-6).copied().unwrap_or_default();
        let leads_away = |facing: &&Segment| ((facing.a - tip.center).length() - tip.radius).abs() < 1e-6 && (facing.a - end).length() > 1e-6;
        (tip, jaws.iter().rfind(leads_away).copied().unwrap_or_default())
    };
    let back_of_facing = |facing: &Segment| {
        let direction = (facing.b - facing.a).normalized();
        facing.a + direction * ((width - (facing.a - nose.a).dot(out)) / direction.dot(out).max(0.05))
    };
    // The points of a tip's rounding between two points on it, the short way round.
    let arc = |tip: Tip, from: V2, to: V2| {
        let angle = |p: V2| (p.z - tip.center.z).atan2(p.x - tip.center.x);
        let (start, mut end) = (angle(from), angle(to));
        while end - start > std::f64::consts::PI {
            end -= std::f64::consts::TAU;
        }
        while end - start < -std::f64::consts::PI {
            end += std::f64::consts::TAU;
        }
        (1..ARC_STEPS).map(move |k| {
            let (s, c) = (start + (end - start) * f64::from(k) / f64::from(ARC_STEPS)).sin_cos();
            tip.center + v2(c, s) * tip.radius
        })
    };
    let ((start_tip, start_facing), (end_tip, end_facing)) = (jaw_at(nose.a), jaw_at(nose.b));
    let mut outline = vec![back_of_facing(&start_facing), start_facing.a];
    outline.extend(arc(start_tip, start_facing.a, nose.a));
    outline.extend([nose.a, nose.b]);
    outline.extend(arc(end_tip, nose.b, end_facing.a));
    outline.extend([end_facing.a, back_of_facing(&end_facing)]);

    // The outward normal of each outline point: the mean of its edges', the back edge left out.
    let count = outline.len();
    let mean = |points: &[V2]| points.iter().fold(V2::default(), |sum, p| sum + *p * (1.0 / points.len() as f64));
    let middle = mean(&outline);
    let edge_normal = |i: usize, j: usize| {
        let normal = (outline[j] - outline[i]).perpendicular().normalized();
        if normal.dot((outline[i] + outline[j]) * 0.5 - middle) < 0.0 { -normal } else { normal }
    };
    let normals: Vec<V2> = (0..count)
        .map(|i| {
            let before = if i > 0 { edge_normal(i - 1, i) } else { V2::default() };
            let after = if i + 1 < count { edge_normal(i, i + 1) } else { V2::default() };
            (before + after).normalized()
        })
        .collect();
    let inset: Vec<V2> = outline.iter().zip(&normals).map(|(p, normal)| *p - *normal * BEVEL).collect();

    for i in 0..count - 1 {
        let j = i + 1;
        let (p, q) = (outline[i], outline[j]);
        let (ni, nj) = (at(normals[i], 0.0), at(normals[j], 0.0));
        // The wall, the bevel above it, and the top.
        add_quad(mesh, [vertex(p, 0.0, ni), vertex(q, 0.0, nj), vertex(q, height(q) - BEVEL, nj), vertex(p, height(p) - BEVEL, ni)]);
        let (bi, bj) = ((ni + Vec3::Y).normalized(), (nj + Vec3::Y).normalized());
        let (top_i, top_j) = (vertex(inset[i], height(inset[i]), Vec3::Y), vertex(inset[j], height(inset[j]), Vec3::Y));
        add_quad(mesh, [vertex(p, height(p) - BEVEL, bi), vertex(q, height(q) - BEVEL, bj), top_j, top_i]);
    }
    let slope = (top - low) / width;
    let up = vec3((-out.x * slope) as f32, 1.0, (-out.z * slope) as f32).normalized();
    let center = mean(&inset);
    for i in 0..count {
        let (p, q) = (inset[i], inset[(i + 1) % count]);
        add_triangle(mesh, [vertex(center, height(center), up), vertex(p, height(p), up), vertex(q, height(q), up)]);
    }
}

/// The measures of a rail across it: its width, its top above the cloth, and how far down its outer side reaches.
struct RailShape {
    width: f64,
    top: f64,
    bottom: f64,
}

/// A point of a rail's outline across it: how far out, how high, and the normal there.
#[derive(Clone, Copy)]
struct Ring {
    d: f64,
    y: f64,
    normal: V2,
    ny: f64,
}

/// A straight rail: its top, the rounded outer edge, the outer side down to the apron, and the inner side. The
/// rail runs between `ends` at the cushion's back, and `out` points outward; `caps` close the ends of a rail
/// that reaches round the corners.
fn add_rail(mesh: &mut Mesh, [inner_a, inner_b]: [V2; 2], out: V2, shape: &RailShape, caps: bool) {
    const ROUND: f64 = 0.016;
    const STEPS: u32 = 6;
    let RailShape { width, top, bottom } = *shape;
    let mut profile = vec![
        Ring { d: 0.0, y: 0.0, normal: -out, ny: 0.0 },
        Ring { d: 0.0, y: top, normal: -out, ny: 0.0 },
        Ring { d: 0.0, y: top, normal: V2::default(), ny: 1.0 },
    ];
    profile.extend((0..=STEPS).map(|k| {
        let (s, c) = (std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(STEPS)).sin_cos();
        Ring { d: width - ROUND + ROUND * s, y: top - ROUND + ROUND * c, normal: out * s, ny: c }
    }));
    profile.push(Ring { d: width, y: bottom, normal: out, ny: 0.0 });

    let along = inner_b - inner_a;
    for pair in profile.windows(2).filter(|pair| (pair[0].d - pair[1].d).abs() >= 1e-9 || (pair[0].y - pair[1].y).abs() >= 1e-9) {
        let corner = |ring: Ring, s: f64| {
            vertex(inner_a + along * s + out * ring.d, ring.y, vec3(ring.normal.x as f32, ring.ny as f32, ring.normal.z as f32).normalized())
        };
        add_quad(mesh, [corner(pair[0], 0.0), corner(pair[0], 1.0), corner(pair[1], 1.0), corner(pair[1], 0.0)]);
    }
    if !caps {
        return;
    }
    for (s, sign) in [(0.0, -1.0), (1.0, 1.0)] {
        let base = inner_a + along * s;
        let normal = at(along.normalized() * sign, 0.0);
        let point = |d: f64, y: f64| vertex(base + out * d, y, normal);
        for pair in profile.windows(2) {
            add_triangle(mesh, [point(width * 0.5, bottom), point(pair[0].d, pair[0].y), point(pair[1].d, pair[1].y)]);
        }
    }
}

/// A box; without its top where the pockets hang inside it.
fn add_box(mesh: &mut Mesh, low: Vec3, high: Vec3, top: bool) {
    let corners = [
        vec3(low.x, low.y, low.z),
        vec3(high.x, low.y, low.z),
        vec3(high.x, high.y, low.z),
        vec3(low.x, high.y, low.z),
        vec3(low.x, low.y, high.z),
        vec3(high.x, low.y, high.z),
        vec3(high.x, high.y, high.z),
        vec3(low.x, high.y, high.z),
    ];
    let faces = [
        ([0, 1, 2, 3], vec3(0.0, 0.0, -1.0)),
        ([4, 5, 6, 7], vec3(0.0, 0.0, 1.0)),
        ([0, 4, 7, 3], vec3(-1.0, 0.0, 0.0)),
        ([1, 5, 6, 2], vec3(1.0, 0.0, 0.0)),
        ([0, 1, 5, 4], vec3(0.0, -1.0, 0.0)),
        ([3, 2, 6, 7], Vec3::Y),
    ];
    for (face, normal) in faces.into_iter().take(if top { 6 } else { 5 }) {
        add_quad(
            mesh,
            face.map(|corner: usize| Vertex {
                position: corners[corner],
                normal,
                uv: vec2(corners[corner].x + corners[corner].y, corners[corner].z + corners[corner].y),
            }),
        );
    }
}

/// A turned leg: a collar under the frame, a swelling, a waist, and a foot.
fn build_leg(height: f32, radius: f32) -> Mesh {
    #[rustfmt::skip]
    const OUTLINE: [(f32, f32); 14] = [
        (0.0, 0.0), (0.9, 0.0), (0.95, -0.03), (0.75, -0.06), (0.8, -0.1), (1.05, -0.3), (1.1, -0.42),
        (0.95, -0.55), (0.62, -0.72), (0.7, -0.86), (0.95, -0.92), (1.0, -0.97), (0.9, -1.0), (0.0, -1.0),
    ];
    lathe(&OUTLINE.map(|(r, y)| (r * radius, y * height)), 40, false)
}

pub fn build_table(table: &TableSpec) -> TableMeshes {
    let (half_length, half_width) = (table.length / 2.0, table.width / 2.0);
    let (cushion, rail, rail_height) = (table.cushion_width, table.rail_width, table.rail_height);
    let pool = table.kind == TableKind::Pool;
    let mut meshes = TableMeshes {
        bed: Mesh::default(),
        cushions: Mesh::default(),
        rails: Mesh::default(),
        frame: Mesh::default(),
        floor_height: if pool { -0.78 } else { -0.8 },
    };

    // The cloth, as one rectangle; the holes of the pockets are cut in the shader.
    let (x, z) = (half_length + cushion, half_width + cushion);
    add_quad(&mut meshes.bed, [v2(-x, -z), v2(x, -z), v2(x, z), v2(-x, z)].map(|corner| vertex(corner, 0.0, Vec3::Y)));

    // The cushions: the last six segments are their noses.
    for nose in &table.segments[table.segments.len() - 6..] {
        add_cushion(&mut meshes.cushions, table, nose);
    }

    // The rails: the long ones reach round the corners, the short ones fit between them.
    let rail_bottom = rail_height - 0.065;
    let shape = RailShape { width: rail, top: rail_height, bottom: rail_bottom };
    for sz in [1.0, -1.0] {
        add_rail(&mut meshes.rails, [v2(-x - rail, sz * z), v2(x + rail, sz * z)], v2(0.0, sz), &shape, true);
    }
    for sx in [1.0, -1.0] {
        add_rail(&mut meshes.rails, [v2(sx * x, -z), v2(sx * x, z)], v2(sx, 0.0), &shape, false);
    }

    // The apron under the rails, and the legs down to the floor.
    let (outer_x, outer_z) = ((x + rail) as f32, (z + rail) as f32);
    let apron = if pool { 0.17 } else { 0.21 };
    add_box(&mut meshes.frame, vec3(-outer_x + 0.012, -apron, -outer_z + 0.012), vec3(outer_x - 0.012, rail_bottom as f32, outer_z - 0.012), false);
    add_box(&mut meshes.frame, vec3(-outer_x + 0.05, -apron - 0.03, -outer_z + 0.05), vec3(outer_x - 0.05, -apron, outer_z - 0.05), true);
    let leg = build_leg(-meshes.floor_height - apron - 0.03, if pool { 0.065 } else { 0.075 });
    let (leg_x, leg_z) = (outer_x - 0.17, outer_z - 0.15);
    let mut legs = vec![(-leg_x, -leg_z), (-leg_x, leg_z), (leg_x, -leg_z), (leg_x, leg_z)];
    if !pool {
        legs.extend([(0.0, leg_z), (0.0, -leg_z)]);
    }
    for (x, z) in legs {
        append(&mut meshes.frame, &leg, &Mat4::translation(vec3(x, -apron - 0.03, z)));
    }
    meshes
}

/// A pocket's cup or net round the y axis: its rim at `top`, its bottom `depth` below the cloth.
pub fn build_pocket(radius: f32, top: f32, depth: f32) -> Mesh {
    // A cup with a rounded bottom, seen from within.
    let mut profile = vec![(radius, top), (radius, -depth * 0.45)];
    profile.extend((1..=8u8).map(|k| {
        let (s, c) = (PI / 2.0 * f32::from(k) / 8.0).sin_cos();
        (if k < 8 { radius * c } else { 0.0 }, -depth * 0.45 - depth * 0.55 * s)
    }));
    lathe(&profile, 48, true)
}

pub fn build_floor(size: f32, height: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let corner = |x: f32, z: f32| Vertex { position: vec3(x, height, z), normal: Vec3::Y, uv: vec2(x, z) };
    add_quad(&mut mesh, [corner(-size, -size), corner(size, -size), corner(size, size), corner(-size, size)]);
    mesh
}

/// A sphere of radius 1; its positions are its normals.
pub fn build_ball(rings: usize, segments: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for i in 0..=rings {
        let (theta_sin, theta_cos) = (PI * i as f32 / rings as f32).sin_cos();
        for j in 0..=segments {
            let (phi_sin, phi_cos) = (2.0 * PI * j as f32 / segments as f32).sin_cos();
            let normal = vec3(theta_sin * phi_cos, theta_cos, theta_sin * phi_sin);
            mesh.vertices.push(Vertex { position: normal, normal, uv: vec2(j as f32 / segments as f32, i as f32 / rings as f32) });
        }
    }
    for i in 0..rings {
        for j in 0..segments {
            let a = (i * (segments + 1) + j) as u32;
            let (b, c, d) = (a + 1, a + segments as u32 + 2, a + segments as u32 + 1);
            mesh.indices.extend([a, c, b, a, d, c]);
        }
    }
    wind_by_normals(&mut mesh);
    mesh
}

/// The cue from its tip at the origin along +z; uv.y is the distance from the tip.
pub fn build_cue() -> Mesh {
    // The radius along the cue: the tip, the ferrule, the shaft tapering out, the joint, the forearm, the wrap and the butt.
    #[rustfmt::skip]
    const OUTLINE: [(f32, f32); 19] = [
        (0.0, 0.0), (0.0045, 0.0), (0.0062, 0.0015), (0.0064, 0.009), (0.0066, 0.009), (0.0066, 0.03), (0.0068, 0.03),
        (0.0082, 0.3), (0.0102, 0.735), (0.0108, 0.74), (0.0108, 0.765), (0.0112, 0.77), (0.0128, 1.03), (0.0132, 1.04),
        (0.0138, 1.32), (0.0144, 1.33), (0.0148, 1.44), (0.0138, CUE_LENGTH), (0.0, CUE_LENGTH),
    ];
    // The lathe runs down y; then it is turned a quarter about x to run along +z: a rotation, which keeps the winding.
    let mut mesh = lathe(&OUTLINE.map(|(r, y)| (r, -y)), 28, false);
    for vertex in &mut mesh.vertices {
        vertex.position = vec3(vertex.position.x, vertex.position.z, -vertex.position.y);
        vertex.normal = vec3(vertex.normal.x, vertex.normal.z, -vertex.normal.y);
    }
    mesh
}
