"""Service tests: who may send commands, stop-all latching, ducks, logs. Run: python -m unittest discover -s tests"""
import asyncio
import json
import tempfile
import time
import unittest
from unittest import mock

from aiohttp.test_utils import TestClient, TestServer

from armature_service import server as srv
from armature_service.paths import default_ui_dir


class ServiceTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.app = srv.make_app(self.tmp.name, default_ui_dir(), token="secret")
        self.client = TestClient(TestServer(self.app))
        await self.client.start_server()
        self.base_origin = f"http://{self.client.host}:{self.client.port}"

    async def asyncTearDown(self):
        await self.client.close()
        self.tmp.cleanup()

    async def test_health_and_page(self):
        r = await self.client.get("/api/health")
        self.assertEqual((await r.json())["service"], "armature-studio")
        r = await self.client.get("/")
        self.assertIn("Armature Studio", await r.text())

    async def test_foreign_origin_cannot_command(self):
        r = await self.client.post("/api/estop", json={}, headers={"Origin": "https://evil.example"})
        self.assertEqual(r.status, 403)
        self.assertFalse(self.app["estop"].latched)

    async def test_token_allows_command_from_other_origin(self):
        r = await self.client.post("/api/estop", json={"source": "duck window", "duck": [{"id": "d1", "ok": True}]},
                                   headers={"Origin": "http://duck-c4ef.local:8000", "X-Armature-Token": "secret"})
        self.assertEqual(r.status, 200)
        self.assertTrue(self.app["estop"].latched)

    async def test_wrong_token_refused(self):
        r = await self.client.post("/api/estop", json={}, headers={"Origin": "http://x:8000", "X-Armature-Token": "nope"})
        self.assertEqual(r.status, 403)

    async def test_other_computers_watch_only(self):
        with mock.patch.object(srv, "_loopback", return_value=False):
            r = await self.client.post("/api/estop", json={})
            self.assertEqual(r.status, 403)
            r = await self.client.get("/api/devices")
            self.assertEqual(r.status, 200)

    async def test_stop_all_calls_every_device_in_parallel_and_latches(self):
        es = self.app["estop"]
        calls = []

        def slow():
            time.sleep(0.4)
            calls.append("slow")
            return "torque off"

        def broken():
            raise OSError("bus gone")

        es.register("a", "Amber", slow)
        es.register("b", "Bone", slow)
        es.register("c", "Piper", broken)
        t0 = time.monotonic()
        r = await self.client.post("/api/estop", json={"source": "Esc"})
        st = await r.json()
        self.assertLess(time.monotonic() - t0, 0.75)          # parallel, not 1.2 s
        self.assertTrue(st["latched"])
        self.assertEqual(sorted(x["ok"] for x in st["results"]), [False, True, True])
        with self.assertRaises(PermissionError):
            es.require_clear()
        r = await self.client.post("/api/estop/reset", json={})
        self.assertFalse((await r.json())["latched"])
        es.require_clear()
        logs = (await (await self.client.get("/api/logs")).json())["items"]
        self.assertTrue(any("Stop all from Esc" in i["message"] for i in logs))

    async def test_nothing_connected_does_not_latch(self):
        r = await self.client.post("/api/estop", json={"source": "Esc"})
        st = await r.json()
        self.assertFalse(st["latched"])
        self.assertTrue(st["nothing"])
        logs = (await (await self.client.get("/api/logs")).json())["items"]
        self.assertTrue(any("nothing to stop" in i["message"] for i in logs))

    async def test_duck_report_from_shell_is_recorded(self):
        r = await self.client.post("/api/estop", json={"source": "Esc", "duck": [{"id": "d1", "name": "Duck", "ok": True,
                                                                               "result": "E-STOP sent"}]})
        st = await r.json()
        self.assertEqual(st["results"][0]["name"], "Duck")

    async def test_add_rename_remove_duck(self):
        async def fake_probe(host, timeout=3.0):
            return {"ok": True, "url": f"http://{host}:8000/"}
        with mock.patch.object(srv, "probe", fake_probe):
            r = await self.client.post("/api/ducks", json={"host": "duck-c4ef.local", "nickname": "Quackers"})
            d = (await r.json())["duck"]
            r = await self.client.post("/api/ducks", json={"host": "duck-c4ef.local"})
            self.assertEqual((await r.json())["duck"]["id"], d["id"])          # same host, same duck
        r = await self.client.patch(f"/api/ducks/{d['id']}", json={"nickname": "Daisy"})
        self.assertEqual((await r.json())["duck"]["nickname"], "Daisy")
        saved = json.loads(open(f"{self.tmp.name}/ducks.json").read())
        self.assertEqual(saved["ducks"][0]["nickname"], "Daisy")
        r = await self.client.delete(f"/api/ducks/{d['id']}")
        self.assertTrue((await r.json())["ok"])
        self.assertEqual((await (await self.client.get("/api/devices")).json())["ducks"], [])

    async def test_bad_host_rejected(self):
        r = await self.client.post("/api/ducks", json={"host": "rm -rf /"})
        self.assertEqual(r.status, 400)

    async def test_unreachable_duck_not_added(self):
        async def fake_probe(host, timeout=3.0):
            return {"ok": False, "why": "No answer"}
        with mock.patch.object(srv, "probe", fake_probe):
            r = await self.client.post("/api/ducks", json={"host": "duck-0000.local"})
        self.assertEqual(r.status, 400)

    async def test_event_stream(self):
        ws = await self.client.ws_connect("/ws/events")
        hello = await ws.receive_json(timeout=2)
        self.assertEqual(hello["type"], "hello")
        await self.client.post("/api/estop", json={"source": "button"})
        seen = set()
        for _ in range(4):
            seen.add((await ws.receive_json(timeout=2))["type"])
            if {"estop", "log"} <= seen:
                break
        self.assertTrue({"estop", "log"} <= seen)
        await ws.close()


class HostCheck(unittest.IsolatedAsyncioTestCase):
    async def test_wrong_host_header_refused(self):
        with tempfile.TemporaryDirectory() as d:
            app = srv.make_app(d, default_ui_dir(), port=54321)
            client = TestClient(TestServer(app))
            await client.start_server()
            r = await client.get("/api/health", headers={"Host": "attacker.example:54321"})
            self.assertEqual(r.status, 421)
            r = await client.get("/api/health", headers={"Host": "127.0.0.1:54321"})
            self.assertEqual(r.status, 200)
            await client.close()


if __name__ == "__main__":
    unittest.main()
