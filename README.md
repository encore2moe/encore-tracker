# encore-tracker

A tracker for encore.moe, built with [GPUI](https://gpui.rs/).

The tracker checks for new releases. Use the release page shown in the notice to download an update manually.

Keep capture running from the start of a Tower of Adversity floor through the clear. On Windows, Android,
and the Linux desktop tracker, open **Tower of Adversity** under **Endgame modes** to see each recorded floor time.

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
See [BUILD.md](BUILD.md) for requirements and build instructions.
