#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

workflow=.github/workflows/release.yml
build=.github/workflows/build-archives.yml
real_host_workflow=.github/workflows/real-host.yml

test -f "$workflow"
test -f "$real_host_workflow"
grep -Fq 'v*.*.*' "$workflow"
grep -Fq 'v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?' "$workflow"

for target in \
	'x86_64-unknown-linux-gnu' \
	'x86_64-unknown-linux-musl' \
	'aarch64-unknown-linux-gnu' \
	'aarch64-unknown-linux-musl'; do
	grep -Fq "$target" "$build"
done

if grep -n 'i686' "$workflow" "$build"; then
	echo 'release workflow must not publish i686 artifacts' >&2
	exit 1
fi

# Match the workflow's literal shell and Actions variables.
# shellcheck disable=SC2016
for required in \
	'contents: write' \
	'attestations: write' \
	'id-token: write' \
	'subject-path: release-artifacts/mihoto-*.tar.gz' \
	'gh release create "$TAG" release-artifacts/mihoto-*.tar.gz' \
	'attest-build-provenance' \
	'uses: ./.github/workflows/build-archives.yml' \
	'host-acceptance:' \
	'if: ${{ false }}' \
	'uses: ./.github/workflows/real-host.yml' \
	'needs: [validate, quality, assemble, attest]' \
	"github.event_name == 'push'" \
	'github.event.inputs.tag' \
	'--repo "$REPOSITORY"' \
	'--prerelease' \
	'--latest'; do
	grep -Fq -- "$required" "$workflow"
done

for required in \
	'workflow_dispatch:' \
	'workflow_call:' \
	'uses: ./.github/workflows/build-archives.yml' \
	'runner: ubuntu-24.04' \
	'runner: ubuntu-24.04-arm' \
	'scripts/ci/test-distro.sh' \
	'scripts/test-systemd-integration.sh' \
	'scripts/test-hosted-network.sh'; do
	grep -Fq -- "$required" "$real_host_workflow"
done

grep -Fq 'scripts/test-tun-integration.sh' scripts/test-hosted-network.sh
for script in scripts/ci/*.sh scripts/test-hosted-network.sh; do
	bash -n "$script"
done
