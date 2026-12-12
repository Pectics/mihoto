#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

temp_dir="$(mktemp -d)"
trap 'rm -rf "$temp_dir"' EXIT INT TERM

fixtures="$temp_dir/fixtures"
fake_bin="$temp_dir/fake-bin"
install_root="$temp_dir/install-root"
api_base='https://api.github.com/repos/Pectics/mihoto/releases'
download_base='https://github.com/Pectics/mihoto/releases/download'
pinned_tag='v1.0.0-rc.1'
latest_tag='v1.0.0'
target="$(uname -m)-unknown-linux-gnu"
pinned_asset="mihoto-$pinned_tag-$target.tar.gz"
latest_asset="mihoto-$latest_tag-$target.tar.gz"
mirror='http://mirror.example'
mkdir -p "$fixtures/payload" "$fake_bin" "$install_root/usr/local/bin"

make_release() (
	tag=$1
	asset="mihoto-$tag-$target.tar.gz"
	cat > "$fixtures/payload/mihoto" <<EOF
#!/bin/sh
test "\${1:-}" = '--version' || exit 1
printf '%s\n' 'mihoto ${tag#v}'
EOF
	chmod 755 "$fixtures/payload/mihoto"
	tar -C "$fixtures/payload" -czf "$fixtures/$asset" mihoto
	checksum=$(sha256sum "$fixtures/$asset")
	jq -cn --arg tag "$tag" --arg asset "$asset" --arg digest "sha256:${checksum%% *}" '
		{tag_name: $tag, assets: [{name: ($asset + ".other"), digest: null},
		                        {name: $asset, digest: $digest}]}
	' > "$fixtures/$tag.json"
)

make_release "$pinned_tag"
make_release "$latest_tag"

cat > "$fake_bin/curl" <<'EOF'
#!/bin/sh
set -eu

output=''
url=''
while [ "$#" -gt 0 ]; do
	case "$1" in
		-o | --output)
			output="$2"
			shift 2
			;;
		*)
			url="$1"
			shift
			;;
	esac
done

printf '%s\n' "$url" >> "$MIHOTO_CURL_LOG"
case "$url" in
	"https://api.github.com/repos/Pectics/mihoto/releases/latest")
		cat "$MIHOTO_INSTALLER_FIXTURES/v1.0.0.json" > "$output"
		;;
	"https://api.github.com/repos/Pectics/mihoto/releases/tags/v1.0.0-rc.1")
		cat "$MIHOTO_INSTALLER_FIXTURES/v1.0.0-rc.1.json" > "$output"
		;;
	"https://github.com/Pectics/mihoto/releases/download/"* | "http://mirror.example/""https://github.com/Pectics/mihoto/releases/download/"*)
		archive=${url##*/}
		case "$archive" in
			*.tar.gz) cat "$MIHOTO_INSTALLER_FIXTURES/$archive" > "$output" ;;
			*) exit 22 ;;
		esac
		;;
	*)
		exit 22
		;;
esac
EOF
chmod 755 "$fake_bin/curl"

old_binary="$install_root/usr/local/bin/mihoto"
printf '%s\n' old > "$old_binary"
chmod 755 "$old_binary"

curl_log="$temp_dir/curl.log"
run_install() {
	: > "$curl_log"
	PATH="$fake_bin:$PATH" \
		MIHOTO_CURL_LOG="$curl_log" \
		MIHOTO_INSTALLER_FIXTURES="$fixtures" \
		MIHOTO_INSTALL_TEST_ROOT="$install_root" \
		sh install.sh "$@"
}

assert_requests() {
	printf '%s\n' "$@" | diff - "$curl_log"
}

run_install --version "$pinned_tag"
"$old_binary" --version | grep -Fqx "mihoto ${pinned_tag#v}"
test -x "$old_binary"
assert_requests "$api_base/tags/$pinned_tag" "$download_base/$pinned_tag/$pinned_asset"

run_install --mirror "$mirror/"
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"
assert_requests "$api_base/latest" "$mirror/$download_base/$latest_tag/$latest_asset"

mv "$fixtures/$latest_tag.json" "$fixtures/latest.backup.json"
if run_install --mirror "$mirror"; then
	echo 'installer unexpectedly succeeded without direct GitHub metadata' >&2
	exit 1
fi
assert_requests "$api_base/latest"
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"
mv "$fixtures/latest.backup.json" "$fixtures/$latest_tag.json"

cp "$fixtures/$latest_asset" "$fixtures/unmodified.tar.gz"
printf '%s\n' corrupted >> "$fixtures/$latest_asset"
if run_install --mirror "$mirror"; then
	echo 'installer accepted a mirror archive with the wrong checksum' >&2
	exit 1
fi
assert_requests "$api_base/latest" "$mirror/$download_base/$latest_tag/$latest_asset"
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"
mv "$fixtures/unmodified.tar.gz" "$fixtures/$latest_asset"

mv "$fixtures/$latest_asset" "$fixtures/latest.backup.tar.gz"
if run_install --mirror "$mirror"; then
	echo 'installer unexpectedly succeeded without a mirrored archive' >&2
	exit 1
fi
assert_requests "$api_base/latest" "$mirror/$download_base/$latest_tag/$latest_asset"
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"

cp "$fixtures/$pinned_tag.json" "$fixtures/pinned.backup.json"
for transform in \
	'del(.assets[1].digest)' \
	'.assets[1].digest = "sha512:abcd"' \
	'.assets[1].digest = "sha256:abcd"' \
	'.assets += [.assets[1]]'; do
	jq "$transform" "$fixtures/pinned.backup.json" > "$fixtures/$pinned_tag.json"
	if run_install --version "${pinned_tag#v}"; then
		echo "installer accepted invalid metadata: $transform" >&2
		exit 1
	fi
	assert_requests "$api_base/tags/$pinned_tag"
	"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"
done

jq '.assets[1].digest = ("sha256:" + ("0" * 64))' \
	"$fixtures/pinned.backup.json" > "$fixtures/$pinned_tag.json"
if run_install --version "${pinned_tag#v}"; then
	echo 'installer accepted a mismatched checksum' >&2
	exit 1
fi
assert_requests "$api_base/tags/$pinned_tag" "$download_base/$pinned_tag/$pinned_asset"
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"

if (MIHOTO_TEST_UNAME_MACHINE=riscv64 run_install --version "$pinned_tag"); then
	echo 'installer accepted an unsupported architecture' >&2
	exit 1
fi
"$old_binary" --version | grep -Fqx "mihoto ${latest_tag#v}"

bootstrap_bin="$temp_dir/bootstrap-bin"
mkdir "$bootstrap_bin"
for tool in cat chmod cp grep gzip id ldd ln mkdir mktemp mv rm sh sha256sum tar uname; do
	ln -s "$(command -v "$tool")" "$bootstrap_bin/$tool"
done

cat > "$bootstrap_bin/apt-get" <<'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$MIHOTO_APT_LOG"
case "$*" in
	update) ;;
	'install -y jq')
		test "$DEBIAN_FRONTEND" = noninteractive
		ln -s "$MIHOTO_TEST_JQ" "${0%/*}/jq"
		;;
	*) exit 1 ;;
esac
EOF
chmod 755 "$bootstrap_bin/apt-get"

cp "$fixtures/pinned.backup.json" "$fixtures/$pinned_tag.json"
apt_log="$temp_dir/apt.log"
test_jq=$(command -v jq)
for attempt in bootstrap reuse; do
	if ! (PATH="$bootstrap_bin" MIHOTO_APT_LOG="$apt_log" MIHOTO_TEST_JQ="$test_jq" \
		run_install --version "$pinned_tag"); then
		echo "installer failed to $attempt jq" >&2
		exit 1
	fi
	assert_requests "$api_base/tags/$pinned_tag" "$download_base/$pinned_tag/$pinned_asset"
	printf '%s\n' update 'install -y jq' | diff - "$apt_log"
done
"$old_binary" --version | grep -Fqx "mihoto ${pinned_tag#v}"
