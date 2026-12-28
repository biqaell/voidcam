//! Spatial math for `check`: camera view, mesh point positions, and inside-object tests.

use panggung_core::glam::{Affine3A, Mat4, Vec3};
use panggung_core::{Assets, Camera, Draw, MeshData};

/// Points examined per mesh; large meshes are sampled so `check` stays fast.
const MAX_POINTS: usize = 4000;

pub struct View {
    to_camera: Affine3A,
    /// Tangents of half the horizontal and vertical viewing angles.
    slope: (f32, f32),
}

impl View {
    pub fn new(camera: &Camera, size: (u32, u32)) -> Self {
        let tall = (camera.fov / 2.0).tan();
        Self {
            to_camera: Affine3A::from_rotation_translation(camera.rotation, camera.position)
                .inverse(),
            slope: (tall * size.0 as f32 / size.1 as f32, tall),
        }
    }

    /// This sphere is at least partly on screen.
    pub fn sees(&self, center: Vec3, radius: f32) -> bool {
        let p = self.to_camera.transform_point3(center);
        let depth = -p.z;
        let side = |offset: f32, slope: f32| {
            // Distance to the side planes, not the difference on screen, so it also holds close to
            // the camera.
            (offset.abs() - depth * slope) / (1.0 + slope * slope).sqrt() <= radius
        };
        depth + radius > 0.0 && side(p.x, self.slope.0) && side(p.y, self.slope.1)
    }
}

/// Mesh points in world space, already following the bones.
pub fn points(draw: &Draw, mesh: &MeshData) -> Vec<Vec3> {
    let stride = mesh.vertices.len().div_ceil(MAX_POINTS).max(1);
    mesh.vertices
        .iter()
        .step_by(stride)
        .map(|v| match &draw.skin {
            Some(bones) => v
                .joints
                .iter()
                .zip(v.weights.to_array())
                .filter(|(_, w)| *w > 0.0)
                .filter_map(|(j, w)| Some(bones.get(*j as usize)?.transform_point3(v.position) * w))
                .sum(),
            None => draw.transform.transform_point3(v.position),
        })
        .collect()
}

/// Center and radius that enclose one draw.
pub fn ball(draw: &Draw, assets: &Assets) -> Option<(Vec3, f32)> {
    let mesh = assets.meshes.get(&draw.mesh)?;
    if draw.skin.is_some() {
        let all = points(draw, mesh);
        let (min, max) = all
            .iter()
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| {
                (a.min(*p), b.max(*p))
            });
        return (!all.is_empty()).then(|| ((min + max) / 2.0, (max - min).length() / 2.0));
    }
    let center = (mesh.min + mesh.max) / 2.0;
    let half = (mesh.max - mesh.min) / 2.0;
    let m = &draw.transform;
    let radius = Vec3::new(
        m.x_axis.truncate().length() * half.x,
        m.y_axis.truncate().length() * half.y,
        m.z_axis.truncate().length() * half.z,
    )
    .length();
    Some((m.transform_point3(center), radius))
}

/// This point is inside a solid object. The hollow of a room does not count: what matters is
/// whether the first surface hit is seen from behind.
pub fn contains(draw: &Draw, mesh: &MeshData, point: Vec3) -> bool {
    if draw.skin.is_some() || draw.transform.determinant().abs() < 1e-9 {
        return false;
    }
    let p = draw.transform.inverse().transform_point3(point);
    if p.cmplt(mesh.min).any() || p.cmpgt(mesh.max).any() {
        return false;
    }
    // Slanted directions so that a ray does not run exactly along a box edge; both must agree.
    [Vec3::new(0.31, 0.87, 0.38), Vec3::new(-0.52, -0.23, 0.82)]
        .iter()
        .all(|d| leaves(mesh, p, *d))
}

/// The nearest surface along `d` faces away from the origin, so the ray is leaving an object.
fn leaves(mesh: &MeshData, from: Vec3, d: Vec3) -> bool {
    let mut nearest = (f32::INFINITY, false);
    for t in mesh.indices.as_chunks::<3>().0 {
        let [Some(a), Some(b), Some(c)] = t.map(|i| mesh.vertices.get(i as usize)) else {
            continue;
        };
        let (a, b, c) = (a.position, b.position, c.position);
        let (u, v) = (b - a, c - a);
        let q = d.cross(v);
        let det = u.dot(q);
        if det.abs() < 1e-12 {
            continue;
        }
        let s = from - a;
        let x = s.dot(q) / det;
        let r = s.cross(u);
        let y = d.dot(r) / det;
        let far = v.dot(r) / det;
        if x >= 0.0 && y >= 0.0 && x + y <= 1.0 && far > 0.0 && far < nearest.0 {
            nearest = (far, det < 0.0);
        }
    }
    nearest.1
}

/// The flat area on top of a block that lies level: the height of its top face and the space for
/// the horizontal test.
pub struct Floor {
    pub top: f32,
    inverse: Mat4,
    up: usize,
}

impl Floor {
    /// `None` when the block is tilted or narrower than `least` studs.
    pub fn of(transform: &Mat4, least: f32) -> Option<Self> {
        let axes = [transform.x_axis, transform.y_axis, transform.z_axis].map(|a| a.truncate());
        let up = (0..3).find(|i| axes[*i].normalize_or_zero().y.abs() > 0.9995)?;
        let wide = (0..3)
            .filter(|i| *i != up)
            .all(|i| axes[i].length() >= least);
        wide.then(|| Self {
            top: transform.w_axis.y + axes[up].length() / 2.0,
            inverse: transform.inverse(),
            up,
        })
    }

    pub fn covers(&self, p: Vec3) -> bool {
        let local = self.inverse.transform_point3(p).to_array();
        (0..3).all(|i| i == self.up || local[i].abs() <= 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use panggung_core::Material;
    use panggung_core::glam::{Quat, Vec4};

    fn draw(transform: Mat4) -> Draw {
        Draw {
            id: None,
            mesh: "x".into(),
            transform,
            material: Material::default(),
            skin: None,
            cast_shadow: true,
            outline: Vec4::ZERO,
            fill: Vec4::ZERO,
        }
    }

    #[test]
    fn solid_contains_but_room_does_not() {
        let big = draw(Mat4::from_scale(Vec3::splat(10.0)));
        let block = panggung_model::shape("Block").unwrap();
        assert!(contains(&big, &block, Vec3::new(1.0, 2.0, -3.0)));
        assert!(!contains(&big, &block, Vec3::new(6.0, 0.0, 0.0)));
        // A room: a box whose faces point inward.
        let mut room = block.clone();
        room.indices
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .for_each(|t| t.swap(0, 1));
        assert!(!contains(&big, &room, Vec3::ZERO));
        let ball = panggung_model::shape("Ball").unwrap();
        assert!(!contains(&big, &ball, Vec3::splat(4.5)));
        assert!(contains(&big, &ball, Vec3::splat(2.0)));
    }

    #[test]
    fn view_and_floor() {
        let view = View::new(&Camera::default(), (1280, 720));
        assert!(view.sees(Vec3::ZERO, 0.1));
        assert!(!view.sees(Vec3::new(0.0, 5.0, 20.0), 1.0));
        assert!(view.sees(Vec3::new(0.0, 5.0, 15.5), 1.0));
        assert!(!view.sees(Vec3::new(100.0, 5.0, 0.0), 1.0));

        let at = Mat4::from_scale_rotation_translation(
            Vec3::new(40.0, 1.0, 20.0),
            Quat::from_rotation_y(1.0),
            Vec3::ZERO,
        );
        let floor = Floor::of(&at, 8.0).unwrap();
        assert!((floor.top - 0.5).abs() < 1e-5);
        assert!(floor.covers(Vec3::new(0.0, 50.0, 0.0)));
        assert!(!floor.covers(Vec3::new(30.0, 0.0, 0.0)));
        assert!(Floor::of(&(Mat4::from_rotation_x(0.2) * at), 8.0).is_none());
        assert!(Floor::of(&Mat4::from_scale(Vec3::splat(3.0)), 8.0).is_none());
    }
}
