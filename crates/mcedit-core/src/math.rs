use glam::{IVec2, IVec3, Vec3};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkPos(pub IVec2);

impl PartialOrd for ChunkPos {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ChunkPos {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.0.x, self.0.y).cmp(&(other.0.x, other.0.y))
    }
}

impl ChunkPos {
    pub const fn new(cx: i32, cz: i32) -> Self {
        Self(IVec2::new(cx, cz))
    }

    pub const fn cx(self) -> i32 {
        self.0.x
    }

    pub const fn cz(self) -> i32 {
        self.0.y
    }

    pub fn region_pos(self) -> (i32, i32) {
        (self.0.x.div_euclid(32), self.0.y.div_euclid(32))
    }

    pub fn region_local(self) -> (usize, usize) {
        (
            self.0.x.rem_euclid(32) as usize,
            self.0.y.rem_euclid(32) as usize,
        )
    }

    pub const fn world_origin(self) -> IVec3 {
        IVec3::new(self.0.x * 16, 0, self.0.y * 16)
    }
}

/// Face directions matching legacy `pymclevel/faces.py` index ordering (0..6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Face {
    East = 0,  // +X (RIGHT)
    West = 1,  // -X (LEFT)
    Up = 2,    // +Y (TOP)
    Down = 3,  // -Y (BOTTOM)
    South = 4, // +Z (BACKWARD)
    North = 5, // -Z (FORWARD)
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::East,
        Face::West,
        Face::Up,
        Face::Down,
        Face::South,
        Face::North,
    ];

    pub const fn normal(self) -> IVec3 {
        match self {
            Face::East => IVec3::new(1, 0, 0),
            Face::West => IVec3::new(-1, 0, 0),
            Face::Up => IVec3::new(0, 1, 0),
            Face::Down => IVec3::new(0, -1, 0),
            Face::South => IVec3::new(0, 0, 1),
            Face::North => IVec3::new(0, 0, -1),
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Face::East => Face::West,
            Face::West => Face::East,
            Face::Up => Face::Down,
            Face::Down => Face::Up,
            Face::South => Face::North,
            Face::North => Face::South,
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    /// Axis index: `0` = X (East/West), `1` = Y (Up/Down), `2` = Z (South/North).
    pub const fn axis(self) -> usize {
        match self {
            Face::East | Face::West => 0,
            Face::Up | Face::Down => 1,
            Face::South | Face::North => 2,
        }
    }

    /// True for the `+` side (`max` bound) of the axis (`East`, `Up`, `South`).
    pub const fn is_max_side(self) -> bool {
        matches!(self, Face::East | Face::Up | Face::South)
    }

    pub const fn from_axis_side(axis: usize, is_max: bool) -> Self {
        match (axis, is_max) {
            (0, true) => Face::East,
            (0, false) => Face::West,
            (1, true) => Face::Up,
            (1, false) => Face::Down,
            (_, true) => Face::South,
            (_, false) => Face::North,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Face::East => "east",
            Face::West => "west",
            Face::Up => "up",
            Face::Down => "down",
            Face::South => "south",
            Face::North => "north",
        }
    }
}

/// Half-open axis-aligned integer bounding box `[min, max)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BoundingBox {
    pub min: IVec3,
    pub max: IVec3,
}

impl BoundingBox {
    pub fn from_min_max(a: IVec3, b: IVec3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    pub fn from_corners_inclusive(a: IVec3, b: IVec3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b) + IVec3::ONE,
        }
    }

    pub fn from_origin_size(origin: IVec3, size: IVec3) -> Self {
        let end = origin + size;
        Self::from_min_max(origin, end)
    }

    pub fn size(self) -> IVec3 {
        (self.max - self.min).max(IVec3::ZERO)
    }

    pub fn is_empty(self) -> bool {
        self.min.x >= self.max.x || self.min.y >= self.max.y || self.min.z >= self.max.z
    }

    pub fn volume(self) -> u64 {
        let s = self.size();
        (s.x as u64) * (s.y as u64) * (s.z as u64)
    }

    pub fn contains(self, pos: IVec3) -> bool {
        pos.x >= self.min.x
            && pos.x < self.max.x
            && pos.y >= self.min.y
            && pos.y < self.max.y
            && pos.z >= self.min.z
            && pos.z < self.max.z
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn expand(self, amount: i32) -> Self {
        Self {
            min: self.min - IVec3::splat(amount),
            max: self.max + IVec3::splat(amount),
        }
    }

    pub fn shift(self, delta: IVec3) -> Self {
        Self {
            min: self.min + delta,
            max: self.max + delta,
        }
    }

    pub fn chunk_bounds(self) -> (ChunkPos, ChunkPos) {
        if self.is_empty() {
            return (ChunkPos::new(0, 0), ChunkPos::new(-1, -1));
        }
        let min_c = ChunkPos::new(self.min.x.div_euclid(16), self.min.z.div_euclid(16));
        let max_c = ChunkPos::new(
            (self.max.x - 1).div_euclid(16),
            (self.max.z - 1).div_euclid(16),
        );
        (min_c, max_c)
    }

    pub fn iter_chunks(self) -> impl Iterator<Item = ChunkPos> {
        let (min_c, max_c) = self.chunk_bounds();
        (min_c.cx()..=max_c.cx())
            .flat_map(move |cx| (min_c.cz()..=max_c.cz()).map(move |cz| ChunkPos::new(cx, cz)))
    }

    /// Port of MCEdit-Unified's `EditorTool.boxFaceUnderCursor`:
    /// Intersects the cursor ray with all 6 box faces and picks the nearest face, EXCEPT when
    /// the hit point lies within `edge_factor` (0.1) of a silhouette edge whose adjacent face
    /// faces away from the camera — in which case it clicks through to the opposite/far face
    /// (allowing every face, including the bottom or back, to be grabbed from any camera angle).
    pub fn box_face_under_cursor(
        self,
        camera_pos: Vec3,
        mouse_ray_dir: Vec3,
        camera_forward: Vec3,
        edge_factor: f32,
    ) -> Option<(Face, Vec3)> {
        let bmin = self.min.as_vec3();
        let bmax = self.max.as_vec3();
        let size = bmax - bmin;

        let mut hits: Vec<(f32, Face, Vec3)> = Vec::with_capacity(6);
        for dim in 0..3 {
            let dim1 = (dim + 1) % 3;
            let dim2 = (dim + 2) % 3;
            let nd = mouse_ray_dir[dim];
            if nd.abs() <= 1e-8 {
                continue;
            }
            let neg = nd < 0.0;
            for (is_max, plane_coord) in [(true, bmax[dim]), (false, bmin[dim])] {
                let d = plane_coord - camera_pos[dim];
                if d >= 0.0 || (neg && d <= 0.0) {
                    let scale = d / nd;
                    if scale < 0.0 {
                        continue;
                    }
                    let pt = camera_pos + mouse_ray_dir * scale;
                    if pt[dim1] >= bmin[dim1]
                        && pt[dim1] <= bmax[dim1]
                        && pt[dim2] >= bmin[dim2]
                        && pt[dim2] <= bmax[dim2]
                    {
                        let dist_sq = (pt - camera_pos).length_squared();
                        hits.push((dist_sq, Face::from_axis_side(dim, is_max), pt));
                    }
                }
            }
        }

        if hits.is_empty() {
            return None;
        }

        let &(_, near_face, near_pt) = hits
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let &(_, far_face, far_pt) = hits
            .iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))?;

        let dim = near_face.axis();
        let dim1 = (dim + 1) % 3;
        let dim2 = (dim + 2) % 3;

        for d in [dim1, dim2] {
            let edge_width = size[d] * edge_factor;
            let mut facenormal = Vec3::ZERO;
            let mut camera_behind = false;

            if near_pt[d] - bmin[d] < edge_width {
                facenormal[d] = -1.0;
                camera_behind = camera_pos[d] - bmin[d] > 0.0;
            }
            if near_pt[d] - bmax[d] > -edge_width {
                facenormal[d] = 1.0;
                camera_behind = camera_pos[d] - bmax[d] < 0.0;
            }

            if facenormal.dot(camera_forward) > 0.0 || camera_behind {
                return Some((far_face, far_pt));
            }
        }

        Some((near_face, near_pt))
    }
}
