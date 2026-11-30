# Hardware recognition check

`tools/hwcheck.py` answers one question: **does the duck see every electronics part it should?**
It is read-only. It never enables torque, moves a joint, writes a register or changes calibration.

## What it checks

| Part | Expected on Armature Duck 2.0 | Source |
|---|---|---|
| Servo bus | Feetech, `/dev/ttyS2`, 1 Mbaud | robotd `robot.busStatus` |
| Servos | 15 Feetech HD-1910: right leg IDs 10-14, left leg 20-24, head 30-34 | robotd (current read only, never old errors) |
| Bus IMU | IMU_TO_DXL board at bus ID 200 (LSM6DSV16X) | robotd, using Studio's own `bus_imu_of()` |
| Battery | 2S pack, 6.6-8.6 V | robotd `robot.health` |
| ToF depth sensor | 8x8 zones, I2C 0x52 on `/dev/i2c-3` | tofd: one read-only frame, using Studio's own probe |
| Camera | IMX219 CSI camera, I2C 0x10 | kernel driver entry (Studio's `camera_present`), mediad hello, Studio camera source setting |
| Gamepad | Bluetooth gamepad, paired | configd `pad.status` |
| Wi-Fi, system | network state, hostname, serial | configd |
| Linux devices | servo UART, I2C bus, Bluetooth adapter, sound card, SoC temperature | `/dev`, `/sys`, `/proc` |

## Run it

From your computer (needs SSH key login first: `ssh-copy-id radxa@<duck>`):
```bash
tools/hwcheck-remote.sh radxa@duck-c4ef.local
tools/hwcheck-remote.sh radxa@duck-c4ef.local --json > hwcheck.json
```
On the duck, from a checkout of this repo:
```bash
python3 tools/hwcheck.py
```
Exit code 0 means every expected part was recognized, 1 means something is missing or failing.

### When robotd is not running

robotd owns the servo bus. If the Studio's Servo Tuning session is active, robotd is paused:
click **Hand Back to robotd** in the Studio, then run the check again.

To probe servos with robotd stopped (for example before its configuration is done), use the direct scan.
It uses the Studio's own Feetech driver and sends only PING and register reads:
```bash
python3 tools/hwcheck.py --direct-scan            # ping the 15 expected IDs, read volts/temp/position
python3 tools/hwcheck.py --direct-scan --sweep    # also ping IDs 0-253 to find servos with a wrong ID
```
It refuses to run while robotd or a Studio servo session holds the bus. New Feetech servos ship as ID 1:
`--sweep` reports them as stray IDs so you can set the right ID in Studio > Servos.

## Suggested bring-up order

Run the check after each step; only move on when that step's rows are OK.

1. **Battery and Robot HAT.** Expect Battery OK (6.6-8.6 V) and robotd reachable.
2. **Servo bus, one chain at a time.** Right leg (10-14), then left leg (20-24), then head (30-34).
   A whole chain missing points at the chain's first connector or power; one missing ID points at that servo.
3. **Bus IMU (ID 200).** robotd detects it at boot: wire it, then reboot (or restart robotd) before checking.
4. **ToF sensor, camera.** Check ribbon orientation if they stay `unavailable`.
5. **Gamepad.** Pair it in Studio > Gamepad.

## Tests

`tests/test_hwcheck.py` covers a healthy duck (recorded robotd replies), a historical bus error that must not
count as a missing servo, a single missing servo, the "no servo answers" state (`waiting_for_bus`),
commissioning mode, the direct scan against the Studio's simulated bus (missing ID and stray ID 1),
and camera/ToF detection.
