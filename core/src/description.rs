//! Robot descriptions: a robot declared once, in a small TOML file: its buses, its devices by ID, joint names,
//! limits, home pose and URDF. Studio, the runtime, recordings and the registry all read the same file.
//!
//! Built-in descriptions live in `assets/robots/` (SO-101 follower and leader, microDuck). A customer's robot is
//! one more file in the same format.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::device::DeviceKind;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RobotDescription {
    /// Stable identifier, e.g. "so101_follower".
    pub id: String,
    /// Display name, e.g. "SO-101 follower".
    pub name: String,
    /// Robot family, e.g. "so101", "open_duck_mini".
    pub family: String,
    /// "follower", "leader" or "robot".
    #[serde(default = "default_role")]
    pub role: String,
    /// Where the control loop runs: "local" (this computer drives the bus) or "on_robot" (the robot's own computer
    /// drives it, and Studio talks to it over the network).
    #[serde(default = "default_runtime")]
    pub runtime: String,
    /// URDF, relative to the core's assets folder.
    #[serde(default)]
    pub urdf: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(rename = "bus")]
    pub buses: Vec<BusSpec>,
    #[serde(rename = "joint", default)]
    pub joints: Vec<JointSpec>,
    #[serde(rename = "device", default)]
    pub devices: Vec<DeviceSpec>,
    #[serde(default)]
    pub home: BTreeMap<String, f64>,
    #[serde(default)]
    pub safety: SafetySpec,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusSpec {
    pub name: String,
    /// "feetech_sts" today. Later: "can_piper", "hiwonder", "ros2", "ethercat".
    pub kind: String,
    #[serde(default)]
    pub baud: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointSpec {
    pub name: String,
    pub bus: String,
    pub id: u8,
    /// Encoder ticks at the joint's zero (Feetech after LeRobot-style calibration: the half turn, 2047).
    #[serde(default = "default_zero_ticks")]
    pub zero_ticks: f64,
    #[serde(default = "default_ticks_per_rev")]
    pub ticks_per_rev: f64,
    /// +1 or -1: direction of positive radians relative to positive ticks.
    #[serde(default = "default_sign")]
    pub sign: f64,
    /// Allowed range in radians (from the URDF, or the robot's own limits).
    pub min_rad: f64,
    pub max_rad: f64,
}

/// A device that is not a joint (an IMU on the servo bus, a camera, a battery).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSpec {
    pub name: String,
    pub kind: DeviceKind,
    #[serde(default)]
    pub bus: Option<String>,
    #[serde(default)]
    pub id: Option<u8>,
    #[serde(default)]
    pub model: Option<String>,
}

/// The safety controller's settings for this robot.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafetySpec {
    /// Largest goal change per loop cycle, radians.
    #[serde(default = "default_max_step")]
    pub max_step_rad: f64,
    /// A joint reading older than this is stale: stop instead of acting on it.
    #[serde(default = "default_stale_ms")]
    pub stale_after_ms: u64,
    /// No command for this long while commanding: stop (operator lost).
    #[serde(default = "default_operator_ms")]
    pub operator_timeout_ms: u64,
}

impl Default for SafetySpec {
    fn default() -> Self {
        Self { max_step_rad: default_max_step(), stale_after_ms: default_stale_ms(), operator_timeout_ms: default_operator_ms() }
    }
}

fn default_role() -> String {
    "robot".into()
}
fn default_runtime() -> String {
    "local".into()
}
fn default_zero_ticks() -> f64 {
    2047.0
}
fn default_ticks_per_rev() -> f64 {
    4096.0
}
fn default_sign() -> f64 {
    1.0
}
// SO101 Studio's limits: 60 ticks per cycle (about 5 degrees), stale after 0.2 s, operator lost after 1 s.
fn default_max_step() -> f64 {
    60.0 * std::f64::consts::TAU / 4096.0
}
fn default_stale_ms() -> u64 {
    200
}
fn default_operator_ms() -> u64 {
    1000
}

#[derive(Debug, thiserror::Error)]
pub enum DescriptionError {
    #[error("reading {0}: {1}")]
    Io(String, std::io::Error),
    #[error("parsing: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("invalid description: {0}")]
    Invalid(String),
}

impl RobotDescription {
    pub fn from_toml(text: &str) -> Result<Self, DescriptionError> {
        let d: Self = toml::from_str(text)?;
        d.check()?;
        Ok(d)
    }

    pub fn load(path: &Path) -> Result<Self, DescriptionError> {
        let text = std::fs::read_to_string(path).map_err(|e| DescriptionError::Io(path.display().to_string(), e))?;
        Self::from_toml(&text)
    }

    /// A built-in description from `assets/robots/<id>.toml`.
    pub fn builtin(id: &str) -> Result<Self, DescriptionError> {
        Self::load(&crate::assets_dir().join("robots").join(format!("{id}.toml")))
    }

    /// Ids of the built-in descriptions.
    pub fn builtin_ids() -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(crate::assets_dir().join("robots"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".toml")).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids
    }

    // `!(a < b)` on purpose: it also rejects NaN.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn check(&self) -> Result<(), DescriptionError> {
        let bad = |m: String| Err(DescriptionError::Invalid(format!("{}: {m}", self.id)));
        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return bad("id must be letters, digits and _".into());
        }
        if !["local", "on_robot"].contains(&self.runtime.as_str()) {
            return bad(format!("runtime must be local or on_robot, not {}", self.runtime));
        }
        let buses: HashSet<&str> = self.buses.iter().map(|b| b.name.as_str()).collect();
        if buses.len() != self.buses.len() {
            return bad("two buses share a name".into());
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for j in &self.joints {
            if !buses.contains(j.bus.as_str()) {
                return bad(format!("joint {} is on unknown bus {}", j.name, j.bus));
            }
            if !names.insert(j.name.as_str()) {
                return bad(format!("two joints are named {}", j.name));
            }
            if !ids.insert((j.bus.as_str(), j.id)) {
                return bad(format!("two devices have id {} on bus {}", j.id, j.bus));
            }
            if !(j.min_rad < j.max_rad) {
                return bad(format!("joint {}: min_rad must be below max_rad", j.name));
            }
            if j.sign != 1.0 && j.sign != -1.0 {
                return bad(format!("joint {}: sign must be 1 or -1", j.name));
            }
            if j.ticks_per_rev <= 0.0 {
                return bad(format!("joint {}: ticks_per_rev must be positive", j.name));
            }
        }
        for d in &self.devices {
            if let Some(b) = &d.bus {
                if !buses.contains(b.as_str()) {
                    return bad(format!("device {} is on unknown bus {b}", d.name));
                }
                if let Some(id) = d.id
                    && !ids.insert((b.as_str(), id)) {
                        return bad(format!("two devices have id {id} on bus {b}"));
                    }
            }
        }
        for (name, q) in &self.home {
            match self.joints.iter().find(|j| &j.name == name) {
                None => return bad(format!("home names unknown joint {name}")),
                Some(j) if *q < j.min_rad || *q > j.max_rad => return bad(format!("home of {name} is outside its limits")),
                _ => {}
            }
        }
        let s = &self.safety;
        if !(s.max_step_rad > 0.0) || s.stale_after_ms == 0 || s.operator_timeout_ms == 0 {
            return bad("safety values must be positive".into());
        }
        Ok(())
    }

    /// Joints on one bus, in description order.
    pub fn joints_on(&self, bus: &str) -> Vec<&JointSpec> {
        self.joints.iter().filter(|j| j.bus == bus).collect()
    }
}

impl JointSpec {
    pub fn ticks_to_rad(&self, ticks: f64) -> f64 {
        self.sign * (ticks - self.zero_ticks) * std::f64::consts::TAU / self.ticks_per_rev
    }

    pub fn rad_to_ticks(&self, rad: f64) -> f64 {
        self.zero_ticks + self.sign * rad * self.ticks_per_rev / std::f64::consts::TAU
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_load_and_check() {
        let ids = RobotDescription::builtin_ids();
        for want in ["microduck", "so101_follower", "so101_leader"] {
            assert!(ids.iter().any(|i| i == want), "{want} missing from {ids:?}");
        }
        for id in &ids {
            let d = RobotDescription::builtin(id).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(&d.id, id);
        }
        let so = RobotDescription::builtin("so101_follower").unwrap();
        let names: Vec<_> = so.joints.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, ["shoulder_pan", "shoulder_lift", "elbow_flex", "wrist_flex", "wrist_roll", "gripper"]);
        assert_eq!(so.joints.iter().map(|j| j.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
        let duck = RobotDescription::builtin("microduck").unwrap();
        assert_eq!(duck.joints.len(), 15);
        assert_eq!(duck.runtime, "on_robot");
        assert!(duck.devices.iter().any(|d| d.kind == DeviceKind::Imu && d.id == Some(200)));
    }

    #[test]
    fn builtin_limits_match_the_urdf() {
        let so = RobotDescription::builtin("so101_follower").unwrap();
        let model = crate::robot::RobotModel::load(&crate::assets_dir().join(so.urdf.as_ref().unwrap())).unwrap();
        for j in &so.joints {
            let u = model.joints.iter().find(|u| u.name == j.name).unwrap_or_else(|| panic!("{} not in URDF", j.name));
            assert!((u.lower - j.min_rad).abs() < 1e-4 && (u.upper - j.max_rad).abs() < 1e-4, "{}", j.name);
        }
    }

    #[test]
    fn ticks_round_trip() {
        let so = RobotDescription::builtin("so101_follower").unwrap();
        let j = &so.joints[0];
        assert_eq!(j.ticks_to_rad(2047.0), 0.0);
        assert!((j.ticks_to_rad(2047.0 + 1024.0) - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!((j.rad_to_ticks(j.ticks_to_rad(3000.0)) - 3000.0).abs() < 1e-9);
        let mut neg = j.clone();
        neg.sign = -1.0;
        assert!((neg.ticks_to_rad(3071.0) + std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn rejects_mistakes() {
        let ok = r#"
            id = "t"
            name = "T"
            family = "t"
            [[bus]]
            name = "a"
            kind = "feetech_sts"
            [[joint]]
            name = "j1"
            bus = "a"
            id = 1
            min_rad = -1.0
            max_rad = 1.0
        "#;
        RobotDescription::from_toml(ok).unwrap();
        for (find, replace, why) in [
            ("bus = \"a\"\n            id = 1", "bus = \"b\"\n            id = 1", "unknown bus"),
            ("min_rad = -1.0", "min_rad = 2.0", "min above max"),
            ("id = \"t\"", "id = \"t x\"", "bad id"),
            ("name = \"j1\"", "name = \"j1\"\n            colour = \"red\"", "unknown field"),
        ] {
            let text = ok.replacen(find, replace, 1);
            assert!(RobotDescription::from_toml(&text).is_err(), "{why} was accepted");
        }
        let two = format!("{ok}\n[[joint]]\nname = \"j2\"\nbus = \"a\"\nid = 1\nmin_rad = -1.0\nmax_rad = 1.0\n");
        assert!(RobotDescription::from_toml(&two).is_err(), "duplicate id was accepted");
        let home = format!("{ok}\n[home]\nj1 = 3.0\n");
        assert!(RobotDescription::from_toml(&home).is_err(), "home outside limits was accepted");
    }
}
