//! Pure math: camera, frustum, shadow cascades, and light tiles. Does not touch the GPU.
use voidcam_core::glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use voidcam_core::{Camera, Error, Light, Result};

pub const SHADOW_SIZE: u32 = 2048;
pub const TILES: (u32, u32) = (32, 18);
/// Width of one lamp shadow map, and how many a frame may use: a spotlight takes one, a point light
/// six.
pub const LAMP_SIZE: u32 = 1024;
pub const LAMP_LAYERS: usize = 24;
pub const LAMP_NEAR: f32 = 0.05;
/// The farthest sun shadow distance in studs.
pub const SHADOW_FAR: f32 = 250.0;

pub struct View {
    pub position: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    /// Tangents of half the horizontal and vertical viewing angles.
    pub tan: Vec2,
    pub near: f32,
    pub far: f32,
    pub view_proj: Mat4,
    /// A point is inside when `dot(n, p) + w >= 0` for all six.
    planes: [Vec4; 6],
}

impl View {
    pub fn new(camera: &Camera, aspect: f32) -> Result<Self> {
        if !camera.position.is_finite()
            || !camera.rotation.is_finite()
            || camera.rotation.length_squared() < 1e-12
            || !camera.fov.is_finite()
            || !camera.near.is_finite()
            || !camera.far.is_finite()
        {
            return Err(Error::new(
                "The camera contains invalid numbers (NaN or infinity). Check the CFrame and FieldOfView of CurrentCamera",
            ));
        }
        let near = camera.near.max(0.001);
        let far = camera.far.max(near * 10.0);
        let basis = Mat3::from_quat(camera.rotation.normalize());
        let (right, up, forward) = (basis.x_axis, basis.y_axis, -basis.z_axis);
        let ty = (camera.fov.clamp(0.01, 3.1) * 0.5).tan();
        let tan = Vec2::new(ty * aspect, ty);
        let position = camera.position;
        let plane = |n: Vec3, through: Vec3| {
            let n = n.normalize();
            n.extend(-n.dot(through))
        };
        let planes = [
            plane(forward * tan.x + right, position),
            plane(forward * tan.x - right, position),
            plane(forward * tan.y + up, position),
            plane(forward * tan.y - up, position),
            plane(forward, position + forward * near),
            plane(-forward, position + forward * far),
        ];
        // Depth is reversed (near = 1, far = 0) so that Depth32Float precision is even.
        let depth = near / (far - near);
        let row = |axis: Vec3, scale: f32| (axis * scale).extend(-axis.dot(position) * scale);
        let along = row(forward, 1.0);
        let view_proj = Mat4::from_cols(
            row(right, 1.0 / tan.x),
            row(up, 1.0 / tan.y),
            Vec4::new(0.0, 0.0, 0.0, depth * far) - along * depth,
            along,
        )
        .transpose();
        Ok(Self {
            position,
            right,
            up,
            forward,
            tan,
            near,
            far,
            view_proj,
            planes,
        })
    }

    pub fn sees(&self, bounds: &Bounds) -> bool {
        self.planes
            .iter()
            .all(|p| p.truncate().dot(bounds.center) + p.w + bounds.reach(p.truncate()) >= 0.0)
    }

    pub fn sees_sphere(&self, center: Vec3, radius: f32) -> bool {
        self.planes
            .iter()
            .all(|p| p.truncate().dot(center) + p.w + radius >= 0.0)
    }
}

/// An oriented box in world space: center and three half axes.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub center: Vec3,
    pub axes: [Vec3; 3],
}

impl Bounds {
    pub fn new(min: Vec3, max: Vec3, m: &Mat4) -> Self {
        let half = (max - min) * 0.5;
        Self {
            center: m.transform_point3((min + max) * 0.5),
            axes: [
                m.x_axis.truncate() * half.x,
                m.y_axis.truncate() * half.y,
                m.z_axis.truncate() * half.z,
            ],
        }
    }

    /// Skinned mesh: the union of each bone's box. A vertex position is a weighted average of each
    /// bone's result, so this union is certain to contain it.
    pub fn skinned(joints: &[Option<(Vec3, Vec3)>], bones: &[Mat4]) -> Self {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for (joint, bone) in joints.iter().zip(bones) {
            let Some((min, max)) = joint else { continue };
            let b = Self::new(*min, *max, bone);
            let reach = b.axes[0].abs() + b.axes[1].abs() + b.axes[2].abs();
            low = low.min(b.center - reach);
            high = high.max(b.center + reach);
        }
        if low.x > high.x {
            (low, high) = (Vec3::ZERO, Vec3::ZERO);
        }
        Self::new(low, high, &Mat4::IDENTITY)
    }

    pub fn reach(&self, direction: Vec3) -> f32 {
        self.axes.iter().map(|a| a.dot(direction).abs()).sum()
    }
}

/// The distance limit of each cascade. `content` = the farthest visible scene content. The value
/// moves in steps so that the texel size does not change every frame.
pub fn shadow_splits(content: f32) -> Vec<f32> {
    if let Some(d) = [11.25, 22.5, 45.0].into_iter().find(|d| content <= *d) {
        return vec![d];
    }
    let far = [90.0, 180.0]
        .into_iter()
        .find(|d| content <= *d)
        .unwrap_or(SHADOW_FAR);
    vec![45.0, far]
}

pub struct Cascade {
    /// The two axes of the shadow plane and the direction toward the sun.
    axes: Mat3,
    /// The center in light space; xy is rounded to texels.
    center: Vec3,
    radius: f32,
}

impl Cascade {
    /// The sphere that encloses a frustum slice: its radius does not change when the camera turns,
    /// and its center moves by whole texels, so shadow edges do not crawl.
    pub fn fit(view: &View, near: f32, far: f32, sun: Vec3) -> Self {
        let k2 = view.tan.length_squared();
        let (along, radius) = if k2 >= (far - near) / (far + near) {
            (far, far * k2.sqrt())
        } else {
            let (sum, gap) = (far + near, far - near);
            let r2 = gap * gap + 2.0 * (far * far + near * near) * k2 + sum * sum * k2 * k2;
            (0.5 * sum * (1.0 + k2), 0.5 * r2.sqrt())
        };
        // A border of a few texels for PCF; rounding removes floating-point noise.
        let radius = (radius * (1.0 + 8.0 / SHADOW_SIZE as f32) * 16.0).ceil() / 16.0;
        let side = if sun.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
        let x = side.cross(sun).normalize();
        let axes = Mat3::from_cols(x, sun.cross(x), sun);
        let mut center = axes.transpose() * (view.position + view.forward * along);
        let texel = 2.0 * radius / SHADOW_SIZE as f32;
        center.x = (center.x / texel).floor() * texel;
        center.y = (center.y / texel).floor() * texel;
        Self {
            axes,
            center,
            radius,
        }
    }

    pub fn texel(&self) -> f32 {
        2.0 * self.radius / SHADOW_SIZE as f32
    }

    /// The highest point of an object toward the sun, if its shadow can fall into this cascade.
    pub fn casts(&self, b: &Bounds) -> Option<f32> {
        let c = self.axes.transpose() * b.center - self.center;
        let r = |axis: Vec3| self.radius + b.reach(axis);
        let top = c.z + b.reach(self.axes.z_axis);
        (c.x.abs() <= r(self.axes.x_axis)
            && c.y.abs() <= r(self.axes.y_axis)
            && top >= -self.radius)
            .then_some(top + self.center.z)
    }

    /// `top` = the largest value from [`Cascade::casts`]. Depth 0 is on the sun's side.
    pub fn matrix(&self, top: f32) -> Mat4 {
        let margin = 0.01 * self.radius + 0.1;
        let high = top.max(self.center.z + self.radius) + margin;
        let low = self.center.z - self.radius - margin;
        let depth = 1.0 / (high - low);
        let r = 1.0 / self.radius;
        Mat4::from_cols(
            (self.axes.x_axis * r).extend(-self.center.x * r),
            (self.axes.y_axis * r).extend(-self.center.y * r),
            (self.axes.z_axis * -depth).extend(high * depth),
            Vec4::W,
        )
        .transpose()
    }
}

/// Tangent of half the view of a lamp shadow map and the directions it faces. A border of a few
/// texels leaves room for PCF. Cones too wide for one flat map use six like a point light.
pub fn lamp_faces(light: &Light) -> (f32, Vec<Vec3>) {
    let border = LAMP_SIZE as f32 / (LAMP_SIZE as f32 - 8.0);
    if light.cone >= 0.5 {
        let tan = (1.0 - light.cone * light.cone).max(0.0).sqrt() / light.cone;
        let direction = light.direction.normalize_or(Vec3::NEG_Y);
        return (tan.max(0.02) * border, vec![direction]);
    }
    let sides = [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|a| [a, -a]);
    (border, sides.collect())
}

pub fn lamp_view(light: &Light, tan: f32, forward: Vec3) -> Result<View> {
    let side = if forward.y.abs() > 0.99 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let right = forward.cross(side).normalize();
    let axes = Mat3::from_cols(right, right.cross(forward), -forward);
    let camera = Camera {
        position: light.position,
        rotation: Quat::from_mat3(&axes),
        fov: 2.0 * tan.atan(),
        near: LAMP_NEAR,
        far: light.range,
    };
    View::new(&camera, 1.0)
}

/// How much a lamp matters for the image: strong, far-reaching, and near the camera first.
pub fn lamp_weight(view: &View, light: &Light) -> f32 {
    let away = (light.position.distance(view.position) - light.range).max(0.0);
    light.color.element_sum() * light.range / (1.0 + away)
}

/// The screen rectangle (left, top, width, height) that covers a lamp's range.
pub fn lamp_rect(view: &View, light: &Light, size: (u32, u32)) -> [u32; 4] {
    let to = light.position - view.position;
    let depth = to.dot(view.forward);
    let span = |side: f32, tan: f32, pixels: u32| {
        let (a, b) = slopes(side, depth, light.range, tan, 64);
        let start = a * pixels / 64;
        (start, ((b + 1) * pixels).div_ceil(64).min(pixels) - start)
    };
    let (x, w) = span(to.dot(view.right), view.tan.x, size.0);
    let (y, h) = span(-to.dot(view.up), view.tan.y, size.1);
    [x, y, w, h]
}

/// Light bits per screen tile; each tile uses `words` words. The lights must already have passed
/// the frustum.
pub fn light_tiles(view: &View, lights: &[Light]) -> (Vec<u32>, u32) {
    let words = lights.len().div_ceil(32);
    let mut tiles = vec![0u32; (TILES.0 * TILES.1) as usize * words];
    for (index, light) in lights.iter().enumerate() {
        let to = light.position - view.position;
        let depth = to.dot(view.forward);
        let x = slopes(to.dot(view.right), depth, light.range, view.tan.x, TILES.0);
        let y = slopes(-to.dot(view.up), depth, light.range, view.tan.y, TILES.1);
        for ty in y.0..=y.1 {
            for tx in x.0..=x.1 {
                let at = (ty * TILES.0 + tx) as usize * words + index / 32;
                tiles[at] |= 1 << (index % 32);
            }
        }
    }
    (tiles, words as u32)
}

/// The first and last tile a sphere covers along one screen axis.
fn slopes(side: f32, depth: f32, radius: f32, tan: f32, count: u32) -> (u32, u32) {
    let last = count - 1;
    if depth <= radius * 1.001 {
        return (0, last);
    }
    let base = depth * depth - radius * radius;
    let root = radius * (side * side + base).sqrt();
    let tile = |slope: f32| {
        let at = (slope / tan * 0.5 + 0.5) * count as f32;
        at.clamp(0.0, last as f32) as u32
    };
    (
        tile((side * depth - root) / base),
        tile((side * depth + root) / base),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(rotation: Quat) -> View {
        let camera = Camera {
            position: Vec3::new(3.0, 4.0, 5.0),
            rotation,
            ..Default::default()
        };
        View::new(&camera, 16.0 / 9.0).unwrap()
    }
    fn cube(center: Vec3) -> Bounds {
        Bounds::new(
            Vec3::splat(-0.5),
            Vec3::splat(0.5),
            &Mat4::from_translation(center),
        )
    }

    #[test]
    fn projection_reverses_depth() {
        let v = view(Quat::from_rotation_y(0.7));
        let at = |d: f32| v.view_proj * (v.position + v.forward * d).extend(1.0);
        let (near, far) = (at(v.near), at(v.far));
        assert!((near.z / near.w - 1.0).abs() < 1e-3 && (far.z / far.w).abs() < 1e-5);
        let edge = v.position + (v.forward + v.right * v.tan.x + v.up * v.tan.y) * 20.0;
        let c = v.view_proj * edge.extend(1.0);
        assert!((c.x / c.w - 1.0).abs() < 1e-3 && (c.y / c.w - 1.0).abs() < 1e-3);
        // The inverse depth formula the shader uses.
        let c = at(37.0);
        let depth = v.far / (c.z / c.w * (v.far - v.near) / v.near + 1.0);
        assert!((depth - 37.0).abs() < 0.05, "{depth}");
    }

    #[test]
    fn frustum_culls_only_outside() {
        let v = view(Quat::from_rotation_y(1.0));
        assert!(v.sees(&cube(v.position + v.forward * 10.0)));
        assert!(!v.sees(&cube(v.position - v.forward * 10.0)));
        assert!(!v.sees(&cube(v.position + v.forward * 10.0 + v.right * 40.0)));
        assert!(!v.sees(&cube(v.position + v.forward * 6000.0)));
        // A giant floor whose center is behind the camera stays visible.
        let m = Mat4::from_translation(v.position - v.forward * 100.0)
            * Mat4::from_scale(Vec3::splat(500.0));
        assert!(v.sees(&Bounds::new(Vec3::splat(-0.5), Vec3::splat(0.5), &m)));
    }

    #[test]
    fn bad_camera_is_an_error() {
        let bad = Camera {
            position: Vec3::NAN,
            ..Default::default()
        };
        assert!(View::new(&bad, 1.0).is_err());
    }

    #[test]
    fn cascade_covers_slice_and_snaps() {
        let sun = Vec3::new(0.4, 0.8, 0.45).normalize();
        for angle in [0.0f32, 0.4, 2.0] {
            let v = view(Quat::from_rotation_y(angle) * Quat::from_rotation_x(-0.3));
            for (near, far) in [(0.1, 45.0), (45.0, 250.0)] {
                let c = Cascade::fit(&v, near, far, sun);
                let m = c.matrix(f32::MIN);
                for d in [near, far] {
                    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        let ray = v.forward + v.right * v.tan.x * x + v.up * v.tan.y * y;
                        let p = m.project_point3(v.position + ray * d);
                        assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0, "{p}");
                        assert!((0.0..=1.0).contains(&p.z), "{p}");
                    }
                }
                let steps = c.center.x / c.texel();
                assert!((steps - steps.round()).abs() < 0.02);
            }
        }
    }

    #[test]
    fn cascade_radius_ignores_rotation() {
        let r = |a| Cascade::fit(&view(Quat::from_rotation_y(a)), 0.1, 45.0, Vec3::Y).radius;
        assert_eq!(r(0.0), r(1.3));
    }

    #[test]
    fn casters_above_the_slice_are_kept() {
        let v = view(Quat::IDENTITY);
        let c = Cascade::fit(&v, 0.1, 45.0, Vec3::Y);
        let above = cube(v.position + Vec3::Y * 900.0);
        let top = c.casts(&above).unwrap();
        let p = c.matrix(top).project_point3(above.center);
        assert!((0.0..1.0).contains(&p.z), "{p}");
        assert!(c.casts(&cube(v.position - Vec3::Y * 900.0)).is_none());
        assert!(c.casts(&cube(v.position + Vec3::X * 900.0)).is_none());
    }

    #[test]
    fn splits_step_with_content() {
        assert_eq!(shadow_splits(8.0), [11.25]);
        assert_eq!(shadow_splits(100.0), [45.0, 180.0]);
        assert_eq!(shadow_splits(1e6), [45.0, SHADOW_FAR]);
    }

    #[test]
    fn tiles_contain_every_lit_point() {
        let v = view(Quat::from_rotation_y(0.3));
        let light = |p: Vec3, range| Light {
            position: v.position + v.right * p.x + v.up * p.y + v.forward * p.z,
            direction: Vec3::NEG_Y,
            color: Vec3::ONE,
            range,
            cone: -1.0,
            shadows: false,
            beam: 0.0,
        };
        let mut lights = vec![light(Vec3::new(500.0, 0.0, 400.0), 1.0); 40];
        lights[0] = light(Vec3::new(4.0, 2.0, 20.0), 5.0);
        lights[35] = light(Vec3::new(-1.0, -3.0, 6.0), 4.0);
        lights[36] = light(Vec3::new(0.0, 0.0, 2.0), 4.0);
        let (tiles, words) = light_tiles(&v, &lights);
        assert_eq!(words, 2);
        for index in [0usize, 35, 36] {
            let l = lights[index];
            for i in 0..2000 {
                let (a, b) = (i as f32 * 2.399_963, i as f32 / 1000.0 - 1.0);
                let dir = Vec3::new(
                    a.cos() * (1.0 - b * b).sqrt(),
                    b,
                    a.sin() * (1.0 - b * b).sqrt(),
                );
                let c = v.view_proj * (l.position + dir * l.range * 0.999).extend(1.0);
                let (x, y) = (c.x / c.w, c.y / c.w);
                if c.w <= 0.0 || x.abs() >= 1.0 || y.abs() >= 1.0 {
                    continue;
                }
                let tx = ((x * 0.5 + 0.5) * TILES.0 as f32) as u32;
                let ty = ((0.5 - y * 0.5) * TILES.1 as f32) as u32;
                let word = tiles[((ty * TILES.0 + tx) * words) as usize + index / 32];
                assert!(
                    word >> (index % 32) & 1 == 1,
                    "light {index} tile {tx},{ty}"
                );
            }
        }
        // A small light must not switch on the whole screen.
        assert!(tiles.iter().step_by(2).filter(|w| **w & 1 == 1).count() < 400);
        assert_eq!(light_tiles(&v, &[]), (vec![], 0));
    }

    #[test]
    fn skinned_bounds_follow_bones() {
        let joints = [
            Some((Vec3::ZERO, Vec3::ONE)),
            None,
            Some((Vec3::ZERO, Vec3::ONE)),
        ];
        let bones = [
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::splat(1e6)),
            Mat4::from_translation(Vec3::X * 10.0),
        ];
        let b = Bounds::skinned(&joints, &bones);
        assert!((b.center.x - 5.5).abs() < 1e-4 && (b.reach(Vec3::X) - 5.5).abs() < 1e-4);
    }
}
