# Armature Studio

One desktop app for every robot and arm at [Armature AI Labs](https://github.com/armature-ai-labs): get started,
calibrate, operate, debug and read the logs of the microDuck, SO-101 arms, the AgileX Piper with the 7-DOF leader,
Hiwonder SO-101 arms, and more as they arrive (SO-102, I2RT YAM).

**Status: Phase 1.** The app shell, the local service, stopping, the microDuck connection and signed releases.
Arms arrive in the next builds. Plan: [docs/architecture.md](docs/architecture.md).

## Download

From [Releases](https://github.com/armature-ai-labs/armature-studio/releases): the `.dmg` for a Mac with Apple chip,
`.msi` or `-setup.exe` for Windows, `.AppImage` or `.deb` for Linux. The Mac app is signed and notarised, so it
opens normally.

## Safety

- **Each device has its own stop** on its card and page: the E-STOP for a microDuck (while its Studio is open in
  the app) and torque off for an arm (it falls under its own weight, the Piper too).
- **Stop all** stops every connected device at once: Esc (unless a dialog is open), Cmd/Ctrl+. or Armature Studio ›
  Stop All Hardware, and a small "Stop all" in the top bar while two or more devices are connected. It stays on
  until you reset it, and nothing can move while it is on. With nothing connected there is nothing to stop, so it
  does nothing.
- Connecting never moves anything. Only a control that says it moves something does.
- Other computers on the network can watch Studio but never control it. Commands must come from Studio's own
  window, or carry the app's secret token.

## How it fits together

```
Armature Studio.app (Tauri)
├── main window ── http://127.0.0.1:<port>/  ←  local service (Python, aiohttp), drives USB/CAN arms
│                                               stop-all latch, device list, nicknames, one log
└── one window per microDuck ── http://<duck>:8000/   (the duck's own Studio: setup, IMU, gamepad, chat)
```

- `app/`: the Tauri shell (Rust). Starts the service, opens duck windows, stops one device or all of them.
- `service/`: the local service (`python -m armature_service`). Bundled as a signed folder build.
- `ui/`: the app's screens (Preact + htm, no build step), served by the service.
- The microDuck's Studio lives in [Armature-Duck-2.0](https://github.com/armature-ai-labs/Armature-Duck-2.0)
  (`software/studio`) and runs on the duck. It works in a browser too.

## Develop

```bash
# The service and the screens, in your browser (cameras work here):
cd service && pip install -r requirements.txt && python -m armature_service --port 8770 --open

# The desktop app (starts the service from source):
cd app && npm ci && npx tauri dev

# Tests
cd service && python -m unittest discover -s tests
bash scripts/build_service.sh          # folder build + smoke test
```

On macOS, build the service with a standalone Python, not a framework one (python.org, Homebrew, setup-python):
the app bundle copies the service without its symlinks, and Apple rejects the copied framework files.
`uv venv --seed --python 3.12 --python-preference only-managed .venv && source .venv/bin/activate` does it;
`build_service.sh` stops with an error if the folder has symlinks.

## Releasing

Push a tag `vX.Y.Z` that matches `app/src-tauri/tauri.conf.json` and `service/armature_service/__init__.py`, or
run **Actions → Release**. The Mac build is signed with the team's Developer ID, notarised and stapled; the job
fails unless Apple answers "Accepted". It needs seven repository secrets, which you set yourself from a Mac with the
certificate in its keychain (each script asks with hidden input):

```bash
scripts/set-apple-secrets.sh "$HOME/Downloads/Armature Lab/.geas-signing"
scripts/set-apple-api-key.sh ~/Downloads/AuthKey_<KEYID>.p8
```

## Licence

Apache-2.0 (`LICENSE`). Fonts and vendored libraries: see `NOTICE.md`.
