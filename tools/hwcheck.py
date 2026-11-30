#!/usr/bin/env python3
"""Armature Duck 2.0 hardware recognition check.

Answers one question: does the duck see every electronics part it should?
Read-only by design: no torque, no motion, no register writes, no calibration changes.

Sources (same ones Armature Studio uses):
  robotd   /run/robotd.sock    servos (IDs 10-14, 20-24, 30-34), bus IMU (ID 200), battery, control loop
  configd  /run/configd.sock   gamepad, Wi-Fi, system info
  tofd/mediad  /run/tofd/tof.sock, /run/mediad/media.sock   ToF frame and camera service (Studio's own probes)
  Linux    /dev, /sys, /proc   serial port, I2C bus, Bluetooth adapter, sound card, SoC temperature

When robotd is stopped and nothing else holds the servo port, --direct-scan pings each servo ID
with the Studio's own Feetech driver (PING + register reads only). It refuses to run while robotd
or a Studio servo session owns the bus.

Usage (on the duck):
  python3 tools/hwcheck.py                 # check everything, human-readable table
  python3 tools/hwcheck.py --json          # machine-readable
  python3 tools/hwcheck.py --direct-scan --sweep   # robotd stopped: ping servos, look for stray IDs
From a computer:  tools/hwcheck-remote.sh radxa@duck-c4ef.local [args]
Exit code: 0 all expected parts recognized, 1 something missing or failing, 2 usage error.
"""
import argparse
import glob
import json
import os
import re
import socket
import subprocess
import sys
import time
import urllib.request

# ---------- locate the Studio package (repo checkout first, then the installed copy) ----------
_HERE = os.path.dirname(os.path.abspath(__file__))
for _root in (os.path.dirname(_HERE), "/opt/microduck/software/current/studio"):
    if os.path.isfile(os.path.join(_root, "studio", "__init__.py")):
        sys.path[:0] = [_root, os.path.join(_root, "deps")]
        break
try:
    from studio.commit import JOINT_ID          # name -> servo ID, the Duck 2.0 wiring contract
    from studio.imu import bus_imu_of           # Studio's own bus-IMU detection
except Exception:  # noqa: BLE001  (keep the tool usable even if Studio is missing)
    JOINT_ID = {"left_hip_yaw": 20, "left_hip_roll": 21, "left_hip_pitch": 22, "left_knee": 23, "left_ankle": 24,
                "neck_pitch": 30, "head_pitch": 31, "head_yaw": 32, "head_roll": 33, "mouth": 34,
                "right_hip_yaw": 10, "right_hip_roll": 11, "right_hip_pitch": 12, "right_knee": 13, "right_ankle": 14}
    bus_imu_of = None

API_VERSION = 42
SERVO_PORT = "/dev/ttyS2"
IMU_ID = 200
BATTERY_V = (6.6, 8.6)          # 2S Li-ion pack, 7.4 V nominal
SIDE = {1: "right leg", 2: "left leg", 3: "head"}
OK, FAIL, WARN, SKIP = "ok", "fail", "warn", "skip"


class Report:
    def __init__(self):
        self.rows = []

    def add(self, group, part, status, detail="", hint=""):
        self.rows.append({"group": group, "part": part, "status": status, "detail": detail, "hint": hint})

    @property
    def failed(self):
        return [r for r in self.rows if r["status"] == FAIL]


# ---------- transports ----------
def rpc(addr, method, params=None, timeout=3.0):
    """One JSON-RPC 2.0 NDJSON call. Returns (result, error_text)."""
    if not addr or addr == "none":
        return None, "disabled"
    try:
        if addr.startswith("tcp:"):
            host, _, port = addr[4:].rpartition(":")
            s = socket.create_connection((host or "127.0.0.1", int(port)), timeout=timeout)
        else:
            path = addr[5:] if addr.startswith("unix:") else addr
            if not os.path.exists(path):
                return None, f"{path} missing (daemon not running)"
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            s.settimeout(timeout)
            s.connect(path)
    except OSError as e:
        return None, f"cannot connect to {addr}: {e}"
    try:
        s.settimeout(timeout)
        s.sendall((json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}}) + "\n").encode())
        buf = b""
        deadline = time.monotonic() + timeout
        while b"\n" not in buf and time.monotonic() < deadline:
            chunk = s.recv(65536)
            if not chunk:
                break
            buf += chunk
        while buf:
            line, _, buf = buf.partition(b"\n")
            try:
                msg = json.loads(line)
            except ValueError:
                continue
            if msg.get("id") == 1:
                if "error" in msg:
                    return None, (msg["error"] or {}).get("message", "error")
                return msg.get("result"), None
            if b"\n" not in buf:                         # skip notifications, read more
                more = s.recv(65536)
                if not more:
                    break
                buf += more
        return None, "no reply"
    except OSError as e:
        return None, f"{type(e).__name__}: {e}"
    finally:
        s.close()


def http_json(url, timeout=4.0):
    if not url or url == "none":
        return None, "disabled"
    try:
        with urllib.request.urlopen(url, timeout=timeout) as r:
            return json.loads(r.read().decode("utf-8")), None
    except Exception as e:  # noqa: BLE001
        return None, f"{type(e).__name__}: {e}"


def unit_active(name):
    try:
        out = subprocess.run(["systemctl", "is-active", name], capture_output=True, text=True, timeout=3)
        return out.stdout.strip() == "active"
    except Exception:  # noqa: BLE001
        return None


# ---------- checks ----------
def missing_ids_in(obj):
    """robotd reports 'missing IDs [10, 11, ...]' inside its error strings."""
    found = set()
    for m in re.finditer(r"missing IDs \[([\d,\s]*)\]", json.dumps(obj)):
        found.update(int(x) for x in m.group(1).replace(" ", "").split(",") if x)
    return found


def check_robotd(rep, addr):
    hello, err = rpc(addr, "hello", {"api_version": API_VERSION})
    if err:
        rep.add("Controller", "robotd", FAIL, err,
                "robotd not reachable. If Studio Servo Tuning is active, click 'Hand Back to robotd', "
                "or run with --direct-scan while robotd is stopped.")
        return None
    v = (hello or {}).get("api_version")
    rep.add("Controller", "robotd", OK if v in (API_VERSION, None) else WARN,
            f"api {v}, daemon {(hello or {}).get('daemon_version', '?')}",
            "" if v in (API_VERSION, None) else f"Studio expects api {API_VERSION}; usually compatible")
    health, herr = rpc(addr, "robot.health")
    bus, berr = rpc(addr, "robot.busStatus", timeout=5)
    calib, _ = rpc(addr, "robot.busCommand", {"action": "calibration-status"})
    if berr:
        rep.add("Servo bus", SERVO_PORT, FAIL, berr)
        return health
    phase = bus.get("phase")
    by_id = (bus.get("device_communication") or {}).get("by_id") or {}
    # Judge the CURRENT read only. native.telemetry.last_failure is history (robotd may have recovered long ago).
    trace = (bus.get("device_communication") or {}).get("last_trace") or {}
    missing = {int(i) for i in trace.get("missing_ids") or [] if str(i).isdigit()}
    if phase != "control":
        current = {k: v for k, v in bus.items() if k not in ("native", "last_failure")}   # skip history
        missing |= missing_ids_in(current) | missing_ids_in(health or {})
    rep.add("Servo bus", f"{bus.get('port', SERVO_PORT)} ({(bus.get('native') or {}).get('backend', 'feetech')})",
            OK if phase == "control" else WARN, f"phase={phase}, mode={bus.get('mode')}, build={bus.get('build')}",
            "waiting_for_bus usually means no servo answers: check servo power and the bus cable" if phase == "waiting_for_bus" else "")
    cal_joints = {j.get("id"): j for j in ((calib or {}).get("calibration") or {}).get("joints") or [] if isinstance(j, dict)}
    # Commissioning mode reports each servo in last_sample.servos; motion mode in device_communication.by_id.
    sample = {s.get("id"): s for s in ((bus.get("last_sample") or {}).get("servos") or []) if isinstance(s, dict)}
    for name, sid in sorted(JOINT_ID.items(), key=lambda kv: kv[1]):
        c = by_id.get(str(sid))
        side = SIDE.get(sid // 10, "")
        label = f"ID {sid} {name}"
        sm = sample.get(sid)
        if sid in missing:
            rep.add("Servos", label, FAIL, f"{side}: no reply on the bus", "Check this servo's cable, power and ID")
        elif sm is not None and c is None:
            v, t = sm.get("voltage_v"), sm.get("temperature_c")
            rep.add("Servos", label, OK, f"{side}: responding" + (f", {v:.1f} V" if isinstance(v, (int, float)) else "")
                    + (f", {t} C" if t is not None else ""))
        elif c is None:
            seen_any = bool(by_id) or bool(sample)
            rep.add("Servos", label, FAIL if (phase in ("control", "ready") and seen_any) else SKIP,
                    f"{side}: not in robotd's device list", "" if phase == "control" else "robotd has not read the bus yet")
        elif c.get("consecutive_missing", 0) or c.get("consecutive_timeout", 0) >= 3:
            rep.add("Servos", label, FAIL, f"{side}: {c.get('consecutive_missing')} missing, {c.get('consecutive_timeout')} timeouts in a row",
                    "Intermittent: reseat the daisy-chain connector")
        else:
            cj = cal_joints.get(sid)
            cal = "" if cj is None else (", calibrated" if cj.get("calibrated") else ", NOT calibrated")
            rate = f", {c.get('timeout', 0)} timeouts total" if c.get("timeout") else ""
            rep.add("Servos", label, OK, f"{side}: responding{cal}{rate}")
    # Bus IMU (ID 200), using Studio's own detection when available
    imu = bus_imu_of(bus) if bus_imu_of else None
    imu_ready = ((health or {}).get("imu") or {}).get("ready")
    if imu:
        rep.add("Sensors", f"Bus IMU (ID {IMU_ID})", OK if imu_ready is not False else WARN,
                f"{imu.get('board') or ''} protocol={imu.get('protocol')} profile={imu.get('profile', '?')}, ready={imu_ready}")
    elif imu_ready:
        rep.add("Sensors", "IMU", OK, "robotd reports IMU ready")
    else:
        rep.add("Sensors", f"Bus IMU (ID {IMU_ID})", FAIL, "robotd did not detect an IMU",
                "Bus IMUs are detected at boot: wire it, then reboot or restart robotd")
    return health


def check_health(rep, health):
    if not health:
        return
    b = health.get("battery") or {}
    v = b.get("volts")
    if isinstance(v, (int, float)):
        lo, hi = BATTERY_V
        rep.add("Power", "Battery (2S)", OK if lo <= v <= hi else FAIL, f"{v:.2f} V, {b.get('percent', 0):.0f}%",
                "" if lo <= v <= hi else f"Expected {lo}-{hi} V: charge or check the battery lead")
    else:
        rep.add("Power", "Battery (2S)", FAIL, "no voltage reading", "Check battery connection to the Robot HAT")
    cl = health.get("control_loop") or {}
    if cl:
        hz, tgt = cl.get("achieved_hz"), cl.get("target_hz")
        rep.add("Controller", "Control loop", OK if hz and tgt and hz >= 0.95 * tgt else WARN, f"{hz or 0:.1f} / {tgt} Hz")
    t = health.get("cpu_temp_c")
    if isinstance(t, (int, float)):
        rep.add("Controller", "SoC temperature", OK if t < 80 else WARN, f"{t:.0f} C", "" if t < 80 else "Add a heatsink or airflow")


def check_configd(rep, addr):
    pad, err = rpc(addr, "pad.status")
    if err:
        rep.add("Inputs", "Gamepad (configd)", SKIP, err)
    else:
        pads = pad.get("pads") or []
        rep.add("Inputs", "Gamepad", OK if pads else WARN, f"{len(pads)} paired/connected, driver {pad.get('driver')}",
                "" if pads else "Pair it in Studio > Gamepad")
    net, err = rpc(addr, "net.status")
    if not err:
        state = net.get("state")
        rep.add("Network", "Wi-Fi", OK if state == "connected" else WARN,
                f"{state} {net.get('ssid') or ''} {net.get('ip4') or ''}".strip())
    info, err = rpc(addr, "system.info")
    if not err:
        rep.add("Controller", "System", OK, f"{info.get('name')} serial {info.get('serial', '?')}")


def check_sensors(rep, tof_addr, camera_addr, studio_url, root="/"):
    """ToF and camera through the Studio's own read-only probes (no login, no capture, no video start)."""
    try:
        import asyncio
        from studio.sensors import Sensors
        from studio.sensors_auto import camera_present
    except Exception:  # noqa: BLE001  Studio package missing: fall back to its HTTP API
        return check_sensors_http(rep, studio_url)
    s = Sensors(root=root, tof_addr=tof_addr, camera_addr=camera_addr)
    try:
        tof = asyncio.run(s.tof())
    except Exception as e:  # noqa: BLE001
        tof = {"state": "error", "reason": f"{type(e).__name__}: {e}"}
    state = tof.get("state")
    if state in ("unavailable", "error"):
        rep.add("Sensors", "ToF depth sensor", FAIL, f"{state}: {tof.get('reason') or ''}".strip(),
                "tofd not running" if "offline" in str(tof.get("reason")) else
                "Check the ToF ribbon and I2C wiring (tofd expects address 0x52 on /dev/i2c-3)")
    elif state == "waiting":
        rep.add("Sensors", "ToF depth sensor", WARN, f"connected, no frame yet ({tof.get('sensor') or 'sensor'})")
    else:
        valid = sum(1 for z in tof.get("zones") or [] if isinstance(z, dict) and z.get("kind") == "range")
        rep.add("Sensors", "ToF depth sensor", OK, f"{tof.get('sensor') or 'sensor'} streaming, {valid}/64 zones in range")
    present = camera_present(root)
    try:
        cam = asyncio.run(s.camera())
    except Exception as e:  # noqa: BLE001
        cam = {"service_state": "error", "service_reason": str(e)}
    rep.add("Sensors", "Camera (IMX219, I2C 0x10)", OK if present else FAIL,
            "detected by the kernel" if present else "not detected by the kernel",
            "" if present else "Check the CSI ribbon (contacts facing the right way, latch closed), then reboot")
    svc = cam.get("service_state")
    rep.add("Sensors", "Camera service (mediad)", OK if svc == "online" else WARN,
            f"{svc}: {cam.get('service_reason') or ''}".strip(": "), "" if svc == "online" else "Check mediad.service")
    if cam.get("source") == "test":
        rep.add("Sensors", "Camera source setting", WARN, "configured to Test Pattern",
                "Switch the source to Camera in Studio > Camera once the camera is detected")


def check_sensors_http(rep, base):
    for key, part in (("tof", "ToF depth sensor"), ("camera", "Camera")):
        data, err = http_json(f"{base}/api/{key}") if base != "none" else (None, "disabled")
        if err or not (isinstance(data, dict) and data.get("ok")):
            rep.add("Sensors", part, SKIP, f"Studio API not readable: {err or (data or {}).get('error')}")
            continue
        d = data["data"]
        if key == "tof":
            good = d.get("state") not in ("unavailable", "error", "waiting")
            rep.add("Sensors", part, OK if good else FAIL, f"{d.get('state')}: {d.get('reason') or ''}".strip(": "))
        else:
            present = (d.get("auto") or {}).get("camera_present")
            rep.add("Sensors", part, OK if present else (FAIL if present is False else WARN),
                    f"present={present}, service {d.get('service_state')}")


def check_linux(rep):
    rep.add("Controller", f"Servo UART {SERVO_PORT}", OK if os.path.exists(SERVO_PORT) else FAIL,
            "present" if os.path.exists(SERVO_PORT) else "missing", "" if os.path.exists(SERVO_PORT) else "UART overlay not enabled")
    rep.add("Controller", "I2C bus /dev/i2c-3", OK if os.path.exists("/dev/i2c-3") else WARN,
            "present" if os.path.exists("/dev/i2c-3") else "missing")
    hci = glob.glob("/sys/class/bluetooth/hci*")
    rep.add("Inputs", "Bluetooth adapter", OK if hci else FAIL, ", ".join(os.path.basename(h) for h in hci) or "none")
    try:
        cards = [l.strip() for l in open("/proc/asound/cards") if re.match(r"\s*\d+ \[", l)]
    except OSError:
        cards = []
    rep.add("Inputs", "Sound card (mic/speaker)", OK if cards else WARN, "; ".join(c.split("]:", 1)[-1].strip() for c in cards) or "none")


# ---------- direct bus scan (robotd stopped only) ----------
def bus_owner():
    if unit_active("robotd"):
        return "robotd is running"
    if unit_active("microduck-bus-hold"):
        return "a Studio servo session holds the bus (click 'Hand Back to robotd' or close Servo Tuning first)"
    return None


def direct_scan(rep, port, sweep, ser=None):
    owner = None if ser is not None else bus_owner()
    if owner:
        rep.add("Servo bus", "direct scan", SKIP, f"not run: {owner}", "Use robotd's view above, or stop robotd first")
        return
    from studio.bus.feetech import FeetechBus   # Studio's driver: PING and READ only are used here
    try:
        bus = FeetechBus(port, ser=ser)
    except Exception as e:  # noqa: BLE001
        rep.add("Servo bus", f"direct scan {port}", FAIL, f"cannot open: {e}", "Is the user in the dialout group?")
        return
    found = {}
    try:
        for name, sid in sorted(JOINT_ID.items(), key=lambda kv: kv[1]):
            err = bus.ping(sid)
            label = f"ID {sid} {name}"
            if err is None:
                rep.add("Servos (direct)", label, FAIL, f"{SIDE.get(sid // 10)}: no reply", "Check cable, power and ID")
                continue
            found[sid] = name
            try:
                st = bus.state(sid)
                rep.add("Servos (direct)", label, OK if 6.0 <= st["volt"] <= 8.8 else WARN,
                        f"{st['volt']:.1f} V, {st['temp']} C, pos {st['pos']}" + (f", status {st['status_text']}" if st["status_text"] else ""))
            except Exception as e:  # noqa: BLE001
                rep.add("Servos (direct)", label, WARN, f"pings but state read failed: {e}")
        imu_err = bus.ping(IMU_ID)
        rep.add("Sensors (direct)", f"Bus IMU (ID {IMU_ID})", OK if imu_err is not None else WARN,
                "answers Feetech PING" if imu_err is not None else "no Feetech reply",
                "" if imu_err is not None else "DXL2-protocol IMU boards do not answer Feetech PING; robotd detects them at boot")
        if sweep:
            expected = set(JOINT_ID.values()) | {IMU_ID}
            stray = [i for i in range(0, 254) if i not in expected and bus.ping(i) is not None]
            rep.add("Servos (direct)", "Stray IDs (0-253)", OK if not stray else FAIL,
                    "none" if not stray else ", ".join(map(str, stray)),
                    "" if not stray else "A servo still has a factory/wrong ID (new Feetech servos ship as ID 1): set its ID in Studio > Servos")
    finally:
        bus.close()


# ---------- output ----------
MARK = {OK: "OK  ", FAIL: "FAIL", WARN: "WARN", SKIP: "SKIP"}


def render(rep):
    out, group = [], None
    for r in rep.rows:
        if r["group"] != group:
            group = r["group"]
            out.append(f"\n{group}")
        line = f"  [{MARK[r['status']]}] {r['part']:<28} {r['detail']}"
        out.append(line.rstrip())
        if r["hint"] and r["status"] in (FAIL, WARN):
            out.append(f"         -> {r['hint']}")
    counts = {s: sum(1 for r in rep.rows if r["status"] == s) for s in (OK, WARN, FAIL, SKIP)}
    servos = [r for r in rep.rows if r["group"].startswith("Servos") and r["part"].startswith("ID ")]
    seen = sum(1 for r in servos if r["status"] == OK)
    out.append(f"\nSummary: {counts[OK]} ok, {counts[WARN]} warn, {counts[FAIL]} fail, {counts[SKIP]} skipped"
               + (f" | servos recognized {seen}/{len(JOINT_ID)}" if servos else ""))
    return "\n".join(out)


def main(argv=None):
    ap = argparse.ArgumentParser(description="Armature Duck 2.0 hardware recognition check (read-only)")
    ap.add_argument("--robotd", default="unix:/run/robotd.sock", help="robotd address, unix:/path or tcp:host:port, or 'none'")
    ap.add_argument("--configd", default="unix:/run/configd.sock", help="configd address or 'none'")
    ap.add_argument("--tof", default="unix:/run/tofd/tof.sock", help="tofd address (read-only tof.stream, one frame)")
    ap.add_argument("--camera", default="unix:/run/mediad/media.sock", help="mediad address (read-only hello)")
    ap.add_argument("--studio", default="http://127.0.0.1:8000", help="Studio URL, only used if the Studio package is missing")
    ap.add_argument("--direct-scan", action="store_true", help="Ping servos directly (only when robotd and Studio servo session are stopped)")
    ap.add_argument("--sweep", action="store_true", help="With --direct-scan: also ping IDs 0-253 to find servos with wrong IDs")
    ap.add_argument("--port", default=SERVO_PORT)
    ap.add_argument("--no-linux", action="store_true", help="Skip /dev, /sys, /proc checks (off-duck testing)")
    ap.add_argument("--sim-bus", help=argparse.SUPPRESS)   # test hook: comma-separated IDs on a simulated bus
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args(argv)
    rep = Report()
    health = check_robotd(rep, a.robotd) if a.robotd != "none" else None
    check_health(rep, health)
    check_configd(rep, a.configd)
    check_sensors(rep, a.tof, a.camera, a.studio)
    if not a.no_linux:
        check_linux(rep)
    if a.direct_scan or a.sim_bus:
        ser = None
        if a.sim_bus:
            from studio.bus.sim_bus import SimSerial
            ser = SimSerial([int(x) for x in a.sim_bus.split(",") if x])
        direct_scan(rep, a.port, a.sweep, ser=ser)
    if a.json:
        print(json.dumps({"ok": not rep.failed, "rows": rep.rows}, indent=2))
    else:
        print("Armature Duck 2.0 hardware recognition check (read-only)")
        print(render(rep))
    return 1 if rep.failed else 0


if __name__ == "__main__":
    sys.exit(main())
