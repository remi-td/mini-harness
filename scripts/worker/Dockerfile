FROM rust:1.94-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY fixtures ./fixtures
RUN cargo build --locked --release --bin mini-harness

FROM rust:1.94-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends openssh-server netcat-openbsd \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 --shell /bin/sh agent \
    && passwd -d agent \
    && mkdir -p /run/sshd /workspace /run/mini-harness \
    && rm -f /etc/ssh/ssh_host_*_key /etc/ssh/ssh_host_*_key.pub
COPY --from=build /build/target/release/mini-harness /usr/local/bin/mini-harness
COPY scripts/worker/sshd_config /etc/ssh/sshd_config
COPY scripts/worker/entrypoint.sh /usr/local/bin/worker-entrypoint
RUN chmod 755 /usr/local/bin/worker-entrypoint
EXPOSE 2222
ENTRYPOINT ["/usr/local/bin/worker-entrypoint"]
