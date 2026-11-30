# Armature Studio

Web engineering console for the **Armature Duck 2.0** (IndieDuck) bipedal robot by [Armature AI Labs](https://github.com/armature-ai-labs).
It runs on the robot's Radxa ZERO 3W and is used from any browser on the same network: servo setup and calibration,
IMU orientation, gamepad pairing and mapping, camera and ToF depth views, actions, models, logs, Wi-Fi and updates.

Based on Microduck Studio from [microduck-replica](https://github.com/fanhao375/microduck-replica). See [NOTICE.md](NOTICE.md) for credits and licences.

## Hardware recognition check

Check that the duck sees all its electronics (15 servos, bus IMU, battery, ToF, camera, gamepad) before and during wiring:
```bash
tools/hwcheck-remote.sh radxa@duck-c4ef.local
```
Read-only: no torque, no motion, no register writes. Details and a part-by-part bring-up order: [docs/HARDWARE_CHECK.md](docs/HARDWARE_CHECK.md).

## Run

On the robot the Studio is installed by the firmware image ([Armature-Duck-2.0-Firmware](https://github.com/armature-ai-labs/Armature-Duck-2.0-Firmware)) and served at `http://<duck>:8000/`.

Local development against the fake robot daemons:
```bash
python3 -I dev/fake_robotd.py --fixture tests/fixtures/now-20261018.jsonl
python3 -I run.py --robotd tcp:127.0.0.1:17001 --configd tcp:127.0.0.1:17002
```

## Deploy changes to a duck

- Single web files, with backup, drift check and rollback (no root needed):
  `DUCK=radxa@duck-c4ef.local tools/gate_deploy.sh <name> web/styles.css`
  and `tools/gate_deploy.sh --rollback <name>`.
- Full install: the `armature-studio-*-update.tar.gz` packages on the firmware repo's releases.

## Tests

```bash
python3 -I run_tests.py                      # full suite (Python)
node tests/duck3d_unit.mjs                   # JS unit tests, one file each
```

## Layout

- `studio/`: backend (Starlette + asyncio): servo bus sessions, IMU and joint calibration, gamepad, updates, maintenance.
- `web/`: frontend (vendored Preact/htm and three.js, no CDN). Theme tokens in `web/tokens.css`.
- `deploy/`: systemd unit, root helpers, install scripts.
- `dev/`: fake robotd/configd and tools for offline development.
- `tools/`: Armature tools: `hwcheck.py`, `hwcheck-remote.sh`, `gate_deploy.sh`.
- `docs/`: hardware check guide, v2.0.1 bug list, upstream README.

## Changelog

- **v2.0.1** (2026-11): brand alignment and contrast fixes on every page, Servos page and mobile tab bar fixes,
  ToF/duck 3D improvements, hardware recognition check. See [docs/BUGLIST-v2.0.1.md](docs/BUGLIST-v2.0.1.md).
- **v2.0.0**: Armature Studio dark interface on Microduck Studio.

Code is Apache-2.0. The 3D duck model in `web/model/` is CC BY-NC-SA 4.0 (non-commercial). See [NOTICE.md](NOTICE.md).
