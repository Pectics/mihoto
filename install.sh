#!/bin/sh
# shellcheck shell=dash

REPOSITORY='Pectics/mihoto'
API_BASE="https://api.github.com/repos/$REPOSITORY"
DOWNLOAD_BASE="https://github.com/$REPOSITORY/releases/download"

main() {
	set -eu

	mirror=''
	requested_version=''
	while [ "$#" -gt 0 ]; do
		case "$1" in
			--version)
				[ "$#" -ge 2 ] || err '--version requires a semantic version'
				requested_version="$2"
				shift 2
				;;
			--mirror)
				[ "$#" -ge 2 ] || err '--mirror requires a URL'
				mirror="$2"
				shift 2
				;;
			--no-mirror)
				mirror=''
				shift
				;;
			-h | --help)
				usage
				exit 0
				;;
			*)
				err "unknown option: $1"
				;;
		esac
	done

	need_cmd cp
	need_cmd grep
	need_cmd id
	need_cmd mkdir
	need_cmd mktemp
	need_cmd mv
	need_cmd sha256sum
	need_cmd tar

	if check_cmd curl; then
		downloader=curl
	elif check_cmd wget; then
		downloader=wget
	else
		err 'need curl or wget'
	fi

	install_dir=$(install_dir)
	if [ -z "${MIHOTO_INSTALL_TEST_ROOT:-}" ] && [ "$(id -u)" -ne 0 ]; then
		err 'installation to /usr/local/bin requires root; run with sudo'
	fi

	arch=$(get_architecture)
	require_supported_arch "$arch"
	echo "Detected architecture: $arch"

	tmp_dir=$(mktemp -d) || err 'mktemp: could not create a temporary directory'
	installed_temp=''
	trap cleanup EXIT INT TERM

	if [ -n "$requested_version" ]; then
		tag=$(normalize_version "$requested_version")
		metadata_url="$API_BASE/releases/tags/$tag"
	else
		metadata_url="$API_BASE/releases/latest"
	fi
	ensure_jq
	download_file "$metadata_url" "$tmp_dir/release.json" metadata
	metadata_tag=$(jq -er '.tag_name | strings' "$tmp_dir/release.json") ||
		err 'release metadata did not contain a valid tag_name'
	validate_release_tag "$metadata_tag"
	if [ -n "$requested_version" ] && [ "$metadata_tag" != "$tag" ]; then
		err "release metadata tag $metadata_tag does not match requested $tag"
	fi
	tag="$metadata_tag"

	asset="mihoto-$tag-$arch.tar.gz"
	expected_sha=$(release_asset_sha256 "$tmp_dir/release.json" "$asset")
	archive="$tmp_dir/$asset"
	archive_url="$DOWNLOAD_BASE/$tag/$asset"
	if [ -n "$mirror" ]; then
		archive_url="${mirror%/}/$archive_url"
	fi
	download_file "$archive_url" "$archive"
	verify_checksum "$expected_sha" "$archive"

	if [ "$(tar -tzf "$archive")" != 'mihoto' ]; then
		err "release archive $asset must contain exactly one mihoto binary"
	fi
	target_dir="$tmp_dir/extracted"
	mkdir "$target_dir"
	tar -xzf "$archive" -C "$target_dir"
	test -f "$target_dir/mihoto" || err 'release archive did not contain mihoto'

	ensure mkdir -p "$install_dir"
	installed_temp=$(mktemp "$install_dir/.mihoto.XXXXXX") || err 'could not create atomic install file'
	ensure cp "$target_dir/mihoto" "$installed_temp"
	ensure chmod 755 "$installed_temp"
	if [ -z "${MIHOTO_INSTALL_TEST_ROOT:-}" ]; then
		ensure chown root:root "$installed_temp"
	fi
	ensure "$installed_temp" --version
	ensure mv -f "$installed_temp" "$install_dir/mihoto"
	installed_temp=''

	echo "Installed Mihoto $tag to $install_dir/mihoto"
}

usage() {
	cat <<'EOF'
Usage: install.sh [--version <semver>] [--mirror <url>]

Installs the latest stable Mihoto release by default. Use --version for a
specific stable or RC release. Installs jq with apt-get, dnf, or pacman if needed.
Use --mirror to proxy archive downloads. Release metadata comes directly from GitHub.
EOF
}

ensure_jq() {
	check_cmd jq && return 0

	echo 'Installing jq to read GitHub release metadata...'
	if check_cmd apt-get; then
		ensure apt-get update
		DEBIAN_FRONTEND=noninteractive ensure apt-get install -y jq
	elif check_cmd dnf; then
		ensure dnf install -y jq
	elif check_cmd pacman; then
		ensure pacman -S --noconfirm --needed jq
	else
		err 'jq is required; install it with your system package manager and try again'
	fi
	need_cmd jq
}

install_dir() {
	if [ -n "${MIHOTO_INSTALL_TEST_ROOT:-}" ]; then
		case "$MIHOTO_INSTALL_TEST_ROOT" in
			/*) printf '%s/usr/local/bin\n' "${MIHOTO_INSTALL_TEST_ROOT%/}" ;;
			*) err 'MIHOTO_INSTALL_TEST_ROOT must be absolute' ;;
		esac
	else
		printf '%s\n' /usr/local/bin
	fi
}

get_architecture() {
	ostype=$(uname -s)
	if [ "$ostype" != Linux ]; then
		err "unsupported operating system: $ostype (Mihoto supports systemd Linux only)"
	fi

	cputype=${MIHOTO_TEST_UNAME_MACHINE:-$(uname -m)}
	case "$cputype" in
		x86_64 | x86-64 | x64 | amd64) cputype=x86_64 ;;
		aarch64 | arm64) cputype=aarch64 ;;
		*) printf '%s-unknown-linux-gnu\n' "$cputype"; return ;;
	esac

	clibtype=gnu
	if check_cmd ldd && ldd --version 2>&1 | grep -q musl; then
		clibtype=musl
	fi
	printf '%s-unknown-linux-%s\n' "$cputype" "$clibtype"
}

require_supported_arch() {
	case "$1" in
		x86_64-unknown-linux-gnu | x86_64-unknown-linux-musl | aarch64-unknown-linux-gnu | aarch64-unknown-linux-musl)
			;;
		*)
			err "unsupported architecture: $1 (supported: x86_64/aarch64 GNU or musl Linux)"
			;;
	esac
}

normalize_version() {
	case "$1" in
		v*) tag=$1 ;;
		*) tag="v$1" ;;
	esac
	validate_release_tag "$tag"
	printf '%s\n' "$tag"
}

validate_release_tag() {
	case "$1" in
		*[!v0-9.rc-]*) err "invalid Mihoto release version: $1" ;;
	esac
	if ! printf '%s\n' "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$'; then
		err "invalid Mihoto release version: $1"
	fi
}

download_file() {
	url=$1
	destination=$2
	case "$downloader:${3:-archive}" in
		curl:metadata)
			curl -sSf --output "$destination" "$url" || err 'failed to fetch release metadata from GitHub'
			;;
		wget:metadata)
			wget --max-redirect=0 -qO "$destination" "$url" || err 'failed to fetch release metadata from GitHub'
			;;
		curl:archive)
			curl -sSfL --output "$destination" "$url" || err "failed to download $url"
			;;
		wget:archive)
			wget -qO "$destination" "$url" || err "failed to download $url"
			;;
	esac
}

release_asset_sha256() {
	metadata=$1
	asset=$2
	digest=$(jq -er --arg asset "$asset" '
		[.assets[]? | select(.name == $asset)]
		| select(length == 1)
		| .[0].digest | strings
	' "$metadata") || err "release metadata must contain exactly one asset with a digest for $asset"
	case "$digest" in
		sha256:*) checksum=${digest#sha256:} ;;
		*) err "expected a SHA-256 digest for $asset" ;;
	esac
	case "$checksum" in
		*[!0123456789abcdefABCDEF]*) err "invalid SHA-256 for $asset" ;;
	esac
	[ "${#checksum}" -eq 64 ] || err "invalid SHA-256 length for $asset"
	printf '%s\n' "$checksum"
}

verify_checksum() {
	expected=$1
	archive=$2
	printf '%s  %s\n' "$expected" "$archive" | sha256sum --check --status - || err 'archive checksum verification failed'
}

check_cmd() {
	command -v "$1" >/dev/null 2>&1
}

need_cmd() {
	check_cmd "$1" || err "need '$1' (command not found)"
}

ensure() {
	"$@" || err "command failed: $*"
}

cleanup() {
	if [ -n "${installed_temp:-}" ]; then
		rm -f "$installed_temp"
	fi
	if [ -n "${tmp_dir:-}" ]; then
		rm -rf "$tmp_dir"
	fi
}

err() {
	echo "Error: $1" >&2
	exit 1
}

main "$@"
