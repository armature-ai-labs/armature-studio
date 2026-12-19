//! `armature-rt`: one robot's control loop. One cycle reads every joint, lets the safety controller judge the
//! command, writes what it allows, and records it all on the robot's clock.
//!
//! The safety controller follows SO101 Studio's rules: never act on a stale reading, never step a joint more than
//! `max_step_rad` per cycle, stop when the operator's commands stop arriving, and once stopped, turn torque off and
//! stay stopped until someone resets it. The flight recorder keeps the last cycles in memory and saves them around
//! every stop.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::clock::{RobotClock, Stamp};
use crate::description::SafetySpec;
use crate::device::{Command, DriverError, JointDriver, RobotState};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StopReason {
    /// Someone pressed stop (the device's own stop, or Stop all).
    Operator,
    /// A joint's reading was too old to act on.
    Stale { joint: String, age_ms: u64 },
    /// Commands stopped arriving while the robot was being commanded.
    OperatorLost { silent_ms: u64 },
    /// The driver failed.
    Fault { message: String },
}

/// What the safety controller lets through this cycle.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// Nothing to write.
    Idle,
    /// Write these goals (already limited).
    Write(Vec<Option<f64>>),
    /// Stopped this cycle: turn torque off.
    TorqueOff(StopReason),
}

pub struct Safety {
    pub spec: SafetySpec,
    limits: Vec<(f64, f64)>,
    names: Vec<String>,
    latched: Option<StopReason>,
    last_command_at: Option<Stamp>,
}

impl Safety {
    pub fn new(spec: SafetySpec, names: Vec<String>, limits: Vec<(f64, f64)>) -> Self {
        Self { spec, limits, names, latched: None, last_command_at: None }
    }

    pub fn stopped(&self) -> Option<&StopReason> {
        self.latched.as_ref()
    }

    /// Latch a stop. Returns true if this is a new stop.
    pub fn stop(&mut self, why: StopReason) -> bool {
        if self.latched.is_some() {
            return false;
        }
        self.latched = Some(why);
        self.last_command_at = None;
        true
    }

    /// Clear the stop. Torque stays off; the next command must turn it on deliberately.
    pub fn reset(&mut self) {
        self.latched = None;
        self.last_command_at = None;
    }

    /// Judge one cycle. `command` is this cycle's command, if a new one arrived.
    pub fn judge(&mut self, now: Stamp, state: &RobotState, command: Option<(&Command, Stamp)>) -> Decision {
        if self.latched.is_some() {
            return Decision::Idle;
        }
        if let Some((_, at)) = command {
            self.last_command_at = Some(at);
        }
        let Some(last) = self.last_command_at else { return Decision::Idle };
        let silent = now.since(last);
        if silent > Duration::from_millis(self.spec.operator_timeout_ms) {
            let why = StopReason::OperatorLost { silent_ms: silent.as_millis() as u64 };
            self.stop(why.clone());
            return Decision::TorqueOff(why);
        }
        let Some((Command::Positions(goals), _)) = command else { return Decision::Idle };
        // Never act on an old reading.
        let stale = Duration::from_millis(self.spec.stale_after_ms);
        for (i, j) in state.joints.iter().enumerate() {
            if goals.get(i).copied().flatten().is_some() && now.since(j.read_at) > stale {
                let why = StopReason::Stale { joint: self.names[i].clone(), age_ms: now.since(j.read_at).as_millis() as u64 };
                self.stop(why.clone());
                return Decision::TorqueOff(why);
            }
        }
        let step = self.spec.max_step_rad;
        let limited = goals
            .iter()
            .enumerate()
            .take(state.joints.len())
            .map(|(i, g)| {
                g.map(|g| {
                    let (lo, hi) = self.limits[i];
                    let here = state.joints[i].position_rad;
                    let g = g.clamp(lo, hi);
                    (here + (g - here).clamp(-step, step)).clamp(lo, hi)
                })
            })
            .collect();
        Decision::Write(limited)
    }
}

/// One cycle as the flight recorder keeps it.
#[derive(Clone, Debug, Serialize)]
pub struct Record {
    pub t: Stamp,
    pub positions: Vec<f64>,
    pub read_at: Vec<Stamp>,
    pub goals: Option<Vec<Option<f64>>>,
    pub event: Option<String>,
}

/// The last `capacity` cycles, and a saved copy around every stop.
pub struct FlightRecorder {
    capacity: usize,
    ring: VecDeque<Record>,
    pub incidents: Vec<(StopReason, Vec<Record>)>,
}

impl FlightRecorder {
    pub fn new(capacity: usize) -> Self {
        Self { capacity: capacity.max(1), ring: VecDeque::with_capacity(capacity), incidents: Vec::new() }
    }

    pub fn push(&mut self, r: Record) {
        if self.ring.len() == self.capacity {
            self.ring.pop_front();
        }
        self.ring.push_back(r);
    }

    pub fn snapshot(&self) -> Vec<Record> {
        self.ring.iter().cloned().collect()
    }

    fn incident(&mut self, why: StopReason) {
        let s = self.snapshot();
        self.incidents.push((why, s));
    }
}

/// Loop timing: how close each cycle started to its tick.
#[derive(Clone, Debug, Default, Serialize)]
pub struct LoopMetrics {
    pub cycles: u64,
    pub overruns: u64,
    pub period_us: f64,
    pub mean_period_us: f64,
    pub max_jitter_us: f64,
    pub p99_jitter_us: f64,
    pub mean_cycle_us: f64,
    pub max_cycle_us: f64,
}

pub struct Runtime<D: JointDriver> {
    pub driver: D,
    pub clock: RobotClock,
    pub safety: Safety,
    pub recorder: FlightRecorder,
    pub period: Duration,
    pub state: Option<RobotState>,
    torque_on: bool,
    starts: Vec<Instant>,
    cycle_us: Vec<f64>,
    jitter_us: Vec<f64>,
    cycles: u64,
    overruns: u64,
}

impl<D: JointDriver> Runtime<D> {
    pub fn new(driver: D, spec: SafetySpec, period: Duration) -> Self {
        let safety = Safety::new(spec, driver.joint_names(), driver.limits());
        Self {
            driver,
            clock: RobotClock::new(),
            safety,
            recorder: FlightRecorder::new(2000),
            period,
            state: None,
            torque_on: false,
            starts: Vec::new(),
            cycle_us: Vec::new(),
            jitter_us: Vec::new(),
            cycles: 0,
            overruns: 0,
        }
    }

    pub fn torque_on(&self) -> bool {
        self.torque_on
    }

    /// Turn torque on (only while not stopped). Returns per-joint confirmation; if any joint did not confirm,
    /// torque goes back off everywhere and this fails.
    pub fn enable(&mut self) -> Result<(), DriverError> {
        if let Some(why) = self.safety.stopped() {
            return Err(DriverError::Config(format!("stopped ({why:?}): reset first")));
        }
        let ok = self.driver.set_torque(true)?;
        if ok.iter().all(|b| *b) {
            self.torque_on = true;
            return Ok(());
        }
        let names = self.driver.joint_names();
        let bad: Vec<_> = ok.iter().zip(&names).filter(|(b, _)| !**b).map(|(_, n)| n.clone()).collect();
        let _ = self.driver.set_torque(false);
        self.torque_on = false;
        Err(DriverError::NoReply(format!("torque on not confirmed by {}", bad.join(", "))))
    }

    /// Stop now: latch, torque off, save the flight recorder.
    pub fn stop(&mut self, why: StopReason) -> Vec<bool> {
        if self.safety.stop(why.clone()) {
            self.recorder.incident(why);
        }
        self.torque_on = false;
        self.driver.set_torque(false).unwrap_or_default()
    }

    /// One loop cycle. `command` is a new command and when it was made (or None if nothing new arrived).
    pub fn step(&mut self, command: Option<(&Command, Stamp)>) -> Result<Decision, DriverError> {
        let started = Instant::now();
        let joints = match self.driver.read(&self.clock) {
            Ok(j) => j,
            Err(e) => {
                let why = StopReason::Fault { message: e.to_string() };
                if self.torque_on {
                    self.stop(why.clone());
                }
                return Err(e);
            }
        };
        let now = self.clock.now();
        let state = RobotState { t: now, joints };
        // Commands only count while torque is on; otherwise there is nothing to protect yet.
        let decision = if self.torque_on { self.safety.judge(now, &state, command) } else { Decision::Idle };
        let (goals, event) = match &decision {
            Decision::Write(g) => {
                self.driver.write_positions(g)?;
                (Some(g.clone()), None)
            }
            Decision::TorqueOff(why) => (None, Some(format!("stop: {why:?}"))),
            Decision::Idle => (None, None),
        };
        self.recorder.push(Record {
            t: now,
            positions: state.positions(),
            read_at: state.joints.iter().map(|j| j.read_at).collect(),
            goals,
            event,
        });
        if let Decision::TorqueOff(why) = &decision {
            self.recorder.incident(why.clone());
            self.torque_on = false;
            let _ = self.driver.set_torque(false);
        }
        self.state = Some(state);
        self.cycles += 1;
        self.cycle_us.push(started.elapsed().as_secs_f64() * 1e6);
        Ok(decision)
    }

    /// Run on a fixed period for `duration`. `next` is asked once per cycle for a new command.
    pub fn run_for(
        &mut self,
        duration: Duration,
        mut next: impl FnMut(&Self) -> Option<Command>,
    ) -> Result<LoopMetrics, DriverError> {
        let t0 = Instant::now();
        let mut tick = t0;
        while tick < t0 + duration {
            let now = Instant::now();
            if now < tick {
                sleep_until(tick);
            }
            let start = Instant::now();
            self.jitter_us.push(start.saturating_duration_since(tick).as_secs_f64() * 1e6);
            self.starts.push(start);
            let cmd = next(self);
            let stamped = cmd.as_ref().map(|c| (c, self.clock.now()));
            self.step(stamped)?;
            tick += self.period;
            if Instant::now() > tick {
                self.overruns += 1;
                // Skip missed ticks instead of bursting to catch up.
                while tick < Instant::now() {
                    tick += self.period;
                }
            }
        }
        Ok(self.metrics())
    }

    pub fn metrics(&self) -> LoopMetrics {
        let mut j = self.jitter_us.clone();
        j.sort_by(|a, b| a.total_cmp(b));
        let p99 = if j.is_empty() { 0.0 } else { j[((j.len() - 1) as f64 * 0.99).round() as usize] };
        let gaps: Vec<f64> = self.starts.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1e6).collect();
        let mean = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
        LoopMetrics {
            cycles: self.cycles,
            overruns: self.overruns,
            period_us: self.period.as_secs_f64() * 1e6,
            mean_period_us: mean(&gaps),
            max_jitter_us: j.last().copied().unwrap_or(0.0),
            p99_jitter_us: p99,
            mean_cycle_us: mean(&self.cycle_us),
            max_cycle_us: self.cycle_us.iter().copied().fold(0.0, f64::max),
        }
    }
}

/// Sleep most of the way, then spin the last stretch: OS sleeps overshoot by up to a millisecond.
fn sleep_until(t: Instant) {
    const SPIN: Duration = Duration::from_micros(300);
    let now = Instant::now();
    if t > now + SPIN {
        std::thread::sleep(t - now - SPIN);
    }
    while Instant::now() < t {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::description::RobotDescription;
    use crate::feetech::sim::SimBus;
    use crate::feetech::FeetechJoints;

    fn runtime() -> (SimBus, Runtime<FeetechJoints<SimBus>>) {
        let sim = SimBus::with_servos(&[1, 2, 3, 4, 5, 6], 2047);
        let desc = RobotDescription::builtin("so101_follower").unwrap();
        let mut j = FeetechJoints::open(sim.clone(), &desc, "arm").unwrap();
        j.set_reply_timeout(Duration::from_millis(3));
        (sim, Runtime::new(j, desc.safety.clone(), Duration::from_millis(10)))
    }

    #[test]
    fn nothing_moves_until_torque_is_on() {
        let (sim, mut rt) = runtime();
        let cmd = Command::Positions(vec![Some(1.0); 6]);
        let d = rt.step(Some((&cmd, rt.clock.now()))).unwrap();
        assert_eq!(d, Decision::Idle);
        assert!(sim.state().servos.values().all(|s| s.u16(0x2A) == 2047 && !s.torque()));
    }

    #[test]
    fn steps_are_limited_and_the_arm_follows() {
        let (sim, mut rt) = runtime();
        rt.enable().unwrap();
        let target = 1.0;
        let m = rt.run_for(Duration::from_millis(400), |_| Some(Command::Positions(vec![Some(target), None, None, None, None, None]))).unwrap();
        assert!(m.cycles >= 30, "{m:?}");
        let st = rt.state.as_ref().unwrap();
        assert!((st.joints[0].position_rad - target).abs() < 0.01, "{}", st.joints[0].position_rad);
        // Every recorded goal was within one step of where the joint was.
        let step = rt.safety.spec.max_step_rad;
        for r in rt.recorder.snapshot() {
            if let Some(g) = &r.goals {
                if let Some(g0) = g[0] {
                    assert!((g0 - r.positions[0]).abs() <= step + 1e-9);
                }
            }
        }
        assert!(sim.state().servos[&1].torque());
    }

    #[test]
    fn operator_loss_stops_and_turns_torque_off() {
        let (sim, mut rt) = runtime();
        rt.safety.spec.operator_timeout_ms = 50;
        rt.enable().unwrap();
        let mut n = 0;
        rt.run_for(Duration::from_millis(200), |_| {
            n += 1;
            (n <= 3).then(|| Command::Positions(vec![Some(0.2); 6]))
        })
        .unwrap();
        assert!(matches!(rt.safety.stopped(), Some(StopReason::OperatorLost { .. })));
        assert!(!rt.torque_on());
        assert!(sim.state().servos.values().all(|s| !s.torque()));
        assert_eq!(rt.recorder.incidents.len(), 1);
        // Stopped stays stopped: commands do nothing and torque cannot come back without a reset.
        let cmd = Command::Positions(vec![Some(0.5); 6]);
        assert_eq!(rt.step(Some((&cmd, rt.clock.now()))).unwrap(), Decision::Idle);
        assert!(rt.enable().is_err());
        rt.safety.reset();
        rt.enable().unwrap();
    }

    #[test]
    fn a_stale_joint_stops_instead_of_moving() {
        let (sim, mut rt) = runtime();
        rt.safety.spec.stale_after_ms = 30;
        rt.enable().unwrap();
        let cmd = Command::Positions(vec![Some(0.1); 6]);
        rt.step(Some((&cmd, rt.clock.now()))).unwrap();
        sim.state().servos.get_mut(&3).unwrap().silent = true;
        std::thread::sleep(Duration::from_millis(40));
        let d = rt.step(Some((&cmd, rt.clock.now()))).unwrap();
        assert!(matches!(d, Decision::TorqueOff(StopReason::Stale { ref joint, .. }) if joint == "elbow_flex"), "{d:?}");
        assert!(!rt.torque_on());
    }

    #[test]
    fn operator_stop_latches_and_saves_the_recorder() {
        let (sim, mut rt) = runtime();
        rt.enable().unwrap();
        for _ in 0..5 {
            let cmd = Command::Positions(vec![Some(0.3); 6]);
            rt.step(Some((&cmd, rt.clock.now()))).unwrap();
        }
        let ok = rt.stop(StopReason::Operator);
        assert!(ok.iter().all(|b| *b));
        assert!(sim.state().servos.values().all(|s| !s.torque()));
        let (why, rec) = &rt.recorder.incidents[0];
        assert_eq!(*why, StopReason::Operator);
        assert_eq!(rec.len(), 5);
        assert!(rec.windows(2).all(|w| w[1].t > w[0].t), "records are in time order");
    }

    #[test]
    fn enable_fails_safe_when_a_joint_does_not_confirm() {
        let (sim, mut rt) = runtime();
        sim.state().servos.get_mut(&5).unwrap().silent = true;
        let e = rt.enable().unwrap_err().to_string();
        assert!(e.contains("wrist_roll"), "{e}");
        assert!(!rt.torque_on());
        assert!(sim.state().servos.iter().filter(|(id, _)| **id != 5).all(|(_, s)| !s.torque()));
    }

    #[test]
    fn loop_keeps_its_period() {
        let (_sim, mut rt) = runtime();
        let m = rt.run_for(Duration::from_millis(300), |_| None).unwrap();
        assert!((25..=31).contains(&m.cycles), "{m:?}");
        assert!((m.mean_period_us - 10_000.0).abs() < 1_500.0, "{m:?}");
    }
}
