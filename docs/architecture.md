# Armature Studio: architecture and plan

## Where Studio is going (decided 19 December 2026)

Armature is focusing more on robotics. Studio becomes two things in one app:

- **The control plane for robots:** one way to see, run, stop and manage every robot, whatever bus it is on.
- **The place where customers own their robot models:** improve them on their own data, run them where they choose,
  and decide when they change, instead of renting all of their intelligence.

It is built for customers from the start, not only for Armature's own robots.

### Why, and what we took from where

- **Owning models** comes from Jon Xu's "Own Your Intelligence" (Y Combinator Requests for Startups, Winter 2027,
  [ycombinator.com/rfs](https://www.ycombinator.com/rfs)): open-weight models are now good enough that companies
  will want models they own, and the hard part is the work around the model: turning workflows into evals,
  expertise into training data, failures into improvements, and carrying all of it to each new base model. For
  robots: a task becomes an eval, a teleop demonstration becomes training data, every time an operator steps in
  becomes a saved example, and the same data and evals retrain the next base model.
- **The control plane** follows coprod's co:system ([coprod.co](https://coprod.co/)): a robot built from parts on
  many buses with no shared clock is fragmented; co:system answers with one bus, one clock and one API on a
  real-time EtherCAT loop. Studio takes the three ideas (one device model, one clock, one API and one stop) but keeps
  them independent of the bus, since our robots are on Feetech, CAN, Hiwonder bus servos, USB cameras and ROS 2.
- **The workflow to match** is Tnkr Studio's ([tnkr.ai](https://tnkr.ai/),
  [docs](https://tnkr.ai/docs/the-desktop-app)): connect, calibrate, teleoperate, record episode by episode,
  replay, any model per role. Where Studio differs: private and local by default (Tnkr's recordings are public and
  uploaded by default), a signed desktop app with a stop on every device, a real-time control plane, and training
  and evals of the customer's own models.

### The parts

**Control plane (per robot, real-time).** One Rust runtime per robot, `armature-rt`: one cyclic loop, one clock, one
device model (joints, IMUs, cameras, batteries, power, grippers) with a driver per bus, a robot description file
(buses, device IDs, joint names, limits, home pose, URDF), a safety controller in the loop (limits, watchdog, the
per-device stop and Stop all), and a flight recorder (every state and command at loop rate, saved around any stop,
fault or takeover). The same API on the laptop, the duck's Radxa or a Jetson, with a Python client.

**Fleet.** A registry of every robot (identity, nickname, description, versions, calibration, owner), one screen
with every robot's state and health, remote robots over the LAN that look the same as USB ones, and updates with
rollback. Any Open Duck Mini is supported, not only the microDuck: the duck pages read the robot's description
instead of assuming microDuck wiring.

**Models the customer owns.** Tasks (start state, success check), recording (episode by episode, LeRobot format,
with depth and camera poses), failures saved as tagged episodes automatically, evals on the real robot and in sim
with a scorecard per model version, training on the customer's own machine first (Studio checks what the machine
can train and picks a fitting recipe), a model registry with each model's data, scores, licence and where it runs,
deployed through Commutator. Sharing or selling a dataset is the owner's choice only, with a clear view of what
leaves the machine and a record of who got it. Agents that move between robots come after evals and the model
registry; the in-app chat agent is kept separate from any one robot so it can move later.

**For customer teams.** Accounts, teams and roles (operator, engineer, admin); a hub the customer runs on their own
network for their robots, datasets, evals and models, with nothing sent to Armature unless they share it; a
documented robot description format and driver kit (worked examples: the microDuck, Open Duck Mini V2, SO-101);
model licences tracked; an audit trail; signed builds for Mac, Windows, Linux and Jetson with offline installers.
Studio still works fully offline for one person with one robot.

**EtherCAT** is supported as one option (one more transport), not the base of future robots.

### Order of work (each step tested before the next)

1. Device model and robot description in `armature-core`, with the SO-101 driver moved onto it; timestamps and
   loop timing from day one.
2. Safety controller and flight recorder in the loop; Logs reads the flight recorder.
3. Local service in Rust serving the one API, with a Python client. Then accounts, teams and roles, the
   self-hosted hub, and the driver kit docs.
4. Recording, with tasks, keep or redo, and failures saved automatically.
5. Fleet view and remote robots (`armature-rt` on a Jetson, then beside the duck's Studio); Open Duck Mini V2.
6. Evals: task suites, sim runs, scorecards.
7. Training on the customer's machine and the model registry, deployed through Commutator.
8. Sharing and selling data, by the owner's choice.
9. Agents that move between robots.
10. EtherCAT as one more transport.

## Earlier decisions (December 2026)

- **One desktop app** (Tauri), signed and notarised for macOS, with Windows and Linux builds. Icon: SO101 Studio's
  "Mirror pair". This repo.
- **Rust for everything real-time:** cameras, the 3D pipeline, arm drivers (Feetech, Piper CAN), the teleop loop
  and stopping live in the Rust core (`core/`, `armature-core`). Python stays only as optional helpers, started when
  their feature is used: SAM2 masking, writing LeRobot datasets in LeRobot's exact format, ROS 2 for the YAM. The
  local service is Python today (device list, nicknames, stop latch, log, update check) and moves to Rust with the
  same HTTP API, so the screens don't change.
- **microDuck:** its Studio keeps running on the duck and keeps working in a browser. The app opens it in its own
  window; while it is open, the app can press its E-STOP.
- **Arms:** several at once, also of the same type, one worker per device. Every arm gets a nickname, tied to its USB
  adapter's serial number, not its port. On arms Armature owns, the name is also stored on the arm; on anyone
  else's, the user chooses.
- **Screens:** Preact + htm, no build step, the Armature palette and fonts. Every device gets Get started, Calibrate,
  Control, Debug, Logs. Arm pages are ported from SO101 Studio to Preact.
- **Stopping:** each device has its own stop on its card and page (duck: E-STOP; arm: torque off, the Piper drops).
  Stop all (Esc, Cmd/Ctrl+., a quiet top-bar control shown with 2+ devices connected) stops every connected device
  at once and latches until reset. Nothing connected: nothing to stop, nothing latches.
- **3D, from [lerobot_3d](https://github.com/SergioMOrozco/lerobot_3d)** (MIT): ported to Rust and checked against
  lerobot_3d's own results. The app draws it in its own three.js view (not viser). Cameras: Intel RealSense,
  Orbbec, and ROS 2 cameras. Computers: Mac (Apple silicon), Linux PCs, Jetson / Linux ARM, Windows. Order: live 3D
  view, camera calibration, recording LeRobot datasets, YAM teleop.
- **Models, with [Commutator](https://github.com/armature-ai-labs/commutator):** Commutator stays its own project.
  Studio uses its router crate as a library, pinned to a commit, and adds what only Studio knows: each hardware
  kind's robot type, Studio's stop state (stop on: every route goes to `safety-controller`), which providers have an
  API key (keys stay in the system keychain), and a per-user config. Connecting to a Commutator running on a robot
  or an edge box comes once Commutator runs there.
- **Chat:** the chat with gated computer use stays. Today: in each duck window (the duck's own chat). Next: the agent
  moves into the app, so the chat works without a duck and operates the app's own screens, with Approve before any
  move; its model calls go through Commutator once Commutator calls models.
- **Versions:** semantic. `X.Y.Z` is a normal release, `X.Y.Z-suffix` a pre-release. `scripts/version.py` keeps the
  version the same in every file; release notes come from `CHANGELOG.md`; builds carry their tag, commit and date
  (Settings → About); the app checks GitHub Releases for updates (can be turned off).
- **Accounts:** none needed for one person with one robot. Sign-in, teams and roles come right after the local
  service moves to Rust, for customer teams (see the order of work above).

## Where it stands

- **Done:** the Tauri shell, the local service, stopping (per device and all), microDuck windows with their E-STOP,
  one log, versions and update check, signed and notarised macOS releases (v0.2.0), the Rust core's 3D pipeline and
  robot kinematics (no screen yet), and the Models page.

## Next, by area (fits into the order of work above)

- **Arms**
  1. SO-101: USB discovery by serial number, nicknames, calibration (from SO101 Studio's calibrator), joint control,
     leader → follower teleop with the 18° readiness check, soft start and the 1 s operator-loss stop; several pairs
     at once. Drivers in Rust.
  2. Piper + 7-DOF leader (CAN link fix-it, the 7-DOF joint map) and Hiwonder SO-101 (HX-30HM bus servos).
  3. Later: SO-102, I2RT YAM.
- **3D and data**
  1. Live 3D view: cameras fused into one cloud, the robot drawn from its joints, camera frustums and views.
  2. Camera calibration: capture, mask the robot, ICP onto its mesh, the table plane.
  3. Recording LeRobot datasets with depth, camera poses and per-link clouds, and trimming.
  4. YAM teleop: keyboard and drag-handle control with IK and the safety limits.
- **App**
  - The local service in Rust; chat in the app; the duck's pages inside the main window; a debug bundle.
  - Models: connect to a remote Commutator; route the chat and the arm policies through it once it calls models.
  - Accounts, teams and roles; the self-hosted hub.

## Who may do what (the local service)

- Binds to 127.0.0.1 only (`--lan` lets other computers watch).
- Commands (anything but GET) only from this computer, and only from Studio's own page (same Origin) or with the
  app's secret token. The Host header must name the service (no DNS rebinding).
- Duck windows get one native command, stop all (`app/src-tauri/capabilities/duck.json`).
- The main window's native commands are listed in `app/src-tauri/capabilities/main.json`. The release page it opens
  and the API keys it saves are checked in Rust; a page never passes a URL, and keys never come back to a page.
