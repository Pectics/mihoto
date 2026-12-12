#!/usr/bin/env bash
# Use a disposable VM with Docker, private cgroup v2 and /dev/net/tun.
set -euo pipefail
cd "$(dirname "$0")/../.."
image=${1:?expected a distribution image}
mihoto=${2:?expected the extracted Mihoto binary}
mihomo=${3:?expected the verified Mihomo core}
[[ -x $mihoto && -x $mihomo && -c /dev/net/tun ]]

work=$(mktemp -d)
cid=
inside() { docker exec "$cid" setpriv --bounding-set=-sys_admin "$@"; }
cleanup() {
    result=$?
    set +e
    if [[ -n $cid ]]; then
        if (( result != 0 )); then
            docker logs --tail 40 "$cid"
            inside journalctl --no-pager -u mihomo.service -n 60
        fi
        docker stop -t 5 "$cid" >/dev/null
        docker rm "$cid" >/dev/null
    fi
    rm -f "$work/image" "$work/nft.before" "$work/nft.after"
    rmdir "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

docker build --build-arg "BASE=$image" --iidfile "$work/image" - < scripts/ci/Dockerfile
# SYS_ADMIN is needed only to make the container's own cgroup writable.
# Drop it before starting PID 1 and in every subsequent docker exec.
cid=$(docker run -d --cgroupns=private --network none --tmpfs /run --tmpfs /run/lock --tmpfs /tmp \
    --device /dev/net/tun --cap-add NET_ADMIN --cap-add NET_RAW --cap-add SYS_ADMIN \
    --security-opt apparmor=unconfined --pids-limit 512 --memory 1g --cpus 1 \
    "$(cat "$work/image")" sh -ec '
        test "$(cat /proc/self/cgroup)" = 0::/
        mount -o remount,bind,rw /sys/fs/cgroup
        exec setpriv --bounding-set=-sys_admin /lib/systemd/systemd --unit=multi-user.target --log-target=console
    ')
for attempt in {1..60}; do
    state=$(inside systemctl is-system-running 2>/dev/null || true)
    case "$state" in running|degraded) break ;; esac
    if (( attempt == 60 )); then echo "systemd did not boot ($state)" >&2; exit 1; fi
    sleep 0.5
done

docker cp "$mihoto" "$cid:/opt/mihoto"
docker cp "$mihomo" "$cid:/opt/mihomo"
docker cp scripts "$cid:/opt/"
docker cp install.sh "$cid:/opt/install.sh"
inside sh -ec '
    grep "^PRETTY_NAME=" /etc/os-release
    uname -m
    systemctl --version
    /opt/mihoto --version
    /opt/mihomo -v
    # Supply a default interface for auto-detection without external connectivity.
    ip link add uplink type veth peer name peer
    ip link set peer up
    ip link set uplink up
    ip addr add 192.0.2.1/30 dev uplink
    ip route add default via 192.0.2.2
'
inside env TMPDIR=/var/tmp timeout 60 sh /opt/scripts/test-installer-contract.sh
inside env MIHOTO_ALLOW_SYSTEMD_MUTATION=1 MIHOTO_BIN=/opt/mihoto \
    MIHOTO_SYSTEMD_INTEGRATION=1 timeout 180 sh /opt/scripts/test-systemd-integration.sh
inside nft list ruleset > "$work/nft.before"
inside env MIHOTO_ALLOW_SYSTEMD_MUTATION=1 MIHOTO_BIN=/opt/mihoto MIHOTO_REAL_MIHOMO=/opt/mihomo \
    MIHOTO_TUN_INTEGRATION=1 timeout 180 sh /opt/scripts/test-tun-integration.sh
inside nft list ruleset > "$work/nft.after"
diff -u "$work/nft.before" "$work/nft.after"
echo 'NFTABLES CLEANUP PASSED'
