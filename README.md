# encore-tracker

A tool for the encore.moe, built with [GPUI](https://gpui.rs/).

The tracker checks for new releases. Use the release page shown in the notice to download an update manually.

Keep capture running from the start of a Tower of Adversity floor through the clear. In the Windows
tracker, click **Tower of Adversity** under **Endgame modes** to expand the recorded floor times.
Android shows the number of timed floors and the latest duration. The encore.moe import shows each floor's clear time.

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
