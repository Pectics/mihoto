#!/usr/bin/env bash
set -euo pipefail
cd "${RUNNER_TEMP:?}"
target=${1:?expected Rust target}
test "$(uname -m)" = "${target%%-*}"
archives=(mihoto-v*-"$target".tar.gz)
test "${#archives[@]}" = 1
test "$(tar -tzf "${archives[0]}")" = mihoto
tar -xzf "${archives[0]}" mihoto
./mihoto --version

case $(uname -m) in
    x86_64)
        core=amd64-v1
        digest=0c07340a01408d033dda4088ea2a4c1e4d82aeed7b2f84f7c046e93b6ff3290c ;;
    aarch64)
        core=arm64
        digest=daaf78a6240a282cdfd75bcbf98fe321f6bd52765cc29e79f344191198f0b50f ;;
    *) exit 1 ;;
esac
curl -fsSL --retry 3 --max-time 120 -o mihomo.gz \
    "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.34/mihomo-linux-$core-v1.19.34.gz"
echo "$digest  mihomo.gz" | sha256sum --check
gzip -dc mihomo.gz > mihomo
chmod 0755 mihomo
./mihomo -v
if ! test -c /dev/net/tun; then sudo -n modprobe tun; fi
test -c /dev/net/tun
