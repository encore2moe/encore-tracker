# encore-tracker

Windows desktop app for the encore.moe map tracker, built with [GPUI](https://gpui.rs/).

Capture requires [Npcap](https://npcap.com/). If it's missing, the app downloads the current installer from
npcap.com and runs it as administrator. The free installer has no silent mode. Accept the Windows prompt
and finish the installer. Capture starts when installation finishes. The app links the C runtime statically,
so you don't need the Visual C++ Redistributable.
