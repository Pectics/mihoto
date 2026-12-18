#!/bin/sh
set -eu

blocked() {
	echo "TUN INTEGRATION BLOCKED: $1" >&2
	exit 2
}

[ "${MIHOTO_TUN_INTEGRATION:-}" = 1 ] || blocked "MIHOTO_TUN_INTEGRATION=1 is required"
[ "${MIHOTO_ALLOW_SYSTEMD_MUTATION:-}" = 1 ] || blocked "MIHOTO_ALLOW_SYSTEMD_MUTATION=1 is required"
[ "$(id -u)" = 0 ] || blocked "root is required"
[ "$(ps -p 1 -o comm= | tr -d ' ')" = systemd ] || blocked "systemd must be PID 1"
[ -c /dev/net/tun ] || blocked "/dev/net/tun is unavailable"
command -v ip >/dev/null || blocked "ip is unavailable"
command -v ss >/dev/null || blocked "ss is unavailable"
command -v curl >/dev/null || blocked "curl is unavailable"
command -v nft >/dev/null || blocked "nft is unavailable"
command -v jq >/dev/null || blocked "jq is unavailable"
stack=${MIHOTO_TUN_STACK:-system}
case "$stack" in
	system|mips) ;;
	*) blocked "unsupported test stack: $stack" ;;
esac

repo_root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
mihoto_source=${MIHOTO_BIN:-"$repo_root/target/release/mihoto"}
mihomo_source=${MIHOTO_REAL_MIHOMO:-}
[ -x "$mihoto_source" ] || blocked "built mihoto binary not found at $mihoto_source"
[ -n "$mihomo_source" ] || blocked "MIHOTO_REAL_MIHOMO must point to a real Mihomo binary"
[ -x "$mihomo_source" ] || blocked "real Mihomo binary is not executable"

managed_paths="/etc/mihoto.toml /etc/mihomo /usr/local/bin/mihoto /usr/local/bin/mihomo /etc/systemd/system/mihomo.service /etc/systemd/system/mihoto-update.service /etc/systemd/system/mihoto-update.timer"
for managed_path in $managed_paths; do
	[ ! -e "$managed_path" ] || blocked "refusing to overwrite existing $managed_path"
done

state_dir=$(mktemp -d /var/tmp/mihoto-tun-state.XXXXXX)
snapshot_routes() {
	ip route show table all |
		sed -E 's/ expires [0-9]+sec//g' |
		sort
}
snapshot_routes > "$state_dir/routes.before"
ip rule show > "$state_dir/rules.before"

cleanup() {
	set +e
	systemctl disable --now mihoto-update.timer >/dev/null 2>&1
	systemctl disable --now mihomo.service >/dev/null 2>&1
	rm -f /etc/systemd/system/mihoto-update.service
	rm -f /etc/systemd/system/mihoto-update.timer
	rm -f /etc/systemd/system/mihomo.service
	rm -f /etc/mihoto.toml
	rm -f /usr/local/bin/mihoto
	rm -f /usr/local/bin/mihomo
	rm -rf /etc/mihomo
	systemctl daemon-reload >/dev/null 2>&1
	ip link delete mihoto-tun0 >/dev/null 2>&1
	rm -rf "$state_dir"
}
trap cleanup EXIT INT TERM

install -m 0755 "$mihoto_source" /usr/local/bin/mihoto
install -m 0755 "$mihomo_source" /usr/local/bin/mihomo
install -d -m 0750 /etc/mihomo/ui
printf '%s\n' \
	'config_url = "file:///etc/mihomo/source.yaml"' \
	'auto_update_interval = 0' \
	'' \
	'[mihomo_config]' \
	'port = 17891' \
	'socks_port = 17892' \
	'mixed_port = 17890' \
	'allow_lan = false' \
	'bind_address = "127.0.0.1"' \
	'mode = "direct"' \
	'log_level = "info"' \
	'ipv6 = false' \
	'external_controller = "if://lo:19090"' \
	'external_ui = "ui"' \
	'' \
	'[mihomo_config.tun]' \
	'enable = true' \
	"stack = \"$stack\"" \
	'device = "mihoto-tun0"' \
	'auto_route = true' \
	'auto_redirect = true' \
	'auto_detect_interface = true' \
	'route_address = ["198.18.0.0/15"]' \
	> /etc/mihoto.toml
chmod 0600 /etc/mihoto.toml
printf '%s\n' \
	'proxies: []' \
	'proxy-groups: []' \
	'rules:' \
	'  - MATCH,DIRECT' \
	> /etc/mihomo/source.yaml
chmod 0600 /etc/mihomo/source.yaml
: > /etc/mihomo/country.mmdb
: > /etc/mihomo/ui/index.html

/usr/local/bin/mihoto init --yes
cmp /etc/mihomo/source.yaml /etc/mihomo/.mihoto-subscription.yaml
[ "$(stat -c %a /etc/mihomo/.mihoto-subscription.yaml)" = 600 ]
systemctl is-active --quiet mihomo.service || {
	journalctl -u mihomo.service --no-pager -n 100 >&2
	exit 1
}

attempt=0
while ! ip link show mihoto-tun0 >/dev/null 2>&1; do
	attempt=$((attempt + 1))
	[ "$attempt" -lt 10 ] || {
		journalctl -u mihomo.service --no-pager -n 100 >&2
		exit 1
	}
	sleep 1
done

curl --fail --silent --show-error http://127.0.0.1:19090/version >/dev/null
[ "$(systemctl show mihomo.service -p User --value)" = root ]
systemctl show mihomo.service -p CapabilityBoundingSet --value |
	tr '[:lower:]' '[:upper:]' |
	grep -Fq CAP_NET_ADMIN
systemctl show mihomo.service -p CapabilityBoundingSet --value |
	tr '[:lower:]' '[:upper:]' |
	grep -Fq CAP_NET_RAW
check_stack() {
	grep -Fxq 'external_controller = "if://lo:19090"' /etc/mihoto.toml
	# A successful HTTP request alone would also accept a wildcard listener.
	listener=$(ss -H -ltn 'sport = :19090' | awk '{print $4}')
	[ "$listener" = 127.0.0.1:19090 ] || {
		echo "Unexpected controller listener: $listener" >&2
		exit 1
	}
	curl --noproxy '*' -fsS --max-time 5 http://127.0.0.1:19090/configs |
		jq -e --arg stack "$stack" '
			.tun | select(.enable and .device == "mihoto-tun0" and (.stack | ascii_downcase) == $stack)
			| {device, stack}'
}
check_stack
ip route show table all | grep -F '198.18.0.0/15' | grep -Fq 'dev mihoto-tun0'
ip rule show | grep -Fq 'lookup 2022'
nft list ruleset 2>/dev/null | grep -iq mihomo
echo "MIHOMO TUN, POLICY ROUTING AND NFTABLES PASSED"

if [ "${MIHOTO_TUN_HTTP_TEST:-}" = 1 ]; then
	# test-hosted-network.sh provides a private HTTP endpoint. Disable TCP
	# redirection so a successful request must exercise the TUN data path.
	sed -i -e 's/^auto_redirect = true$/auto_redirect = false/' \
		-e 's/^route_address = .*/route_address = ["192.0.2.50\/32"]/' /etc/mihoto.toml
	/usr/local/bin/mihoto apply
	check_stack
	route=$(ip route get 192.0.2.50)
	echo "$route"
	case "$route" in
		*'dev mihoto-tun0 table 2022'*) ;;
		*) echo "HTTP route bypassed mihoto-tun0 or table 2022" >&2; exit 1 ;;
	esac
	tun_bytes() {
		ip -j -s link show dev mihoto-tun0 | jq -er ".[0].stats64.$1.bytes"
	}
	tx=$(tun_bytes tx)
	rx=$(tun_bytes rx)
	reply=$(curl --noproxy '*' -fsS --max-time 10 http://192.0.2.50:18080/probe)
	[ "$reply" = mihoto-e2e ] || { echo "Unexpected HTTP response through TUN" >&2; exit 1; }
	tx_after=$(tun_bytes tx)
	rx_after=$(tun_bytes rx)
	tx_delta=$((tx_after - tx))
	rx_delta=$((rx_after - rx))
	echo "HTTP through mihoto-tun0: TX +$tx_delta B, RX +$rx_delta B"
	[ "$tx_delta" -gt 0 ]
	[ "$rx_delta" -gt 0 ]
fi

/usr/local/bin/mihoto stop
attempt=0
while ip link show mihoto-tun0 >/dev/null 2>&1; do
	attempt=$((attempt + 1))
	[ "$attempt" -lt 10 ] || {
		echo "TUN interface remained after service stop" >&2
		exit 1
	}
	sleep 1
done

/usr/local/bin/mihoto uninstall --purge --yes
snapshot_routes > "$state_dir/routes.after"
ip rule show > "$state_dir/rules.after"
diff -u "$state_dir/routes.before" "$state_dir/routes.after"
diff -u "$state_dir/rules.before" "$state_dir/rules.after"

echo "TUN INTEGRATION PASSED"
