# pap-schema

The wire format of the Plutos Agent Protocol (PAP): the Protocol Buffers
schema, the fixed 28-byte frame header, the per-stream string table, snapshot
parts and the JSON debug mirror.

- Schema: [`docs/design/pap/pap-v1.proto`](../../docs/design/pap/pap-v1.proto)
- Spec: [`docs/design/2026-12-15-plutos-agent-protocol.md`](../../docs/design/2026-12-15-plutos-agent-protocol.md)

`src/gen/` is generated from the schema and committed. After changing the
schema, regenerate it with `PAP_REGEN=1 cargo test -p pap-schema --test regen`;
no system `protoc` is needed.
