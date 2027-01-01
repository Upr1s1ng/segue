# Segue

Segue is a small Windows 11 app that turns your lock screen into your desktop: unlock, and the picture starts to move, flows into your wallpaper and comes to rest.

![The lock screen picture blurs, surges into motion and settles as the desktop wallpaper](docs/unlock.gif)

**[Try it in your browser](https://segueapp.pages.dev)** or **[download it for Windows 11](https://github.com/Upr1s1ng/segue/releases/latest)** (64-bit, about 5 MB, no admin rights needed). Windows will warn you about an unknown publisher; [here is why and what to do](#windows-says-unknown-publisher).

## What it does

- **Plays when you unlock to the desktop.** If an app is open on a screen, that screen simply unlocks as usual. You can change this in Settings.
- **146 built-in looks in 18 styles**, light and dark, all drawn by your PC while they play. Nothing extra to download. Six of the styles are **3D places** where unlocking is a camera move: a planet, a valley, glass shapes, an island, a city and a paper diorama.
- **Your own two pictures**, one for the lock screen and one for the desktop, with eleven ways to turn one into the other.
- **Small reactions**, each with its own switch: plugging in the charger, low battery, music, the next song, time of day, a new device, coming back after a break. Your own pictures react too, and are exactly themselves again afterwards.
- **Depth**, if you turn it on: near and far parts of the picture shift a little as you move the mouse over the desktop, as if you looked through a window.
- **Stays out of the way.** It pauses in fullscreen games, and once the picture has settled nothing is drawn until something happens.

![The Library page in Settings showing some of the 3D places](docs/library.jpg)

## Use your own two pictures

1. Open **Segue** from the Start menu and choose **My pictures**.
2. Drop two pictures on the window, or press a slot to browse. The left one is for the lock screen, the right one for the desktop.
3. Drag inside a slot to choose which part shows.
4. Leave the transition on **Auto** or pick one: Melt, Ink, Silk, Ripple, Depth, Match, Travel, Flight, Shape, Glow or Strokes. Point at one to see it play on your pictures. Auto says in one sentence why it chose what it plays. Match suits two pictures of the same scene, such as day and night. Travel moves the things both pictures show, such as the Moon, to their new places; **Link things** shows what was found and lets you correct it.

**Pictures in layers:** choose or drop several PNG files at once. If you can see through all but one of them, they become one picture, sorted by name with the first at the back. All have to be of the same size. Depth then knows exactly what is near and what lies behind it.

**Depth** is a slider on the Reactions page in Settings and off at first. When you turn it on with pictures of your own, Settings fetches a second small model once (27 MB, from Hugging Face) that tells near from far. Without it Segue makes a simpler guess. Depth waits while Gentle is on, on battery saver and in safe mode.

Segue keeps its own copies, so you can move or delete the originals. JPG, PNG, BMP, GIF and TIFF always work; WebP, HEIC and AVIF work if Windows can open them. Finding the things in them is done on your PC by a small AI model, which runs for about a second while a pair is being prepared. Your pictures never leave your PC.

## What it costs your PC

Measured on one laptop: Ryzen 7 7730U with its built-in graphics, one 1920×1080 screen at 60 Hz.

| | |
|---|---|
| Processor at rest | 0 ms over several seconds |
| Memory at rest | about 8 MB, about 20 MB after the first unlock (the graphics driver keeps a cache) |
| Graphics time per frame, built-in looks | 2.3 to 5.1 ms, depending on the style |
| Graphics time per frame, your own pictures, in the busiest moment | 3 to 7 ms, depending on the transition |
| Graphics time per frame, mouse moving with Depth on | 2.6 ms, 4.4 ms together with music |
| Program size | 2 MB, and 4.6 MB for the model that finds things in your photos |

A frame at 60 Hz has 16.7 ms. If frames cost too much, Segue lowers the size or the frame rate while things move. **Gentle** in Settings does that from the start, and if the graphics driver keeps failing Segue stops animating and shows still pictures. More in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Get your old wallpaper back

- **For now:** right-click the tray icon and choose **Quit**. Your own lock screen picture and wallpaper come back.
- **For longer:** open Settings and press **Restore my original wallpapers**. Segue stays off until you turn it on again.

One exception: if your lock screen used Windows Spotlight, Windows does not give Segue a copy of it. Segue tells you so, and you choose Spotlight again in *Settings > Personalisation > Lock screen*. If your desktop used a slideshow or Spotlight, check it as well.

## Uninstall

*Windows Settings > Apps > Installed apps > Segue > Uninstall.* This puts your old lock screen picture and wallpaper back first, then removes the program. It asks whether to delete your settings and picture copies too.

## Windows says "unknown publisher"

Windows only names a publisher whose certificate comes from a company it trusts. We do not have one. Downloads are either unsigned or signed with a certificate we made ourselves, and Windows treats both as unknown.

- **"Windows protected your PC":** press **More info**, then **Run anyway**.
- **Smart App Control is on:** Windows blocks the app and offers no way round it. Please do not turn that protection off just for Segue.
- **Check your download first:** compare it with `SHA256SUMS.txt` on the release page.

```powershell
Get-FileHash .\Segue-*-Setup.exe
```

This shows that the file is the one on the release page, not that Windows trusts it. Never install our certificate as a trusted root to make the warning go away. [docs/SIGNING.md](docs/SIGNING.md) says how we plan to fix this properly.

## Build it yourself

You need Windows 11 and [Rust](https://rustup.rs) with the C++ build tools it asks for.

```powershell
git clone https://github.com/Upr1s1ng/segue
cd segue
cargo build --release
.\target\release\segue.exe
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers the tests and the installer, [ARCHITECTURE.md](ARCHITECTURE.md) how it works.

## Help and ideas

[Report a bug, suggest something or ask for a wallpaper](https://github.com/Upr1s1ng/segue/issues/new/choose). Segue has no accounts and goes online only when you ask it to, for updates and for the depth model; [PRIVACY.md](PRIVACY.md) lists what it reads and keeps.

[MIT licence](LICENSE). The model in `assets/model` is [U-2-Net](https://github.com/xuebinqin/U-2-Net) by Xuebin Qin and others, under the [Apache License 2.0](assets/model/u2netp-license.txt). The one Settings can fetch is [Depth Anything V2 Small](https://github.com/DepthAnything/Depth-Anything-V2), also under the Apache License 2.0, in the [ONNX version](https://huggingface.co/onnx-community/depth-anything-v2-small) by the ONNX community. Not connected with Microsoft.

<sub>Built with help from Claude.</sub>
