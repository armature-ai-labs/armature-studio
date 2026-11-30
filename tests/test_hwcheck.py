"""tools/hwcheck.py: hardware recognition verdicts from robotd replies (no hardware needed)."""
import copy
import importlib.util
import json
import os
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("hwcheck", os.path.join(HERE, "..", "tools", "hwcheck.py"))
hw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hw)

FIXTURE = os.path.join(HERE, "fixtures", "now-20261018.jsonl")
ALL_IDS = sorted(hw.JOINT_ID.values())


def replies():
    out = {}
    with open(FIXTURE, encoding="utf-8") as f:
        for line in f:
            d = json.loads(line)
            if d.get("kind") == "reply":
                key = d["method"] + (":" + d["params"].get("action", "") if d["method"] == "robot.busCommand" else "")
                out[key] = (d["reply"] or {}).get("result")
    return out


def fake_rpc(table):
    def rpc(addr, method, params=None, timeout=3.0):
        key = method + (":" + params.get("action", "") if method == "robot.busCommand" else "")
        if key == "hello":
            return {"api_version": 42, "daemon_version": "test"}, None
        if key in table and table[key] is not None:
            return copy.deepcopy(table[key]), None
        return None, "no reply"
    return rpc


def servo_rows(rep):
    return {int(r["part"].split()[1]): r["status"] for r in rep.rows if r["group"].startswith("Servos") and r["part"].startswith("ID ")}


class Verdicts(unittest.TestCase):
    def run_robotd(self, table):
        rep = hw.Report()
        with mock.patch.object(hw, "rpc", fake_rpc(table)):
            hw.check_robotd(rep, "unix:/x")
        return rep

    def test_healthy_duck_recognizes_all_15_servos_and_imu(self):
        rep = self.run_robotd(replies())
        self.assertEqual(servo_rows(rep), {i: hw.OK for i in ALL_IDS})
        self.assertFalse(rep.failed)

    def test_historical_sync_read_failure_is_not_a_missing_servo(self):
        t = replies()
        self.assertIn("missing IDs", json.dumps(t["robot.busStatus"]["native"]["telemetry"]["last_failure"]))
        self.assertEqual(set(servo_rows(self.run_robotd(t)).values()), {hw.OK})

    def test_current_trace_missing_id_fails_that_servo_only(self):
        t = replies()
        t["robot.busStatus"]["device_communication"]["last_trace"]["missing_ids"] = [32]
        rows = servo_rows(self.run_robotd(t))
        self.assertEqual(rows[32], hw.FAIL)
        self.assertEqual(sum(1 for s in rows.values() if s == hw.OK), 14)

    def test_waiting_for_bus_with_no_replies_fails_every_servo(self):
        # Shape of duck-c4ef on 2026-11-27: servo power or bus cable absent.
        err = ("bus transaction failed: torque readback at register 40: bus transaction failed: Feetech Sync Read timeout; "
               "missing IDs [10, 11, 12, 13, 14, 20, 21, 22, 23, 24, 30, 31, 32, 33, 34]; request_sent=true, rx_bytes=0")
        t = {"robot.busStatus": {"mode": "commissioning", "phase": "waiting_for_bus", "port": "/dev/ttyS2",
                                 "last_cycle_error": err, "device_communication": {"by_id": {}, "last_trace": {}}},
             "robot.health": {"imu": {"ready": False}}}
        rep = self.run_robotd(t)
        self.assertEqual(servo_rows(rep), {i: hw.FAIL for i in ALL_IDS})
        self.assertTrue(any(r["part"].startswith("Bus IMU") and r["status"] == hw.FAIL for r in rep.rows))

    def test_commissioning_sample_counts_as_recognized(self):
        sample = [{"id": i, "voltage_v": 7.6, "temperature_c": 31} for i in ALL_IDS if i != 14]
        t = {"robot.busStatus": {"mode": "commissioning", "phase": "ready", "last_sample": {"servos": sample},
                                 "device_communication": {"by_id": {}, "last_trace": {}}},
             "robot.health": {"imu": {"ready": True}}}
        rows = servo_rows(self.run_robotd(t))
        self.assertEqual(rows[14], hw.FAIL)
        self.assertEqual(sum(1 for s in rows.values() if s == hw.OK), 14)

    def test_robotd_unreachable_is_reported_not_crashed(self):
        rep = hw.Report()
        with mock.patch.object(hw, "rpc", lambda *a, **k: (None, "/run/robotd.sock missing (daemon not running)")):
            self.assertIsNone(hw.check_robotd(rep, "unix:/run/robotd.sock"))
        self.assertEqual(rep.rows[0]["status"], hw.FAIL)


class DirectScan(unittest.TestCase):
    def test_sim_bus_finds_missing_and_stray_ids(self):
        from studio.bus.sim_bus import SimSerial
        rep = hw.Report()
        hw.direct_scan(rep, "/dev/null", sweep=True, ser=SimSerial([1] + [i for i in ALL_IDS if i != 34]))
        rows = servo_rows(rep)
        self.assertEqual(rows[34], hw.FAIL)
        self.assertEqual(sum(1 for s in rows.values() if s == hw.OK), 14)
        stray = next(r for r in rep.rows if r["part"].startswith("Stray"))
        self.assertEqual((stray["status"], stray["detail"]), (hw.FAIL, "1"))

    def test_direct_scan_refuses_while_bus_is_owned(self):
        rep = hw.Report()
        with mock.patch.object(hw, "bus_owner", return_value="robotd is running"):
            hw.direct_scan(rep, "/dev/ttyS2", sweep=False)
        self.assertEqual(rep.rows[0]["status"], hw.SKIP)


class Sensors(unittest.TestCase):
    def run_sensors(self, with_camera):
        import tempfile
        root = tempfile.mkdtemp()
        if with_camera:
            os.makedirs(os.path.join(root, "sys/bus/i2c/drivers/imx219/4-0010"))
        rep = hw.Report()
        hw.check_sensors(rep, "none", "none", "none", root=root)
        return {r["part"]: r for r in rep.rows}

    def test_camera_detected_from_kernel_imx219_entry(self):
        rows = self.run_sensors(with_camera=True)
        self.assertEqual(rows["Camera (IMX219, I2C 0x10)"]["status"], hw.OK)

    def test_missing_camera_and_tof_fail_with_wiring_hints(self):
        rows = self.run_sensors(with_camera=False)
        self.assertEqual(rows["Camera (IMX219, I2C 0x10)"]["status"], hw.FAIL)
        self.assertIn("CSI ribbon", rows["Camera (IMX219, I2C 0x10)"]["hint"])
        self.assertEqual(rows["ToF depth sensor"]["status"], hw.FAIL)


if __name__ == "__main__":
    unittest.main()
