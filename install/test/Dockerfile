# A Linux that starts systemd, for run.sh.
# docker build --build-arg FROM=debian:13 -t mainlib-test install/test
ARG FROM=ubuntu:24.04
FROM $FROM
RUN if command -v apt-get; then \
      apt-get update -qq && apt-get install -y -qq systemd systemd-sysv curl procps; \
    elif command -v dnf; then \
      dnf install -y -q systemd procps-ng util-linux passwd which; \
      command -v curl || dnf install -y -q curl; \
    fi >/dev/null
CMD ["/sbin/init"]
