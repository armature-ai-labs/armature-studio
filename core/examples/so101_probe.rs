//! Read-only check of a Feetech robot (an SO-101 arm by default) through `armature-rt`.
//!
//! It never moves anything and never changes torque: it opens the bus, pings each servo, reads its own angle
//! limits, then runs the control loop with no commands and reports what each joint reads and how steady the loop is.
//!
//!   cargo run --release --example so101_probe -- --list
//!   cargo run --release --example so101_probe -- --port /dev/cu.usbmodem5A7A0123451 [--robot so101_leader]
//!   cargo run --release --example so101_probe -- --sim
//! Options: --hz 100, --seconds 5, --robot <built-in id>, --description <file.toml>, --bus <name>
//! A robot whose bus belongs to its own computer (the microDuck) needs --on-robot, run on that computer with its
//! servo service stopped, so the two never talk on the bus at once.

use std::collections::HashSet;
use std::time::Duration;

use armature_core::description::RobotDescription;
use armature_core::device::JointDriver;
use armature_core::feetech::bus::{usb_ports, SerialTransport, Transport};
use armature_core::feetech::sim::SimBus;
use armature_core::feetech::FeetechJoints;
use armature_core::rt::Runtime;

/// Degrees, without "-0.0".
fn deg(rad: f64) -> f64 {
    rad.to_degrees() + 0.0
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("see the top of core/examples/so101_probe.rs");
        return;
    }
    if args.iter().any(|a| a == "--list") {
        match usb_ports() {
            Ok(ports) if ports.is_empty() => println!("No USB serial ports found. Is the arm's board plugged in?"),
            Ok(ports) => {
                println!("{:<34} {:<22} product", "port", "USB serial number");
                for p in ports {
                    println!(
                        "{:<34} {:<22} {}",
                        p.path,
                        p.serial_number.unwrap_or_else(|| "-".into()),
                        p.product.or(p.manufacturer).unwrap_or_default()
                    );
                }
            }
            Err(e) => eprintln!("could not list ports: {e}"),
        }
        return;
    }
    let desc = match arg(&args, "--description") {
        Some(f) => RobotDescription::load(f.as_ref()),
        None => RobotDescription::builtin(&arg(&args, "--robot").unwrap_or_else(|| "so101_follower".into())),
    }
    .unwrap_or_else(|e| fail(&e.to_string()));
    let bus = arg(&args, "--bus").unwrap_or_else(|| desc.buses[0].name.clone());
    let hz: f64 = arg(&args, "--hz").map(|v| v.parse().unwrap_or_else(|_| fail("--hz needs a number"))).unwrap_or(100.0);
    let secs: f64 = arg(&args, "--seconds").map(|v| v.parse().unwrap_or_else(|_| fail("--seconds needs a number"))).unwrap_or(5.0);
    if !(1.0..=1000.0).contains(&hz) || !(0.1..=600.0).contains(&secs) {
        fail("--hz must be 1 to 1000 and --seconds 0.1 to 600");
    }
    println!("{} ({}), bus \"{bus}\", {hz} Hz for {secs} s. Read-only: nothing moves, torque is not touched.", desc.name, desc.id);
    if args.iter().any(|a| a == "--sim") {
        let ids: Vec<u8> = desc.joints_on(&bus).iter().map(|j| j.id).collect();
        let pos = desc.joints_on(&bus)[0].zero_ticks.round() as u16;
        println!("Simulated bus with servos {ids:?}.");
        probe(SimBus::with_servos(&ids, pos), &desc, &bus, hz, secs);
    } else {
        if desc.runtime == "on_robot" && !args.iter().any(|a| a == "--on-robot") {
            fail(&format!(
                "{}'s bus is driven by the robot's own computer. Run this there, with its servo service stopped, and add --on-robot.",
                desc.name
            ));
        }
        let port = arg(&args, "--port").unwrap_or_else(|| fail("give --port <path> (see --list) or --sim"));
        let baud = desc.buses.iter().find(|b| b.name == bus).and_then(|b| b.baud).unwrap_or(1_000_000);
        let wire = SerialTransport::open(&port, baud).unwrap_or_else(|e| fail(&format!("could not open {port}: {e}")));
        probe(wire, &desc, &bus, hz, secs);
    }
}

fn probe<T: Transport>(wire: T, desc: &RobotDescription, bus: &str, hz: f64, secs: f64) {
    let joints = FeetechJoints::open(wire, desc, bus).unwrap_or_else(|e| fail(&e.to_string()));
    if !joints.missing.is_empty() {
        println!("No answer to ping from servo id(s) {:?}: check the cable, the 12 V supply and the ids.", joints.missing);
    }
    if !joints.limits_unread.is_empty() {
        println!("Could not read the angle limits of servo id(s) {:?}: the description's limits apply.", joints.limits_unread);
    }
    let names = joints.joint_names();
    let limits = joints.limits();
    let period = Duration::from_secs_f64(1.0 / hz);
    let mut rt = Runtime::new(joints, desc.safety.clone(), period);
    rt.recorder = armature_core::rt::FlightRecorder::new((hz * secs) as usize + 10);
    let every = (hz / 2.0).max(1.0) as u64;
    let mut n = 0u64;
    let m = rt
        .run_for(Duration::from_secs_f64(secs), |rt| {
            n += 1;
            if n % every == 0 {
                if let Some(s) = &rt.state {
                    let row: Vec<String> = s.joints.iter().map(|j| format!("{:7.1}", deg(j.position_rad))).collect();
                    println!("t={:6.2}s  deg: {}", s.t.secs(), row.join(" "));
                }
            }
            None
        })
        .unwrap_or_else(|e| fail(&e.to_string()));
    let recs = rt.recorder.snapshot();
    println!();
    println!("{:<14} {:>9} {:>15} {:>9} {:>8} {:>7}  status", "joint", "deg now", "limits deg", "answered", "volts", "temp C");
    let last = rt.state.as_ref().expect("at least one cycle");
    for (i, name) in names.iter().enumerate() {
        let fresh: HashSet<u64> = recs.iter().map(|r| r.read_at[i].0).collect();
        let j = &last.joints[i];
        println!(
            "{:<14} {:>9.1} {:>7.1}..{:<7.1} {:>8.0}% {:>8} {:>7}  {}",
            name,
            deg(j.position_rad),
            deg(limits[i].0),
            deg(limits[i].1),
            100.0 * fresh.len().saturating_sub(usize::from(fresh.contains(&0))) as f64 / recs.len().max(1) as f64,
            j.voltage_v.map(|v| format!("{v:.1}")).unwrap_or("-".into()),
            j.temperature_c.map(|v| format!("{v:.0}")).unwrap_or("-".into()),
            if j.status == 0 { "ok".to_string() } else { format!("error bits {:#04x}", j.status) },
        );
    }
    println!();
    println!(
        "Loop: {} cycles, period {:.0} us (target {:.0}), jitter p99 {:.0} us / max {:.0} us, cycle {:.0} us mean / {:.0} us max, {} overruns",
        m.cycles, m.mean_period_us, m.period_us, m.p99_jitter_us, m.max_jitter_us, m.mean_cycle_us, m.max_cycle_us, m.overruns
    );
}

fn fail(msg: &str) -> ! {
    eprintln!("so101_probe: {msg}");
    std::process::exit(1)
}
