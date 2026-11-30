# Armature Studio bug list (duck-c4ef, release 2026.11.25)

Audit date: 2026-11-27. Method: static scan of all 48 web modules and stylesheets, live audit of
10 routes in dark and light themes (WCAG contrast, JS errors, failed requests), backend service
and log check, Studio unit test suite.

Baseline: 0 JS errors on any route. 94 distinct contrast failures. 9 stylesheets still carry the
old white theme (~260 hardcoded colours). Backend healthy, no Studio warnings in the last hour.

**Status 2026-11-27: all 21 bugs fixed and deployed across 7 gates (1, 2, 2b, 3-6). Final live audit: 12/12 routes, 0 contrast failures in dark and light, 0 JS errors, mobile layout verified at 375px.**

Gate for every fix: backup live file, syntax check, deploy that section only, re-run live audit
on affected routes (must not add any failure or JS error), roll back on regression.

## P0: safety and electronics bring-up (Gates 1, 2, 2b: fixed)
| # | Area | Bug | Measured | Fix |
|---|------|-----|----------|-----|
| 1 | Global top bar | E-Stop label 4.45:1, "Space" key hint 3.10:1. Safety control must be unmistakable | dark+light | Darker E-Stop red, solid key hint |
| 2 | Global buttons | `.btn-dark` ("Start", "Find Servos", "Save") is white text on Bone: 1.12:1 | all routes | Text uses page colour on ink fill |
| 3 | Servos | Nudge -/+ buttons, row "Zero" mini buttons, torque "Off" chips on hardcoded white/grey: 1.06-1.48:1 | /servos | Theme tokens |
| 4 | Servos | Servo ID badges hardcoded blue/red/yellow (off-brand), white text 2.0:1 | /servos | Brand-neutral side coding with readable text |
| 5 | Servos | "Servo Tuning" live label teal #0F7C80 on black: 3.79:1, off-brand | /servos | Theme token |
| 6 | Status badges | "!" warning badge white on amber 2.31:1 (46 instances) | /, /logs | Dark text on status fills |
| 7 | Primary buttons | White text on orange (Connect AI via SSH, Start Preview, Onboard Mic): 3.21:1 | /, /camera, /settings | `--on-accent` token |

## P1: pages used during commissioning (Gates 3, 4, 5: fixed)
| # | Area | Bug | Fix |
|---|------|-----|-----|
| 8 | Overview onboarding | "Write to robotd" box hardcoded #F7F7FA: 1.08:1. "Next" tag white on Bone 1.12:1. Check marks unreadable | Tokens |
| 9 | Overview onboarding | Frozen checklist dimmed to 50% opacity: text drops to 3.3-4.5:1 | Dim to 70% |
| 10 | Gamepad | Input chips ("Left Stick" etc.) hardcoded #F2F2F7: 1.11:1 (38 instances). Step marks on hardcoded fills | Tokens |
| 11 | Gamepad | Motion recorder and voice section is a white panel inside the dark page (motion-studio.css): 1.2-1.8:1 | Rewrite on tokens |
| 12 | Camera / ToF | Stop Preview, Reconnect, Refresh, 3D Frustum on white: 1.24:1. ToF canvas hardcoded #090d13 | Tokens |
| 13 | Settings | SSH guide notices, step numbers, state pills on hardcoded light fills: 1.16-1.7:1. Apple blue | Rewrite on tokens |
| 14 | Models | Notices hardcoded light pink/yellow: 2.1:1 | Tokens |

## P2: light theme and polish (Gates 1, 2b, 3, 4: fixed)
| # | Area | Bug | Fix |
|---|------|-----|-----|
| 15 | Light theme | Warning text #b97516 on white 3.74:1, danger text on tint 4.09:1 | Darker light-theme warn/danger tokens |
| 16 | Light theme | 3D HUD buttons (Front/Side/Top) 1.73:1, stage subtitle hardcoded #c3c3bb 1.77:1 | Light overrides |
| 17 | Servos / IMU | Hint chips white on 35% black over light stage: 2.44:1 | Solid chip |
| 18 | Global | Apple blue/focus colours (#2F7CF6, #0A84FF, #8EC5FF) still in several files | Accent token |

## Found while fixing (fixed)
| # | Area | Bug | Fix |
|---|------|-----|-----|
| 19 | Tokens | styles.css redefined --warn/--danger after tokens.css, so theme token changes were silently ignored | Light overrides moved into styles.css's own light block (Gate 2b) |
| 20 | Mobile | Bottom tab bar was 94% white with Bone labels (unreadable), and defined 3 times (5/4/6 columns) so its shape changed by page | Single 4x2 definition on panel colour, safe-area padding, current-tab marker (Gates 3, 6) |
| 21 | 3D stage | Stage text followed the page theme: dark text on the dark stage in light mode | Stage-specific text tokens follow data-stage, not data-theme (Gate 3) |

## Verification
- Live audit (contrast + JS errors), 12 routes x 2 themes after every gate.
- JS unit tests: duck3d 23/23, sensors_ui 23/23, startup_ui 5/5, models_ui 9/9, stepper 5/5.
- Python suite (Mac, 1550 tests): 4 failures, none in changed files. 2 are Python 3.15 only (pass on the duck's 3.13); 2 controller_bundle tests need the device update harness (same result before changes).
- Studio service: 0 restarts, no journal warnings; all 13 changed files on the duck match this repo.

## Still open (not Studio UI)
- Changes live in release folder 2026.11.25. A software update switches release and drops them: merge into the firmware repo.
- robotd API 43 vs Studio 42 warning at startup (Studio says usually compatible).
- Duck timezone is +08:00 (image default); set to Asia/Kolkata (needs sudo).

## Not bugs (checked)
- `/pad` renders the Overview scrolled to the gamepad block: by design.
- 403 on `/api/updates`: needs admin web login.
- Servos, IMU, ToF, battery show no data: hardware not wired yet (servo bus returns 0 bytes, ToF absent at i2c-3 0x52).
