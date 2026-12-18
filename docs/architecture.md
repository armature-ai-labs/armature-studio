# Armature Studio: architecture and plan

## Decisions (December 2026)

- One desktop app (Tauri), signed and notarised. Icon: SO101 Studio's "Mirror pair". This repo.
- **microDuck:** its Studio keeps running on the duck and keeps working in a browser. The app opens it in its own
  window; while it is open, the app can press its E-STOP.
- **Arms:** run by a local service on the operator's computer, next to the USB and CAN ports. One service on one
  port, one worker per device, so several arms (also of the same type) run in parallel.
- **Screens:** Preact + htm, same palette and fonts as the duck's Studio. Arm pages are ported to Preact.
- **Every device:** Get started, Calibrate, Control, Debug, Logs.
- **Stopping:** each device has its own stop on its card and page (duck: E-STOP; arm: torque off, the Piper
  drops). Stop all (Esc, Cmd/Ctrl+., a quiet top-bar control shown with 2+ devices connected) does every connected
  device at once and latches until reset. Nothing connected: nothing to stop, nothing latches.
- **Nicknames:** every arm gets one, tied to its USB adapter's serial number, not its port. On arms Armature owns,
  the name is also stored on the arm; on anyone else's, the user chooses.
- **Chat:** the chat with gated computer use stays. Phase 1: in each duck window (the duck's own chat, unchanged).
  Next: the agent and the AI key move into the local service, so the chat works without a duck and operates the
  app's own screens, with Approve before any move.
- **Accounts:** none needed. An optional Armature sign-in later, for lab fleet ownership, syncing nicknames and
  calibrations, and a shared AI key.

## Phases

1. **Shell and release** (this build): Tauri shell, local service, stopping, microDuck windows, one log,
   signed macOS releases.
2. **SO-101:** USB discovery by serial number, nicknames, calibration (from SO101 Studio's calibrator), joint
   control, leader → follower teleop with the 18° readiness check, soft start and the 1 s operator-loss stop;
   several pairs at once.
3. **Piper + 7-DOF leader and Hiwonder SO-101:** CAN link fix-it, the 7-DOF joint map, Hiwonder bus servos.
4. **Chat in the app, unified logs and the debug bundle;** the duck's pages inside the main window.
5. **Later:** SO-102, I2RT YAM, optional sign-in.

## Who may do what (the service)

- Binds to 127.0.0.1 only (`--lan` lets other computers watch).
- Commands (anything but GET) only from this computer, and only from Studio's own page (same Origin) or with the
  app's secret token. The Host header must name the service (no DNS rebinding).
- Duck windows get one native command, stop all (`app/src-tauri/capabilities/duck.json`).
