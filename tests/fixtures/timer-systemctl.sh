#!/bin/sh
set -eu

# The invoking symlink lives in the individual test's temporary directory.
dir=${0%/*}
printf '%s\n' "$*" >> "$dir/systemctl.log"
case "$1" in
	is-active|is-enabled)
		read -r status < "$dir/query-exit"
		exit "$status"
		;;
esac
