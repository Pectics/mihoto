ARG BASE=debian:bookworm-slim
FROM ${BASE}
ENV container=docker
RUN if command -v apt-get >/dev/null; then \
        apt-get -o Acquire::Retries=3 update && \
        DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
            systemd systemd-sysv dbus jq procps iproute2 nftables iptables curl ca-certificates util-linux && \
        rm -rf /var/lib/apt/lists/*; \
    elif command -v dnf >/dev/null; then \
        dnf -y --setopt=install_weak_deps=False install systemd dbus-daemon procps-ng iproute \
            nftables jq tar gzip diffutils util-linux findutils && dnf clean all && command -v curl; \
    else \
        pacman -Syu --needed --noconfirm systemd dbus procps-ng iproute2 nftables \
            jq tar gzip diffutils util-linux findutils curl && pacman -Scc --noconfirm; \
    fi
STOPSIGNAL SIGRTMIN+3
