# Notices and licences

Armature Studio is the web engineering console for the Armature Duck 2.0 (IndieDuck) robot,
maintained by Armature AI Labs. It is based on **Microduck Studio** from the
[microduck-replica](https://github.com/fanhao375/microduck-replica) project
(`software/studio/`), which builds on Pollen Robotics' Microduck.

Different parts of this repository carry different licences:

| Path | What | Licence |
|---|---|---|
| `studio/`, `web/` (code), `deploy/`, `dev/`, `tests/`, `tools/`, `run.py`, `run_tests.py` | Studio backend, frontend code, deploy scripts, tests, Armature tools | Apache-2.0 (see `LICENSE`) |
| `web/model/` (`model.json`, `meshes.bin`, `meshes.bin.gz`, `stills/`) | 3D duck model and action thumbnails shown in the Studio | **CC BY-NC-SA 4.0**: derivative of Pollen Robotics' Microduck 3D model. Non-commercial, share-alike. See `web/model/NOTICE.md` |
| Upstream documentation: `MODEL_IMPORT.md`, `deploy/*.md`, `docs/upstream-README.md` | Docs from microduck-replica | CC BY-NC-SA 4.0 (upstream documentation licence) |
| `web/vendor/three/` | three.js 0.160.0 | MIT (`web/vendor/licenses/three-0.160.0-MIT.txt`) |
| `web/vendor/preact-htm*.js` | Preact, htm | MIT, Apache-2.0 (`web/vendor/licenses/`) |
| `web/vendor/fonts/` | Space Grotesk, Space Mono, Instrument Serif | SIL Open Font License 1.1 (`web/vendor/fonts/OFL-*.txt`) |
| `deps/` | Bundled pure-Python packages (Starlette, Uvicorn, AnyIO, pyserial, ...) | Each package's own licence, in its `*.dist-info` folder |

Documentation written by Armature AI Labs (`README.md`, `NOTICE.md`, `docs/HARDWARE_CHECK.md`,
`docs/BUGLIST-v2.0.1.md`) is Apache-2.0.

## Attribution

- Microduck Studio and the microduck-replica project: https://github.com/fanhao375/microduck-replica
- Pollen Robotics Microduck: https://github.com/pollen-robotics/microduck (Apache-2.0) and
  https://github.com/pollen-robotics/microduck_rl (code Apache-2.0, 3D models CC BY-NC-SA)
- Simulation model source used to generate `web/model/`: https://github.com/apirrone/microduck_rl

## Changes by Armature AI Labs

- v2.0.1 (2026-11): theme tokens and brand alignment, WCAG contrast fixes across all pages,
  Servos page and mobile tab bar fixes, ToF and duck 3D view improvements
  (see `docs/BUGLIST-v2.0.1.md`).
- `tools/hwcheck.py`: read-only hardware recognition check (see `docs/HARDWARE_CHECK.md`).
- `tools/gate_deploy.sh`: per-file deploy to the duck with drift check, backup and rollback.

Not affiliated with or endorsed by Pollen Robotics.
