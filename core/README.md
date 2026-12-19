# armature-core

The fast path of Armature Studio, in Rust: cameras, 3D and robots, and `armature-rt`, the robot runtime (one device
model, one clock, one API and one stop for every robot; see [the plan](../docs/architecture.md)). The 3D parts are ported from
[lerobot_3d](https://github.com/SergioMOrozco/lerobot_3d) (MIT, Sergio Orozco).

| Module | What | lerobot_3d source |
|---|---|---|
| `rgbd` | Depth to points, transforms, color sampling, depth-to-color registration | `point_clouds/rgbd.py` |
| `fuse` | Aligned RGB-D cameras into one world-frame colored cloud; voxel downsampling | `get_fused_point_cloud` (Open3D) |
| `robot` | URDF forward kinematics, visual meshes, per-link point samples | `RobotState` (urchin, Open3D) |
| `so101` | LeRobot motor positions to SO-101 joint radians and back | `RobotState` calibration |
| `models` | Which AI model handles a robot request, where it runs and why | [Commutator](https://github.com/armature-ai-labs/commutator)'s router, as a library |

## The robot runtime (`armature-rt`)

| Module | What |
|---|---|
| `clock` | One clock per robot. Every reading and command carries a stamp from it |
| `device` | The device model: joints (position, load, voltage, temperature, status, when read), modes, commands, and the `JointDriver` trait every bus driver implements |
| `description` | Robot descriptions: one TOML file per robot (buses, devices by id, joint names, limits, zero and direction, home pose, URDF, safety settings) |
| `feetech` | Feetech serial-bus servos: protocol (ported from SO101 Studio), bus with timeouts and one SYNC_READ per cycle, a simulated bus, and the joint driver |
| `rt` | The control loop on a fixed period, the safety controller and the flight recorder |

Built-in descriptions in `assets/robots/`: `so101_follower`, `so101_leader` (limits from the SO-101 URDF) and
`microduck` (15 joints and the bus IMU, from the duck's own Studio: ids, zero 2048, direction -1, limits, HOME). A
customer's robot is one more file in the same format.

What the runtime promises, each covered by a test against the simulated bus:
- **Opening a robot only reads.** It pings each servo and reads its own angle limits; it never moves anything and
  never changes torque.
- **Nothing moves until torque is on**, and torque on must be confirmed by every joint, or it goes back off.
- **Goals are clamped** to the description's limits narrowed by each servo's own, and **stepped**: at most
  `max_step_rad` per cycle from where the joint is (SO101 Studio's 60 ticks, about 5 degrees).
- **Never act on a stale reading:** a joint that has not answered for `stale_after_ms` (200 ms) stops the robot.
- **Operator lost:** no command for `operator_timeout_ms` (1 s) while commanding stops the robot.
- **A stop latches:** torque off on every joint, confirmed per joint; commands are ignored and torque cannot come
  back until a reset.
- **Flight recorder:** the last cycles (positions, when each joint was read, goals, events), saved around every stop.

Try it without hardware, or read-only on a real arm (nothing moves, torque is not touched):

```bash
cargo run --release --example so101_probe -- --sim
cargo run --release --example so101_probe -- --list                          # USB ports and their serial numbers
cargo run --release --example so101_probe -- --port /dev/cu.usbmodemXXXX     # an SO-101 follower
cargo run --release --example so101_probe -- --port /dev/cu.usbmodemXXXX --robot so101_leader
```

On Linux, serial port discovery needs `libudev-dev` and `pkg-config`.

`models` uses Commutator (Armature's open-source AI gateway for robots) pinned to a commit in `Cargo.toml`. It adds
Studio's robot types, Studio's stop state (stop on: everything goes to `safety-controller`), which providers have an
API key, and a per-user config (`<data>/commutator/router.yaml`, falling back to the built-in one if broken). Try it:
`cargo run --example route -- "pick up the red cup" so101`. To move to a newer Commutator, change the `rev` in
`Cargo.toml` and `COMMUTATOR_REV` in `src/models.rs`, then run the tests.

`assets/` holds the SO-101 and I2RT YAM station URDFs and meshes (MIT, see the licence files there).

## Tests

```bash
cargo test --release                       # unit tests and parity with lerobot_3d
cargo run --release --example bench        # timing at real camera sizes
```

`tests/parity.rs` checks the Rust results against numbers from lerobot_3d's own code (`rgbd.py`, the Open3D calls
of its fusion, urchin forward kinematics). To regenerate them:

```bash
python -m venv venv && . venv/bin/activate && pip install numpy urchin open3d
python tests/gen_fixtures.py /path/to/lerobot_3d
```

## Speed

Same machine (2 cores), Rust (`--release`) against lerobot_3d's Python:

| Step | Rust | Python |
|---|---|---|
| Fuse 2 cameras, 848×480, every pixel (751,458 points) | 5.5 to 7 ms | 21.5 ms (Open3D) |
| Voxel downsample, 5 mm | 42 to 53 ms | 631 ms (Open3D) |
| Register depth to color, 640×480 | 6 to 9 ms | 38 ms (numpy) |
| SO-101 forward kinematics and posed link points | 0.03 ms | 0.21 ms (urchin, numpy) |
