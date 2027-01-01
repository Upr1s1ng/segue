# Performance

All numbers come from one laptop: AMD Ryzen 7 7730U with built-in Radeon graphics, 1920×1080 at 60 Hz, on mains power unless noted. Other PCs will differ. We have not measured a separate graphics card, a 4K screen or two real monitors.

## Graphics time per frame

Average over a whole unlock at full quality, middle of three runs. Runs differ by up to two times, because the graphics chip changes its speed.

| Style | ms | Style | ms |
|---|---|---|---|
| Ribbons | 5.1 | Glass | 3.7 |
| Blobs | 2.9 | Dunes | 3.3 |
| Ink | 4.4 | Threads | 2.9 |
| Aurora | 4.2 | Contours | 2.4 |
| Paper | 3.8 | Stars | 3.0 |
| Chrome | 2.9 | Dots | 2.3 |

The 3D places (0.1.9), measured on another day when Ribbons took 3.4 ms:

| Place | ms | Place | ms |
|---|---|---|---|
| Planet | 3.5 | Island | 3.2 |
| Valley | 3.6 | City | 3.0 |
| Crystal | 3.5 | Diorama | 3.8 |

In the busiest quarter of a second they take 5 to 8 ms, so Segue may draw them smaller for a moment. They have not been measured on battery.

Your own pictures (0.1.5): 3.3 to 7.0 ms per frame in the busiest quarter of a second of an unlock, depending on the transition, and 2.3 to 3.4 ms with Gentle on. Travel costs the most. The numbers swing with the clock of the graphics chip: the same transition can take half as long again a minute later.

Your own picture reacting on the desktop (0.1.7): 1.4 ms per frame with music, at 30 frames a second or 20 with Gentle on, 2.8 to 3.6 ms with the wave of the charger, and nothing at all when nothing happens.

Depth (0.1.8), while the mouse moves over the desktop: 2.6 ms per frame, 4.4 ms together with music. At 3840×2160, drawn without a screen, 9.3 and 15.5 ms; there Segue draws smaller or less often while things move. Nothing is drawn while the mouse is still. With the mouse moving over other windows Segue took 0 to 16 ms of processor time in 4 seconds.

On battery the same work takes about twice as long. Measured on an earlier build with a sharp picture filling the screen: ribbons 7.6 ms, ink 6.3 ms, blobs 4.4 ms, and 3.3, 2.6 and 2.0 ms with Gentle on. A lightly blurred frame is the most expensive: up to 13.9 ms, or 7.4 ms with Gentle on.

Segue aims for 6 ms. Above that it draws smaller while things move, then drops to 30 frames a second. A picture at rest is always at full size.

## Memory and processor

| | Private memory | Processor |
|---|---|---|
| At rest, before the first unlock | 7.9 MB, 8.4 MB with your own pictures | 0 ms |
| At rest, after an unlock | about 20 MB | 0 ms |
| Settings open | about 24 MB, 44 MB after the Library page | 0 ms while nothing moves |

The extra memory after an unlock is a cache of the graphics driver. It did not grow over 50 unlocks in a row, and one unlock took about 75 ms of processor time. Both were measured on an earlier build.

## Measure it yourself

```powershell
cargo test --profile quick cost -- --ignored --nocapture --test-threads=1
powershell -File tools\soak.ps1 -Exe target\release\segue.exe -Cycles 10
```

The second one plays previews on your screen. Quit Segue first and leave the PC alone while it runs.
