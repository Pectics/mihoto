#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

workflow=.github/workflows/release.yml
build=.github/workflows/build-archives.yml
real_host_workflow=.github/workflows/real-host.yml
ci=.github/workflows/ci.yml

test -f "$workflow"
test -f "$real_host_workflow"
grep -q '^  pull_request:' "$ci"
grep -q '^  push:' "$ci"
grep -Fq 'cargo test --locked --all-targets --no-default-features' "$ci"

# Only the release workflow can start the full matrix automatically.
for file in .github/workflows/*.yml .github/workflows/*.yaml; do
	[ -f "$file" ] || continue
	if [ "$file" != "$workflow" ] && grep -Fq 'uses: ./.github/workflows/real-host.yml' "$file"; then
		echo "unexpected Linux acceptance caller: $file" >&2
		exit 1
	fi
	if [ "$file" != "$real_host_workflow" ] && grep -Fq 'uses: ./.github/workflows/build-archives.yml' "$file"; then
		echo "archive builds must belong to the acceptance matrix: $file" >&2
		exit 1
	fi
done
if grep -nE '^  (pull_request(_target)?|push):' "$real_host_workflow" "$build"; then
	echo 'the full Linux matrix must not run on ordinary pushes or pull requests' >&2
	exit 1
fi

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
	'host-acceptance:' \
	'uses: ./.github/workflows/real-host.yml' \
	'ref: ${{ needs.validate.outputs.commit }}' \
	'needs: host-acceptance' \
	'needs: [validate, quality, host-acceptance, assemble, attest]' \
	"github.event_name == 'push'" \
	'github.event.inputs.tag' \
	'--repo "$REPOSITORY"' \
	'--prerelease' \
	'--latest'; do
	grep -Fq -- "$required" "$workflow"
done

if sed -n '/^  host-acceptance:/,/^  [[:alnum:]_-]*:/p' "$workflow" | grep -q '^    if:'; then
	echo 'Linux acceptance must be unconditional for every release' >&2
	exit 1
fi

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
