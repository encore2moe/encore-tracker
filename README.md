# encore-tracker

Desktop window for the encore.moe map tracker, built with [GPUI](https://gpui.rs/).

Capture needs [Npcap](https://npcap.com/). If it is missing, the app downloads the current installer from
npcap.com and runs it elevated; the user accepts the Windows prompt and clicks through it (the free Npcap has no
silent install), then capture starts by itself. The C runtime is linked statically, so nothing else is needed.

