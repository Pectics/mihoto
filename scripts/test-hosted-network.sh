#!/usr/bin/env bash
# Run only on a disposable systemd machine. The VM's management network
# stays outside both the service and HTTP endpoint namespaces.
set -euo pipefail

[[ $EUID == 0 && ${MIHOTO_ALLOW_SYSTEMD_MUTATION:-} == 1 && ${MIHOTO_TUN_INTEGRATION:-} == 1 ]] || {
	echo 'Requires root and explicit TUN and systemd integration opt-ins' >&2
	exit 2
}
repo_root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
dropin=/run/systemd/system/mihomo.service.d
if systemctl cat mihomo.service >/dev/null 2>&1 || [[ -e /etc/systemd/system/mihomo.service.d ]]; then
	echo 'Refusing to modify an existing Mihomo service' >&2
	exit 2
fi
mkdir "$dropin"
client=
server=
work=
http_pid=
cleanup() {
	set +e
	if [[ -n $http_pid ]]; then
		kill "$http_pid" 2>/dev/null
		wait "$http_pid" 2>/dev/null
	fi
	rm -f "$dropin/network.conf"
	rmdir "$dropin"
	systemctl daemon-reload
	if [[ -n $client ]]; then ip netns delete "$client"; fi
	if [[ -n $server ]]; then ip netns delete "$server"; fi
	if [[ -n $work ]]; then
		rm -f "$work/www/probe" "$work/nft.before" "$work/nft.after"
		rmdir "$work/www" "$work"
	fi
}
trap cleanup EXIT
trap 'exit 130' INT TERM

work=$(mktemp -d)
mkdir "$work/www"
ip netns add "mihoto-client-$$"
client=mihoto-client-$$
ip netns add "mihoto-server-$$"
server=mihoto-server-$$
ip -n "$client" link add uplink type veth peer name peer netns "$server"
ip -n "$client" link set lo up
ip -n "$client" addr add 10.55.0.1/30 dev uplink
# Keep this IPv4 fixture stable. IPv6 duplicate address detection can add
# a link-local route after the initial snapshot on a newly created veth.
ip -n "$client" link set uplink addrgenmode none
ip -n "$client" link set uplink up
ip -n "$server" link set lo up
ip -n "$server" addr add 10.55.0.2/30 dev peer
ip -n "$server" link set peer up
# Only the default route reaches the endpoint, so a connected route cannot
# take precedence over Mihomo's policy route during the test.
ip -n "$server" addr add 192.0.2.50/32 dev lo
ip -n "$client" route add default via 10.55.0.2
printf '[Service]\nNetworkNamespacePath=/run/netns/%s\n' "$client" > "$dropin/network.conf"

printf 'mihoto-e2e\n' > "$work/www/probe"
ip netns exec "$server" python3 -m http.server 18080 --bind 192.0.2.50 --directory "$work/www" &
http_pid=$!
in_client() { ip netns exec "$client" "$@"; }
in_client ip route get 192.0.2.50 | grep -F 'dev uplink'
in_client curl --noproxy '*' -fs --retry 4 --retry-connrefused --max-time 5 \
	http://192.0.2.50:18080/probe | cmp - "$work/www/probe"
echo 'HTTP BASELINE PASSED'

in_client nft list ruleset > "$work/nft.before"
in_client env MIHOTO_TUN_HTTP_TEST=1 "$repo_root/scripts/test-tun-integration.sh"
in_client nft list ruleset > "$work/nft.after"
diff -u "$work/nft.before" "$work/nft.after"
in_client ip route get 192.0.2.50 | grep -F 'dev uplink'
echo 'NFTABLES AND ROUTE CLEANUP PASSED'
