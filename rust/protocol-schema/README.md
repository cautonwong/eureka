# `protocol-schema` — HFP 3.0 Single-Source Schema Compiler

Rust library crate integrated into `eureka` single binary `hx` / `hx.exe` (`hx schema`) following DDD + Clean Architecture.

## Supported Schema Families

1. **`protocol` (`dl698` / `dl645` / `dlms`)**: Compiles declarative object tables into naturally-aligned Cortex-M0 **10-byte SoA Flash `.rodata` tables** (`uint32_t k_<pfx>_keys[N]` 4B + `nd_obj_meta_t k_<pfx>_meta[N]` 6B), zero `__attribute__((packed))`, zero raw RAM pointers, `_Static_assert` size/align/length locks, deduplicated `u32` bounds tables, `ND_KIND_CUSTOM` handler enums, and `O(log N)` binary search helpers.
2. **`persistence`**: Computes exact C11 natural struct offsets/padding, enforces `max_bytes`/`exact_bytes` and `<= 50% BOARD_HOLDUP_MS` power-fail margins, and emits per-field `_Static_assert(offsetof(...))` plus IEEE CRC32 golden byte test vectors.
3. **`ipc_pod`**: Validates dual-core AMP SPSC ring power-of-two capacity and pure-POD zero-pointer messages.
4. **`mod_abi`**: Validates Profile S fixed-address (`.resident_abi_table`) and Profile M MPU syscall pure-POD ABIs with contiguous append-only slots, capability bitmasks, Confused-Deputy `ptr+len` pairing, structural ABI CRC32, and overflow-safe `nd_*_ptr_in_slot()` helpers.
5. **`edge_698_registry`** (EdgeC Linux DCU): Compiles single-source 698.45 OI + Class 20 ACL registries into pure `.rodata` `<pfx>_counts_gen.h` (including exact A-XDR `ACL_ENCODED_BYTES`), `<pfx>_objects_gen.h` (sorted OIs, `dcu_698_object_t`, `dcu_698_tier_t`, `O(log N)` lookup), and `<pfx>_acl_gen.h` (deduplicated `.rodata` attr/method lists).
6. **`edge_point_mapping`** (EdgeC Linux IEMS / FTU / DTU / Robotics): Compiles Modbus, IEC 60870-5-104, IEC 61850 MMS, and `zc_topic` point mappings into pure `.rodata` `<pfx>_mapping_gen.h` with `O(log N)` forward (`proto_key`) and reverse (`handle`) lookups and fail-closed `CONTROL` route validation.
7. **`parameter_table`** (W6-06 profile + customer composite): Compiles `parameter_item[]` into a range-keyed `const` table with `(return_code, addr, size, offset)` tuples, a `O(log N)` lookup, a startup `nd_<pfx>_param_check()` sortedness/non-overlap guard, and side tables for default-data symbols and direct-init ranges. A `role: customer` fragment merges into exactly one `role: profile` table through its declared `merge: append|override` rule; an override only replaces a whole base entry marked `overridable: true`. A legacy four-field `<legacy_symbol>[]` view keeps `tools/checks/check_param_tables.py` parseable. `layout: compact` instead emits 8-byte `nd_param_compact_t { first_id, count, len, addr }` rows; `addr` is the prefix sum of preceding rows' `count*len + 2` bytes, and lookup derives `size = count*len + 2`, `offset = (id - first_id)*len`, `return_code = 1`.

### `parameter_table` fields

- `name`, `prefix`, `legacy_symbol` (default `parameter_item`), `capacity` (default `65536`).
- `layout`: `tuple` (default) or `compact`.
- `role`: `profile` (default) or `customer`; `merges_into` (customer only, the profile `name`); `merge`: `append` (default) or `override`.
- `entries[]`: `id` or `ids: { first, last }`, `return_code` (default `0`), `addr`, `size`, `offset`, `overridable` (default `false`), `default` (`init_*` symbol), `repeat` (default `1`). A compact entry declares `len` (bytes per id) and must not declare `addr`, `size`, `offset`, or `return_code`, which are derived.
- `init_direct[]`: id ranges copied directly at init; all other default data uses the prefix/repeat rule.

Compact row payload is `count*len + 2` bytes (the 2-byte CRC included), and the whole block must fit `uint16_t` (<= 65535 bytes).

## CLI Usage

```sh
hx schema self-check
hx schema validate rust/protocol-schema/examples
hx schema gen rust/protocol-schema/examples -o out/generated
hx schema verify rust/protocol-schema/examples -o out/generated --strict-stale
hx schema inspect rust/protocol-schema/examples --json
```
