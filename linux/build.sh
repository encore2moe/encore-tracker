#!/bin/sh
set -eu

directory=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
tool=$(dirname -- "$directory")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

version=1.10.6
source_archive="$work/libpcap.tar.xz"
pcap="$work/libpcap-$version"
curl -fsSL "https://www.tcpdump.org/release/libpcap-$version.tar.xz" -o "$source_archive"
printf '%s  %s\n' ec97d1206bdd19cb6bdd043eaa9f0037aa732262ec68e070fd7c7b5f834d5dfc "$source_archive" | sha256sum -c -
tar -xJf "$source_archive" -C "$work"
(
    cd "$pcap"
    ./configure --disable-shared --disable-dbus --disable-rdma --disable-bluetooth \
        --without-libnl --without-dpdk
    make -j "$(getconf _NPROCESSORS_ONLN)" libpcap.a
)

binary=map-tracker-linux-amd64
(
    cd "$tool/../webui/tools/map-tracker"
    export GOOS=linux GOARCH=amd64 CGO_ENABLED=1
    export CGO_CFLAGS="${CGO_CFLAGS:--O2 -g} \"-I$pcap\""
    export CGO_LDFLAGS="\"-L$pcap\" ${CGO_LDFLAGS:--O2 -g}"
    go test -tags='' ./...
    go vet -tags='' ./...
    go build -tags='' -trimpath -ldflags '-s -w' -o "$work/$binary" .
)

dynamic_info=$(readelf -d "$work/$binary")
if printf '%s\n' "$dynamic_info" | grep -q 'NEEDED.*\[libpcap'; then
    printf 'Tracker unexpectedly depends on shared libpcap.\n' >&2
    exit 1
fi

package="$work/package"
mkdir "$package"
install -m 0755 "$directory/encore-tracker" "$work/$binary" "$package/"
install -m 0644 "$pcap/LICENSE" "$package/LICENSE.libpcap"
archive=encore-tracker-linux-amd64.tar.gz
tar -C "$package" -czf "$work/$archive" encore-tracker "$binary" LICENSE.libpcap
install -m 0755 "$package/$binary" "$directory/$binary"
install -m 0644 "$work/$archive" "$tool/$archive"
printf '%s\n' "$tool/$archive"
