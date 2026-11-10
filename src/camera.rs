//! A camera circling a point over the table. Its moves are eased: dragging, zooming and the views set where it
//! heads. From behind the ball it looks along the aim; over the table it takes it in whole, at an angle or from
//! straight above.

use crate::math::{Mat4, PI, Vec2, Vec3, vec2, vec3};

const MIN_PITCH: f32 = 0.1;
const MAX_PITCH: f32 = 1.5703;
const OVERVIEW_PITCH: f32 = 0.98;
const BEHIND_PITCH: f32 = 0.3;
const FIELD_OF_VIEW: f32 = 0.6;
const MIN_ASPECT: f32 = 1.55; // of the space for the table, below which the view widens
const EASE: f32 = 7.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Overview,
    Behind,
    Top,
}

impl CameraMode {
    pub const ALL: [CameraMode; 3] = [CameraMode::Overview, CameraMode::Behind, CameraMode::Top];
}

/// The angle nearest to `current` that points the same way as `angle`.
fn unwrap(mut angle: f32, current: f32) -> f32 {
    while angle - current > PI {
        angle -= 2.0 * PI;
    }
    while angle - current < -PI {
        angle += 2.0 * PI;
    }
    angle
}

/// Where the camera is, or where it heads.
#[derive(Clone, Copy)]
struct Pose {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    shift: f32,
    space: f32,
}

pub struct TableCamera {
    mode: CameraMode,
    width: f32,
    reach: f32,
    pose: Pose,
    goal: Pose,
    ball: Vec3,
    aim_yaw: f32,
}

impl TableCamera {
    /// A camera over a table: the table's width between the cushions and how far the rails reach from its middle
    /// along its length.
    pub fn new(width: f32, reach: f32) -> TableCamera {
        let pose = Pose { target: Vec3::ZERO, yaw: 0.0, pitch: 1.0, distance: 4.0, shift: 0.0, space: 1.0 };
        let mut camera = TableCamera { mode: CameraMode::Overview, width, reach, pose, goal: pose, ball: Vec3::ZERO, aim_yaw: 0.0 };
        camera.set_table(width, reach);
        camera
    }

    /// Another table: the view of the mode, taken at once.
    pub fn set_table(&mut self, width: f32, reach: f32) {
        self.width = width;
        self.reach = reach;
        self.reset();
        self.pose = self.goal;
    }

    pub fn mode(&self) -> CameraMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: CameraMode) {
        self.mode = mode;
        self.reset();
    }

    /// Back to the view of its mode.
    pub fn reset(&mut self) {
        match self.mode {
            CameraMode::Overview => {
                self.goal.target = vec3(0.0, 0.0, 0.04 * self.width);
                self.goal.yaw = unwrap(0.0, self.goal.yaw);
                self.goal.pitch = OVERVIEW_PITCH;
                self.goal.distance = 2.45 * self.reach;
            }
            CameraMode::Top => {
                self.goal.target = Vec3::ZERO;
                self.goal.yaw = unwrap(0.0, self.goal.yaw);
                self.goal.pitch = MAX_PITCH;
                self.goal.distance = 2.3 * self.reach;
            }
            CameraMode::Behind => {
                self.goal.pitch = BEHIND_PITCH;
                self.goal.distance = 0.42 * self.reach + 0.5;
                self.follow(self.ball, vec2(-self.aim_yaw.sin(), -self.aim_yaw.cos()), false);
            }
        }
    }

    /// In the view from behind: the ball struck and the direction of the aim, looked along; `instant` without
    /// easing there.
    pub fn follow(&mut self, ball: Vec3, aim: Vec2, instant: bool) {
        self.ball = ball;
        let length = aim.length();
        if length < 1e-6 {
            return;
        }
        self.aim_yaw = (-aim.x).atan2(-aim.y);
        if self.mode != CameraMode::Behind {
            return;
        }
        let ahead = 0.16 * self.reach;
        self.goal.target = ball + vec3(aim.x / length * ahead, 0.0, aim.y / length * ahead);
        self.goal.yaw = unwrap(self.aim_yaw, self.goal.yaw);
        if self.goal.pitch > 0.75 {
            self.goal.pitch = BEHIND_PITCH;
        }
        if instant {
            self.pose = self.goal;
        }
    }

    /// While the balls roll, the view from behind rises to see more of the table.
    pub fn lift(&mut self) {
        if self.mode != CameraMode::Behind {
            return;
        }
        self.goal.pitch = self.goal.pitch.max(0.62);
        self.goal.distance = (self.goal.distance * 1.3).max(0.9 * self.reach);
        self.goal.target = self.goal.target.lerp(Vec3::ZERO, 0.35);
    }

    pub fn rotate(&mut self, yaw: f32, pitch: f32) {
        self.goal.yaw += yaw;
        self.goal.pitch = (self.goal.pitch + pitch).clamp(MIN_PITCH, MAX_PITCH);
        if self.mode == CameraMode::Top {
            self.mode = CameraMode::Overview;
        }
    }

    pub fn zoom(&mut self, steps: f32) {
        self.goal.distance = (self.goal.distance * 0.88f32.powf(steps)).clamp(0.3 * self.reach, 4.2 * self.reach);
    }

    /// The share of the window's width left for the table beside the panel: the view centers on it, and widens
    /// when it is narrow, so the whole table stays in sight.
    pub fn set_space(&mut self, share: f32) {
        self.goal.shift = (share - 1.0) / 2.0;
        self.goal.space = share;
    }

    pub fn update(&mut self, seconds: f32) {
        let ease = 1.0 - (-seconds * EASE).exp();
        self.pose.target = self.pose.target.lerp(self.goal.target, ease);
        self.pose.yaw += (self.goal.yaw - self.pose.yaw) * ease;
        self.pose.pitch += (self.goal.pitch - self.pose.pitch) * ease;
        // The distance eases by ratio, so that zooming feels the same near and far.
        self.pose.distance *= (self.goal.distance / self.pose.distance).powf(ease);
        self.pose.shift += (self.goal.shift - self.pose.shift) * ease;
        self.pose.space += (self.goal.space - self.pose.space) * ease;
    }

    pub fn moving(&self) -> bool {
        (self.goal.target - self.pose.target).length() > 1e-4
            || (self.goal.yaw - self.pose.yaw).abs() > 1e-4
            || (self.goal.pitch - self.pose.pitch).abs() > 1e-4
            || (self.goal.distance / self.pose.distance - 1.0).abs() > 1e-4
            || (self.goal.shift - self.pose.shift).abs() > 1e-4
            || (self.goal.space - self.pose.space).abs() > 1e-4
    }

    pub fn eye(&self) -> Vec3 {
        let (yaw_sin, yaw_cos) = self.pose.yaw.sin_cos();
        let (pitch_sin, pitch_cos) = self.pose.pitch.sin_cos();
        self.pose.target + vec3(yaw_sin * pitch_cos, pitch_sin, yaw_cos * pitch_cos) * self.pose.distance
    }

    pub fn view(&self) -> Mat4 {
        // Looking straight down, "up" on the screen points away from the eye's side of the table.
        let (yaw_sin, yaw_cos) = self.pose.yaw.sin_cos();
        let (pitch_sin, pitch_cos) = self.pose.pitch.sin_cos();
        let up = vec3(-yaw_sin * pitch_sin, pitch_cos, -yaw_cos * pitch_sin).normalized();
        Mat4::look_at(self.eye(), self.pose.target, up)
    }

    pub fn projection(&self, aspect: f32) -> Mat4 {
        let widen = (MIN_ASPECT / (aspect * self.pose.space)).max(1.0);
        let mut projection = Mat4::perspective(2.0 * ((FIELD_OF_VIEW / 2.0).tan() * widen).atan(), aspect, 0.01 * self.reach, 16.0 * self.reach);
        projection.set(0, 2, -2.0 * self.pose.shift); // shift in normalized coordinates, which span 2
        projection
    }

    /// The ray through a point of the window, in pixels from the top left: its origin and its direction.
    pub fn ray(&self, x: f32, y: f32, width: f32, height: f32) -> (Vec3, Vec3) {
        let inverse = (self.projection(width / height.max(1.0)) * self.view()).inverse();
        let (nx, ny) = (x / width * 2.0 - 1.0, 1.0 - y / height * 2.0);
        let near = inverse.transform_point(vec3(nx, ny, -1.0));
        let far = inverse.transform_point(vec3(nx, ny, 1.0));
        (near, (far - near).normalized())
    }

    /// A point of the scene in pixels from the window's top left; none behind the camera.
    pub fn to_screen(&self, point: Vec3, width: f32, height: f32) -> Option<Vec2> {
        let clip = self.projection(width / height.max(1.0)) * self.view() * point.extend(1.0);
        (clip.w > 1e-6).then(|| vec2((clip.x / clip.w + 1.0) / 2.0 * width, (1.0 - clip.y / clip.w) / 2.0 * height))
    }
}
