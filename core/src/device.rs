//! The device model: what every robot looks like to Studio, whatever bus it is on.
//!
//! A robot is a set of devices (joints first; IMUs, cameras, batteries, power rails and grippers follow) described
//! by a [`crate::description::RobotDescription`]. A driver speaks one bus (Feetech today; CAN, Hiwonder, ROS 2 and
//! EtherCAT later) and turns it into these types, in SI units, stamped on the robot's clock.

use serde::{Deserialize, Serialize};

use crate::clock::{RobotClock, Stamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Joint,
    Imu,
    Camera,
    Battery,
    PowerRail,
    Gripper,
}

/// How a joint is driven. Position is what the arms use today; velocity, torque and impedance come with drivers
/// that support them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointMode {
    /// Torque off: the joint is free (and falls under gravity).
    Off,
    Position,
}

/// One joint's latest reading. Fields a driver cannot read are `None`.
#[derive(Clone, Debug, Serialize)]
pub struct JointState {
    pub position_rad: f64,
    /// Load as a fraction of the joint's maximum, signed (-1..1).
    pub load: Option<f64>,
    pub voltage_v: Option<f64>,
    pub temperature_c: Option<f64>,
    /// The device's own status or error byte from its last reply (0 = fine).
    pub status: u8,
    /// When this reading was taken. A joint that did not answer keeps its older stamp.
    pub read_at: Stamp,
}

/// Every joint of a robot at one moment of its loop.
#[derive(Clone, Debug, Serialize)]
pub struct RobotState {
    pub t: Stamp,
    pub joints: Vec<JointState>,
}

impl RobotState {
    pub fn positions(&self) -> Vec<f64> {
        self.joints.iter().map(|j| j.position_rad).collect()
    }
}

/// What the robot should do this cycle.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Goal positions per joint, in description order; `None` leaves that joint's goal where it is.
    Positions(Vec<Option<f64>>),
}

#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("bus: {0}")]
    Bus(String),
    #[error("no reply from {0}")]
    NoReply(String),
    #[error("{0}")]
    Config(String),
}

/// A driver for a robot's joints on one bus.
pub trait JointDriver: Send {
    /// Joint names, in description order. Every vector below uses this order.
    fn joint_names(&self) -> Vec<String>;

    /// Allowed range per joint in radians: the description's limits narrowed by the device's own.
    fn limits(&self) -> Vec<(f64, f64)>;

    /// Read every joint. A joint that did not answer keeps its last value and stamp.
    fn read(&mut self, clock: &RobotClock) -> Result<Vec<JointState>, DriverError>;

    /// Send goal positions (radians). Goals are clamped to [`JointDriver::limits`].
    fn write_positions(&mut self, goals: &[Option<f64>]) -> Result<(), DriverError>;

    /// Turn torque on or off on every joint. Returns, per joint, whether the device confirmed it.
    fn set_torque(&mut self, on: bool) -> Result<Vec<bool>, DriverError>;
}
