# The build compiles exclusively from the clean, vendored corresponding-source archive.
FROM rust:1.97.1-slim-bookworm@sha256:39f68a3e8e3ff425f8945ffa91128e60ff930d53e17fbb5214e95824bdd46f1b AS builder
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev python3 && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY CORRESPONDING-SOURCE.tar.gz /source.tar.gz
ARG SOURCE_REVISION
RUN python3 - <<'PY'
import json, os, pathlib, re, tarfile
assert re.fullmatch('[0-9a-f]{40}', os.environ['SOURCE_REVISION'])
with tarfile.open('/source.tar.gz') as archive:
    roots = {item.name.split('/')[0] for item in archive.getmembers()}
    assert len(roots) == 1
    archive.extractall('/build', filter='data')
pathlib.Path('/build', roots.pop()).rename('/build/source')
assert json.loads(pathlib.Path('/build/source/BUILD-INFO.json').read_text())['revision'] == os.environ['SOURCE_REVISION']
PY
WORKDIR /build/source
RUN FAUCET_BUILD_REVISION=$SOURCE_REVISION rustup run 1.97.1 cargo build --release --offline --locked -p eqty-faucet-service
RUN python3 - <<'PY'
import pathlib, sys
sys.path.insert(0, '/build/source/scripts')
import release
release.dependency_notices(pathlib.Path('/build/source'), pathlib.Path('/build/dependency-licenses'))
PY

FROM debian:bookworm-slim@sha256:311f7a192fd9a92b165a86b32fa3aae9005b11849bfb1db2d4fd784559ee464f
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
ARG SOURCE_REVISION
LABEL org.opencontainers.image.source="https://github.com/eqty-dao/faucet" \
      org.opencontainers.image.revision=$SOURCE_REVISION \
      org.opencontainers.image.licenses="MIT AND LGPL-3.0-or-later"
COPY --from=builder /build/source/target/release/eqty-faucet-service /usr/local/bin/eqty-faucet-service
COPY --from=builder /source.tar.gz /usr/share/eqty-faucet/CORRESPONDING-SOURCE.tar.gz
COPY --from=builder /build/source/BUILD-INFO.json /build/source/DEPENDENCIES.json /build/source/LICENSE /usr/share/eqty-faucet/
COPY --from=builder /build/source/docs/third-party.md /usr/share/eqty-faucet/
COPY --from=builder /build/source/crates/pow/vendor/hashwx/LICENSE /usr/share/eqty-faucet/HashWX-LICENSE
COPY --from=builder /build/source/crates/pow/vendor/hashwx/COPYING /usr/share/eqty-faucet/HashWX-COPYING
COPY --from=builder /build/dependency-licenses/ /usr/share/eqty-faucet/dependency-licenses/
USER 10001:10001
ENV FAUCET_LISTEN=0.0.0.0:8080 FAUCET_METRICS_LISTEN=0.0.0.0:9090
EXPOSE 8080 9090
HEALTHCHECK --interval=15s --timeout=4s --start-period=30s --retries=3 CMD curl --fail --silent --max-time 3 http://127.0.0.1:8080/api/v1/health/ready || exit 1
ENTRYPOINT ["/usr/local/bin/eqty-faucet-service"]
