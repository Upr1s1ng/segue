# Privacy

Segue has no account, no telemetry and no crash reports. It goes online for one thing only, updates, and only in these cases:

- You press **Look for updates** or **Update** in Settings > About.
- You switched on **Look for updates every day** there. It is off at first.

It then asks GitHub for the list of files of the newest release, and for the installer if you want it. As with any download, GitHub sees your IP address, and that the program asking is called Segue. Nothing else about you or your PC is sent. Links open in your browser only when you press them.

## What it keeps on your PC

Everything is in `%LOCALAPPDATA%\Segue`:

| File | What it is |
|---|---|
| `settings.txt`, `presets.txt`, `favourites.txt` | your choices |
| `pictures\` | copies of pictures you chose, at screen size, and what was worked out for them |
| `segue-lock.png` | the picture Segue puts on the lock screen |
| `lock-original.img`, `wallpaper-original.txt` | your own lock screen picture, and where your wallpaper is, to put them back |
| `update.txt` | when Segue last looked for updates, and the newest version it found |
| `Segue-<version>-Setup.exe` | a downloaded update, deleted the next time Settings opens |
| `safety.txt`, `drawing.txt` | whether the graphics driver had trouble |
| `segue.log`, `segue.old.log` | what Segue did and when |

If Windows refuses to change the lock screen, Segue also saves its picture as `Segue lock screen.png` in your Pictures folder so you can set it yourself.

The log holds times, screen sizes, why an unlock did or did not play, and errors. An error can include a folder path, and with it your Windows user name, so read the log before you post it.

## What it reads

- **Your lock screen picture and wallpaper**, to give them back.
- **Open windows**: their size, kind and program, to decide whether to play. Not their content.
- **Music**: whether something is playing, how loud, and that another song began. Not which one, and no sound is recorded.
- **The sound this PC plays, only if you switch on "Bass and treble apart"**: each piece is turned into three numbers (low, middle, high) in memory at once and is then gone. Nothing of it is recorded, stored or sent, and the microphone is never used. It is off at first.
- **New devices**: that a USB device or headphones were connected. Not which one.
- **The display**: when it went off and on again, to notice that you are back.
- **Power, battery and the clock**, for the reactions.
- **Windows' own event log**: only graphics driver failures and sudden restarts.
- **Keyboard and mouse, only while an animation is on the screen**: any input ends it. Which key it was is not looked at or kept.

## Your own pictures

A small AI model finds the things in them, so that Travel can move them. It comes with the installer, runs on your PC through the machine learning built into Windows, and only while a pair is being prepared. Nothing is sent anywhere.

## Issues on GitHub

Whatever you post there is public, pictures included. Post only pictures you may share.
