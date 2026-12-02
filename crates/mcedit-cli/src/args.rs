use glam::{IVec3, Vec3};
use mcedit_core::{BoundingBox, DimensionId};
use serde::{Deserialize, Serialize};

/// Cursor over CLI argument slices with helpful error messages.
pub struct ArgCursor<'a> {
    args: &'a [String],
    idx: usize,
}

impl<'a> ArgCursor<'a> {
    pub fn new(args: &'a [String]) -> Self {
        Self { args, idx: 0 }
    }

    pub fn next(&mut self) -> Option<&'a str> {
        let s = self.args.get(self.idx).map(String::as_str);
        if s.is_some() {
            self.idx += 1;
        }
        s
    }

    pub fn next_value(&mut self, flag: &str) -> Result<&'a str, String> {
        self.next()
            .ok_or_else(|| format!("missing value for {flag}"))
    }

    pub fn parse_next<T: std::str::FromStr>(&mut self, flag: &str) -> Result<T, String>
    where
        T::Err: std::fmt::Display,
    {
        let raw = self.next_value(flag)?;
        raw.parse::<T>()
            .map_err(|e| format!("invalid value '{raw}' for {flag}: {e}"))
    }
}

pub fn parse_vec3(s: &str) -> Result<Vec3, String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!("expected 'x,y,z' coordinates, got '{s}'"));
    }
    let x = parts[0]
        .parse::<f32>()
        .map_err(|e| format!("invalid x in '{s}': {e}"))?;
    let y = parts[1]
        .parse::<f32>()
        .map_err(|e| format!("invalid y in '{s}': {e}"))?;
    let z = parts[2]
        .parse::<f32>()
        .map_err(|e| format!("invalid z in '{s}': {e}"))?;
    Ok(Vec3::new(x, y, z))
}

pub fn parse_ivec3(s: &str) -> Result<IVec3, String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!("expected 'x,y,z' integer coordinates, got '{s}'"));
    }
    let x = parts[0]
        .parse::<i32>()
        .map_err(|e| format!("invalid x in '{s}': {e}"))?;
    let y = parts[1]
        .parse::<i32>()
        .map_err(|e| format!("invalid y in '{s}': {e}"))?;
    let z = parts[2]
        .parse::<i32>()
        .map_err(|e| format!("invalid z in '{s}': {e}"))?;
    Ok(IVec3::new(x, y, z))
}

pub fn parse_xz(s: &str) -> Result<(i32, i32), String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(format!("expected 'x,z' coordinates, got '{s}'"));
    }
    let x = parts[0]
        .parse::<i32>()
        .map_err(|e| format!("invalid x in '{s}': {e}"))?;
    let z = parts[1]
        .parse::<i32>()
        .map_err(|e| format!("invalid z in '{s}': {e}"))?;
    Ok((x, z))
}

pub fn parse_f32_pair(s: &str) -> Result<(f32, f32), String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(format!("expected 'u,v' pair, got '{s}'"));
    }
    let a = parts[0]
        .parse::<f32>()
        .map_err(|e| format!("invalid first value in '{s}': {e}"))?;
    let b = parts[1]
        .parse::<f32>()
        .map_err(|e| format!("invalid second value in '{s}': {e}"))?;
    Ok((a, b))
}

/// Parses an inclusive block box `"x1,y1,z1..x2,y2,z2"` (or `"x1,y1,z1:x2,y2,z2"`).
pub fn parse_box(s: &str) -> Result<BoundingBox, String> {
    let (a, b) = s
        .split_once("..")
        .or_else(|| s.split_once(':'))
        .ok_or_else(|| format!("expected box 'x1,y1,z1..x2,y2,z2', got '{s}'"))?;
    let p1 = parse_ivec3(a)?;
    let p2 = parse_ivec3(b)?;
    Ok(BoundingBox::from_corners_inclusive(p1, p2))
}

pub fn parse_dim(s: &str) -> Result<DimensionId, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "overworld" | "ow" | "0" => Ok(DimensionId::Overworld),
        "nether" | "the_nether" | "-1" => Ok(DimensionId::Nether),
        "end" | "the_end" | "1" => Ok(DimensionId::End),
        other => other
            .parse::<i32>()
            .map(DimensionId::from_id)
            .map_err(|_| format!("invalid dimension '{s}' (use overworld, nether, end, or integer id)")),
    }
}

pub fn dim_slug(dim: DimensionId) -> String {
    match dim {
        DimensionId::Overworld => "overworld".to_string(),
        DimensionId::Nether => "nether".to_string(),
        DimensionId::End => "end".to_string(),
        DimensionId::Custom(id) => id.to_string(),
    }
}

/// Case-insensitive ASCII glob matching supporting `*` and `?`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let t: Vec<u8> = text.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// Named camera angles for `--angle` and multi-view contact sheets (`--views`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewPreset {
    IsoNw,
    IsoNe,
    IsoSw,
    IsoSe,
    North,
    South,
    East,
    West,
    Top,
    Front,
    Back,
    Left,
    Right,
}

impl ViewPreset {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "iso-nw" | "isonw" | "nw" => Ok(Self::IsoNw),
            "iso-ne" | "isone" | "ne" => Ok(Self::IsoNe),
            "iso-sw" | "isosw" | "sw" => Ok(Self::IsoSw),
            "iso-se" | "isose" | "se" => Ok(Self::IsoSe),
            "north" | "n" => Ok(Self::North),
            "south" | "s" => Ok(Self::South),
            "east" | "e" => Ok(Self::East),
            "west" | "w" => Ok(Self::West),
            "top" | "overhead" | "up" => Ok(Self::Top),
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            _ => Err(format!(
                "unknown view preset '{s}' (valid: iso-nw, iso-ne, iso-sw, iso-se, north, south, east, west, top, front, back, left, right)"
            )),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::IsoNw => "ISO-NW",
            Self::IsoNe => "ISO-NE",
            Self::IsoSw => "ISO-SW",
            Self::IsoSe => "ISO-SE",
            Self::North => "NORTH",
            Self::South => "SOUTH",
            Self::East => "EAST",
            Self::West => "WEST",
            Self::Top => "TOP",
            Self::Front => "FRONT",
            Self::Back => "BACK",
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }

    /// Unit vector pointing from the target toward the camera position.
    pub fn offset_dir(self) -> Vec3 {
        match self {
            Self::IsoNw => Vec3::new(-1.0, 0.85, -1.0).normalize(),
            Self::IsoNe => Vec3::new(1.0, 0.85, -1.0).normalize(),
            Self::IsoSw => Vec3::new(-1.0, 0.85, 1.0).normalize(),
            Self::IsoSe => Vec3::new(1.0, 0.85, 1.0).normalize(),
            Self::North | Self::Back => Vec3::new(0.0, 0.35, -1.0).normalize(),
            Self::South | Self::Front => Vec3::new(0.0, 0.35, 1.0).normalize(),
            Self::East | Self::Right => Vec3::new(1.0, 0.35, 0.0).normalize(),
            Self::West | Self::Left => Vec3::new(-1.0, 0.35, 0.0).normalize(),
            Self::Top => Vec3::new(0.0, 1.0, 0.02).normalize(),
        }
    }
}
