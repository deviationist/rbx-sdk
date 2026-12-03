# JSON shape, schema v1

What `rbx-sdk` returns, as serde types and as JSON. The Rust types live in
`crates/rbx-sdk/src/model.rs`; `crates/rbx-sdk/tests/fixtures/schema-v1.json`
locks the shape.

Field names are `snake_case`. No upstream type appears in the shape. Times are
milliseconds. A key written `a | b` means one of the two.

## File outcome

One per file. The `status` field tells the two apart.

| `status` | Meaning | Fields |
|---|---|---|
| `analyzed` | The file decoded; each asked-for step has its own outcome | `FileAnalysis` below |
| `failed` | The file could not be analyzed at all | `schema_version`, `path`, `error` |

`error` is `{ "kind": "not_found" | "unreadable" | "unsupported" | "invalid_options" | "internal", "message": string }`.

The set of `kind` values may grow (the Rust enum is `#[non_exhaustive]`):
consumers must tolerate an unknown `kind`.

A file that cannot be decoded is a `failed` file outcome, never a failed step.

### `analyzed`

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `path` | string | as given, lossy UTF-8; `""` for in-memory samples |
| `audio` | object | below |
| `provenance` | object | below |
| `bpm`, `key`, `waveform` | step outcome | **absent** unless the step was asked for |

`audio`:

| Field | Type | Meaning |
|---|---|---|
| `sample_rate` | integer | Hz |
| `source_channels` | integer | channels in the file |
| `duration_ms` | integer | the whole file, counted while decoding |
| `analyzed_ms` | integer | the head BPM and key were computed on |
| `truncated` | bool | `analyzed_ms < duration_ms` |

`provenance` holds everything that changes a result and nothing that does not
(no timings): `sdk_version`, `upstream_tag`, `preset` (`rekordbox` | `rbxport`),
`min_bpm`, `max_bpm`, `high_precision`, `max_analysis_secs`.

## Present, absent and null

- A **step key** (`bpm`, `key`, `waveform`) on an analyzed file is **absent**
  when the step was not requested.
- Fields inside a step result are **always present**. `bpm.beats` and
  `waveform.detail` are `null` when not asked for (`include_beats` false,
  `waveform_detail` false).

## Step outcome

Each step is an object tagged by `status`:

| `status` | Fields |
|---|---|
| `ok` | the step's result fields, inline |
| `not_found` | `reason` (string) |
| `failed` | `message` (string) |

When a step is `not_found` or `failed`:

| Step | `not_found` | `failed` |
|---|---|---|
| `bpm` | upstream's tempo result has no segments or its `bpm` is not above 0 (reason: "no beat found") | the upstream call panicked (caught) |
| `key` | upstream's detector returns nothing (reason: "too short or no pitch content") | the upstream call panicked (caught) |
| `waveform` | never: silence is an `ok` of zeros | the upstream call panicked (caught) |

Otherwise `ok`.

### `bpm` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `bpm` | number | tempo at the start, what a library shows |
| `bpm_x100` | integer | rounded, as Rekordbox stores it |
| `confidence` | number | 0 to 1, upstream's |
| `constant_tempo` | bool | one segment |
| `first_beat_ms` | number | |
| `segments` | array | `{ from_ms, to_ms, bpm, first_beat_ms }` |
| `beats` | array or `null` | `{ time_ms, number, bpm_x100 }`; `number` is 1 to 4, 1 is the downbeat; `null` when beats were not asked for |

```json
{ "status": "ok", "bpm": 128.0, "bpm_x100": 12800, "confidence": 0.97,
  "constant_tempo": true, "first_beat_ms": 12.5,
  "segments": [{ "from_ms": 0.0, "to_ms": 30000.0, "bpm": 128.0, "first_beat_ms": 12.5 }],
  "beats": [{ "time_ms": 12, "number": 1, "bpm_x100": 12800 }] }
```

### `key` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `name` | string | Rekordbox's `ScaleName` form: `Ebm`, `F#` |
| `tonic` | integer | 0 is C |
| `mode` | `major` or `minor` | |
| `camelot` | string | for example `2A` |

```json
{ "status": "ok", "name": "Am", "tonic": 9, "mode": "minor", "camelot": "8A" }
```

There is no confidence value: upstream has none.

### `waveform` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `overview` | array | 1,200 columns of `[low, mid, high]`, always; a silent or zero-length file gives 1,200 zero columns and `gain_percent` `[300, 300, 500]` |
| `gain_percent` | array | per-band gain, three values |
| `detail` | array or `null` | `[low, mid, high]` at a constant 150 columns per second (PWV7); `null` unless asked for |

```json
{ "status": "ok", "overview": [[1, 2, 3]], "gain_percent": [100, 110, 120],
  "detail": null }
```

(A real overview has 1,200 columns.)

## Versioning rule

Adding an optional field or a new step key is additive and keeps
`schema_version`. Renaming, removing or retyping a field, or changing a unit,
bumps it. Consumers ignore unknown fields. The fixture test fails on any
change, so every shape change is a deliberate fixture edit in the same PR.
