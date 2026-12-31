# Privacy

Segue never goes online. It has no account, no telemetry, no crash reports and no update check. Links in Windows or on GitHub open in your browser only when you press them.

## What it keeps on your PC

Everything is in `%LOCALAPPDATA%\Segue`:

| File | What it is |
|---|---|
| `settings.txt`, `presets.txt`, `favourites.txt` | your choices |
| `pictures\` | copies of pictures you chose, at screen size, and what was worked out for them |
| `segue-lock.png` | the picture Segue puts on the lock screen |
| `lock-original.img`, `wallpaper-original.txt` | your own lock screen picture, and where your wallpaper is, to put them back |
| `safety.txt`, `drawing.txt` | whether the graphics driver had trouble |
| `segue.log`, `segue.old.log` | what Segue did and when |

If Windows refuses to change the lock screen, Segue also saves its picture as `Segue lock screen.png` in your Pictures folder so you can set it yourself.

The log holds times, screen sizes, why an unlock did or did not play, and errors. An error can include a folder path, and with it your Windows user name, so read the log before you post it.

## What it reads

- **Your lock screen picture and wallpaper**, to give them back.
- **Open windows**: their size, kind and program, to decide whether to play. Not their content.
- **Music**: whether something is playing and how loud. Not the title, and no sound is recorded.
- **Power, battery and the clock**, for the reactions.
- **Windows' own event log**: only graphics driver failures and sudden restarts.
- **Keyboard and mouse, only while an animation is on the screen**: any input ends it. Which key it was is not looked at or kept.

## Issues on GitHub

Whatever you post there is public, pictures included. Post only pictures you may share.
