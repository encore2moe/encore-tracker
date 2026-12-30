# Build encore-tracker

The clients share the Go capture engine in `../webui/tools/map-tracker`. Release clients use relay mode. Build without the `embeddata` tag and keep protocol files, private keys, and tokens out of release archives.

## Linux x86-64

### Capture engine and terminal launcher

Build on an x86-64 Linux host with GCC, glibc headers, make, flex, bison, binutils, curl, GNU tar, xz, and a Go version supported by `../webui/tools/map-tracker/go.mod`. The build script verifies the libpcap source archive, builds a static library, and includes its license in the tracker archive. [libpcap 1.10.6](https://github.com/the-tcpdump-group/libpcap/releases/tag/libpcap-1.10.6)

Run these commands from `tool/`.

```sh
sh linux/build.sh
```

Keep the launcher and binary together. The supplied archive includes libpcap and requires glibc 2.34 or newer. For future releases, build against the Ubuntu 22.04 glibc baseline or an equivalent toolchain to preserve that requirement. Run capture on a Linux host whose network interface can see the game's traffic.

```sh
tar -xzf encore-tracker-linux-amd64.tar.gz
./encore-tracker -l
sudo setcap cap_net_raw,cap_net_admin=eip ./map-tracker-linux-amd64
./encore-tracker
# Select one adapter if needed.
./encore-tracker -device eth0
```

Start the launcher before logging into the game. Open the printed Import link in your browser to finish importing. The Live Map link is optional. Keep both links private and press Ctrl+C to stop capture.

If `setcap` is unavailable, run the launcher with `sudo ./encore-tracker`.

### Desktop app

The GPUI app supports Wayland and X11 and requires glibc 2.35 or newer. On Ubuntu or Debian, install the desktop dependencies with
`sudo apt install build-essential pkg-config libfontconfig-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev`.
Running the app requires a working Vulkan driver and `curl` for relay status. Install `xdg-utils` for
browser opening and `fonts-dejavu-core fonts-dejavu-mono` if the desktop lacks those fonts.

To include the desktop app in the Linux archive, run `sh linux/build.sh --desktop` from `tool/`.
The bundled `./encore-tracker` starts the desktop app in a graphical session on supported systems and falls back to terminal capture on glibc 2.34. Use
`./encore-tracker --terminal` to use the terminal launcher.

After building the capture engine above, run these commands from `tool/` to build the desktop app directly.

```sh
(cd windows && cargo build --locked --release -j 1)
install -m 0755 linux/map-tracker-linux-amd64 windows/target/release/
sudo setcap cap_net_raw,cap_net_admin=eip windows/target/release/map-tracker-linux-amd64
./windows/target/release/encore-tracker
```

Keep both executables in the same directory and run the app as your regular user. Reapply `setcap`
after replacing or copying the capture binary. Once capture is ready, click **Open import** to finish
in your browser.

The lockfile keeps `libc` at 0.2.189 and `mio` at 1.2.4 for GPUI 0.2.2's Linux dependency on
`xattr` 0.2.3. [Upstream GPUI build issue](https://github.com/zed-industries/zed/issues/67211)

## Windows and Android

- **Windows.** Build the relay-only `map-tracker.exe` from `../webui/tools/map-tracker`, gzip it into `windows/tracker/map-tracker.exe.gz`, then run `cargo build --locked --release -j 1` from `windows/`. Update `GPUI_FXC_PATH` in `windows/.cargo/config.toml` if the Windows SDK is in a different location.
  For local test builds, set `ENCORE_RELAY` (full relay URL) and `ENCORE_SITE` (site base URL) before building. Unset variables use the production defaults.
- **Android.** Follow the Android NDK section of `../webui/tools/map-tracker/README.md` for the ARM64 relay binary. Put it at `android/app/src/main/jniLibs/arm64-v8a/libtracker.so`. From `android/`, run `./gradlew assembleRelease` or `gradlew.bat assembleRelease` on Windows with release signing configured. Check the APK contains `lib/arm64-v8a/libtracker.so`.
