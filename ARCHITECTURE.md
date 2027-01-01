# How Segue works

Rust, Direct3D 11 and DirectComposition, in one program of about 2 MB with no libraries beyond Windows itself. A model of 4.6 MB lies beside it; without that file everything still works, only things in photos are found less well.

## The idea

1. Segue sets the lock screen picture itself, so it knows every pixel of it.
2. When Windows reports the unlock, it covers the screen with a window that shows the same picture, blurred as Windows blurs it behind the sign-in box.
3. That picture starts to move, and the window fades out over a second layer behind the desktop icons that shows the same scene at the same moment.
4. The layer comes to rest, and drawing stops.

Windows fades its own lock screen out over the first 400 ms or so, which is why the picture holds still for 350 ms before it moves.

A frame depends only on a `Look` (clock, pose, energy, and so on) and a `Paint` (style and colours, or pictures). That is why the exported lock picture, the window and the desktop agree pixel for pixel. It is not a fluid simulation: a simulation could not start from a given picture.

## Processes

| Started as | Job |
|---|---|
| `segue.exe` | the tray icon and all drawing |
| `--watchdog` | removes a stuck animation, restarts Segue after a crash |
| `--settings` | the Settings window. A process of its own, so closing it frees its memory |
| `--look`, `--pictures` | short helpers: read Windows' event log, prepare a picture pair |
| `--cut` | runs the model for `--pictures` or Settings. It takes half a gigabyte for about a second, so it gets a process of its own |
| `--deep` | the same for the depth model, if it was fetched: about 300 MB for a second or two |
| `--stop`, `--give-back` | used by the installer: quit, and put your own pictures back |

`--preview`, `--pause` and `--quit` talk to the running copy.

## Files

| File | Job |
|---|---|
| `src/engine.rs` | all timing and state: events and time in, a `View` out. No Windows calls |
| `src/unlock.rs` | whether an unlock plays, per monitor. Pure |
| `src/budget.rs` | how big and how often to draw, from what frames cost. Pure |
| `src/app.rs` | the main loop, which makes the screen match the engine |
| `src/gfx.rs` | the graphics device, drawing, reading frames back, pixel tests |
| `src/scene.hlsl`, `src/styles/`, `src/pictures.hlsl` | the shaders, compiled by `build.rs` |
| `src/space.hlsl`, `src/scenes/` | the 3D places. Valley and City are made of triangles that the vertex shader works out by itself, the others are drawn per pixel |
| `src/looks.txt`, `src/scenes.txt`, `src/library.rs`, `src/shelf.rs` | the built-in looks and their page |
| `src/update.rs`, `src/about.rs` | looking for and installing updates, and the page for that and for uninstalling |
| `src/pair.rs`, `src/album.rs`, `src/studio.rs` | your own pictures: reading, comparing, keeping |
| `src/travel.rs`, `src/travel.hlsl`, `src/discs.rs`, `src/things.rs`, `src/model.rs` | Travel: finding the things in both pictures (with the model in `assets/model`), what went where, and the path |
| `src/alive.rs`, `src/alive.hlsl` | how your own picture reacts |
| `src/depth.rs`, `src/lean.hlsl`, `src/mouse.rs` | Depth: how near everything is and what lies behind it (with a model, by rules, or from layers), the picture seen from a little to one side, and where the mouse is |
| `src/lockscreen.rs`, `src/wallpaper.rs` | the lock picture and the still wallpaper, and the way back for both |
| `src/safety.rs`, `src/faults.rs`, `src/watchdog.rs` | graphics failures, safe mode, the second process |
| `src/panel.rs`, `src/controls.rs`, `src/canvas.rs`, `src/uia.rs` | the Settings window, its layout, drawing and screen reader support |
| `src/settings.rs`, `src/startup.rs`, `src/tray.rs`, `src/music.rs`, `src/palette.rs` | settings files, start with Windows, tray menu, music, colours from a photo |
| `src/win.rs`, `src/layout.rs`, `src/setup.rs`, `src/log.rs` | windows and messages, rectangles, installer commands, the log |
| `tests/` | drives the real program, mostly on made-up monitors |
| `installer/`, `tools/` | the installer; release, signing, soak test, README pictures |

## Rules worth knowing

- **Everything is a spring.** Movement can be redirected at any time without a jump, and comes to a true stop.
- **The shader clock starts over at 200π.** Rates inside `sin` and `cos` must be multiples of 0.01; anything that slides uses `t*k/2π`. A test checks this.
- **One frame at a time.** No new frame is started while the graphics chip is busy with the last one.
- **Nothing is drawn** at rest, behind the lock screen, asleep, covered or with the display off.
- **No loop without a fixed limit** in any shader.
- **Do not call `GenerateMips`.** One AMD driver crashes in it. `Gfx::shoot` makes the smaller copies itself.
- **No mouse hook.** With Depth on, Windows tells us once that the mouse moved; then its position is looked up, 60 times a second over the desktop and 5 times elsewhere, until it is still.
- **The tray process stays small.** Direct2D, DirectWrite and UI Automation are loaded only by the Settings window, through `win::system_fn`.
- **The user's pictures come first.** Their wallpaper and lock picture are saved before anything of ours is set, and returned on quit, restore and uninstall.
- **If drawing behind the icons fails** three times, Segue uses a still wallpaper instead.
