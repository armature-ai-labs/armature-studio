//! Feetech serial-bus servos (SO-101 arms, the microDuck's bus): protocol, bus, simulated bus, and the joint
//! driver that turns them into the device model.

pub mod bus;
pub mod protocol;
pub mod sim;

use std::time::Duration;

use bus::{BusError, FeetechBus, Transport};
use protocol::{reg, sign_magnitude, u16_le, Status};

use crate::clock::{RobotClock, Stamp};
use crate::description::{JointSpec, RobotDescription};
use crate::device::{DriverError, JointDriver, JointState};

const POSITION_SIGN_BIT: u32 = 15;
const LOAD_SIGN_BIT: u32 = 10;
const LOAD_FULL_SCALE: f64 = 1000.0; // 0.1 % units
const TORQUE_CONFIRM_TRIES: usize = 3;

impl From<BusError> for DriverError {
    fn from(e: BusError) -> Self {
        match e {
            BusError::NoReply(id) => DriverError::NoReply(format!("servo {id}")),
            other => DriverError::Bus(other.to_string()),
        }
    }
}

/// The joints of one robot on one Feetech bus.
///
/// Opening it only reads: connecting never moves anything and never changes torque.
pub struct FeetechJoints<T: Transport> {
    bus: FeetechBus<T>,
    joints: Vec<JointSpec>,
    limits: Vec<(f64, f64)>,
    last: Vec<JointState>,
    /// Servos that did not answer the first ping.
    pub missing: Vec<u8>,
    /// Servos whose own angle limits could not be read (the description's limits apply alone).
    pub limits_unread: Vec<u8>,
}

impl<T: Transport> FeetechJoints<T> {
    /// Open the joints of `bus_name` in `desc`. Pings each servo and reads its own angle limits.
    pub fn open(wire: T, desc: &RobotDescription, bus_name: &str) -> Result<Self, DriverError> {
        let b = desc.buses.iter().find(|b| b.name == bus_name).ok_or_else(|| DriverError::Config(format!("no bus {bus_name}")))?;
        if b.kind != "feetech_sts" {
            return Err(DriverError::Config(format!("bus {bus_name} is {}, not feetech_sts", b.kind)));
        }
        let joints: Vec<JointSpec> = desc.joints_on(bus_name).into_iter().cloned().collect();
        if joints.is_empty() {
            return Err(DriverError::Config(format!("no joints on bus {bus_name}")));
        }
        let mut bus = FeetechBus::new(wire);
        let mut missing = Vec::new();
        let mut limits_unread = Vec::new();
        let mut limits = Vec::new();
        for j in &joints {
            if !bus.ping(j.id)? {
                missing.push(j.id);
            }
            let mut lo = j.min_rad;
            let mut hi = j.max_rad;
            match bus.read(j.id, reg::MIN_ANGLE, 4) {
                Ok(st) => {
                    let (a, b) = (u16_le(st.data[0], st.data[1]) as f64, u16_le(st.data[2], st.data[3]) as f64);
                    // 0..0 means "no limit" (multi-turn mode); only narrow with a real range.
                    if b > a {
                        let (ra, rb) = (j.ticks_to_rad(a), j.ticks_to_rad(b));
                        lo = lo.max(ra.min(rb));
                        hi = hi.min(ra.max(rb));
                    }
                }
                Err(_) => limits_unread.push(j.id),
            }
            if lo >= hi {
                return Err(DriverError::Config(format!(
                    "joint {}: the servo's own angle limits leave no range inside the description's",
                    j.name
                )));
            }
            limits.push((lo, hi));
        }
        let last = joints
            .iter()
            .map(|_| JointState { position_rad: 0.0, load: None, voltage_v: None, temperature_c: None, status: 0, read_at: Stamp(0) })
            .collect();
        Ok(Self { bus, joints, limits, last, missing, limits_unread })
    }

    pub fn bus_mut(&mut self) -> &mut FeetechBus<T> {
        &mut self.bus
    }

    pub fn set_reply_timeout(&mut self, t: Duration) {
        self.bus.reply_timeout = t;
    }

    fn apply(&mut self, i: usize, st: &Status, t: Stamp) {
        let d = &st.data;
        let j = &self.joints[i];
        let ticks = sign_magnitude(u16_le(d[0], d[1]), POSITION_SIGN_BIT) as f64;
        let load = sign_magnitude(u16_le(d[4], d[5]), LOAD_SIGN_BIT) as f64 / LOAD_FULL_SCALE;
        self.last[i] = JointState {
            position_rad: j.ticks_to_rad(ticks),
            load: Some(load * j.sign),
            voltage_v: Some(d[6] as f64 * 0.1),
            temperature_c: Some(d[7] as f64),
            status: st.error,
            read_at: t,
        };
    }
}

impl<T: Transport> JointDriver for FeetechJoints<T> {
    fn joint_names(&self) -> Vec<String> {
        self.joints.iter().map(|j| j.name.clone()).collect()
    }

    fn limits(&self) -> Vec<(f64, f64)> {
        self.limits.clone()
    }

    fn read(&mut self, clock: &RobotClock) -> Result<Vec<JointState>, DriverError> {
        let ids: Vec<u8> = self.joints.iter().map(|j| j.id).collect();
        let got = self.bus.sync_read(reg::PRESENT_POSITION, reg::STATE_LEN, &ids)?;
        let t = clock.now();
        for (i, st) in got.iter().enumerate() {
            match st {
                Some(st) => self.apply(i, st, t),
                None => {
                    // Not every board answers SYNC_READ for every servo: ask this one directly.
                    if let Ok(st) = self.bus.read(ids[i], reg::PRESENT_POSITION, reg::STATE_LEN) {
                        let t = clock.now();
                        self.apply(i, &st, t);
                    }
                }
            }
        }
        Ok(self.last.clone())
    }

    fn write_positions(&mut self, goals: &[Option<f64>]) -> Result<(), DriverError> {
        let mut items = Vec::new();
        for (i, g) in goals.iter().enumerate().take(self.joints.len()) {
            let Some(rad) = g else { continue };
            if !rad.is_finite() {
                return Err(DriverError::Config(format!("goal for {} is not a number", self.joints[i].name)));
            }
            let (lo, hi) = self.limits[i];
            let ticks = self.joints[i].rad_to_ticks(rad.clamp(lo, hi)).round().clamp(0.0, 4095.0) as u16;
            let mut data = ticks.to_le_bytes().to_vec();
            data.extend_from_slice(&[0, 0, 0, 0]); // goal time 0, goal speed 0 (the safety controller limits steps)
            items.push((self.joints[i].id, data));
        }
        if !items.is_empty() {
            self.bus.sync_write(reg::GOAL_POSITION, 6, &items)?;
        }
        Ok(())
    }

    fn set_torque(&mut self, on: bool) -> Result<Vec<bool>, DriverError> {
        let want = u8::from(on);
        let mut ok = Vec::with_capacity(self.joints.len());
        for j in &self.joints {
            let mut confirmed = false;
            for _ in 0..TORQUE_CONFIRM_TRIES {
                let _ = self.bus.write(j.id, reg::TORQUE_ENABLE, &[want]);
                if let Ok(st) = self.bus.read(j.id, reg::TORQUE_ENABLE, 1)
                    && st.data[0] == want {
                        confirmed = true;
                        break;
                    }
            }
            ok.push(confirmed);
        }
        Ok(ok)
    }
}

#[cfg(test)]
mod tests {
    use super::sim::SimBus;
    use super::*;

    fn follower() -> RobotDescription {
        RobotDescription::builtin("so101_follower").unwrap()
    }

    #[test]
    fn open_reads_only() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        let j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        assert!(j.missing.is_empty() && j.limits_unread.is_empty());
        let st = sim.state();
        assert!(st.servos.values().all(|s| !s.torque()), "opening changed torque");
        // Only PING and READ went out.
        assert!(st.sent.iter().all(|p| p[4] == protocol::inst::PING || p[4] == protocol::inst::READ));
    }

    #[test]
    fn reads_positions_in_radians_with_one_sync_read() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        sim.state().servos.get_mut(&2).unwrap().pos = 2047.0 + 1024.0;
        sim.state().servos.get_mut(&2).unwrap().set_u16(reg::GOAL_POSITION, 3071);
        let mut j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        let clock = RobotClock::new();
        sim.state().sent.clear();
        let s = j.read(&clock).unwrap();
        assert_eq!(sim.state().sent.len(), 1, "one SYNC_READ per cycle");
        assert!(s[0].position_rad.abs() < 1e-9);
        assert!((s[1].position_rad - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(s[1].voltage_v, Some(12.0));
        assert!(s.iter().all(|x| x.read_at > Stamp(0)));
    }

    #[test]
    fn a_silent_servo_keeps_its_old_stamp() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        let mut j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        j.set_reply_timeout(Duration::from_millis(2));
        let clock = RobotClock::new();
        let first = j.read(&clock).unwrap();
        sim.state().servos.get_mut(&4).unwrap().silent = true;
        std::thread::sleep(Duration::from_millis(2));
        let second = j.read(&clock).unwrap();
        assert_eq!(second[3].read_at, first[3].read_at);
        assert!(second[0].read_at > first[0].read_at);
    }

    #[test]
    fn goals_are_clamped_to_the_servos_own_limits() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        // Servo 1 only allows 1500..2600 ticks.
        sim.state().servos.get_mut(&1).unwrap().set_u16(reg::MIN_ANGLE, 1500);
        sim.state().servos.get_mut(&1).unwrap().set_u16(reg::MAX_ANGLE, 2600);
        let mut j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        let (lo, hi) = j.limits()[0];
        assert!((lo - (1500.0 - 2047.0) * std::f64::consts::TAU / 4096.0).abs() < 1e-9);
        assert!(hi < 1.91986);
        j.write_positions(&[Some(3.0), None, None, None, None, None]).unwrap();
        assert_eq!(sim.state().servos[&1].u16(reg::GOAL_POSITION), 2600);
        assert_eq!(sim.state().servos[&2].u16(reg::GOAL_POSITION), 2047, "None left it alone");
        assert!(j.write_positions(&[Some(f64::NAN)]).is_err());
    }

    #[test]
    fn torque_is_confirmed_per_joint() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        let mut j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        j.set_reply_timeout(Duration::from_millis(2));
        sim.state().servos.get_mut(&6).unwrap().silent = true;
        let ok = j.set_torque(true).unwrap();
        assert_eq!(ok, [true, true, true, true, true, false]);
        let ok = j.set_torque(false).unwrap();
        assert_eq!(&ok[..5], [true; 5]);
    }

    #[test]
    fn works_through_an_echoing_adapter() {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        sim.state().echo = true;
        let mut j = FeetechJoints::open(sim.clone(), &follower(), "arm").unwrap();
        assert!(j.missing.is_empty());
        let s = j.read(&RobotClock::new()).unwrap();
        assert!(s.iter().all(|x| x.read_at > Stamp(0)));
    }
}
