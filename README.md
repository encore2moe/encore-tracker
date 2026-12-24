# encore-tracker

A tracker for encore.moe, built with [GPUI](https://gpui.rs/).

The tracker checks for new releases. Use the release page shown in the notice to download an update manually.

Use **Language** in the desktop tracker or **Choose language** on Android for web links and supported game labels.
The tracker bundles the labels from the game's Release textmaps and loads them locally.

Keep capture running from the start of a Tower of Adversity floor through the clear. On Windows, Android,
and the Linux desktop tracker, open **Tower of Adversity** under **Endgame modes** to see each recorded floor time.

### Compass (Windows)

Turn on **Compass** in the **Tweak** box for a strip at the top of the game that points to nearby markers you have not found,
such as Supply Chests and Treasure Spots. Pick the marker types below the switch. The strip is a separate click-through window
that reads the relay's live position. It does not touch the game process. It turns with your character, not the camera.

### Windows

Capture requires [Npcap](https://npcap.com/). If it's missing, the app downloads the current installer from
npcap.com and runs it as administrator. The free installer has no silent mode. Accept the Windows prompt
and finish the installer. Capture starts when installation finishes. The app links the C runtime statically,
so you don't need the Visual C++ Redistributable.

### Linux usage

```sh
tar -xzf encore-tracker-linux-amd64.tar.gz
./encore-tracker -l
sudo setcap cap_net_raw,cap_net_admin=eip ./map-tracker-linux-amd64
./encore-tracker
```

The launcher opens the desktop app in a graphical session. Use `./encore-tracker --terminal` for terminal capture.
Run `./encore-tracker --languages` to list languages. For terminal links in Simplified Chinese, use `ENCORE_TRACKER_LANG=zh-Hans ./encore-tracker --terminal`.
See [BUILD.md](BUILD.md) for requirements and build instructions.
