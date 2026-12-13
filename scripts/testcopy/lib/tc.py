#!/usr/bin/env python3
"""The test-copy scripts' helper: generated audio and the JSON the dev tool
prints (scripts/testcopy/, docs/library-edits.md, *Test copies*).

Standard library only. Run as `python3 -I -B tc.py <command> ...` (the
scripts' `tc_py`): isolated mode, no bytecode written. It writes only the
files named on its command line, which the scripts check are inside the
test-copy root.

Commands:
  field <json> <path>                    print one value (dotted path, list indexes as numbers;
                                         nothing for a path that is not there)
  same-source <before> <after>           source-check snapshots and SHA-256 equal, or exit 1
  base-json ...                          write base.json (see the code)
  fixture-base-json ...                  write a fixture base's base.json (see the code)
  gen-audio <audio> <keys> <prefix> <manifest> [<extra file>...]
                                         the acceptance set and its expectations
  steps <manifest>                       <index> TAB <file> TAB <row only 0|1> per add
  ids <results>                          the ids added
  check-add <manifest> <step> <outcome> <results>
                                         one add against its expectation; exit 1 on a mismatch
  report <manifest> <results> <readback> <keys-before> <keys-after> <report> <summary> <work> <commit>
                                         the acceptance report; exit 1 on any mismatch
  layout <report>                        <local file> TAB <path under outbox/audio> per added track
  checklist <report> <base.json> <doc> <out>
                                         CHECKLIST.txt for the outbox
  returned-report <diff> <report> <out>  what rekordbox kept and changed; prints the summary
  audio-sums <audio> <out>               the SHA-256 of every file under audio/
  audio-facts <file> <out>               a file's SHA-256 and its audio data's (an AIFF's chunks but ID3)
  edit-plan <accept-report> <keys> <my-tags> <base.json or -> <audio> <out>
                                         the edit acceptance set (edit.sh) and its expectations
  edit-steps <plan>                      <index> TAB <name> TAB <kind> TAB <id> per step
  edit-args <plan> <index>               the step's --set values, one per line; for a My Tag step
                                         its operation, then its tag ids
  key-tag <plan> <index> <outcome>       <local path> TAB <key> for the step's key tag write
  check-edit <plan> <index> <reports> <results>
                                         one step against its expectations; exit 1 on a mismatch
  edit-report <plan> <results> <sums-before> <sums-after> <report> <summary> <work> <commit>
                                         the edit report; exit 1 on any mismatch
  delete-status <outcome>                <status> TAB <tracks removed> of a delete
  check-delete <reports> <index> <kind> <ids>
                                         one delete step against its expectations; exit 1 on a mismatch
  delete-report <ids> <results> <sums-before> <sums-after> <report> <summary> <work> <commit>
                                         the delete report; exit 1 on any mismatch
  playlist-plan <ids> <tree> <readback> <out>
                                         the playlist acceptance set (playlist.sh) and its expectations
  playlist-steps <plan>                  <index> TAB <name> TAB <kind> per step
  playlist-args <plan> <index> <reports> the step's `playlist` arguments, one per line
  playlist-status <outcome>              <status> TAB <rows written> of a playlist change
  check-playlist <plan> <index> <reports>
                                         one step against its expectations; exit 1 on a mismatch
  playlist-report <plan> <results> <sums-before> <sums-after> <report> <summary> <work> <commit>
                                         the playlist report; exit 1 on any mismatch
  gen-images <images>                    fill images/ with the artwork set's images (each new, or checked
                                         to be what it should be: a second call writes nothing)
  tree-sums <folder> <out>               every entry under a folder but folders: a file's SHA-256, a
                                         link's target, a FIFO by its kind (nothing followed or opened)
  trap-name <artwork folder>             a three-character name no entry has, in any letter case
  trap-listing <folder> <out>            the entries of the folder artwork.sh's link points at
  artwork-tracks <accept-report> <base.json or -> <base track or ->
                                         the two tracks the artwork set edits, one per line
  artwork-plan <accept-report> <base.json or -> <base track or -> <images> <readback> <out>
                                         the artwork acceptance set (artwork.sh) and its expectations
  artwork-steps <plan>                   <index> TAB <name> TAB <kind> TAB <id> per step
  artwork-args <plan> <index>            the step's --set values (artwork=<path>), one per line
  artwork-check-paths <plan>             <index> TAB <path> per image the check is run on
  check-images <plan> <reports>          the image check's answers against the images; exit 1 on a mismatch
  artwork-status <outcome>               <status> TAB <1 when an edit changed the track> of a step
  check-artwork <plan> <index> <reports> one step against its expectations; exit 1 on a mismatch
  artwork-report <plan> <results> <audio-before> <audio-after> <images-before> <images-after>
                 <report> <summary> <work> <commit>
                                         the artwork report; exit 1 on any mismatch
  gen-reload <audio/reload> <keys> <manifest>
                                         the reload track and the key track (reload.sh), each new
  reload-files <manifest>                the two files, one per line
  file-facts <file> <out>                a file's size, times, inode and SHA-256
  watch <folder> <armed> <out>           an inotify watch for writes, from <armed> until SIGTERM
  reload-plan <manifest> <reports> <ids> <readback> <prefix or -> <audio> <out>
                                         the reload acceptance set (reload.sh) and its expectations
  reload-steps <plan>                    <index> TAB <name> TAB <kind> TAB <id> per step
  reload-prep <plan> <index>             the step's edits before its reload (--set values), one per line
  reload-status <outcome>                the status of a reload
  check-reload <plan> <index> <reports>  one step against its expectations; exit 1 on a mismatch
  reload-report <plan> <results> <audio-before> <audio-after> <watch> <report> <summary> <work> <commit>
                                         the reload report; exit 1 on any mismatch
  cue-track <accept-report>              the track the cue set takes when none is given
  cue-plan <track> <readback> <survey> <out>
                                         the cue acceptance set (cues.sh) and its expectations
  cue-steps <plan>                       <index> TAB <name> per step
  cue-args <plan> <index> <reports>      the step's `cue` arguments, each ended by a NUL
  cue-status <outcome>                   <status> TAB <rows written> TAB <the cue it names, or -> of a cue edit
  check-cue <plan> <index> <reports>     one step against its expectations; exit 1 on a mismatch
  cue-report <plan> <results> <survey-before> <survey-after> <audio-before> <audio-after> <report>
             <summary> <work> <commit>
                                         the cue report; exit 1 on any mismatch
  usb-gen <audio/usb> <manifest>         usb.sh's click tracks, each new
  usb-files <manifest>                   <name> TAB <file> per track
  usb-playlists                          <key> TAB <name> TAB <parent key or -> TAB <track names> per
                                         playlist usb.sh makes
  usb-plan <manifest> <ids> <tree> <stick or -> <out>
                                         the USB set (usb.sh): its tracks and playlists by id, and the steps
  usb-steps <plan>                       <step from 1> TAB <name> per step
  usb-value <plan> <dotted path>         one value of the plan
  check-usb <plan> <step> <reports>      one step against its expectations; exit 1 on a mismatch
  usb-report <plan> <results> <audio-before> <audio-after> <share-before> <share-after> <keys-before>
             <keys-after> <report> <summary> <work> <commit>
                                         the USB report; exit 1 on any mismatch
  stick-listing <folder> <out>           every entry of a stick's folder (nothing followed); exit 1 on
                                         anything but files and folders
  same-stick <listing> <listing>         two listings equal, or exit 1
  stick-json <out> <name> <source> <listing> <commit> <taken>
                                         a stick copy's stick.json
"""
import base64
import hashlib
import json
from array import array
import math
import os
import re
import stat
import struct
import sys
import unicodedata
import wave
import zlib

RATE = 44100
SECONDS = 90


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def load_opt(path):
    """A JSON file's value, or {} when it is missing or empty."""
    if not os.path.exists(path) or not os.path.getsize(path):
        return {}
    return load(path)


def load_lines(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def dump(path, value):
    # The scripts make each output file new; never over another file.
    with open(path, "x", encoding="utf-8") as f:
        json.dump(value, f, indent=2, ensure_ascii=False)
        f.write("\n")


def write_text(path, text):
    with open(path, "x", encoding="utf-8") as f:
        f.write(text)


def die(message, code=1):
    print(f"tc.py: {message}", file=sys.stderr)
    sys.exit(code)


# ---- field -------------------------------------------------------------------


def cmd_field(path, dotted):
    value = load(path)
    for part in dotted.split("."):
        if isinstance(value, list):
            at = int(part)
            value = value[at] if -len(value) <= at < len(value) else None
        elif isinstance(value, dict):
            value = value.get(part)
        else:
            value = None
    if isinstance(value, (dict, list)):
        print(json.dumps(value, ensure_ascii=False))
    elif value is None:
        print("")
    elif isinstance(value, bool):
        print("true" if value else "false")
    else:
        print(value)


# ---- the base -------------------------------------------------------------------

STAT_KEYS = ("size", "mtime_ns", "ctime_ns", "inode", "device", "links")


def cmd_same_source(before_path, after_path):
    before, after = load(before_path), load(after_path)
    diffs = []
    for part in ("file", "folder"):
        for k in STAT_KEYS:
            if before[part].get(k) != after[part].get(k):
                diffs.append(f"{part} {k}: {before[part].get(k)} -> {after[part].get(k)}")
    if sorted(before["companions"]) != sorted(after["companions"]):
        diffs.append(f"companions: {sorted(before['companions'])} -> {sorted(after['companions'])}")
    for name, snap in before["companions"].items():
        other = after["companions"].get(name, {})
        for k in STAT_KEYS:
            if snap.get(k) != other.get(k):
                diffs.append(f"{name} {k}: {snap.get(k)} -> {other.get(k)}")
    if before["sha256"] != after["sha256"]:
        diffs.append(f"sha256: {before['sha256']} -> {after['sha256']}")
    if diffs:
        die("the source changed while the base was taken: " + "; ".join(diffs))


def cmd_base_json(out, name, source, before_path, quick_path, copy_sha, commit, taken):
    before, quick = load(before_path), load(quick_path)
    dump(out, {
        "name": name,
        "source": source,
        "source_stat": before["file"],
        "source_folder_stat": before["folder"],
        "source_leftovers_not_copied": before["companions"],
        "source_notes": before["notes"],
        "sha256": copy_sha,
        "taken_utc": taken,
        "commit": commit,
        "tracks": quick["tracks"],
        "quick_check": quick["quick_check"],
    })


def cmd_fixture_base_json(out, name, record_path, quick_path, sha, commit, made):
    """A fixture base's base.json: marked a fixture, with the tool's record of
    how the library was made (its shape by name) and the passphrase file
    new-work.sh carries over. The fields new-work.sh and pack.sh read are the
    same as a copy's."""
    record, quick = load(record_path), load(quick_path)
    dump(out, {
        "name": name,
        "fixture": True,
        "shape": (record.get("shape") or {}).get("name"),
        "source": None,
        "made_by": record,
        "passphrase": record.get("passphrase"),
        "passphrase_file": record.get("passphrase_file"),
        "sha256": sha,
        "taken_utc": made,
        "commit": commit,
        "tracks": quick["tracks"],
        "quick_check": quick["quick_check"],
    })


# ---- audio ---------------------------------------------------------------------


def pcm(sample):
    """One sample as 16-bit PCM, as the SDK's write_wav_16 scales it."""
    return int(max(-32768.0, min(32767.0, max(-1.0, min(1.0, sample)) * 32768.0)))


def click_pcm(bpm, seconds=SECONDS, rate=RATE):
    """A mono click track as 16-bit samples: a short decaying 60 Hz thump on
    every beat, silence between (the SDK's testing::click_track)."""
    total = round(seconds * rate)
    out = array("h", bytes(2 * total))
    thump = array("h", (pcm(0.9 * math.exp(-(i / rate) * 45.0) * math.sin(2 * math.pi * 60.0 * i / rate))
                        for i in range(int(0.08 * rate))))
    period = 60.0 / bpm
    beat = 0
    while True:
        start = round(beat * period * rate)
        if start >= total:
            break
        n = min(len(thump), total - start)
        out[start:start + n] = thump[:n]
        beat += 1
    return out


def keyed_click_pcm(bpm, pitch, minor, seconds=SECONDS, rate=RATE):
    """A click track over a sustained triad of the key (root, third, fifth,
    four harmonics each), so the analysis finds the key the tag names (the
    SDK's edit tests' click_a_minor_samples, for any key). The chord's
    frequencies are rounded to whole hertz, so one second of it repeats
    exactly and is computed once."""
    root = 220.0 * 2 ** ((pitch - 9) / 12)
    freqs = [round(root * 2 ** (step / 12)) for step in (0, 3 if minor else 4, 7)]
    partials = [(f * h, 1.0 / h) for f in freqs for h in range(1, 5)]
    gain = 0.3 / sum(w for _, w in partials)
    chord = [gain * sum(w * math.sin(2 * math.pi * f * i / rate) for f, w in partials) for i in range(rate)]
    clicks = click_pcm(bpm, seconds, rate)
    return array("h", (pcm(0.6 * c / 32768.0 + chord[i % rate]) for i, c in enumerate(clicks)))


def ordered(samples, big_endian):
    data = array("h", samples)
    if (sys.byteorder == "big") != big_endian:
        data.byteswap()
    return data.tobytes()


def write_wav(path, samples):
    with open(path, "xb") as f, wave.open(f, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(ordered(samples, False))


def synchsafe(n):
    return bytes([(n >> 21) & 0x7F, (n >> 14) & 0x7F, (n >> 7) & 0x7F, n & 0x7F])


def id3_tag(frames):
    """An ID3v2.4 tag of UTF-8 text frames."""
    body = b""
    for frame_id, text in frames:
        payload = b"\x03" + text.encode("utf-8")
        body += frame_id.encode("ascii") + synchsafe(len(payload)) + b"\x00\x00" + payload
    return b"ID3\x04\x00\x00" + synchsafe(len(body)) + body


def write_aiff_with_tag(path, samples, frames):
    """A 16-bit mono AIFF at 44.1 kHz with an `ID3 ` chunk."""
    comm = struct.pack(">hIh", 1, len(samples), 16) + bytes([0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0])
    ssnd = struct.pack(">II", 0, 0) + ordered(samples, True)
    tag = id3_tag(frames)
    body = b"AIFF"
    for cid, chunk in ((b"COMM", comm), (b"SSND", ssnd), (b"ID3 ", tag)):
        body += cid + struct.pack(">I", len(chunk)) + chunk + (b"\x00" if len(chunk) % 2 else b"")
    with open(path, "xb") as f:
        f.write(b"FORM" + struct.pack(">I", len(body)) + body)


def pick_key(keys):
    """The key track's tag and what it must end on (docs/library-edits.md,
    *Keys*). A key the library has in no notation, tagged in the other
    notation: one new row, named in the library's notation. When every key
    has a row: one key (held by a single row where there is one) tagged in
    the other notation, which must end on an existing row, none made. The audio sounds
    the same key, so the analysis agrees with the tag."""
    notation = keys["notation"]
    other = "classic" if notation == "camelot" else "camelot"
    missing = [k for k in keys["keys"] if not k["holding"]]
    if missing:
        k = missing[0]
        expect, new_row = k["name"], True
    else:
        k = next((k for k in keys["keys"] if k["rows"] == 1), keys["keys"][0])
        # The analysis agrees with the tag and has a row: the track ends on
        # the analysed key's row (the tag's, when one row holds the key).
        expect, new_row = k["analysed"]["name"], False
    return {"tag": k[other], "pitch": k["pitch"], "minor": k["minor"],
            "expect_name": expect, "new_row": new_row}


def cmd_gen_audio(audio, keys_path, prefix, manifest, *extras):
    key = pick_key(load(keys_path))
    nfc = unicodedata.normalize("NFC", "Café")
    nfd = unicodedata.normalize("NFD", "Café")
    steps = []

    def step(rel, bpm=None, *, row_only=False, expect=None, source=None):
        steps.append({
            "label": rel,
            "file": os.path.join(audio, rel),
            "relative": rel,
            "bpm": bpm,
            "row_only": row_only,
            "source": source,
            "expect": expect or {"status": "added"},
        })

    step("clicks/click 120 bpm.wav", 120.0)
    step("clicks/click 128.5 bpm.wav", 128.5)
    step(f"{nfc}/click 122 bpm.wav", 122.0)
    step(f"{nfd}/click 124 bpm.wav", 124.0, expect={"status": "added", "spelling": "unicode_form"})
    step("Case Folder/click 126 bpm.wav", 126.0)
    step("CASE FOLDER/click 127 bpm.wav", 127.0, expect={"status": "added", "spelling": "letter_case"})
    step("clicks/CLICK 120 bpm.wav", 120.0, expect={"status": "refused", "reason": "already_in_library", "same_as": 0})
    steps.append(dict(steps[0], label="clicks/click 120 bpm.wav (again)",
                      expect={"status": "refused", "reason": "already_in_library", "same_as": 0}))
    step("control/control 125 bpm.wav", 125.0, row_only=True, expect={"status": "added", "row_only": True})
    key_rel = f"keys/key {key['tag']} 123 bpm.aiff"
    step(key_rel, 123.0, expect={"status": "added", "key": key["expect_name"]})
    for extra in extras:
        step(f"extra/{os.path.basename(extra)}", source=extra)

    for s in steps:
        if s["label"].endswith("(again)"):
            continue
        os.makedirs(os.path.dirname(s["file"]), mode=0o700, exist_ok=True)
        if s["source"]:
            continue  # copied in by the script (cp, read only)
        if s["relative"] == key_rel:
            samples = keyed_click_pcm(s["bpm"], key["pitch"], key["minor"])
            write_aiff_with_tag(s["file"], samples, [("TKEY", key["tag"]), ("TIT2", "rbx key track")])
        else:
            write_wav(s["file"], click_pcm(s["bpm"]))
    dump(manifest, {"prefix": prefix, "audio": audio, "key": key, "steps": steps})


# ---- checking the adds --------------------------------------------------------------


def cmd_steps(manifest_path):
    for i, s in enumerate(load(manifest_path)["steps"]):
        print(f"{i}\t{s['file']}\t{1 if s['row_only'] else 0}")


def cmd_ids(results_path):
    for r in load_lines(results_path):
        if r["status"] == "added" and r.get("id"):
            print(r["id"])


def expected_stored(manifest, s):
    return manifest["prefix"].rstrip("/") + "/" + s["relative"]


def check_step(manifest, index, outcome, results):
    """Problems of one outcome against its step's expectation."""
    s = manifest["steps"][index]
    want = s["expect"]
    problems = []
    status = outcome.get("status")
    if status != want["status"]:
        detail = outcome.get("reason") or (outcome.get("error") or {}).get("message", "")
        return [f"expected {want['status']}, got {status} {detail}".rstrip()]
    if status == "refused":
        if outcome.get("reason") != want["reason"]:
            problems.append(f"expected reason {want['reason']}, got {outcome.get('reason')}")
        if "same_as" in want:
            first = next((r for r in results if r["step"] == want["same_as"]), None)
            if not first or first.get("id") not in outcome.get("ids", []):
                problems.append(f"the refusal does not name the first add's id ({outcome.get('ids')})")
        return problems
    stored = expected_stored(manifest, s)
    if outcome.get("stored_path") != stored:
        problems.append(f"stored path {outcome.get('stored_path')!r}, expected {stored!r}")
    if not outcome.get("path_rewritten"):
        problems.append("the stored path was not rewritten from the local path")
    note = outcome.get("spelling_note")
    kind = want.get("spelling")
    if kind is None and note:
        problems.append(f"unexpected spelling note: {note.get('message')}")
    if kind is not None:
        if not note or not any(f.get(kind) for f in note.get("folders", [])):
            problems.append(f"expected a spelling note ({kind}), got {note}")
    row_only = want.get("row_only", False)
    if bool(outcome.get("row_only")) != row_only:
        problems.append(f"row_only is {outcome.get('row_only')}, expected {row_only}")
    if row_only:
        if outcome.get("files"):
            problems.append("the row-only track has analysis files")
    elif s["bpm"] is not None:
        bpm = outcome.get("bpm")
        if bpm is None or abs(bpm - s["bpm"]) > 0.5:
            problems.append(f"BPM {bpm}, expected {s['bpm']}")
        if not outcome.get("beats"):
            problems.append("no beats in the grid")
        if len(outcome.get("files", [])) != 3:
            problems.append(f"{len(outcome.get('files', []))} analysis files written, expected 3")
    if "key" in want and outcome.get("key") != want["key"]:
        problems.append(f"key {outcome.get('key')!r}, expected {want['key']!r} ({outcome.get('key_note')})")
    return problems


def cmd_check_add(manifest_path, index, outcome_path, results_path):
    manifest = load(manifest_path)
    index = int(index)
    results = load_lines(results_path)
    printed = load(outcome_path)
    outcomes = printed.get("outcomes", [])
    if len(outcomes) != 1:
        outcome = {"status": "error", "error": {"message": printed.get("error", "no outcome")}}
    else:
        outcome = outcomes[0]
    problems = check_step(manifest, index, outcome, results)
    s = manifest["steps"][index]
    results.append({
        "step": index,
        "label": s["label"],
        "status": outcome.get("status"),
        "reason": outcome.get("reason"),
        "id": outcome.get("id"),
        "outcome": outcome,
        "problems": problems,
    })
    with open(results_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(results[-1], ensure_ascii=False) + "\n")
    verdict = "ok" if not problems else "MISMATCH: " + "; ".join(problems)
    print(f"{s['label']}: {outcome.get('status')}{' ' + outcome['reason'] if outcome.get('reason') else ''} ({verdict})")
    sys.exit(0 if not problems else 1)


def cmd_report(manifest_path, results_path, readback_path, keys_before, keys_after, out, summary, work, commit):
    manifest, results = load(manifest_path), load_lines(results_path)
    readback = load(readback_path) if os.path.getsize(readback_path) else {"tracks": []}
    before, after = load(keys_before), load(keys_after)
    problems = []
    for r in results:
        problems += [f"{r['label']}: {p}" for p in r["problems"]]
    if len(results) != len(manifest["steps"]):
        problems.append(f"{len(results)} of {len(manifest['steps'])} adds ran")
    by_id = {t["id"]: t for t in readback.get("tracks", [])}
    tracks = []
    for r in results:
        if r["status"] != "added":
            continue
        o = r["outcome"]
        t = by_id.get(r["id"], {})
        row = t.get("row") or {}
        analysis = t.get("analysis") or {}
        details = t.get("details") or {}
        if not t or "error" in t or "row_error" in t or "analysis_error" in t:
            problems.append(f"{r['label']}: read-back failed: {t.get('error') or t.get('row_error') or t.get('analysis_error')}")
        if row.get("folder_path") != o["stored_path"]:
            problems.append(f"{r['label']}: read back FolderPath {row.get('folder_path')!r}")
        if o["row_only"]:
            if row.get("analysis_data_path"):
                problems.append(f"{r['label']}: the row-only track has an analysis path")
        else:
            if row.get("analysed") != 105:
                problems.append(f"{r['label']}: Analysed {row.get('analysed')}, expected 105")
            if analysis.get("beats") != o.get("beats"):
                problems.append(f"{r['label']}: read back {analysis.get('beats')} beats, the add wrote {o.get('beats')}")
            name = os.path.basename(o["stored_path"])
            for f in analysis.get("files", []):
                if f.get("ppth") != f"?/{name}" or not f.get("present"):
                    problems.append(f"{r['label']}: {f.get('extension')} PPTH {f.get('ppth')!r}, present {f.get('present')}")
        tracks.append({
            "label": r["label"],
            "id": o["id"],
            "title": details.get("title"),
            "local_path": o["local_path"],
            "stored_path": o["stored_path"],
            "row_only": o["row_only"],
            "bpm": o.get("bpm"),
            "key": o.get("key"),
            "key_note": (o.get("key_note") or {}).get("message"),
            "spelling_note": (o.get("spelling_note") or {}).get("message"),
            "beats": o.get("beats"),
            "first_beat_ms": o.get("first_beat_ms"),
            "analysis_path": o.get("analysis_path"),
            "files": o.get("files"),
        })
    # The key rows: exactly the expected new rows, none touched.
    names_before = {r["id"]: r["name"] for r in before["rows"]}
    names_after = {r["id"]: r["name"] for r in after["rows"]}
    new_rows = sorted(names_after[i] for i in names_after if i not in names_before)
    gone = sorted(names_before[i] for i in names_before if i not in names_after)
    renamed = sorted(i for i in names_before if i in names_after and names_before[i] != names_after[i])
    key = manifest["key"]
    want = {key["expect_name"]} if key["new_row"] else set()
    if not before["rows"]:
        # An empty djmdKey table (a fixture base): the first analysed add
        # whose analysis found a key (by the tool's own key_note: anything
        # but not_detected) makes that key's row, named as the analysis names
        # it, and the track ends on it (docs/library-edits.md, *Keys*).
        first = next((r for r in results
                      if r["status"] == "added" and not r["outcome"].get("row_only")
                      and (r["outcome"].get("key_note") or {}).get("reason") != "not_detected"), None)
        if first is not None:
            found = first["outcome"].get("key")
            if found:
                want.add(found)
            else:
                problems.append(
                    f"{first['label']}: the analysis found a key in a library with no key rows, "
                    f"but the track has none ({first['outcome'].get('key_note')})")
    want_new = sorted(want)
    if new_rows != want_new:
        problems.append(f"djmdKey rows made: {new_rows}, expected {want_new}")
    if gone or renamed:
        problems.append(f"djmdKey rows removed {gone} or renamed {renamed}")
    report = {
        "work": work,
        "commit": commit,
        "library_prefix": manifest["prefix"],
        "key_track": key,
        "djmd_key_rows_made": new_rows,
        "tracks": tracks,
        "refusals": [{"label": r["label"], "reason": r["reason"]} for r in results if r["status"] == "refused"],
        "problems": problems,
        "ok": not problems,
    }
    dump(out, report)
    lines = [f"acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for t in tracks:
        what = "row only" if t["row_only"] else f"BPM {bpm(t)}, key {t['key']}, {t['beats']} beats, first beat {t['first_beat_ms']} ms"
        lines.append(f"  added {t['label']}: {t['stored_path']} ({what})")
    for r in report["refusals"]:
        lines.append(f"  refused as expected {r['label']}: {r['reason']}")
    lines.append(f"  djmdKey rows made: {new_rows or 'none'}")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- the outbox -------------------------------------------------------------------


def bpm(track):
    return "none" if track.get("bpm") is None else f"{track['bpm']:.2f}"


def audio_path_for(stored):
    """Where a stored path's file goes under outbox/audio: the path without
    its root (`/Volumes/T/a.wav` -> `Volumes/T/a.wav`, `C:/T/a.wav` -> `C/T/a.wav`)."""
    p = stored.replace("\\", "/")
    if len(p) > 1 and p[1] == ":":
        p = p[0] + p[2:]
    parts = [n for n in p.split("/") if n]
    if not parts or any(n in (".", "..") for n in parts):
        die(f"stored path {stored!r} cannot be laid out")
    return "/".join(parts)


def cmd_layout(report_path):
    for t in load(report_path)["tracks"]:
        print(f"{t['local_path']}\t{audio_path_for(t['stored_path'])}")


def doc_section(doc, heading):
    lines, inside = [], False
    with open(doc, encoding="utf-8") as f:
        for line in f:
            if line.startswith("## "):
                if inside:
                    break
                inside = line.strip() == heading
                continue
            if inside:
                lines.append(line.rstrip("\n"))
    text = "\n".join(lines).strip()
    if not text:
        die(f"no section '{heading}' in {doc}")
    return text


def cmd_checklist(report_path, base_path, doc, out):
    report, base = load(report_path), load(base_path)
    steps = doc_section(doc, "## The operator's check on the rekordbox machine")
    lines = [
        "rbx-sdk add-track acceptance: the check on the rekordbox machine",
        "",
        f"Working copy: {report['work']}",
        f"Commit: {report['commit']}",
        f"Base: {base['name']}, {base['tracks']} tracks (taken {base['taken_utc']})",
        f"Expected collection after the copy: {base['tracks']} + {len(report['tracks'])} added = {base['tracks'] + len(report['tracks'])} tracks",
        "",
        "Where each file goes (outbox path -> path on the rekordbox machine):",
        "  library/master.db and library/share/ -> the test account's rekordbox library folder",
    ]
    for t in report["tracks"]:
        lines.append(f"  audio/{audio_path_for(t['stored_path'])} -> {t['stored_path']}")
    lines += ["", "The added tracks:"]
    for t in report["tracks"]:
        lines.append(f"- {t['title']}")
        lines.append(f"    stored path: {t['stored_path']}")
        if t["row_only"]:
            lines.append("    row only (the control track: no analysis written)")
        else:
            lines.append(f"    BPM {bpm(t)}, key {t['key'] or 'none'}, {t['beats']} beats, first beat {t['first_beat_ms']} ms")
        if t.get("key_note"):
            lines.append(f"    key note: {t['key_note']}")
        if t.get("spelling_note"):
            lines.append(f"    spelling note: {t['spelling_note']}")
    k = report["key_track"]
    lines += [
        "",
        f"The key track is tagged {k['tag']!r} and must show the key {k['expect_name']!r}"
        + (" (a row the add made in the library's notation)." if k["new_row"] else " (an existing row)."),
        "",
        "The steps (docs/library-edits.md, The operator's check on the rekordbox machine):",
        "",
        steps,
        "",
    ]
    write_text(out, "\n".join(lines))


# ---- what came back ----------------------------------------------------------------

KEPT = ("BPM", "KeyID", "Analysed")


def cmd_returned_report(diff_path, report_path, out):
    """What rekordbox kept and changed. "kept" is said only of what was
    compared and found equal: a track the returned library lacks is
    "missing from the returned library", and a column only one side has is
    "not compared (columns differ)"."""
    diff, report = load(diff_path), load(report_path)
    tables = {t["name"]: t for t in diff["tables"]}
    content_gone = "djmdContent" in diff["tables_only_in_against"]
    content = tables.get("djmdContent", {})
    changed = {str(c["key"]): c["columns"] for c in content.get("rows_changed", [])}
    gone_ids = {str(r.get("ID")) for r in content.get("rows_removed", [])}
    uncompared = set(content.get("columns_added", [])) | set(content.get("columns_removed", []))
    analysis = {a["id"]: a for a in diff["analysis"]}
    added_ids = {t["id"] for t in report["tracks"]}
    lines = [
        f"returned library compared with {diff['against']}",
        f"identical: {'yes' if diff['identical'] else 'no'}",
        "",
        "The added tracks:",
    ]
    for t in report["tracks"]:
        lines.append(f"- {t['title']} ({'row only' if t['row_only'] else 'analysed'}), id {t['id']}")
        if content_gone or t["id"] in gone_ids:
            lines.append("    missing from the returned library")
            continue
        cols = changed.get(t["id"], {})
        kept = [c for c in KEPT if c not in cols and c not in uncompared]
        skipped = [c for c in KEPT if c in uncompared]
        lines.append(f"    kept: {', '.join(kept) or 'none'}")
        if skipped:
            lines.append(f"    not compared (columns differ): {', '.join(skipped)}")
        for c, v in sorted(cols.items()):
            lines.append(f"    changed {c}: {v['against']!r} -> {v['db']!r}")
        a = analysis.get(t["id"])
        if a:
            ours, theirs = a.get("against") or {}, a.get("db") or {}
            grid = ("beats", "first_beat_ms", "grid_bpm_x100")
            if not theirs or "error" in theirs:
                lines.append("    grid (PQTZ): not in the returned share")
            elif not ours or "error" in ours:
                lines.append("    grid (PQTZ): not compared (none in the working copy)")
            elif all(ours.get(g) == theirs.get(g) for g in grid):
                lines.append("    grid (PQTZ): kept")
            else:
                lines.append("    grid (PQTZ): changed: " + ", ".join(
                    f"{g} {ours.get(g)} -> {theirs.get(g)}" for g in grid))
            for f in a["files"]:
                if f["against"] is None and f["db"] is None:
                    continue
                state = ("same" if f["same"] else
                         "added by rekordbox" if f["against"] is None else
                         "missing from the returned share" if f["db"] is None else "rewritten")
                lines.append(f"    .{f['extension']}: {state}")
        elif not t["row_only"]:
            lines.append("    analysis files: none in either share")
    keys = tables.get("djmdKey")
    lines += ["", "djmdKey:"]
    if "djmdKey" in diff["tables_only_in_against"]:
        lines.append("  missing from the returned library")
    elif not keys:
        lines.append("  no difference (the add's key row, if any, is kept; rekordbox added none)")
    else:
        if keys["columns_added"] or keys["columns_removed"]:
            lines.append(f"  not compared (columns differ): {', '.join(keys['columns_added'] + keys['columns_removed'])}")
        for r in keys["rows_added"]:
            lines.append(f"  added by rekordbox: {r.get('ScaleName')!r} (id {r.get('ID')})")
        for r in keys["rows_removed"]:
            lines.append(f"  removed: {r.get('ScaleName')!r} (id {r.get('ID')})")
        for r in keys["rows_changed"]:
            lines.append(f"  changed id {r['key']}: {r['columns']}")
    lines += ["", "Everything else, table by table:"]
    other = False
    for name, t in sorted(tables.items()):
        if name == "djmdKey":
            continue
        rows_changed = [c for c in t["rows_changed"] if not (name == "djmdContent" and str(c["key"]) in added_ids)]
        if not (t["rows_added"] or t["rows_removed"] or rows_changed or t["columns_added"] or t["columns_removed"]):
            continue
        other = True
        lines.append(f"  {name}: {len(t['rows_added'])} added, {len(t['rows_removed'])} removed, {len(rows_changed)} changed"
                     + (f", columns added {t['columns_added']}" if t["columns_added"] else "")
                     + (f", columns removed {t['columns_removed']}" if t["columns_removed"] else ""))
        for c in rows_changed[:5]:
            lines.append(f"    changed {c['key']}: {', '.join(sorted(c['columns']))}")
    for name in diff["tables_only_in_db"]:
        other = True
        lines.append(f"  {name}: only in the returned library")
    for name in diff["tables_only_in_against"]:
        other = True
        lines.append(f"  {name}: only in the working copy")
    if not other:
        lines.append("  no difference")
    text = "\n".join(lines) + "\n"
    write_text(out, text)
    sys.stdout.write(text)


# ---- edits (edit.sh) ------------------------------------------------------------

# The lookup table a reference field's new name goes into.
REFERENCE_TABLES = {
    "artist": "djmdArtist", "original_artist": "djmdArtist", "composer": "djmdArtist",
    "remixer": "djmdArtist", "album": "djmdAlbum", "genre": "djmdGenre", "label": "djmdLabel",
}
LOOKUP_TABLES = sorted(set(REFERENCE_TABLES.values()))
# What an edit may change besides the field's column (docs/library-edits.md,
# What an edit may change): the row's update number and time, the counter.
ROW_BOOKKEEPING = ("rb_local_usn", "updated_at")
COUNTER = ("agentRegistry", "localUpdateCount", ("int_1", "updated_at"))
# The analysis lock: bit 7 of Analysed. Its row is written also when the
# lock stays as it was (docs/library-edits.md, Editing a field).
LOCK_FIELD = "analysis_lock"
LOCK_BIT = 0x80
# A row taken out: it stays, flagged.
TOMBSTONE = {"rb_local_deleted", "rb_local_usn", "updated_at"}


def counter_problems(tables):
    """The update counter moved, and only it, in its table."""
    counter = tables.get(COUNTER[0])
    if counter is None:
        return ["the update counter did not move"]
    changed = counter.get("rows_changed", [])
    if counter.get("rows_added") or counter.get("rows_removed") or [c["key"] for c in changed] != [COUNTER[1]]:
        return [f"agentRegistry: more than its {COUNTER[1]} row changed"]
    if set(changed[0]["columns"]) - set(COUNTER[2]):
        return [f"agentRegistry: {sorted(changed[0]['columns'])} changed"]
    return []


def artwork_tree_problems(diff):
    """The diff's artwork tree (`share/PIONEER/Artwork` on both sides): the
    same, as every write but an artwork set leaves it."""
    art = diff.get("artwork") or {}
    if art.get("error"):
        return [f"the artwork tree could not be compared: {art['error']}"]
    moved = sorted(e.get("path") for part in ("added", "removed", "changed") for e in art.get(part) or [])
    return [f"the artwork files changed: {moved}"] if moved else []


def shape_problems(diff, allowed, what, artwork=False):
    """What every write's diff must hold: the same tables with the same
    columns, the analysis files as they were, no table but `allowed`, and
    (unless `artwork`: an artwork set's new files are checked by its
    caller) the artwork tree as it was."""
    problems = [] if artwork else artwork_tree_problems(diff)
    for side in ("tables_only_in_db", "tables_only_in_against"):
        if diff.get(side):
            problems.append(f"{side}: {diff[side]}")
    for a in diff.get("analysis", []):
        if a["path"]["db"] != a["path"]["against"] or not all(f["same"] for f in a["files"]):
            problems.append(f"the analysis files of track {a['id']} changed")
    for t in diff["tables"]:
        if t["columns_added"] or t["columns_removed"]:
            problems.append(f"{t['name']}: columns added {t['columns_added']}, removed {t['columns_removed']}")
        if t["name"] not in allowed:
            problems.append(f"{t['name']} changed: {what} may not change it")
    return problems


def tombstoned(c):
    """Whether a changed row is one taken out: only the flag, 0 to 1, and
    the bookkeeping moved."""
    flag = c["columns"].get("rb_local_deleted") or {}
    return set(c["columns"]) == TOMBSTONE and flag.get("db") == "1" and flag.get("against") == "0"


def sha_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def cmd_audio_sums(audio, out):
    sums = {}
    for top, dirs, files in os.walk(audio):
        dirs.sort()
        for name in sorted(files):
            path = os.path.join(top, name)
            sums[os.path.relpath(path, audio)] = sha_file(path)
    dump(out, sums)


def aiff_audio_digest(data):
    """The SHA-256 of an AIFF's chunks but its ID3 tag (`ID3 `, `id3 `), in
    order: what a key tag write must leave as it was. None when the bytes are
    not an AIFF."""
    if len(data) < 12 or data[:4] != b"FORM" or data[8:12] not in (b"AIFF", b"AIFC"):
        return None
    h = hashlib.sha256(data[8:12])
    at = 12
    while at + 8 <= len(data):
        cid = data[at:at + 4]
        size = struct.unpack(">I", data[at + 4:at + 8])[0]
        body = data[at + 8:at + 8 + size]
        if cid not in (b"ID3 ", b"id3 "):
            h.update(cid + struct.pack(">I", size) + body)
        at += 8 + size + (size & 1)
    return h.hexdigest()


def cmd_audio_facts(path, out):
    with open(path, "rb") as f:
        data = f.read()
    dump(out, {"sha256": hashlib.sha256(data).hexdigest(), "audio_digest": aiff_audio_digest(data)})


def one_line(value):
    if "\n" in value or "\r" in value:
        die(f"an edit value holds a line break: {value!r}")
    return value


def cmd_edit_plan(report_path, keys_path, my_tags_path, base_json_path, audio, out):
    """The edit acceptance set (docs/library-edits.md, edit.sh), from add.sh's
    report, the library's keys and My Tag catalog now, and a fixture base's
    record (its first track; `-` for a copy base, whose tracks are not listed
    anywhere). Every value is chosen so its outcome is known in advance."""
    report, keys = load(report_path), load(keys_path)
    categories = load_opt(my_tags_path).get("categories") or []
    if not report.get("ok"):
        die("the add acceptance did not pass (reports/accept-report.json): run edit.sh after a passing add.sh")
    tracks = report.get("tracks", [])
    added = [t for t in tracks if not t.get("row_only")]
    wav = next((t for t in added if t["stored_path"].lower().endswith(".wav")), None)
    aiff = next((t for t in added if "/keys/" in t["stored_path"]), None)
    row_only = next((t for t in tracks if t.get("row_only")), None)
    if not (wav and aiff and row_only):
        die("the add report lacks an analysed WAV, the key track or the row-only control track")
    base_ids = []
    if base_json_path != "-":
        made = load(base_json_path).get("made_by") or {}
        base_ids = [str(i) for i in made.get("track_ids", [])]
    rows = [r["name"] for r in keys.get("rows", [])]
    if not rows:
        die("the library has no djmdKey row after add.sh: the key track makes one")

    def other_than(name):
        return next((r for r in rows if r != name), None)

    wav_key = other_than(wav.get("key"))
    lacking = next((k["classic"] for k in keys.get("keys", []) if not k.get("rows")), "rbx-edit no such key")
    known = {t["id"] for t in tracks} | set(base_ids)
    unknown = next(str(n) for n in range(999_999_999, 0, -1) if str(n) not in known)

    def every_field(key):
        sets = [
            ("title", "rbx-edit title"), ("artist", "rbx-edit Artist"), ("album", "rbx-edit Album"),
            ("genre", "rbx-edit Genre"), ("label", "rbx-edit Label"),
            ("original_artist", "rbx-edit Original Artist"), ("composer", "rbx-edit Composer"),
            ("remixer", "rbx-edit Remixer"), ("lyricist", "rbx-edit Lyricist"), ("year", "2024"),
            ("track_number", "7"), ("disc_number", "2"), ("play_count", "12"), ("key", key),
            ("rating", "4"), ("color", "3"), ("comment", "rbx-edit comment"),
        ]
        return [edit(f, v, changed=True) for f, v in sets if v is not None]

    def edit(field, value, changed=None, stored_after=..., status="edited", reason=None):
        expect = {"status": status}
        if reason:
            expect["reason"] = reason
        if changed is not None:
            expect["changed"] = changed
        if stored_after is not ...:
            expect["stored_after"] = stored_after
        return {"field": field, "value": one_line(value), "expect": expect}

    def refused(field, value, reason="invalid_value"):
        return edit(field, value, status="refused", reason=reason)

    steps = [
        {"name": "in-use", "kind": "in_use", "id": wav["id"],
         "about": "an empty master.db-journal beside the copy: the library is in use",
         "sets": [refused("genre", "rbx-edit in use", "not_at_rest")]},
        {"name": "every-field-added", "kind": "edit", "id": wav["id"],
         "about": "every field set on an added track, four new artist names and one each of album, genre, label",
         "sets": every_field(wav_key),
         "new_rows": {"djmdArtist": 4, "djmdAlbum": 1, "djmdGenre": 1, "djmdLabel": 1}},
    ]
    if base_ids:
        steps.append({"name": "every-field-base", "kind": "edit", "id": base_ids[0],
                      "about": "every field set on a base track, with names the library has now: no new row",
                      "sets": every_field(rows[0])})
    same = [edit("title", "rbx-edit title", changed=False), edit("genre", "rbx-edit Genre", changed=False),
            edit("year", "2024", changed=False), edit("rating", "4", changed=False),
            edit("color", "3", changed=False)]
    if wav_key is not None:
        same.append(edit("key", wav_key, changed=False))
    steps += [
        {"name": "same-value", "kind": "edit", "id": wav["id"],
         "about": "the same values again: nothing written",
         "sets": same, "identical": True},
        {"name": "empty-values", "kind": "edit", "id": wav["id"],
         "about": "each empty value upstream defines: a reference to \"\", a number to 0, no key, No Color",
         "sets": [edit("artist", "", changed=True, stored_after=""),
                  edit("year", "", changed=True, stored_after=0),
                  edit("key", "", changed=True, stored_after=None),
                  edit("color", "", changed=True, stored_after="0")]},
        {"name": "new-artist", "kind": "edit", "id": row_only["id"],
         "about": "a new artist name on the row-only track: one djmdArtist row more",
         "sets": [edit("artist", "rbx-edit New Artist", changed=True)],
         "new_rows": {"djmdArtist": 1}},
        {"name": "refusals", "kind": "edit", "id": wav["id"],
         "about": "values upstream or the SDK refuse: nothing written",
         "sets": [refused("year", "abc"), refused("year", "10000"), refused("rating", "6"),
                  refused("color", "9"), refused("key", lacking)],
         "identical": True},
        {"name": "unknown-id", "kind": "edit", "id": unknown,
         "about": "an id no live track has: nothing written",
         "sets": [refused("year", "2000", "not_found")], "identical": True},
    ]
    aiff_key = other_than(aiff.get("key"))
    key_sets = ([edit("key", aiff_key, changed=True)] if aiff_key is not None
                else [edit("key", "", changed=True, stored_after=None), edit("key", aiff["key"], changed=True)])
    steps += [
        {"name": "key-tag", "kind": "key_tag", "id": aiff["id"],
         "about": "a key edit to another row, then the edited name written into the AIFF's tag and read back",
         "sets": key_sets, "tag": {"status": "written", "file": aiff["local_path"]}},
        {"name": "key-tag-wav", "kind": "key_tag", "id": wav["id"],
         "about": "a key edit on a WAV track: its file is passed over (unsupported), unchanged",
         "sets": [edit("key", rows[0], changed=True)], "tag": {"status": "unsupported", "file": wav["local_path"]}},
        # The analysis lock: one bit of Analysed, and the row written also
        # when the lock stays (upstream writes it either way).
        {"name": "lock", "kind": "edit", "id": wav["id"],
         "about": "the analysis lock set: bit 7 of Analysed, its other bits kept",
         "sets": [edit("analysis_lock", "1", changed=True)]},
        {"name": "lock-again", "kind": "edit", "id": wav["id"],
         "about": "the lock set again: unchanged, and the row written all the same",
         "sets": [edit("analysis_lock", "1", changed=False)]},
        {"name": "unlock", "kind": "edit", "id": wav["id"],
         "about": "the lock cleared with the empty value",
         "sets": [edit("analysis_lock", "", changed=True)]},
        {"name": "lock-refusals", "kind": "edit", "id": wav["id"],
         "about": "values that name no lock state: nothing written",
         "sets": [refused("analysis_lock", "2"), refused("analysis_lock", "yes")], "identical": True},
    ]
    # My Tags, by the ids the catalog gives. The set needs two tags; a
    # library with fewer gets the refusal of an unknown tag only.
    tag_ids = [t["id"] for c in categories for t in c.get("tags", [])]
    taken = set(tag_ids) | {c["id"] for c in categories}
    unknown_tag = next(str(n) for n in range(999_999_999, 0, -1) if str(n) not in taken)

    def tags(name, op, ids, about, track=None, after=None, changed=None, reason=None):
        expect = {"status": "refused", "reason": reason} if reason else \
            {"status": "edited", "changed": changed, "after": after}
        return {"name": name, "kind": "my_tags", "id": track or wav["id"], "about": about, "op": op,
                "tags": [one_line(t) for t in ids], "sets": [], "expect": expect,
                "identical": bool(reason) or not changed}

    if len(tag_ids) >= 2:
        one, two = tag_ids[:2]
        steps += [
            tags("my-tags-add", "add", [one], "a tag put on a track that has none", after=[one], changed=True),
            tags("my-tags-add-again", "add", [one], "the same tag again: nothing written", after=[one], changed=False),
            tags("my-tags-replace", "replace", [two], "the track's tags replaced: the first off, the second on",
                 after=[two], changed=True),
            tags("my-tags-add-both", "add", [one, two], "both added: the first on again, the second passed over",
                 after=[one, two], changed=True),
            tags("my-tags-remove", "remove", [two], "one tag taken off", after=[one], changed=True),
            tags("my-tags-clear", "replace", [], "a replace with no tags: the track has none", after=[], changed=True),
            tags("my-tags-clear-again", "replace", [], "the same again: nothing written", after=[], changed=False),
        ]
        if base_ids:
            steps.append(tags("my-tags-base", "replace", [one, two], "both tags put on a base track",
                              track=base_ids[0], after=[one, two], changed=True))
        steps.append(tags("my-tags-unknown-track", "add", [one], "an id no live track has: nothing written",
                          track=unknown, reason="not_found"))
    steps.append(tags("my-tags-unknown-tag", "add", [unknown_tag], "a tag the catalog lacks: nothing written",
                      reason="invalid_value"))
    if categories:
        steps.append(tags("my-tags-category", "replace", [categories[0]["id"]],
                          "a category's id is no tag: nothing written", reason="invalid_value"))
    for i, step in enumerate(steps):
        step["index"] = i
        step.setdefault("new_rows", {})
        step.setdefault("identical", False)
    dump(out, {
        "library_prefix": report["library_prefix"],
        "audio": audio,
        # edit.sh reads it back first: it must be no track of this library.
        "unknown_id": unknown,
        "tracks": {"wav": wav, "aiff": aiff, "row_only": row_only, "base": base_ids[:1]},
        "key_rows": rows,
        "my_tags": tag_ids,
        "steps": steps,
    })


def cmd_edit_steps(plan_path):
    for s in load(plan_path)["steps"]:
        print(f"{s['index']}\t{s['name']}\t{s['kind']}\t{s['id']}")


def cmd_edit_args(plan_path, index):
    step = load(plan_path)["steps"][int(index)]
    if step["kind"] == "my_tags":
        print("\n".join([step["op"], *step["tags"]]))
        return
    for e in step["sets"]:
        print(f"{e['field']}={e['value']}")


def outcomes_of(path):
    """The outcomes a step's call printed: `edit` prints a list, `my-tags`
    one."""
    printed = load(path) if os.path.exists(path) and os.path.getsize(path) else {}
    if isinstance(printed.get("outcome"), dict):
        return [printed["outcome"]], printed
    return printed.get("outcomes") or [], printed


def cmd_key_tag(plan_path, index, outcome_path):
    """Where the step's key tag goes and the name, as rb writes it: the last
    key outcome's local path and its value as edited, trimmed; only for an
    edit that changed the track."""
    outcomes, _ = outcomes_of(outcome_path)
    last = next((o for o in reversed(outcomes) if o.get("field") == "key"), None)
    if not last or last.get("status") != "edited" or not last.get("changed"):
        die(f"step {index}: no key edit that changed the track, so no key tag is written")
    print(f"{last['local_path']}\t{last['value'].strip()}")


def text_of(value):
    """A stored value as the diff gives it: SQLite's text of it."""
    return None if value is None else str(value)


def check_outcomes(step, outcomes, printed):
    problems = []
    if len(outcomes) != len(step["sets"]):
        problems.append(f"{len(outcomes)} outcomes for {len(step['sets'])} edits ({printed.get('error', '')})".rstrip(" ()"))
    for e, o in zip(step["sets"], outcomes):
        want, label = e["expect"], f"{e['field']}={e['value']!r}"
        if o.get("status") != want["status"]:
            detail = o.get("reason") or (o.get("error") or {}).get("message", "")
            problems.append(f"{label}: expected {want['status']}, got {o.get('status')} {detail}".rstrip())
            continue
        if o.get("field") != e["field"] or o.get("value") != e["value"] or o.get("id") != step["id"]:
            problems.append(f"{label}: the outcome names {o.get('id')} {o.get('field')}={o.get('value')!r}")
        if "reason" in want and o.get("reason") != want["reason"]:
            problems.append(f"{label}: expected reason {want['reason']}, got {o.get('reason')}")
        if "changed" in want and o.get("changed") != want["changed"]:
            problems.append(f"{label}: changed is {o.get('changed')}, expected {want['changed']}")
        if "stored_after" in want and o.get("stored_after") != want["stored_after"]:
            problems.append(f"{label}: stored {o.get('stored_after')!r}, expected {want['stored_after']!r}")
        if o.get("status") == "edited" and not o.get("changed"):
            if o.get("stored_before") != o.get("stored_after"):
                problems.append(f"{label}: unchanged, but stored {o.get('stored_before')!r} -> {o.get('stored_after')!r}")
        if o.get("status") == "edited" and e["field"] == LOCK_FIELD:
            problems += [f"{label}: {p}" for p in lock_problems(e["value"], o)]
    return problems


def lock_problems(value, o):
    """An analysis-lock edit: bit 7 of Analysed as asked, every other bit as
    it was, and before and after as the lock reads (1 or 0)."""
    want = 1 if value.strip() == "1" else 0
    before, after = o.get("stored_before"), o.get("stored_after")
    if not isinstance(before, int) or not isinstance(after, int):
        return [f"Analysed is stored as {before!r} -> {after!r}, not as numbers"]
    problems = []
    if (after & LOCK_BIT != 0) != bool(want):
        problems.append(f"Analysed {after} does not have the lock bit {'set' if want else 'clear'}")
    if after & ~LOCK_BIT != before & ~LOCK_BIT:
        problems.append(f"Analysed {before} -> {after}: a bit other than the lock moved")
    if o.get("after") != want or o.get("before") != (1 if before & LOCK_BIT else 0):
        problems.append(f"before {o.get('before')!r} and after {o.get('after')!r} do not read as the lock")
    return problems


def check_diff(step, edited, diff):
    """The diff against the step's snapshot shows only what an edit may
    change, and everything the edits say they changed."""
    problems = []
    if "tables" not in diff:
        return [f"no diff ({diff.get('error', 'the tool printed no tables')})"]
    if step["identical"] or not any(o.get("changed") or o.get("field") == LOCK_FIELD for o in edited):
        if not diff.get("identical"):
            names = [t["name"] for t in diff["tables"]] or ["the analysis files"]
            problems.append(f"the library changed, but nothing was to be written: {', '.join(names)}")
        return problems
    problems += artwork_tree_problems(diff)
    for side in ("tables_only_in_db", "tables_only_in_against"):
        if diff.get(side):
            problems.append(f"{side}: {diff[side]}")
    for a in diff.get("analysis", []):
        if a["path"]["db"] != a["path"]["against"] or not all(f["same"] for f in a["files"]):
            problems.append(f"the analysis files of track {a['id']} changed")
    tables = {t["name"]: t for t in diff["tables"]}
    for name, t in tables.items():
        if t["columns_added"] or t["columns_removed"]:
            problems.append(f"{name}: columns added {t['columns_added']}, removed {t['columns_removed']}")
        if name not in ("djmdContent", COUNTER[0], *LOOKUP_TABLES):
            problems.append(f"{name} changed: an edit may not change it")
    # The track's row: the edited columns and the bookkeeping, nothing else.
    first, last = {}, {}
    for o in edited:
        first.setdefault(o["column"], o)
        last[o["column"]] = o
    content = tables.get("djmdContent", {})
    if content.get("rows_added") or content.get("rows_removed"):
        problems.append("djmdContent: rows added or removed")
    rows = {str(c["key"]): c["columns"] for c in content.get("rows_changed", [])}
    for key in rows:
        if key != step["id"]:
            problems.append(f"djmdContent: row {key} changed, not the edited track")
    columns = rows.get(step["id"], {})
    allowed = set(first) | set(ROW_BOOKKEEPING)
    for c in sorted(set(columns) - allowed):
        problems.append(f"djmdContent {step['id']}: {c} changed, which the step did not edit")
    for c in ROW_BOOKKEEPING:
        if c not in columns:
            problems.append(f"djmdContent {step['id']}: {c} did not move")
    for c, o in last.items():
        before, after = text_of(first[c].get("stored_before")), text_of(o.get("stored_after"))
        got = columns.get(c)
        if before == after:
            if got is not None:
                problems.append(f"djmdContent {step['id']}: {c} changed, but the edits leave it as it was")
        elif got is None or got["db"] != after or got["against"] != before:
            problems.append(f"djmdContent {step['id']}: {c} is {got}, expected {before!r} -> {after!r}")
    counter = tables.get(COUNTER[0])
    if counter is None:
        problems.append("the update counter did not move")
    else:
        changed = counter.get("rows_changed", [])
        if counter.get("rows_added") or counter.get("rows_removed") or [c["key"] for c in changed] != [COUNTER[1]]:
            problems.append(f"agentRegistry: more than its {COUNTER[1]} row changed")
        elif set(changed[0]["columns"]) - set(COUNTER[2]):
            problems.append(f"agentRegistry: {sorted(changed[0]['columns'])} changed")
    # Lookup rows: exactly the new names the step expects, each one an edit's.
    for name in LOOKUP_TABLES:
        t = tables.get(name, {})
        if t.get("rows_changed") or t.get("rows_removed"):
            problems.append(f"{name}: rows changed or removed")
        made = t.get("rows_added", [])
        want = step["new_rows"].get(name, 0)
        if len(made) != want:
            problems.append(f"{name}: {len(made)} rows made, expected {want}")
        named = {(text_of(o.get("stored_after")), o["value"].strip()) for o in edited
                 if REFERENCE_TABLES.get(o["field"]) == name}
        for r in made:
            if (r.get("ID"), r.get("Name")) not in named:
                problems.append(f"{name}: a row no edit names: {r.get('ID')} {r.get('Name')!r}")
    return problems


def check_readback(step, edited, readback):
    if all(e["expect"].get("reason") == "not_found" for e in step["sets"]):
        return []  # no such track to read back
    tracks = readback.get("tracks") or []
    t = tracks[0] if tracks else {}
    details = t.get("details")
    if details is None:
        return [f"read-back failed: {t.get('error') or readback.get('error') or 'no track'}"]
    last = {}
    for o in edited:
        last[o["field"]] = o
    def read(field):
        if field == LOCK_FIELD:  # the reads give the lock as a flag
            return int(bool((details.get("analysis") or {}).get("locked")))
        return details.get(field)

    return [f"read back {f}={read(f)!r}, the edit says {o.get('after')!r}"
            for f, o in last.items() if read(f) != o.get("after")]


# ---- My Tags (edit.sh's My Tag steps) ---------------------------------------------

def tag_ids(refs):
    return [r.get("id") for r in refs or []]


def check_my_tags(step, outcomes, printed, diff, readback):
    """One `my-tags` call: its outcome, the diff against the step's snapshot
    (only what a My Tag edit may change: the track's djmdSongMyTag rows, new
    or taken out, and the counter) and the read-back of the track's tags."""
    want, label = step["expect"], f"my_tags {step['op']} {step['tags']}"
    if len(outcomes) != 1:
        return [f"{label}: no outcome ({printed.get('error', 'the tool printed none')})"]
    o = outcomes[0]
    problems = []
    if o.get("status") != want["status"]:
        detail = o.get("reason") or (o.get("error") or {}).get("message", "")
        return [f"{label}: expected {want['status']}, got {o.get('status')} {detail}".rstrip()]
    if (o.get("id"), o.get("field"), o.get("op"), o.get("tags")) != (step["id"], "my_tags", step["op"], step["tags"]):
        problems.append(f"{label}: the outcome names {o.get('id')} {o.get('field')} {o.get('op')} {o.get('tags')}")
    if "tables" not in diff:
        return problems + [f"no diff ({diff.get('error', 'the tool printed no tables')})"]
    if want["status"] == "refused":
        if o.get("reason") != want["reason"]:
            problems.append(f"{label}: expected reason {want['reason']}, got {o.get('reason')}")
        if not diff.get("identical"):
            problems.append("the library changed, but the edit was refused")
        return problems
    before, after = tag_ids(o.get("before")), tag_ids(o.get("after"))
    if o.get("changed") != want["changed"]:
        problems.append(f"{label}: changed is {o.get('changed')}, expected {want['changed']}")
    if sorted(after) != sorted(want["after"]):
        problems.append(f"{label}: the track's tags are {after}, expected {want['after']}")
    if o.get("changed") != (sorted(before) != sorted(after)):
        problems.append(f"{label}: changed is {o.get('changed')}, but the tags went {before} -> {after}")
    on, off = set(after) - set(before), set(before) - set(after)
    if not o.get("changed"):
        if o.get("rows") != 0 or not diff.get("identical"):
            names = [t["name"] for t in diff["tables"]] or ["the analysis files"]
            problems.append(f"unchanged, but rows is {o.get('rows')} and the library changed: {', '.join(names)}")
    else:
        problems += shape_problems(diff, ("djmdSongMyTag", COUNTER[0]), "a My Tag edit")
        tables = {t["name"]: t for t in diff["tables"]}
        problems += counter_problems(tables)
        rows = tables.get("djmdSongMyTag", {})
        if rows.get("rows_removed"):
            problems.append("djmdSongMyTag: rows removed (a tag taken off is tombstoned)")
        made, gone = rows.get("rows_added", []), rows.get("rows_changed", [])
        for r in made:
            if r.get("ContentID") != step["id"] or r.get("rb_local_deleted") != "0":
                problems.append(f"djmdSongMyTag {r.get('ID')}: a new row that is not a live tag of track {step['id']}")
        for c in gone:
            if (c.get("row") or {}).get("ContentID") != step["id"] or not tombstoned(c):
                problems.append(f"djmdSongMyTag {c['key']}: {sorted(c['columns'])} changed, not a tag of track {step['id']} taken off")
        if sorted(r.get("MyTagID") for r in made) != sorted(on):
            problems.append(f"djmdSongMyTag: rows made for {sorted(r.get('MyTagID') for r in made)}, the tags put on are {sorted(on)}")
        if sorted((c.get("row") or {}).get("MyTagID") for c in gone) != sorted(off):
            problems.append(f"djmdSongMyTag: rows taken out for {sorted((c.get('row') or {}).get('MyTagID') for c in gone)}, the tags taken off are {sorted(off)}")
        if o.get("rows") != len(made) + len(gone):
            problems.append(f"rows {o.get('rows')}, expected {len(made)} made + {len(gone)} taken out")
    tracks = readback.get("tracks") or []
    details = (tracks[0] if tracks else {}).get("details")
    if details is None:
        problems.append("read-back failed: no track")
    elif tag_ids(details.get("my_tags")) != after:
        problems.append(f"read back my_tags {tag_ids(details.get('my_tags'))}, the edit says {after}")
    return problems


def check_key_tag(step, reports, i, edited):
    want = step["tag"]
    problems = []
    write, read, before, after = (load_opt(os.path.join(reports, f"edit-{i}-{n}.json"))
                                  for n in ("write-key", "read-key", "audio-before", "audio-after"))
    if not (before and after):
        return ["no key tag write was tried"], {"write": write, "read": read}
    last_key = next((o for o in reversed(edited) if o["field"] == "key"), {})
    name = (last_key.get("value") or "").strip()
    if last_key.get("local_path") != want["file"]:
        problems.append(f"the key edit's local path is {last_key.get('local_path')!r}, the file is {want['file']!r}")
    if write.get("status") != want["status"]:
        problems.append(f"write-key: {write.get('status')} ({write.get('message') or (write.get('error') or {}).get('message')}), expected {want['status']}")
    if want["status"] == "written":
        if write.get("key") != name:
            problems.append(f"write-key wrote {write.get('key')!r}, the edit's name is {name!r}")
        if read.get("key") != name:
            problems.append(f"read-key gives {read.get('key')!r}, expected {name!r}")
        if before.get("sha256") == after.get("sha256"):
            problems.append("the file's bytes did not change")
        if before.get("audio_digest") is None or before.get("audio_digest") != after.get("audio_digest"):
            problems.append("the AIFF's audio data (its chunks but the ID3 tag) changed")
    elif before != after:
        problems.append(f"the {want['status']} file changed")
    return problems, {"write": write, "read": read}


def check_share(reports, prefix):
    """The share folder's files, by SHA-256, before and after a step: an edit
    or a delete writes none of them."""
    before, after = (load_opt(os.path.join(reports, f"{prefix}-share-{n}.json")) for n in ("before", "after"))
    if not os.path.exists(os.path.join(reports, f"{prefix}-share-before.json")) \
            or not os.path.exists(os.path.join(reports, f"{prefix}-share-after.json")):
        return ["no SHA-256 of the share folder before and after the step"]
    if before != after:
        changed = sorted(k for k in set(before) | set(after) if before.get(k) != after.get(k))
        return [f"the share folder changed (it must stay byte for byte): {changed}"]
    return []


def cmd_check_edit(plan_path, index, reports, results_path):
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i]
    outcomes, printed = outcomes_of(os.path.join(reports, f"edit-{i}.json"))
    edited = [o for o in outcomes if o.get("status") == "edited"]
    quick = load_opt(os.path.join(reports, f"edit-{i}-quick.json"))
    diff = load_opt(os.path.join(reports, f"edit-{i}-diff.json"))
    readback = load_opt(os.path.join(reports, f"edit-{i}-readback.json"))
    if step["kind"] == "my_tags":
        problems = check_my_tags(step, outcomes, printed, diff, readback)
    else:
        problems = check_outcomes(step, outcomes, printed)
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    problems += check_share(reports, f"edit-{i}")
    if step["kind"] != "my_tags":
        problems += check_diff(step, edited, diff)
        problems += check_readback(step, edited, readback)
    tag = None
    if step["kind"] == "key_tag":
        more, tag = check_key_tag(step, reports, i, edited)
        problems += more
    entry = {
        "step": i, "name": step["name"], "about": step["about"], "id": step["id"],
        "outcomes": [{k: o.get(k) for k in ("status", "field", "value", "op", "tags", "changed", "before", "after",
                                            "stored_before", "stored_after", "reason", "message")}
                     for o in outcomes],
        "key_tag": tag,
        "quick_check": quick.get("quick_check"),
        "problems": problems,
    }
    with open(results_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    verdict = "ok" if not problems else "MISMATCH: " + "; ".join(problems)
    print(f"{step['name']} ({len(outcomes)} of {len(step['sets']) or 1}): {verdict}")
    sys.exit(0 if not problems else 1)


def cmd_edit_report(plan_path, results_path, sums_before, sums_after, out, summary, work, commit):
    plan, results = load(plan_path), load_lines(results_path)
    before, after = load(sums_before), load(sums_after)
    problems = []
    for r in results:
        problems += [f"{r['name']}: {p}" for p in r["problems"]]
    if len(results) != len(plan["steps"]):
        problems.append(f"{len(results)} of {len(plan['steps'])} steps ran")
    # Only the key tag's AIFF may change under audio/.
    tagged = {os.path.relpath(s["tag"]["file"], plan["audio"]) for s in plan["steps"]
              if s["kind"] == "key_tag" and s["tag"]["status"] == "written"}
    if sorted(before) != sorted(after):
        problems.append(f"files under audio/ came or went: {sorted(set(before) ^ set(after))}")
    for rel in sorted(set(before) & set(after)):
        if before[rel] != after[rel] and rel not in tagged:
            problems.append(f"audio/{rel} changed")
    report = {"work": work, "commit": commit, "steps": results, "problems": problems, "ok": not problems}
    dump(out, report)
    lines = [f"edit acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for r in results:
        lines.append(f"  {r['name']} (track {r['id']}): {r['about']}")
        for o in r["outcomes"]:
            mine = o.get("op") is not None  # a My Tag edit: its tags by id
            before, after = (tag_ids(o.get(k)) if mine else o.get(k) for k in ("before", "after"))
            if o["status"] == "edited":
                what = (f"{before!r} -> {after!r}" if o["changed"] else f"unchanged ({after!r})")
            else:
                what = f"{o['status']} {o.get('reason') or ''}".rstrip()
            asked = f"{o['field']} {o['op']} {o.get('tags')}" if mine else f"{o['field']}={o['value']!r}"
            lines.append(f"    {asked}: {what}")
        if r["key_tag"]:
            w = r["key_tag"]["write"]
            lines.append(f"    key tag: {w.get('status')} {w.get('key') or ''}".rstrip()
                         + f"; read back {r['key_tag']['read'].get('key')!r}")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- deletes (delete.sh) -----------------------------------------------------------

# What a delete may change (docs/library-edits.md, What a delete may change):
# the removed tracks' rows and their playlist entries (tombstoned), the other
# entries of their playlists whose number moves, the counter.
RENUMBER = {"TrackNo", "rb_local_usn", "updated_at"}


def cmd_delete_status(path):
    outcome = load_opt(path).get("outcome") or {}
    print(f"{outcome.get('status', 'none')}\t{len(outcome.get('tracks') or [])}")


def readback_by_id(readback):
    return {t.get("id"): t for t in readback.get("tracks") or []}


def check_delete_diff(ids, deleted, diff):
    """The diff against the step's snapshot shows only what a delete may
    change, and every entry of the removed tracks tombstoned."""
    problems = []
    if "tables" not in diff:
        return [f"no diff ({diff.get('error', 'the tool printed no tables')})"]
    problems += artwork_tree_problems(diff)
    for side in ("tables_only_in_db", "tables_only_in_against"):
        if diff.get(side):
            problems.append(f"{side}: {diff[side]}")
    tables = {t["name"]: t for t in diff["tables"]}
    for name, t in tables.items():
        if name not in ("djmdContent", "djmdSongPlaylist", COUNTER[0]):
            problems.append(f"{name} changed: a delete may not change it")
        if t["columns_added"] or t["columns_removed"]:
            problems.append(f"{name}: columns added {t['columns_added']}, removed {t['columns_removed']}")
        if t.get("rows_added") or t.get("rows_removed"):
            problems.append(f"{name}: rows added or removed (a delete tombstones)")

    def tombstoned(c):
        flag = c["columns"].get("rb_local_deleted") or {}
        return flag.get("db") == "1" and flag.get("against") == "0"

    content = {str(c["key"]): c for c in tables.get("djmdContent", {}).get("rows_changed", [])}
    if sorted(content) != sorted(ids):
        problems.append(f"djmdContent: rows {sorted(content)} changed, expected the removed {sorted(ids)}")
    for key, c in content.items():
        if set(c["columns"]) != TOMBSTONE or not tombstoned(c):
            problems.append(f"djmdContent {key}: {sorted(c['columns'])} changed ({c['columns'].get('rb_local_deleted')})")
    entries = tables.get("djmdSongPlaylist", {}).get("rows_changed", [])
    gone = [c for c in entries if (c.get("row") or {}).get("ContentID") in ids]
    moved = [c for c in entries if c not in gone]
    playlists = {c["row"]["PlaylistID"] for c in gone}
    for c in gone:
        if set(c["columns"]) != TOMBSTONE or not tombstoned(c):
            problems.append(f"djmdSongPlaylist {c['key']}: {sorted(c['columns'])} changed, not tombstoned")
    def number(c, side):
        """An entry's TrackNo on one side of the diff, as a number."""
        moved_no = c["columns"].get("TrackNo")
        text = moved_no[side] if moved_no else (c.get("row") or {}).get("TrackNo")
        try:
            return int(text)
        except (TypeError, ValueError):
            return None

    for c in moved:
        row = c.get("row") or {}
        if row.get("PlaylistID") not in playlists:
            problems.append(f"djmdSongPlaylist {c['key']}: an entry of playlist {row.get('PlaylistID')}, which held no removed track, changed")
        if set(c["columns"]) != RENUMBER:
            problems.append(f"djmdSongPlaylist {c['key']}: {sorted(c['columns'])} changed, not a renumbering")
            continue
        # Numbered 1 to n again in order: one less for each removed entry of
        # the same playlist before it.
        old, new = number(c, "against"), number(c, "db")
        before_it = sum(1 for g in gone if g["row"]["PlaylistID"] == row.get("PlaylistID")
                        and number(g, "against") is not None and old is not None and number(g, "against") < old)
        if old is None or new != old - before_it:
            problems.append(f"djmdSongPlaylist {c['key']}: TrackNo {old} -> {new}, expected {None if old is None else old - before_it}")
    want = {(t["id"], p["id"]) for t in deleted.get("tracks", []) for p in t.get("playlists", [])}
    have = {(c["row"]["ContentID"], c["row"]["PlaylistID"]) for c in gone}
    if want - have:
        problems.append(f"playlist entries not tombstoned: {sorted(want - have)}")
    if deleted.get("rows") != len(deleted.get("tracks", [])) + len(gone):
        problems.append(f"rows {deleted.get('rows')}, expected {len(deleted.get('tracks', []))} tracks + {len(gone)} entries")
    counter = tables.get(COUNTER[0])
    if counter is None:
        problems.append("the update counter did not move")
    elif [c["key"] for c in counter.get("rows_changed", [])] != [COUNTER[1]] \
            or set(counter["rows_changed"][0]["columns"]) - set(COUNTER[2]):
        problems.append(f"agentRegistry: more than its {COUNTER[1]} row's {list(COUNTER[2])} changed")
    # The diff reads the analysis files of live tracks only: a removed one's
    # shows as gone from the library side. Its bytes are checked apart.
    removed = {t["id"]: t.get("analysis_path") for t in deleted.get("tracks", [])}
    for a in diff.get("analysis", []):
        same = a["path"]["db"] == a["path"]["against"] and all(f["same"] for f in a["files"])
        if not same and not (a["id"] in removed and a["path"]["db"] is None
                             and a["path"]["against"] == removed[a["id"]]):
            problems.append(f"the analysis files of track {a['id']} changed")
    return problems


def cmd_check_delete(reports, index, kind, ids_path):
    i = int(index)
    with open(ids_path, encoding="utf-8") as f:
        ids = [line.strip() for line in f if line.strip()]
    printed = load_opt(os.path.join(reports, f"delete-{i}.json"))
    outcome = printed.get("outcome") or {}
    diff = load_opt(os.path.join(reports, f"delete-{i}-diff.json"))
    quick = load_opt(os.path.join(reports, f"delete-{i}-quick.json"))
    before = readback_by_id(load_opt(os.path.join(reports, f"delete-{i}-before.json")))
    after = readback_by_id(load_opt(os.path.join(reports, f"delete-{i}-readback.json")))
    problems = []
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    problems += check_share(reports, f"delete-{i}")
    status = outcome.get("status")
    if kind == "in_use":
        if status != "refused" or outcome.get("reason") != "not_at_rest":
            problems.append(f"expected refused not_at_rest, got {status} {outcome.get('reason') or ''}".rstrip())
    elif kind == "again":
        if status != "deleted" or outcome.get("tracks") or outcome.get("not_found") != ids or outcome.get("rows") != 0:
            problems.append(f"expected every id not found and nothing removed, got {status}: "
                            f"tracks {[t.get('id') for t in outcome.get('tracks') or []]}, not_found {outcome.get('not_found')}")
    else:
        if status != "deleted":
            problems.append(f"expected deleted, got {status} {(outcome.get('error') or {}).get('message') or outcome.get('reason') or ''}".rstrip())
        tracks = outcome.get("tracks") or []
        if [t.get("id") for t in tracks] != ids or outcome.get("not_found"):
            problems.append(f"removed {[t.get('id') for t in tracks]}, not found {outcome.get('not_found')}; expected {ids} removed")
        for t in tracks:
            b = before.get(t.get("id")) or {}
            details, row = b.get("details") or {}, b.get("row") or {}
            if t.get("title") != details.get("title") or t.get("stored_path") != row.get("folder_path"):
                problems.append(f"{t.get('id')}: the outcome names {t.get('title')!r} {t.get('stored_path')!r}, the read-back before {details.get('title')!r} {row.get('folder_path')!r}")
            if t.get("analysis_path") != row.get("analysis_data_path"):
                problems.append(f"{t.get('id')}: analysis path {t.get('analysis_path')!r}, the row had {row.get('analysis_data_path')!r}")
            if [p["id"] for p in t.get("playlists", [])] != [p["id"] for p in details.get("playlists", [])]:
                problems.append(f"{t.get('id')}: removed from {t.get('playlists')}, the read-back before shows {details.get('playlists')}")
            a = after.get(t.get("id")) or {}
            if a.get("details") is not None or "error" not in a:
                problems.append(f"{t.get('id')}: still reads back as a track")
    if kind in ("in_use", "again"):
        if not diff.get("identical"):
            names = [t["name"] for t in diff.get("tables", [])] or ["no diff, or the analysis files"]
            problems.append(f"the library changed, but nothing was to be written: {', '.join(names)}")
    else:
        problems += check_delete_diff(ids, outcome, diff)
    entry = {"step": i, "kind": kind, "outcome": outcome, "problems": problems}
    with open(os.path.join(reports, "delete-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    print(f"{kind}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def cmd_delete_report(ids_path, results_path, sums_before, sums_after, out, summary, work, commit):
    with open(ids_path, encoding="utf-8") as f:
        ids = [line.strip() for line in f if line.strip()]
    results = load_lines(results_path)
    problems = [f"{r['kind']}: {p}" for r in results for p in r["problems"]]
    if [r["kind"] for r in results] != ["in_use", "delete", "again"]:
        problems.append(f"the steps that ran: {[r['kind'] for r in results]}")
    if load(sums_before) != load(sums_after):
        problems.append("a file under audio/ changed")
    report = {"work": work, "commit": commit, "ids": ids, "steps": results, "problems": problems, "ok": not problems}
    dump(out, report)
    lines = [f"delete acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for r in results:
        o = r["outcome"]
        if r["kind"] == "delete":
            for t in o.get("tracks") or []:
                names = ", ".join("/".join(p["path"]) for p in t.get("playlists", [])) or "no playlist"
                lines.append(f"  removed {t['id']} {t['title']!r} (from {names}); the file stays at {t['local_path']}")
            lines.append(f"  rows: {o.get('rows')}")
        elif r["kind"] == "again":
            lines.append(f"  again: not found {o.get('not_found')}")
        else:
            lines.append(f"  in use: {o.get('status')} {o.get('reason') or ''}".rstrip())
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- playlists (playlist.sh) -----------------------------------------------------

# What a playlist change may change (docs/library-edits.md, What each call
# may change): rows of the tree and of a playlist's entries, and the counter.
PLAYLIST_TABLES = ("djmdPlaylist", "djmdSongPlaylist", COUNTER[0])
RESEQUENCE = {"Seq", "rb_local_usn", "updated_at"}
RENAME = {"Name", "rb_local_usn", "updated_at"}
PLAYLIST_NAMES = {"folder": "rbx-playlist Folder", "playlist": "rbx-playlist Set",
                  "first": "rbx-playlist First", "renamed": "rbx-playlist Renamed"}


def read_ids(path):
    with open(path, encoding="utf-8") as f:
        return [line.strip() for line in f if line.strip()]


def cmd_playlist_plan(ids_path, tree_path, readback_path, out):
    """The playlist acceptance set (docs/library-edits.md, playlist.sh), from
    the track ids given, the tree now and the read-back of those ids and of
    the id the set takes as unknown. Each step is one `playlist` call whose
    outcome is known in advance; the ids of the nodes the set makes come
    from its own earlier outcomes (`playlist-args`)."""
    ids = read_ids(ids_path)
    nodes = load(tree_path).get("playlists")
    if nodes is None:
        die("the tool printed no playlist tree")
    back = readback_by_id(load(readback_path))
    for i in ids:
        if (back.get(i) or {}).get("details") is None:
            die(f"{i} is no track of this library: the playlist set adds live tracks")
    unknown_track = next((i for i in back if i not in ids), None)
    if unknown_track is None:
        die("the read-back lacks the id the playlist set takes as unknown")
    if back[unknown_track].get("details") is not None:
        die(f"the id the playlist set takes as unknown ({unknown_track}) is a track in this library")
    taken = {n["id"] for n in nodes}
    unknown_node = next(str(n) for n in range(999_999_999, 0, -1) if str(n) not in taken)
    back_order = list(reversed(ids))
    left = back_order[1:]

    def step(name, kind, about, **expect):
        return {"name": name, "kind": kind, "about": about, "expect": expect}

    def refused(name, kind, reason, about):
        return step(name, kind, about, status="refused", reason=reason)

    steps = [
        refused("in-use", "in_use", "not_at_rest",
                "an empty master.db-journal beside the copy: the library is in use"),
        step("create-folder", "create_folder", "a folder at the top of the tree, last",
             status="edited", changed=True),
        step("create-playlist", "create_playlist", "a playlist in the folder",
             status="edited", changed=True, index=0),
        step("create-first", "create_first", "a second playlist in the folder, at the first place: the other moves down",
             status="edited", changed=True, index=0),
        step("add", "add", "the tracks added to the playlist, in the order given",
             status="edited", changed=True, after=ids, already_in_playlist=[]),
        step("add-again", "add", "the same tracks again: each passed over, nothing written",
             status="edited", changed=False, after=ids, already_in_playlist=ids),
        step("reorder", "reorder", "the tracks in the opposite order: every entry written",
             status="edited", changed=True, after=back_order, not_in_playlist=[]),
        step("reorder-same", "reorder", "the order it has: unchanged, and every entry written all the same",
             status="edited", changed=False, after=back_order, not_in_playlist=[]),
        step("remove", "remove", "the first track taken out: the rest numbered again",
             status="edited", changed=True, after=left, not_in_playlist=[]),
        step("remove-again", "remove", "the same track again: not in the playlist, nothing written",
             status="edited", changed=False, after=left, not_in_playlist=[back_order[0]]),
        step("rename", "rename", "the playlist renamed", status="edited", changed=True,
             before=PLAYLIST_NAMES["playlist"], after=PLAYLIST_NAMES["renamed"]),
        step("rename-same", "rename", "the name it has: nothing written", status="edited", changed=False,
             before=PLAYLIST_NAMES["renamed"], after=PLAYLIST_NAMES["renamed"]),
        refused("add-to-folder", "add_to_folder", "wrong_kind", "tracks added to a folder: nothing written"),
        refused("create-under-playlist", "create_under_playlist", "wrong_kind",
                "a playlist made under a playlist: nothing written"),
        refused("unknown-track", "add_unknown", "not_found", "an id no live track has: the whole add refused"),
        refused("unknown-playlist", "rename_unknown", "not_found", "an id no node has: nothing written"),
        refused("padded-name", "create_padded", "invalid_value", "a name with white space at its ends: nothing written"),
        step("delete-folder", "delete", "the folder deleted with both playlists and their entries; the tracks stay",
             status="edited", changed=True),
        refused("delete-again", "delete", "not_found", "the folder again: no such node, nothing written"),
    ]
    for i, s in enumerate(steps):
        s["index"] = i
    dump(out, {"ids": ids, "unknown_track": unknown_track, "unknown_node": unknown_node,
               "names": PLAYLIST_NAMES, "steps": steps})


def cmd_playlist_steps(plan_path):
    for s in load(plan_path)["steps"]:
        print(f"{s['index']}\t{s['name']}\t{s['kind']}")


def playlist_outcome(reports, i):
    return load_opt(os.path.join(reports, f"playlist-{i}.json")).get("outcome") or {}


def made_node(plan, reports, name):
    """The id of a node an earlier step of the set made."""
    i = next(s["index"] for s in plan["steps"] if s["name"] == name)
    node = (playlist_outcome(reports, i).get("playlist") or {}).get("id")
    if not node:
        die(f"the step {name} made no node: the steps after it cannot run")
    return node


def cmd_playlist_args(plan_path, index, reports):
    plan = load(plan_path)
    step = plan["steps"][int(index)]
    kind, names, ids = step["kind"], plan["names"], plan["ids"]
    folder = lambda: made_node(plan, reports, "create-folder")
    playlist = lambda: made_node(plan, reports, "create-playlist")
    back_order = list(reversed(ids))
    if kind in ("in_use", "create_folder"):
        args = ["create", "--name", names["folder"], "--folder"]
    elif kind == "create_playlist":
        args = ["create", "--name", names["playlist"], "--parent", folder()]
    elif kind == "create_first":
        args = ["create", "--name", names["first"], "--parent", folder(), "--at", "0"]
    elif kind == "add":
        args = ["add", "--id", playlist(), "--", *ids]
    elif kind == "reorder":
        args = ["reorder", "--id", playlist(), "--", *back_order]
    elif kind == "remove":
        args = ["remove", "--id", playlist(), "--", back_order[0]]
    elif kind == "rename":
        args = ["rename", "--id", playlist(), "--name", names["renamed"]]
    elif kind == "add_to_folder":
        args = ["add", "--id", folder(), "--", ids[0]]
    elif kind == "create_under_playlist":
        args = ["create", "--name", names["first"], "--parent", playlist()]
    elif kind == "add_unknown":
        args = ["add", "--id", playlist(), "--", ids[0], plan["unknown_track"]]
    elif kind == "rename_unknown":
        args = ["rename", "--id", plan["unknown_node"], "--name", names["renamed"]]
    elif kind == "create_padded":
        args = ["create", "--name", f" {names['first']} "]
    elif kind == "delete":
        args = ["delete", "--id", folder()]
    else:
        die(f"no playlist step of kind {kind}")
    print("\n".join(args))


def cmd_playlist_status(path):
    outcome = load_opt(path).get("outcome") or {}
    print(f"{outcome.get('status', 'none')}\t{outcome.get('rows') or 0}")


def tree_by_id(tree):
    return {n["id"]: n for n in tree.get("playlists") or []}


def number_of(row):
    try:
        return int(row.get("TrackNo"))
    except (TypeError, ValueError):
        return None


def check_members(o, kind, playlist, before_tree, entries):
    """A member edit's rows in djmdSongPlaylist: only this playlist's, and the
    ones the operation may write."""
    problems = []
    before, after = o.get("before") or [], o.get("after") or []
    made, changed = entries.get("rows_added", []), entries.get("rows_changed", [])
    for r in made:
        if r.get("PlaylistID") != playlist:
            problems.append(f"djmdSongPlaylist {r.get('ID')}: a new entry of playlist {r.get('PlaylistID')}")
    for c in changed:
        if (c.get("row") or {}).get("PlaylistID") != playlist:
            problems.append(f"djmdSongPlaylist {c['key']}: an entry of playlist {(c.get('row') or {}).get('PlaylistID')} changed")
    gone = [c for c in changed if "rb_local_deleted" in c["columns"]]
    moved = [c for c in changed if c not in gone]
    for c in moved:
        if not set(c["columns"]) <= RENUMBER:
            problems.append(f"djmdSongPlaylist {c['key']}: {sorted(c['columns'])} changed, not a renumbering")
    # Every live entry the diff shows carries the number of its place.
    place = {t: n for n, t in enumerate(after, 1)}
    for row in made + [c["row"] for c in moved]:
        if number_of(row) != place.get(row.get("ContentID")):
            problems.append(f"djmdSongPlaylist {row.get('ID')}: track {row.get('ContentID')} is numbered "
                            f"{row.get('TrackNo')}, its place is {place.get(row.get('ContentID'))}")
    if kind == "add":
        if changed:
            problems.append("djmdSongPlaylist: an add changed entries that were there")
        if [r.get("ContentID") for r in sorted(made, key=lambda r: number_of(r) or 0)] != after[len(before):]:
            problems.append(f"djmdSongPlaylist: entries made for {[r.get('ContentID') for r in made]}, "
                            f"the tracks added are {after[len(before):]}")
        written = len(made)
    elif kind == "remove":
        out = [t for t in before if t not in after]
        if made or sorted(c["row"].get("ContentID") for c in gone) != sorted(out) or not all(tombstoned(c) for c in gone):
            problems.append(f"djmdSongPlaylist: the entries taken out are {[c['row'].get('ContentID') for c in gone]}, "
                            f"the tracks removed are {out}")
        written = len(changed)
    else:
        if made or gone:
            problems.append("djmdSongPlaylist: a reorder made or took out entries")
        if len(moved) != len(after):
            problems.append(f"djmdSongPlaylist: {len(moved)} entries written, the playlist holds {len(after)}")
        written = len(moved)
    if o.get("rows") != written:
        problems.append(f"rows {o.get('rows')}, the diff shows {written} entries written")
    held = (before_tree.get(playlist) or {}).get("track_ids")
    if held != before:
        problems.append(f"the outcome's before is {before}, the tree read before the step gives {held}")
    return problems


def check_playlist_diff(plan, step, reports, o, diff, before_tree, after_tree):
    """The diff against the step's snapshot shows only what the change may
    change, and the tree read after it shows the change."""
    kind, want = step["kind"], step["expect"]
    if "tables" not in diff:
        return [f"no diff ({diff.get('error', 'the tool printed no tables')})"]
    if o.get("status") != "edited" or not o.get("rows"):
        problems = []
        if not diff.get("identical"):
            names = [t["name"] for t in diff["tables"]] or ["the analysis files"]
            problems.append(f"the library changed, but nothing was to be written: {', '.join(names)}")
        if before_tree != after_tree:
            problems.append("the playlist tree reads differently, but nothing was to be written")
        return problems
    problems = shape_problems(diff, PLAYLIST_TABLES, "a playlist change")
    tables = {t["name"]: t for t in diff["tables"]}
    problems += counter_problems(tables)
    for name in PLAYLIST_TABLES[:2]:
        if tables.get(name, {}).get("rows_removed"):
            problems.append(f"{name}: rows removed (a change tombstones)")
    nodes, entries = tables.get("djmdPlaylist", {}), tables.get("djmdSongPlaylist", {})
    node = o.get("playlist") or {}
    read = after_tree.get(node.get("id"))
    if kind.startswith("create"):
        made = nodes.get("rows_added", [])
        folder = kind == "create_folder"
        parent = "root" if folder else made_node(plan, reports, "create-folder")
        name = plan["names"]["folder" if folder else "first" if kind == "create_first" else "playlist"]
        row = made[0] if len(made) == 1 else {}
        if (row.get("ID"), row.get("Name"), row.get("ParentID"), row.get("Attribute"), row.get("rb_local_deleted")) \
                != (node.get("id"), name, parent, "1" if folder else "0", "0"):
            problems.append(f"djmdPlaylist: the rows made are {made}, expected one {name!r} under {parent}")
        if (node.get("name"), node.get("kind")) != (name, "folder" if folder else "playlist"):
            problems.append(f"the outcome names {node}")
        siblings = nodes.get("rows_changed", [])
        for c in siblings:
            if (c.get("row") or {}).get("ParentID") != parent or not set(c["columns"]) <= RESEQUENCE:
                problems.append(f"djmdPlaylist {c['key']}: {sorted(c['columns'])} changed, not a sibling moved")
        if siblings and "index" not in want:
            problems.append("djmdPlaylist: a create with no index moved its siblings")
        if "index" in want and o.get("index") != want["index"]:
            problems.append(f"index {o.get('index')}, expected {want['index']}")
        if o.get("rows") != 1 + len(siblings):
            problems.append(f"rows {o.get('rows')}, expected the node and {len(siblings)} siblings")
        if entries:
            problems.append("djmdSongPlaylist changed: a create changes no entry")
        if not read or (read["name"], read["kind"], read["path"]) != (node.get("name"), node.get("kind"), node.get("path")):
            problems.append(f"the tree reads the new node as {read}, the outcome says {node}")
        if len(after_tree) != len(before_tree) + 1:
            problems.append(f"the tree holds {len(after_tree)} nodes, {len(before_tree)} before")
    elif kind == "rename":
        changed = nodes.get("rows_changed", [])
        if nodes.get("rows_added") or [c["key"] for c in changed] != [node.get("id")] or set(changed[0]["columns"]) != RENAME:
            problems.append(f"djmdPlaylist: {[(c['key'], sorted(c['columns'])) for c in changed]} changed, expected the node's name")
        elif (changed[0]["columns"]["Name"]["against"], changed[0]["columns"]["Name"]["db"]) != (o.get("before"), o.get("after")):
            problems.append(f"djmdPlaylist: Name {changed[0]['columns']['Name']}, the outcome says {o.get('before')!r} -> {o.get('after')!r}")
        if entries:
            problems.append("djmdSongPlaylist changed: a rename changes no entry")
        if o.get("rows") != 1:
            problems.append(f"rows {o.get('rows')}, expected 1")
        if not read or read["name"] != o.get("after") or node.get("name") != o.get("after"):
            problems.append(f"the tree reads the node as {read}, the outcome says {o.get('after')!r}")
    elif kind == "delete":
        removed = o.get("removed") or []
        gone = {r["id"] for r in removed}
        # The node and every node under it, at any depth.
        under, more = set(), {node.get("id")}
        while more:
            under |= more
            more = {i for i, n in before_tree.items() if n.get("parent_id") in more} - under
        if gone != under or not removed or removed[0]["id"] != node.get("id"):
            problems.append(f"removed {sorted(gone)}, the node and the nodes under it were {sorted(under)}")
        changed = nodes.get("rows_changed", [])
        if nodes.get("rows_added") or {c["key"] for c in changed} != gone or not all(tombstoned(c) for c in changed):
            problems.append(f"djmdPlaylist: {[(c['key'], sorted(c['columns'])) for c in changed]} changed, expected {sorted(gone)} tombstoned")
        out = entries.get("rows_changed", [])
        # Only a playlist holds entries: a folder's tracks are its
        # playlists' (an intelligent playlist holds none).
        held = sum(len(before_tree[i].get("track_ids") or []) for i in under
                   if (before_tree.get(i) or {}).get("kind") == "playlist")
        if entries.get("rows_added") or len(out) != held or not all(
                tombstoned(c) and c["row"].get("PlaylistID") in gone for c in out):
            problems.append(f"djmdSongPlaylist: {len(out)} entries changed, expected the {held} of the removed playlists tombstoned")
        if sum(r.get("track_count") or 0 for r in removed) != held:
            problems.append(f"the removed nodes count {sum(r.get('track_count') or 0 for r in removed)} entries, they held {held}")
        if o.get("rows") != len(gone) + held:
            problems.append(f"rows {o.get('rows')}, expected {len(gone)} nodes + {held} entries")
        if set(after_tree) != set(before_tree) - gone:
            problems.append(f"the tree after holds {sorted(set(after_tree) & gone)} of the removed nodes")
    else:
        if nodes:
            problems.append("djmdPlaylist changed: a member edit changes no node")
        problems += check_members(o, kind, node.get("id"), before_tree, entries)
        if not read or read.get("track_ids") != o.get("after"):
            problems.append(f"the tree reads the playlist's tracks as {(read or {}).get('track_ids')}, the outcome says {o.get('after')}")
    return problems


def cmd_check_playlist(plan_path, index, reports):
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i]
    want = step["expect"]
    printed = load_opt(os.path.join(reports, f"playlist-{i}.json"))
    o = printed.get("outcome") or {}
    quick = load_opt(os.path.join(reports, f"playlist-{i}-quick.json"))
    diff = load_opt(os.path.join(reports, f"playlist-{i}-diff.json"))
    before_tree, after_tree = (tree_by_id(load_opt(os.path.join(reports, f"playlist-{i}-tree-{n}.json")))
                               for n in ("before", "after"))
    problems = []
    if o.get("status") != want["status"]:
        detail = o.get("reason") or (o.get("error") or {}).get("message") or printed.get("error") or ""
        problems.append(f"expected {want['status']}, got {o.get('status')} {detail}".rstrip())
    for key in ("reason", "changed", "before", "after", "already_in_playlist", "not_in_playlist"):
        if key in want and o.get(key) != want[key]:
            problems.append(f"{key} is {o.get(key)!r}, expected {want[key]!r}")
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    problems += check_share(reports, f"playlist-{i}")
    problems += check_playlist_diff(plan, step, reports, o, diff, before_tree, after_tree)
    # The tracks stay in the collection, whatever the change.
    back = readback_by_id(load_opt(os.path.join(reports, f"playlist-{i}-readback.json")))
    for t in plan["ids"]:
        if (back.get(t) or {}).get("details") is None:
            problems.append(f"track {t} no longer reads back as a track")
    entry = {"step": i, "name": step["name"], "about": step["about"], "outcome": o, "problems": problems}
    with open(os.path.join(reports, "playlist-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    print(f"{step['name']}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def cmd_playlist_report(plan_path, results_path, sums_before, sums_after, out, summary, work, commit):
    plan, results = load(plan_path), load_lines(results_path)
    problems = [f"{r['name']}: {p}" for r in results for p in r["problems"]]
    if [r["name"] for r in results] != [s["name"] for s in plan["steps"]]:
        problems.append(f"the steps that ran: {[r['name'] for r in results]}")
    if load(sums_before) != load(sums_after):
        problems.append("a file under audio/ changed")
    report = {"work": work, "commit": commit, "ids": plan["ids"], "steps": results, "problems": problems,
              "ok": not problems}
    dump(out, report)
    lines = [f"playlist acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for r in results:
        o = r["outcome"]
        if o.get("status") == "edited":
            node = o.get("playlist") or {}
            what = f"{o.get('op')} {node.get('kind')} {node.get('id')} {'/'.join(node.get('path') or [])!r}"
            if "after" in o:
                what += f": {o.get('before')!r} -> {o.get('after')!r}"
            what += f" ({'changed' if o.get('changed') else 'unchanged'}, rows {o.get('rows')})"
        else:
            what = f"{o.get('status')} {o.get('reason') or ''}".rstrip()
        lines.append(f"  {r['name']}: {r['about']}")
        lines.append(f"    {what}")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- images and artwork (new-work.sh, artwork.sh) -----------------------------------

# A 48x32 baseline JPEG (a gradient), its bytes in the script so the set
# needs no image library.
SMALL_JPEG = base64.b64decode("""
/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAoHBwgHBgoICAgLCgoLDhgQDg0NDh0VFhEYIx8lJCIf
IiEmKzcvJik0KSEiMEExNDk7Pj4+JS5ESUM8SDc9Pjv/2wBDAQoLCw4NDhwQEBw7KCIoOzs7Ozs7
Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozv/wAARCAAgADADASIA
AhEBAxEB/8QAFgABAQEAAAAAAAAAAAAAAAAAAAMF/8QAFRABAQAAAAAAAAAAAAAAAAAAABL/xAAW
AQEBAQAAAAAAAAAAAAAAAAAABgT/xAAWEQEBAQAAAAAAAAAAAAAAAAAAFGH/2gAMAwEAAhEDEQA/
AMiy0bLZYlRWtZaNlkRWtZaNlkRWhZaFlrGNK16vZaFlkZXq9loWWRlev//Z
""")
SMALL_JPEG_SIZE = (48, 32)
# A 1x1 GIF: a picture upstream does not take (not a JPEG or PNG).
TINY_GIF = base64.b64decode("R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
# The image check reads at most this many bytes (the SDK's MAX_ARTWORK_BYTES).
MAX_ARTWORK_BYTES = 32 * 1024 * 1024
WIDE_PNG_SIZE = (300, 100)


def png_chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)


def png_bytes(width, height):
    """An RGB PNG of a gradient (so a crop shows), standard library only."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)  # filter: none
        for x in range(width):
            rows += bytes((x * 255 // width, y * 255 // height, (x + y) % 256))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return PNG_SIGNATURE + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", zlib.compress(bytes(rows), 9)) \
        + png_chunk(b"IEND", b"")


# The images of images/, by name: what each is, and what the SDK's image
# check (`artwork-check`) gives it: "ok" or the refusal's reason.
IMAGES = [
    ("wide.png", "png", "ok"),
    ("small.jpg", "jpeg", "ok"),
    ("UPPER.JPEG", "jpeg", "ok"),
    ("link.jpg", "link", "ok"),
    ("png-bytes.jpg", "png_named_jpg", "wrong_signature"),
    ("text.png", "text", "wrong_signature"),
    ("broken.png", "broken_png", "undecodable"),
    ("huge.png", "sparse", "too_large"),
    ("fifo.jpg", "fifo", "not_a_file"),
    ("cover.gif", "gif", "not_jpeg_or_png"),
]


def image_bytes(kind):
    return {
        "png": lambda: png_bytes(*WIDE_PNG_SIZE),
        "jpeg": lambda: SMALL_JPEG,
        "png_named_jpg": lambda: png_bytes(*WIDE_PNG_SIZE),
        "text": lambda: b"rbx-sdk test copy: text, not an image\n",
        "broken_png": lambda: PNG_SIGNATURE + b"\x00\x00\x00\x0dIHDR not a PNG after its signature\n",
        "gif": lambda: TINY_GIF,
    }[kind]()


def cmd_gen_images(images):
    """Fills images/ (new-work.sh; artwork.sh for a working copy made before
    it): each image made new, or, when it is there, checked to be what it
    should be (by type, then bytes, or the link's target, or the sparse
    file's size), so a second call writes nothing. Nothing is followed."""
    for name, kind, _ in IMAGES:
        path = os.path.join(images, name)
        try:
            st = os.lstat(path)
        except FileNotFoundError:
            st = None
        if kind == "link":
            if st is None:
                os.symlink("small.jpg", path)
            elif not stat.S_ISLNK(st.st_mode) or os.readlink(path) != "small.jpg":
                die(f"images/{name} is there, but is not the link to small.jpg")
        elif kind == "fifo":
            if st is None:
                os.mkfifo(path, 0o600)
            elif not stat.S_ISFIFO(st.st_mode):
                die(f"images/{name} is there, but is not a FIFO")
        elif kind == "sparse":
            if st is None:
                with open(path, "xb") as f:
                    f.truncate(MAX_ARTWORK_BYTES + 1)
            elif not stat.S_ISREG(st.st_mode) or st.st_size != MAX_ARTWORK_BYTES + 1:
                die(f"images/{name} is there, but is not a file of {MAX_ARTWORK_BYTES + 1} bytes")
        else:
            data = image_bytes(kind)
            if st is None:
                with open(path, "xb") as f:
                    f.write(data)
            elif not stat.S_ISREG(st.st_mode) or sha_file(path) != hashlib.sha256(data).hexdigest():
                die(f"images/{name} is there, but is not the image it should be")


def tree_entry(path):
    """A file by its SHA-256; a link by its target; anything else by its
    kind. Nothing is followed, and a FIFO is never opened."""
    st = os.lstat(path)
    if stat.S_ISLNK(st.st_mode):
        return f"link:{os.readlink(path)}"
    if stat.S_ISREG(st.st_mode):
        return sha_file(path)
    return "fifo" if stat.S_ISFIFO(st.st_mode) else "other"


def cmd_tree_sums(top, out):
    """Every entry under a folder but folders, as `tree_entry` gives it: the
    sums of images/ and of the share around an artwork step (a link is
    listed, never followed)."""
    sums = {}
    for here, dirs, files in os.walk(top):
        dirs.sort()
        for name in sorted(dirs):
            if os.path.islink(os.path.join(here, name)):
                files.append(name)
        for name in sorted(files):
            path = os.path.join(here, name)
            sums[os.path.relpath(path, top)] = tree_entry(path)
    dump(out, sums)


def cmd_trap_name(artwork):
    """A three-character hexadecimal name no entry of the artwork folder has,
    in any letter case: where artwork.sh puts its link."""
    taken = {n.lower() for n in os.listdir(artwork)} if os.path.isdir(artwork) else set()
    print(next(f"{n:03x}" for n in range(0xFFF, -1, -1) if f"{n:03x}" not in taken))


ARTWORK_COLUMNS = {"ImagePath", "rb_local_usn", "updated_at"}
ARTWORK_TABLES = ("djmdContent", COUNTER[0])
SMALL_SIZES = {"artwork_m.jpg": 240, "artwork_s.jpg": 80}
UUID_SHAPE = re.compile(r"^/PIONEER/Artwork/([0-9a-f]{3})/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})"
                        r"/artwork\.(jpg|jpeg|png)$")


def artwork_tracks(report_path, base_json_path, base_track):
    """The tracks the artwork set edits: an analysed added WAV (with no
    artwork), and the base track: the one given, a fixture base's first, or
    on a copy base without one the key track. With why the second."""
    report = load(report_path)
    if not report.get("ok"):
        die("the add acceptance did not pass (reports/accept-report.json): run artwork.sh after a passing add.sh")
    tracks = report.get("tracks", [])
    added = next((t for t in tracks if not t.get("row_only") and t["stored_path"].lower().endswith(".wav")), None)
    keyed = next((t for t in tracks if "/keys/" in t["stored_path"]), None)
    if not (added and keyed):
        die("the add report lacks an analysed WAV or the key track")
    if base_track != "-":
        return added, base_track, "the base track given"
    if base_json_path != "-":
        ids = [str(i) for i in (load(base_json_path).get("made_by") or {}).get("track_ids", [])]
        if not ids:
            die("the fixture base's record lists no track: give --base-track")
        return added, ids[0], "the base's first track"
    return added, keyed["id"], "the key track (a copy base, no --base-track)"


def cmd_artwork_tracks(report_path, base_json_path, base_track):
    added, base, _ = artwork_tracks(report_path, base_json_path, base_track)
    print(f"{added['id']}\n{base}")


def cmd_artwork_plan(report_path, base_json_path, base_track, images, readback_path, out):
    """The artwork acceptance set (docs/library-edits.md, artwork.sh), from
    add.sh's report, a fixture base's record (`-` for a copy base), the base
    track given (`-` for none) and the read-back of the tracks it edits.
    Each step is one `edit` call whose outcome is known in advance; the
    images' own facts come from `artwork-check` (`check-images`)."""
    added, base, base_about = artwork_tracks(report_path, base_json_path, base_track)
    back = readback_by_id(load(readback_path))
    for t in (added["id"], base):
        if (back.get(t) or {}).get("details") is None:
            die(f"{t} is no track of this library")
    if back[added["id"]]["details"].get("artwork_path"):
        die(f"the added track {added['id']} has artwork already: the set starts on a track with none")

    def path(name):
        return os.path.join(images, name)

    checks = [{"name": n, "path": path(n), "expect": want} for n, _, want in IMAGES]
    checks += [{"name": "relative", "path": "images/wide.png", "expect": "not_absolute"},
               {"name": "missing", "path": path("missing.png"), "expect": "not_a_file"}]
    refused = [c for c in checks if c["expect"] != "ok"]

    def step(name, kind, track, about, values, **expect):
        return {"name": name, "kind": kind, "id": track, "about": about, "values": values, "expect": expect}

    steps = [
        step("in-use", "in_use", added["id"], "an empty master.db-journal beside the copy: the library is in use",
             [path("wide.png")], status="refused", reason="not_at_rest"),
        step("set", "set", added["id"], "the PNG on an added track with no artwork: a new folder, three files",
             [path("wide.png")], status="edited", changed=True, image="wide.png"),
        step("set-again", "set", added["id"], "the same image again: a second folder, the first stays",
             [path("wide.png")], status="edited", changed=True, image="wide.png"),
        step("upper", "set", base, f"UPPER.JPEG on {base_about}: filed as artwork.jpeg",
             [path("UPPER.JPEG")], status="edited", changed=True, image="UPPER.JPEG"),
        step("clear", "clear", base, "a clear of that track: \"\", its files stay",
             [""], status="edited", changed=True),
        step("clear-again", "clear_none", base, "the same again: a track without artwork, nothing written",
             [""], status="edited", changed=False),
        step("refusals", "refusals", added["id"], "each image the check refuses: invalid_value, nothing written",
             [c["path"] for c in refused], status="refused", reason="invalid_value"),
        step("trap", "trap", added["id"], "a link among Artwork's three-character folders: target_unsafe, "
             "and the folder it points at still empty", [path("wide.png")], status="refused", reason="target_unsafe"),
    ]
    for i, s in enumerate(steps):
        s["index"] = i
        for v in s["values"]:
            one_line(v)
    dump(out, {"images": images, "tracks": {"added": added["id"], "base": base}, "checks": checks, "steps": steps})


def cmd_artwork_steps(plan_path):
    for s in load(plan_path)["steps"]:
        print(f"{s['index']}\t{s['name']}\t{s['kind']}\t{s['id']}")


def cmd_artwork_args(plan_path, index):
    for v in load(plan_path)["steps"][int(index)]["values"]:
        print(f"artwork={v}")


def cmd_artwork_check_paths(plan_path):
    for i, c in enumerate(load(plan_path)["checks"]):
        print(f"{i}\t{c['path']}")


def image_checks(plan, reports):
    """Each check's printed answer, by its path."""
    return {c["path"]: load_opt(os.path.join(reports, f"artwork-check-{i}.json"))
            for i, c in enumerate(plan["checks"])}


def cmd_check_images(plan_path, reports):
    """The SDK's image check on each image of images/ (and a relative and a
    missing path): taken, with the facts tc.py made it with, or refused for
    the reason expected."""
    plan = load(plan_path)
    answers = image_checks(plan, reports)
    problems = []
    for c in plan["checks"]:
        got = answers[c["path"]]
        if c["expect"] == "ok":
            facts = got.get("facts") or {}
            if got.get("status") != "ok":
                problems.append(f"{c['name']}: refused {got.get('reason')} ({got.get('message')}), expected taken")
                continue
            kind = dict((n, k) for n, k, _ in IMAGES).get(c["name"])
            want = {"png": ("png", WIDE_PNG_SIZE, png_bytes(*WIDE_PNG_SIZE))}.get(
                kind, ("jpeg", SMALL_JPEG_SIZE, SMALL_JPEG))
            if (facts.get("format"), (facts.get("width"), facts.get("height")), facts.get("sha256"), facts.get("size")) \
                    != (want[0], want[1], hashlib.sha256(want[2]).hexdigest(), len(want[2])):
                problems.append(f"{c['name']}: the check read {facts}, the image is a {want[0]} {want[1]}")
        elif (got.get("status"), got.get("reason")) != ("refused", c["expect"]):
            problems.append(f"{c['name']}: {got.get('status')} {got.get('reason') or ''}, expected refused {c['expect']}")
    entry = {"step": "image-checks", "name": "image-checks", "about": "the image check on each image",
             "outcomes": [{"status": answers[c["path"]].get("status"), "value": c["name"],
                           "reason": answers[c["path"]].get("reason")} for c in plan["checks"]],
             "problems": problems}
    with open(os.path.join(reports, "artwork-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    print(f"image-checks: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def cmd_artwork_status(path):
    """<status> TAB <1 when an edit changed the track, else 0> of a step."""
    outcomes, _ = outcomes_of(path)
    statuses = {o.get("status") for o in outcomes} or {"none"}
    status = "failed" if "failed" in statuses else "refused" if "refused" in statuses else statuses.pop()
    print(f"{status}\t{int(any(o.get('changed') for o in outcomes))}")


def kept_files(before):
    """The old artwork's files an artwork edit names as kept, from the
    read-back before the step: the file the track shows and its `_m.jpg`
    and `_s.jpg`, where the copy's share holds them; None for a track that
    shows no artwork."""
    art = (before.get("details") or {}).get("artwork_path")
    if not art:
        return None
    folder, name = art.rsplit("/", 1)
    stem = name.rsplit(".", 1)[0]
    present = {f.get("name") for f in (before.get("artwork") or {}).get("files") or [] if f.get("kind") == "file"}
    return sorted(f"{folder}/{n}" for n in (name, f"{stem}_m.jpg", f"{stem}_s.jpg") if n in present)


def check_artwork_set(step, o, image, before, after, diff, share_before, share_after):
    """An artwork set: the new path, the three files (the image byte for
    byte, the small sizes), nothing else new in the share, and the
    read-back."""
    problems = []
    ext = os.path.splitext(step["expect"]["image"])[1][1:].lower()
    m = UUID_SHAPE.match(o.get("after") or "")
    if not m or m.group(1) != m.group(2)[:3] or m.group(3) != ext:
        return [f"the new path {o.get('after')!r} is not /PIONEER/Artwork/<b>/<uuid>/artwork.{ext}"]
    folder = o["after"].rsplit("/", 1)[0]
    if o.get("stored_after") != o.get("after"):
        problems.append(f"stored {o.get('stored_after')!r}, the outcome's path is {o.get('after')!r}")
    shown = (before.get("details") or {}).get("artwork_path")
    if o.get("before") != shown:
        problems.append(f"before is {o.get('before')!r}, the track showed {shown!r}")
    files = o.get("artwork_files") or []
    names = [f"artwork.{ext}", "artwork_m.jpg", "artwork_s.jpg"]
    if [f.get("path") for f in files] != [f"{folder}/{n}" for n in names]:
        return problems + [f"artwork_files {[f.get('path') for f in files]}, expected {names} in {folder}"]
    if (files[0].get("size"), files[0].get("sha256")) != (image.get("size"), image.get("sha256")):
        problems.append(f"{names[0]} is not the image byte for byte ({files[0]} against {image})")
    if o.get("artwork_files_kept") != kept_files(before):
        problems.append(f"artwork_files_kept {o.get('artwork_files_kept')}, the old files are {kept_files(before)}")
    # The share: every file as it was, and the three new ones the outcome names.
    new = {k: v for k, v in share_after.items() if k not in share_before}
    gone = [k for k in share_before if share_after.get(k) != share_before[k]]
    if gone:
        problems.append(f"files of the share changed or went: {gone}")
    if new != {f["path"].lstrip("/"): f["sha256"] for f in files}:
        problems.append(f"the share's new files are {sorted(new)}, the outcome names {[f['path'] for f in files]}")
    art = diff.get("artwork") or {}
    made = sorted((e.get("path"), e.get("sha256")) for e in art.get("added") or [])
    if made != sorted((f["path"], f["sha256"]) for f in files) or art.get("removed") or art.get("changed") \
            or art.get("error"):
        problems.append(f"the diff's artwork tree: {art}")
    # The read-back: the path, and the folder's three files at their sizes.
    shows = (after.get("details") or {}).get("artwork_path")
    if shows != o["after"]:
        problems.append(f"the track reads back artwork_path {shows!r}, the outcome says {o['after']!r}")
    folder_back = after.get("artwork") or {}
    by_name = {f.get("name"): f for f in folder_back.get("files") or []}
    if not folder_back.get("present") or sorted(by_name) != sorted(names):
        problems.append(f"the read-back finds {sorted(by_name)} in {folder_back.get('folder')}, expected {names}")
    else:
        for f in files:
            n = f["path"].rsplit("/", 1)[1]
            if (by_name[n].get("size"), by_name[n].get("sha256")) != (f["size"], f["sha256"]):
                problems.append(f"{n} reads back as {by_name[n]}, the outcome says {f}")
        sizes = {names[0]: (image.get("width"), image.get("height")),
                 **{n: (side, side) for n, side in SMALL_SIZES.items()}}
        for n, (w, h) in sizes.items():
            if (by_name[n].get("width"), by_name[n].get("height")) != (w, h):
                problems.append(f"{n} is {by_name[n].get('width')}x{by_name[n].get('height')}, expected {w}x{h}")
    return problems


def check_artwork_row(step, o, diff):
    """The row: ImagePath and the bookkeeping of the track, the counter;
    no other row, table, or analysis file."""
    problems = shape_problems(diff, ARTWORK_TABLES, "an artwork edit", artwork=True)
    tables = {t["name"]: t for t in diff.get("tables", [])}
    problems += counter_problems(tables)
    content = tables.get("djmdContent", {})
    rows = {str(c["key"]): c["columns"] for c in content.get("rows_changed", [])}
    if content.get("rows_added") or content.get("rows_removed") or list(rows) != [step["id"]]:
        return problems + [f"djmdContent: rows {sorted(rows)} changed, added or removed; expected track {step['id']}"]
    columns = rows[step["id"]]
    if set(columns) != ARTWORK_COLUMNS:
        problems.append(f"djmdContent {step['id']}: {sorted(columns)} changed, expected {sorted(ARTWORK_COLUMNS)}")
    path = columns.get("ImagePath") or {}
    if (path.get("against"), path.get("db")) != (text_of(o.get("stored_before")), text_of(o.get("stored_after"))):
        problems.append(f"ImagePath {path}, the outcome says {o.get('stored_before')!r} -> {o.get('stored_after')!r}")
    return problems


def cmd_check_artwork(plan_path, index, reports):
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i]
    want, kind = step["expect"], step["kind"]
    at = lambda name: load_opt(os.path.join(reports, f"artwork-{i}{name}.json"))
    outcomes, printed = outcomes_of(os.path.join(reports, f"artwork-{i}.json"))
    quick, diff = at("-quick"), at("-diff")
    before = readback_by_id(at("-readback-before")).get(step["id"]) or {}
    after = readback_by_id(at("-readback-after")).get(step["id"]) or {}
    share_before, share_after = at("-share-before"), at("-share-after")
    problems = []
    if len(outcomes) != len(step["values"]):
        problems.append(f"{len(outcomes)} outcomes for {len(step['values'])} values "
                        f"({printed.get('error', '')})".rstrip(" ()"))
    answers = image_checks(plan, reports)
    for v, o in zip(step["values"], outcomes):
        label = f"artwork={v!r}"
        if o.get("status") != want["status"]:
            detail = o.get("reason") or (o.get("error") or {}).get("message", "")
            problems.append(f"{label}: expected {want['status']}, got {o.get('status')} {detail}".rstrip())
            continue
        if (o.get("id"), o.get("field"), o.get("value")) != (step["id"], "artwork", v):
            problems.append(f"{label}: the outcome names {o.get('id')} {o.get('field')}={o.get('value')!r}")
        if "reason" in want and o.get("reason") != want["reason"]:
            problems.append(f"{label}: expected reason {want['reason']}, got {o.get('reason')}")
        if kind == "refusals" and o.get("message") != answers.get(v, {}).get("message"):
            problems.append(f"{label}: the message {o.get('message')!r} is not the image check's "
                            f"{answers.get(v, {}).get('message')!r}")
        if "changed" in want and o.get("changed") != want["changed"]:
            problems.append(f"{label}: changed is {o.get('changed')}, expected {want['changed']}")
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    if at("-images-before") != at("-images-after") or not os.path.exists(os.path.join(reports, f"artwork-{i}-images-after.json")):
        problems.append("a file under images/ changed (an image given is only read)")
    o = outcomes[0] if len(outcomes) == 1 else {}
    if "tables" not in diff:
        problems.append(f"no diff ({diff.get('error', 'the tool printed no tables')})")
    elif want["status"] == "edited" and want.get("changed") and o.get("status") == "edited":
        problems += check_artwork_row(step, o, diff)
        if kind == "set":
            image = (answers.get(step["values"][0]) or {}).get("facts") or {}
            problems += check_artwork_set(step, o, image, before, after, diff, share_before, share_after)
        else:
            if o.get("after") is not None or o.get("stored_after") != "" or o.get("artwork_files") != []:
                problems.append(f"a clear gives after {o.get('after')!r}, stored {o.get('stored_after')!r}, "
                                f"files {o.get('artwork_files')}")
            if o.get("before") != (before.get("details") or {}).get("artwork_path"):
                problems.append(f"before is {o.get('before')!r}, the track showed "
                                f"{(before.get('details') or {}).get('artwork_path')!r}")
            if o.get("artwork_files_kept") != kept_files(before):
                problems.append(f"artwork_files_kept {o.get('artwork_files_kept')}, the old files are {kept_files(before)}")
            if share_before != share_after:
                problems.append("the share folder changed: a clear writes no file (the old files stay)")
            if (after.get("details") or {}).get("artwork_path") is not None:
                problems.append(f"the track reads back artwork_path {(after.get('details') or {}).get('artwork_path')!r}")
    else:
        if not diff.get("identical"):
            names = [t["name"] for t in diff.get("tables", [])] or ["the share's files"]
            problems.append(f"the library changed, but nothing was to be written: {', '.join(names)}")
        if share_before != share_after:
            problems.append("the share folder changed, but nothing was to be written")
        if kind == "clear_none" and o.get("status") == "edited":
            if o.get("artwork_files") != [] or o.get("artwork_files_kept") is not None or o.get("after") is not None:
                problems.append(f"a clear of none gives files {o.get('artwork_files')}, kept {o.get('artwork_files_kept')}")
    if kind == "trap":
        trap = load_opt(os.path.join(reports, f"artwork-{i}-trap.json"))
        if trap.get("entries") != []:
            problems.append(f"the folder the link points at holds {trap.get('entries')}: something was written through it")
    entry = {"step": i, "name": step["name"], "about": step["about"], "id": step["id"],
             "outcomes": [{k: o.get(k) for k in ("status", "value", "changed", "before", "after", "reason", "message",
                                                 "artwork_files", "artwork_files_kept")} for o in outcomes],
             "problems": problems}
    with open(os.path.join(reports, "artwork-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    print(f"{step['name']}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def cmd_trap_listing(folder, out):
    """The entries of the folder artwork.sh's link points at."""
    dump(out, {"folder": folder, "entries": sorted(os.listdir(folder))})


def cmd_artwork_report(plan_path, results_path, audio_before, audio_after, images_before, images_after,
                       out, summary, work, commit):
    plan, results = load(plan_path), load_lines(results_path)
    problems = [f"{r['name']}: {p}" for r in results for p in r["problems"]]
    if [r["name"] for r in results] != ["image-checks"] + [s["name"] for s in plan["steps"]]:
        problems.append(f"the steps that ran: {[r['name'] for r in results]}")
    if load(audio_before) != load(audio_after):
        problems.append("a file under audio/ changed")
    if load(images_before) != load(images_after):
        problems.append("a file under images/ changed")
    report = {"work": work, "commit": commit, "tracks": plan["tracks"], "steps": results, "problems": problems,
              "ok": not problems}
    dump(out, report)
    lines = [f"artwork acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for r in results:
        lines.append(f"  {r['name']}{' (track ' + r['id'] + ')' if r.get('id') else ''}: {r['about']}")
        for o in r["outcomes"]:
            if o.get("status") == "edited":
                what = (f"{o.get('before') or '-'} -> {o.get('after') or '-'}" if o.get("changed")
                        else "unchanged (no artwork; nothing written)")
                if o.get("artwork_files"):
                    what += f" ({len(o['artwork_files'])} files)"
            else:
                what = f"{o.get('status')} {o.get('reason') or ''}".rstrip()
            lines.append(f"    {o.get('value')!r}: {what}")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- Reload Tag (reload.sh) ---------------------------------------------------------

RELOAD_SECONDS = 20
# The columns a reload may write besides the bookkeeping (docs/library-edits.md,
# Reload Tag: the reload set), and the lookup tables it may add rows to.
RELOAD_SET = {"Title", "Commnt", "Subtitle", "Lyricist", "ISRC", "ArtistID", "GenreID", "LabelID", "OrgArtistID",
              "ComposerID", "RemixerID", "AlbumID", "KeyID", "ReleaseYear", "ReleaseDate", "TrackNo", "DiscNo",
              "FileType", "BPM", "ImagePath"}
RELOAD_LOOKUPS = ("djmdArtist", "djmdAlbum", "djmdGenre", "djmdLabel", "djmdKey")
RELOAD_EDITS = [("title", "rbx-reload edited title"), ("artist", "rbx-reload Edited Artist"),
                ("genre", "rbx-reload Edited Genre")]
# A watch's events: every kind of write (inotify(7)).
IN_WRITES = {0x2: "modify", 0x4: "attrib", 0x8: "close_write", 0x40: "moved_from", 0x80: "moved_to",
             0x100: "create", 0x200: "delete", 0x400: "delete_self", 0x800: "move_self"}


def id3_frames(frames):
    """An ID3v2.4 tag of raw frames: (id, payload bytes)."""
    body = b""
    for frame_id, payload in frames:
        body += frame_id.encode("ascii") + synchsafe(len(payload)) + b"\x00\x00" + payload
    return b"ID3\x04\x00\x00" + synchsafe(len(body)) + body


def reload_tag(tags, cover):
    """The reload track's tag: UTF-8 text frames, a comment, and a front
    cover when one is given."""
    text = lambda t: b"\x03" + t.encode("utf-8")
    frames = [("TIT2", text(tags["title"])), ("TPE1", text(tags["artist"])), ("TALB", text(tags["album"])),
              ("TCON", text(tags["genre"])), ("TKEY", text(tags["key"])),
              ("COMM", b"\x03eng\x00" + tags["comment"].encode("utf-8"))]
    if cover:
        frames.append(("APIC", b"\x03image/jpeg\x00\x03\x00" + cover))
    return id3_frames(frames)


def pick_reload_key(keys):
    """A key the library holds by one row's name, and its spelling in the
    other notation, which no row has: the reload track's tag spells it as
    the row is named (no new row), the key track's the other way (a new
    djmdKey row, as upstream makes it: decision 9)."""
    names = {r["name"] for r in keys.get("rows", [])}
    for r in keys.get("rows", []):
        if not r.get("classic") or not r.get("camelot"):
            continue
        other = r["camelot"] if r["name"] == r["classic"] else r["classic"]
        if other not in names and r["name"] in (r["classic"], r["camelot"]):
            return {"name": r["name"], "other": other}
    die("the library holds no key by a name whose other spelling no row has: the key step needs one "
        "(run reload.sh after a passing add.sh, which makes the key track's row)")


def cmd_gen_reload(folder, keys_path, manifest):
    """The reload set's two AIFF files in audio/reload/ (reload.sh), each
    new: the reload track (title, artist, album, genre, comment, the key as
    the library names it, the JPEG as front cover) and the key track (the
    same key spelled in the other notation, no picture)."""
    key = pick_reload_key(load(keys_path))
    tracks = []
    for name, spelled, cover in (("reload", key["name"], SMALL_JPEG), ("key", key["other"], None)):
        tags = {"title": f"rbx {name} track", "artist": "rbx-reload Artist", "album": "rbx-reload Album",
                "genre": "rbx-reload Genre", "comment": f"rbx-reload comment ({name})", "key": spelled}
        path = os.path.join(folder, f"rbx {name}.aiff")
        samples = click_pcm(122.0, RELOAD_SECONDS)
        comm = struct.pack(">hIh", 1, len(samples), 16) + bytes([0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0])
        ssnd = struct.pack(">II", 0, 0) + ordered(samples, True)
        body = b"AIFF"
        for cid, chunk in ((b"COMM", comm), (b"SSND", ssnd), (b"ID3 ", reload_tag(tags, cover))):
            body += cid + struct.pack(">I", len(chunk)) + chunk + (b"\x00" if len(chunk) % 2 else b"")
        with open(path, "xb") as f:
            f.write(b"FORM" + struct.pack(">I", len(body)) + body)
        tracks.append({"name": name, "file": path, "tags": tags,
                       "cover": hashlib.sha256(cover).hexdigest() if cover else None,
                       "cover_size": len(cover) if cover else None})
    dump(manifest, {"key": key, "tracks": tracks})


def cmd_reload_files(manifest):
    for t in load(manifest)["tracks"]:
        print(t["file"])


def cmd_file_facts(path, out):
    """A file's size, times, inode and SHA-256: what a reload must leave."""
    st = os.stat(path)
    dump(out, {"size": st.st_size, "mtime_ns": st.st_mtime_ns, "ctime_ns": st.st_ctime_ns, "inode": st.st_ino,
               "links": st.st_nlink, "sha256": sha_file(path)})


def cmd_watch(folder, armed, out):
    """An inotify watch on a folder, for every kind of write to it or to
    anything in it, from when `armed` is written until SIGTERM; then the
    events seen go to `out`. reload.sh runs it in the background through
    its reloads (Linux; ctypes over the C library, standard library only)."""
    import ctypes
    import select
    import signal
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
    if fd < 0:
        die(f"inotify_init1: {os.strerror(ctypes.get_errno())}")
    mask = sum(IN_WRITES)
    if libc.inotify_add_watch(fd, os.fsencode(folder), mask) < 0:
        die(f"inotify_add_watch {folder}: {os.strerror(ctypes.get_errno())}")
    stop = []
    signal.signal(signal.SIGTERM, lambda *_: stop.append(1))
    events = []

    def drain():
        while True:
            try:
                data = os.read(fd, 65536)
            except BlockingIOError:
                return
            at = 0
            while at + 16 <= len(data):
                _, ev_mask, _, n = struct.unpack_from("iIII", data, at)
                name = data[at + 16:at + 16 + n].rstrip(b"\x00").decode("utf-8", "replace")
                kinds = [v for k, v in IN_WRITES.items() if ev_mask & k]
                events.append({"name": name, "events": kinds})
                at += 16 + n

    write_text(armed, "armed\n")
    while not stop:
        try:
            select.select([fd], [], [], 0.2)
        except InterruptedError:
            pass
        drain()
    drain()
    dump(out, {"folder": folder, "events": events})


def readback_details(path):
    return {t.get("id"): t for t in load_opt(path).get("tracks") or []}


def cmd_reload_plan(manifest_path, adds_dir, ids_path, readback_path, prefix, audio, out):
    """The reload acceptance set (docs/library-edits.md, reload.sh), from the
    two files it made and added (their adds in adds_dir), the track ids given
    (whose files are not here), and the read-back of every id, the one the
    set takes as unknown among them. `prefix` is add.sh's library prefix
    (`-` without one): the path map that names the local path in a
    refusal."""
    manifest = load(manifest_path)
    added = {}
    for t in manifest["tracks"]:
        o = (load_opt(os.path.join(adds_dir, f"reload-add-{t['name']}.json")).get("outcomes") or [{}])[0]
        if o.get("status") != "added":
            die(f"the {t['name']} track was not added: {o.get('reason') or o.get('error')}")
        if o.get("stored_path") != t["file"]:
            die(f"the {t['name']} track is stored as {o.get('stored_path')!r}, not its local path {t['file']!r}: "
                "Reload Tag reads the stored path")
        added[t["name"]] = dict(t, id=o["id"])
    given = read_ids(ids_path)
    back = readback_details(readback_path)
    for i in given:
        if (back.get(i) or {}).get("details") is None:
            die(f"{i} is no track of this library")
    unknown = next((i for i in back if i not in given and i not in {a["id"] for a in added.values()}), None)
    if unknown is None or (back.get(unknown) or {}).get("details") is not None:
        die("the read-back lacks the id the set takes as unknown, or it is a track")
    main, key = added["reload"], added["key"]

    def step(name, kind, track, about, **expect):
        return {"name": name, "kind": kind, "id": track["id"] if isinstance(track, dict) else track,
                "track": track["name"] if isinstance(track, dict) else None, "about": about, "expect": expect}

    steps = [
        step("in-use", "in_use", main, "an empty master.db-journal beside the copy: the library is in use",
             status="refused", reason="not_at_rest"),
        step("reload", "reload", main, "the reload track as added: its row already holds its tags",
             status="reloaded", changed=False, cover="kept", new_rows=[]),
        step("after-edits", "edits", main, "its title, artist (a new name) and genre edited, then reloaded: "
             "the tags' values back, the edit's new artist row stays", status="reloaded", changed=True,
             cover="kept", new_rows=[], columns=["ArtistID", "GenreID", "Title"]),
        step("after-clear", "clear", main, "its artwork cleared, then reloaded: the file's picture filed",
             status="reloaded", changed=True, cover="written", new_rows=[], columns=["ImagePath"]),
        step("key", "reload", key, f"the key track, its tag {key['tags']['key']!r} where the library names the key "
             f"{manifest['key']['name']!r}: a new djmdKey row (decision 9)", status="reloaded", changed=True,
             cover="none", new_rows=[["djmdKey", key["tags"]["key"]]]),
    ]
    for i in given:
        steps.append(step(f"unreachable-{i}", "unreachable", i, "a track whose file is not here: refused, "
                          "the path map's local path named, not read", status="refused", reason="file_unreachable"))
    steps.append(step("unknown", "unknown", unknown, "an id no live track has", status="refused", reason="not_found"))
    for n, s in enumerate(steps):
        s["index"] = n
    dump(out, {"key": manifest["key"], "tracks": added, "given": given, "unknown": unknown,
               "prefix": None if prefix == "-" else prefix, "audio": audio, "steps": steps})


def cmd_reload_steps(plan_path):
    for s in load(plan_path)["steps"]:
        print(f"{s['index']}\t{s['name']}\t{s['kind']}\t{s['id']}")


def cmd_reload_prep(plan_path, index):
    """The edits a step makes before its reload, `--set` values one per line."""
    kind = load(plan_path)["steps"][int(index)]["kind"]
    if kind == "edits":
        print("\n".join(f"{f}={v}" for f, v in RELOAD_EDITS))
    elif kind == "clear":
        print("artwork=")


def cmd_reload_status(path):
    o = load_opt(path).get("outcome") or {}
    print(o.get("status", "none"))


def reload_row_problems(step, o, diff):
    """A reload's diff: the track's row (the reload set, the bookkeeping,
    each change the outcome names), the counter, and new lookup rows exactly
    the outcome's new_rows; nothing else."""
    cover = o.get("cover")
    problems = shape_problems(diff, ("djmdContent", COUNTER[0], *RELOAD_LOOKUPS), "a reload",
                              artwork=cover == "written")
    tables = {t["name"]: t for t in diff.get("tables", [])}
    problems += counter_problems(tables)
    content = tables.get("djmdContent", {})
    rows = {str(c["key"]): c["columns"] for c in content.get("rows_changed", [])}
    if content.get("rows_added") or content.get("rows_removed") or list(rows) != [step["id"]]:
        return problems + [f"djmdContent: rows {sorted(rows)} changed, added or removed; expected track {step['id']}"]
    columns = rows[step["id"]]
    for c in ROW_BOOKKEEPING:
        if c not in columns:
            problems.append(f"djmdContent {step['id']}: {c} did not move (a reload always writes the row)")
    moved = set(columns) - set(ROW_BOOKKEEPING)
    if moved - RELOAD_SET:
        problems.append(f"djmdContent {step['id']}: {sorted(moved - RELOAD_SET)} changed, not in the reload set")
    changes = {c.get("column"): c for c in o.get("changes") or []}
    if moved != set(changes):
        problems.append(f"djmdContent {step['id']}: {sorted(moved)} changed, the outcome names {sorted(changes)}")
    for name in sorted(moved & set(changes)):
        got, c = columns[name], changes[name]
        if (got.get("against"), got.get("db")) != (text_of(c.get("before")), text_of(c.get("after"))):
            problems.append(f"{name} is {got}, the outcome says {c.get('before')!r} -> {c.get('after')!r}")
    made = sorted((t, r.get("ID"), r.get("ScaleName") if t == "djmdKey" else r.get("Name"))
                  for t in RELOAD_LOOKUPS for r in tables.get(t, {}).get("rows_added", []))
    named = sorted((r.get("table"), r.get("id"), r.get("name")) for r in o.get("new_rows") or [])
    if made != named:
        problems.append(f"lookup rows made {made}, the outcome's new_rows {named}")
    for t in RELOAD_LOOKUPS:
        if tables.get(t, {}).get("rows_changed") or tables.get(t, {}).get("rows_removed"):
            problems.append(f"{t}: a row there before changed or went")
    return problems


def cmd_check_reload(plan_path, index, reports):
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i]
    want, kind = step["expect"], step["kind"]
    at = lambda name: load_opt(os.path.join(reports, f"reload-{i}{name}.json"))
    printed = at("")
    o = printed.get("outcome") or {}
    quick, diff = at("-quick"), at("-diff")
    after = readback_details(os.path.join(reports, f"reload-{i}-readback-after.json")).get(step["id"]) or {}
    share_before, share_after = at("-share-before"), at("-share-after")
    problems = []
    if o.get("status") != want["status"]:
        detail = o.get("reason") or (o.get("error") or {}).get("message") or printed.get("error") or ""
        problems.append(f"expected {want['status']}, got {o.get('status')} {detail}".rstrip())
    if o.get("id") != step["id"]:
        problems.append(f"the outcome names track {o.get('id')}")
    for k in ("reason", "changed", "cover"):
        if k in want and o.get(k) != want[k]:
            problems.append(f"{k} is {o.get(k)!r}, expected {want[k]!r}")
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    # Every reload file as it was: a reload only reads.
    for t in plan["tracks"].values():
        b, a = (load_opt(os.path.join(reports, f"reload-{i}-file-{t['name']}-{n}.json")) for n in ("before", "after"))
        if not b or b != a:
            problems.append(f"{t['file']} changed (size, times, inode or SHA-256): {b} -> {a}")
    track = plan["tracks"].get(step["track"]) if step.get("track") else None
    if "tables" not in diff:
        problems.append(f"no diff ({diff.get('error', 'the tool printed no tables')})")
    elif want["status"] == "reloaded" and o.get("status") == "reloaded":
        problems += reload_row_problems(step, o, diff)
        if not o.get("columns_written"):
            problems.append("columns_written is 0: a reload writes every column the tags fill")
        if (o.get("file"), o.get("stored_path")) != (track["file"], track["file"]):
            problems.append(f"it read {o.get('file')!r} (stored {o.get('stored_path')!r}), the file is {track['file']!r}")
        if "columns" in want and sorted(c.get("column") for c in o.get("changes") or []) != sorted(want["columns"]):
            problems.append(f"the columns changed are {[c.get('column') for c in o.get('changes') or []]}, "
                            f"expected {want['columns']}")
        if sorted([r.get("table"), r.get("name")] for r in o.get("new_rows") or []) != sorted(want["new_rows"]):
            problems.append(f"new_rows {o.get('new_rows')}, expected {want['new_rows']}")
        # The row reads back as the file's tags.
        details = after.get("details") or {}
        for k, v in track["tags"].items():
            if details.get(k) != v:
                problems.append(f"{k} reads back as {details.get(k)!r}, the tag is {v!r}")
        files = o.get("artwork_files") or []
        if o.get("cover") == "written":
            folder = (o.get("artwork_files") or [{}])[0].get("path", "").rsplit("/", 1)[0]
            names = ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"]
            if [f.get("path") for f in files] != [f"{folder}/{n}" for n in names]:
                problems.append(f"artwork_files {[f.get('path') for f in files]}, expected {names} in one new folder")
            elif (files[0].get("sha256"), files[0].get("size")) != (track["cover"], track["cover_size"]):
                problems.append("artwork.jpg is not the file's picture byte for byte")
            new = {k: v for k, v in share_after.items() if k not in share_before}
            if [k for k in share_before if share_after.get(k) != share_before[k]] or \
                    new != {f["path"].lstrip("/"): f["sha256"] for f in files}:
                problems.append(f"the share's files: new {sorted(new)}, the outcome names {[f.get('path') for f in files]}")
            art = diff.get("artwork") or {}
            if sorted((e.get("path"), e.get("sha256")) for e in art.get("added") or []) != \
                    sorted((f.get("path"), f.get("sha256")) for f in files) or art.get("removed") or art.get("changed"):
                problems.append(f"the diff's artwork tree: {art}")
            back = {f.get("name"): (f.get("width"), f.get("height")) for f in (after.get("artwork") or {}).get("files") or []}
            if back != {"artwork.jpg": SMALL_JPEG_SIZE, "artwork_m.jpg": (240, 240), "artwork_s.jpg": (80, 80)}:
                problems.append(f"the cover's folder reads back as {back}")
            if details.get("artwork_path") != f"{folder}/artwork.jpg":
                problems.append(f"the track reads back artwork_path {details.get('artwork_path')!r}")
        else:
            if files:
                problems.append(f"artwork_files {files} for cover {o.get('cover')!r}")
            if share_before != share_after:
                problems.append("the share folder changed, but no cover was filed")
    else:
        if not diff.get("identical"):
            names = [t["name"] for t in diff.get("tables", [])] or ["the share's files"]
            problems.append(f"the library changed, but nothing was to be written: {', '.join(names)}")
        if share_before != share_after:
            problems.append("the share folder changed, but nothing was to be written")
        if kind == "unreachable" and o.get("status") == "refused":
            if not o.get("file") or o["file"] not in (o.get("message") or ""):
                problems.append(f"the refusal does not name the file it would read ({o.get('file')!r})")
            prefix = plan.get("prefix")
            if prefix and (o.get("file") or "").startswith(prefix + "/"):
                local = plan["audio"] + o["file"][len(prefix):]
                if local not in (o.get("message") or ""):
                    problems.append(f"the refusal does not name the path map's local path {local}")
    if kind in ("edits", "clear"):
        prep = load_opt(os.path.join(reports, f"reload-{i}-prep.json")).get("outcomes") or []
        if len(prep) != (len(RELOAD_EDITS) if kind == "edits" else 1) or \
                any(p.get("status") != "edited" or not p.get("changed") for p in prep):
            problems.append(f"the edits before the reload: {[(p.get('field'), p.get('status')) for p in prep]}")
    entry = {"step": i, "name": step["name"], "about": step["about"], "id": step["id"],
             "outcome": {k: o.get(k) for k in ("status", "reason", "message", "changed", "columns_written", "changes",
                                               "new_rows", "cover", "artwork_files", "file")},
             "problems": problems}
    with open(os.path.join(reports, "reload-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
    print(f"{step['name']}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def cmd_reload_report(plan_path, results_path, audio_before, audio_after, watch_path, out, summary, work, commit):
    plan, results = load(plan_path), load_lines(results_path)
    problems = [f"{r['name']}: {p}" for r in results for p in r["problems"]]
    if [r["name"] for r in results] != [s["name"] for s in plan["steps"]]:
        problems.append(f"the steps that ran: {[r['name'] for r in results]}")
    if load(audio_before) != load(audio_after):
        problems.append("a file under audio/ changed")
    watch = load_opt(watch_path)
    if "events" not in watch:
        problems.append("no inotify watch of audio/reload/ through the reloads")
    elif watch["events"]:
        problems.append(f"audio/reload/ was written during the reloads: {watch['events']}")
    report = {"work": work, "commit": commit, "key": plan["key"], "tracks": plan["tracks"], "steps": results,
              "watch": watch, "problems": problems, "ok": not problems}
    dump(out, report)
    lines = [f"reload acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    for r in results:
        o = r["outcome"]
        lines.append(f"  {r['name']} (track {r['id']}): {r['about']}")
        if o.get("status") == "reloaded":
            changes = ", ".join(f"{c['column']} {c.get('before_name') or c.get('before')!r} -> "
                                f"{c.get('after_name') or c.get('after')!r}" for c in o.get("changes") or [])
            new = ", ".join(f"{n['table']} {n['name']!r}" for n in o.get("new_rows") or [])
            lines.append(f"    {'changed' if o.get('changed') else 'unchanged'} ({o.get('columns_written')} columns "
                         f"written), cover {o.get('cover')}{': ' + changes if changes else ''}"
                         f"{'; new rows ' + new if new else ''}")
        else:
            lines.append(f"    {o.get('status')} {o.get('reason') or ''}".rstrip())
    lines.append(f"  watch of audio/reload/: {len(watch.get('events') or [])} write events")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- cues (cues.sh) ---------------------------------------------------------------

# What a cue edit may change (docs/library-edits.md, What a cue edit may
# change): the track's djmdCue rows and the counter.
CUE_TABLES = ("djmdCue", COUNTER[0])
PADS = "ABCDEFGHIJKLMNOP"
MEMORY_ENTRIES = 10
# Positions the set's cues take: from 2 s, one a second, none within 100 ms
# of a cue the track holds (the 20 ms rule must meet only the set's own).
CUE_FIRST_MS = 2000
CUE_STEP_MS = 1000
CUE_CLEAR_MS = 100
# What a later memory add is off the first by: within the app's 20 ms.
CUE_NEAR_MS = 15
# A loop's length: its end this far after its start.
CUE_LOOP_MS = 500
# The hot colour, by its place in the picker (`hot_cue_colors`, which the
# survey gives: the tenth, Color 10), and a memory colour (Yellow).
CUE_HOT_COLOR_PLACE = 9
CUE_MEMORY_COLOR = 3
CUE_NAMES = {"hot": "rbx-cue Drop", "memory": "rbx-cue\tMemory", "broken": "rbx-cue\nTwo"}
# The fields of a cue the set compares, as `cues` lists it.
CUE_FIELDS = ("id", "kind", "pad", "position_ms", "end_ms", "active_loop", "beats", "color", "comment")


def kind_number(pad):
    """`djmdCue.Kind` of a pad (`memory`, or `A` to `P`): 0, then 1 to 3,
    then 5 to 17 (4 is the Active Loop)."""
    if pad == "memory":
        return 0
    i = PADS.index(pad)
    return i + 1 if i < 3 else i + 2


def cue_track_pick(report_path):
    """The track the cue set takes when none is given: the analysed WAV
    edit.sh edits (the first added track that is not row-only and is a WAV)."""
    report = load_opt(report_path)
    if not report.get("ok"):
        die("no passing add.sh (reports/accept-report.json): give the track the cue set takes")
    wav = next((t for t in report.get("tracks", [])
                if not t.get("row_only") and t["stored_path"].lower().endswith(".wav")), None)
    if wav is None:
        die("the add report lacks an analysed WAV: give the track the cue set takes")
    return wav["id"]


def cmd_cue_track(report_path):
    print(cue_track_pick(report_path))


def cmd_cue_plan(track_path, readback_path, survey_path, out):
    """The cue acceptance set (docs/library-edits.md, cues.sh), from the track
    given, its read-back (its length and its cues now) and the survey (an id
    no cue row has). Every step is one `cue` call; the ids of the cues the
    set makes come from its own earlier outcomes (`cue-args`). What a step
    must do to the track's cues is checked against the cues read before it
    (`check-cue`), so a track with cues of its own (a base track of a real
    library) meets the same checks."""
    track = read_ids(track_path)[0]
    entry = readback_by_id(load(readback_path)).get(track) or {}
    details = entry.get("details")
    if details is None:
        die(f"{track} is no live track of this library: the cue set edits a live track")
    if "cues" not in entry:
        die(f"the read-back of {track} has no cues ({entry.get('cues_error', 'no answer')})")
    start = entry["cues"]
    survey = load(survey_path)
    unknown = survey.get("unknown_cue_id")
    if not unknown:
        die("the survey gives no id that no cue row has")
    length_ms = int(details.get("duration_sec") or 0) * 1000
    hot_pads = {c.get("pad") for c in start if c.get("kind") == "hot"}
    free = [p for p in PADS if p not in hot_pads]
    if len(free) < 5:
        die(f"track {track} has {len(free)} free hot cue pads; the cue set needs five")
    p1, p2, p3, p4, p5 = free[:5]
    memory = [c for c in start if c.get("kind") == "memory"]
    # The set's own MEMORY entries before its fills: a cue and two loops.
    adds = 3
    if len(memory) + adds > MEMORY_ENTRIES:
        die(f"track {track}'s MEMORY list holds {len(memory)} entries; the cue set needs room for {adds}")
    fills = MEMORY_ENTRIES - len(memory) - adds
    picker = [c["color"] for c in survey.get("hot_cue_colors") or []]
    if len(picker) <= CUE_HOT_COLOR_PLACE:
        die("the survey gives no hot cue picker (hot_cue_colors)")
    hot_color = picker[CUE_HOT_COLOR_PLACE]
    outside = next(v for v in range(1, 256) if v not in picker)
    near = [c["position_ms"] for c in start] + [c["end_ms"] for c in start if c.get("end_ms") is not None]

    def positions():
        at = CUE_FIRST_MS
        while True:
            if all(abs(p - n) > CUE_CLEAR_MS for n in near for p in (at, at + CUE_NEAR_MS, at + CUE_LOOP_MS)):
                yield at
            at += CUE_STEP_MS

    spots = positions()
    taken = []

    def spot():
        at = next(spots)
        taken.append(at + CUE_LOOP_MS)
        return at

    def cue(name):
        return {"cue_of": name}

    def step(name, about, args, **expect):
        return {"name": name, "about": about, "args": args, "expect": expect}

    def edited(name, about, args, changed=True, **more):
        return step(name, about, args, status="edited", changed=changed, **more)

    def refused(name, about, args, reason):
        return step(name, about, args, status="refused", reason=reason)

    def add(pad, at):
        return ["add", "--id", track, "--pad", pad, "--at", str(at)]

    def loop(pad, at, beats=None, length=CUE_LOOP_MS):
        args = ["loop", "--id", track, "--pad", pad, "--in", str(at), "--out", str(at + length)]
        return args + (["--beats", beats] if beats else [])

    def active(name, state):
        return ["active-loop", "--cue", cue(name), "--state", state]

    first = spot()
    steps = [
        refused("in-use", "an empty master.db-journal beside the copy: the library is in use",
                add(p1, first), "not_at_rest"),
        edited("hot-1", f"a hot cue on {p1}", add(p1, first), rows=1),
        edited("hot-2", f"a hot cue on {p2}", add(p2, spot()), rows=1),
        edited("hot-4", f"a hot cue on {p4}, {p3} left free", add(p4, spot()), rows=1),
        refused("pad-taken", f"a hot cue on {p1}, which holds one: nothing written", add(p1, spot()), "pad_taken"),
    ]
    m0, l4, l2 = spot(), spot(), spot()
    steps += [
        edited("memory", "a memory cue", add("memory", m0), rows=1, matched=False),
        edited("memory-again", f"a memory cue {CUE_NEAR_MS} ms later: that entry, nothing written",
               add("memory", m0 + CUE_NEAR_MS), changed=False, rows=0, matched=True, cue=cue("memory")),
        edited("memory-loop-4", "a memory loop of 4 beats, (4, 1)", loop("memory", l4, "4"), rows=1, matched=False),
        edited("memory-loop-half", "a memory loop of half a beat, (1, 2)", loop("memory", l2, "1/2"), rows=1,
               matched=False),
        edited("memory-loop-again", f"the first loop {CUE_NEAR_MS} ms later at both ends: that entry, nothing written",
               loop("memory", l4 + CUE_NEAR_MS, "4"), changed=False, rows=0, matched=True, cue=cue("memory-loop-4")),
    ]
    for k in range(1, fills + 1):
        steps.append(edited(f"memory-fill-{k}", f"memory entry {len(memory) + adds + k} of {MEMORY_ENTRIES}",
                            add("memory", spot()), rows=1, matched=False))
    steps += [
        refused("memory-full", "an eleventh memory entry: nothing written", add("memory", spot()), "memory_full"),
        edited("hot-loop", f"a hot loop on {p3}, no beats", loop(p3, spot()), rows=1),
        edited("pad-move", f"the hot cue on {p4} to {p1}: the hot cues from {p1} on shift one pad",
               ["pad", "--cue", cue("hot-4"), "--pad", p1]),
        edited("pad-back", f"back to {p4}: they shift back", ["pad", "--cue", cue("hot-4"), "--pad", p4]),
        edited("pad-own", "to the pad it is on: not called, nothing written",
               ["pad", "--cue", cue("hot-4"), "--pad", p4], changed=False, rows=0),
        refused("pad-memory", "a memory cue to a pad: nothing written",
                ["pad", "--cue", cue("memory"), "--pad", p3], "wrong_kind"),
        edited("color-hot", f"a hot cue's color, {hot_color}",
               ["color", "--cue", cue("hot-1"), "--color", str(hot_color)], rows=1),
        edited("color-hot-again", "the same again: written all the same",
               ["color", "--cue", cue("hot-1"), "--color", str(hot_color)], changed=False, rows=1),
        edited("color-hot-none", "no color",
               ["color", "--cue", cue("hot-1"), "--color", "none"], rows=1),
        edited("color-memory", f"a memory cue's color, {CUE_MEMORY_COLOR}",
               ["color", "--cue", cue("memory"), "--color", str(CUE_MEMORY_COLOR)], rows=1),
        edited("color-memory-again", "the same again: written all the same",
               ["color", "--cue", cue("memory"), "--color", str(CUE_MEMORY_COLOR)], changed=False, rows=1),
        edited("comment-hot", "a hot cue's comment",
               ["comment", "--cue", cue("hot-1"), "--comment", CUE_NAMES["hot"]], rows=1),
        edited("comment-hot-again", "the same again: written all the same",
               ["comment", "--cue", cue("hot-1"), "--comment", CUE_NAMES["hot"]], changed=False, rows=1),
        edited("comment-memory", "a memory cue's comment, a tab inside",
               ["comment", "--cue", cue("memory"), "--comment", CUE_NAMES["memory"]], rows=1),
        edited("comment-clear", "the hot cue's comment cleared",
               ["comment", "--cue", cue("hot-1"), "--comment", ""], rows=1),
        # The Active Loop on the set's own memory loops; the track's own
        # Active Loop, if it has one, goes back to a memory loop at the first.
        edited("active-on", "the Active Loop on, at the 4-beat loop", active("memory-loop-4", "on")),
        edited("active-other", "on at the half-beat loop: the first off", active("memory-loop-half", "on"), rows=2),
        edited("active-off", "off", active("memory-loop-half", "off"), rows=1),
        edited("active-off-again", "off again: nothing written", active("memory-loop-half", "off"),
               changed=False, rows=0),
        refused("active-point", "the Active Loop on a memory cue point: nothing written",
                active("memory", "on"), "wrong_kind"),
        refused("active-hot", "the Active Loop on a hot cue: nothing written", active("hot-1", "on"), "wrong_kind"),
        refused("active-hot-loop", "the Active Loop on a hot loop: nothing written",
                active("hot-loop", "on"), "wrong_kind"),
        edited("delete-hot", f"the hot cue on {p2} deleted", ["delete", "--cue", cue("hot-2")], rows=1),
        edited("delete-loop", "the 4-beat memory loop deleted", ["delete", "--cue", cue("memory-loop-4")], rows=1),
        refused("delete-again", "the hot cue again: no such cue, nothing written",
                ["delete", "--cue", cue("hot-2")], "not_found"),
        refused("past-p", "a hot cue on Q: nothing written", add("Q", spot()), "invalid_value"),
        refused("beats-3-2", f"a hot loop on {p5} of (3, 2) beats: nothing written",
                loop(p5, spot(), "3/2"), "invalid_value"),
        refused("loop-no-length", f"a hot loop on {p5} that ends where it starts: nothing written",
                loop(p5, spot(), length=0), "invalid_value"),
        refused("hot-color-outside", f"a hot cue color outside the picker, {outside}: nothing written",
                ["color", "--cue", cue("hot-1"), "--color", str(outside)], "invalid_value"),
        refused("comment-newline", "a comment with a line break: nothing written",
                ["comment", "--cue", cue("hot-1"), "--comment", CUE_NAMES["broken"]], "invalid_value"),
    ]
    if length_ms:
        steps.append(refused("past-end", f"a hot cue past the track's end ({length_ms // 1000} s): nothing written",
                             add(p5, length_ms + 1001), "invalid_value"))
    steps.append(refused("unknown-cue", f"a cue id no row has ({unknown}): nothing written",
                         ["comment", "--cue", unknown, "--comment", CUE_NAMES["hot"]], "not_found"))
    last = max(taken)
    if length_ms and last >= length_ms:
        die(f"track {track} is {length_ms // 1000} s long; the cue set needs {last // 1000 + 1} s")
    for i, s in enumerate(steps):
        s["index"] = i
    dump(out, {"track": track, "title": details.get("title"), "length_ms": length_ms, "unknown_cue": unknown,
               "pads": [p1, p2, p3, p4, p5], "picker": survey.get("hot_cue_colors"), "start": start,
               "steps": steps})


def cmd_cue_steps(plan_path):
    for s in load(plan_path)["steps"]:
        print(f"{s['index']}\t{s['name']}")


def cue_outcome(reports, i):
    return load_opt(os.path.join(reports, f"cue-{i}.json")).get("outcome") or {}


def made_cue(plan, reports, name):
    """The id of the cue an earlier step of the set made (or matched)."""
    i = next(s["index"] for s in plan["steps"] if s["name"] == name)
    cue = cue_outcome(reports, i).get("cue")
    if not cue:
        die(f"the step {name} made no cue: the steps after it cannot run")
    return cue


def resolved(plan, reports, value):
    return made_cue(plan, reports, value["cue_of"]) if isinstance(value, dict) else value


def cmd_cue_args(plan_path, index, reports):
    """The step's `cue` arguments, each ended by a NUL (a comment may hold a
    line break)."""
    plan = load(plan_path)
    step = plan["steps"][int(index)]
    sys.stdout.write("".join(f"{resolved(plan, reports, a)}\0" for a in step["args"]))


def cmd_cue_status(path):
    outcome = load_opt(path).get("outcome") or {}
    print(f"{outcome.get('status', 'none')}\t{outcome.get('rows') or 0}\t{outcome.get('cue') or '-'}")


def cues_read(path):
    """A `cues` read's list, by id; None when it gave none."""
    listed = load_opt(path).get("cues")
    return None if listed is None else {c.get("id"): c for c in listed}


def shown_cue(c):
    return {k: c.get(k) for k in CUE_FIELDS}


def pad_shift(pad, by):
    return PADS[PADS.index(pad) + by]


def expected_cues(change, o, before):
    """The track's cues after the change, from the cues before it and the
    outcome (what upstream chose: a new cue's id), as upstream's calls
    change them; and the problems with the outcome's own account."""
    op, problems = change["op"], []
    after = {i: dict(c) for i, c in before.items()}
    cue = change.get("cue")
    if op in ("add", "add_loop"):
        if o.get("matched"):
            return after, problems
        new = o.get("cue")
        if new in before:
            problems.append(f"the new cue {new} was there before")
        pad = change["pad"]
        after[new] = {"id": new, "kind": "memory" if pad == "memory" else "hot",
                      "pad": None if pad == "memory" else pad.upper(), "position_ms": change["at"],
                      "end_ms": change.get("out"), "active_loop": False, "beats": beats_shown(change.get("beats")),
                      "color": None, "comment": ""}
    elif op == "pad":
        p, q = before[cue]["pad"], change["pad"].upper()
        shifted = []
        if p != q:
            lo, hi, by = (q, p, 1) if q < p else (p, q, -1)
            for i, c in before.items():
                if i == cue or c.get("kind") != "hot" or not c.get("pad"):
                    continue
                if (lo <= c["pad"] < hi) if by == 1 else (lo < c["pad"] <= hi):
                    after[i]["pad"] = pad_shift(c["pad"], by)
                    shifted.append({"cue": i, "from": c["pad"], "to": after[i]["pad"]})
            after[cue]["pad"] = q
        got = sorted(o.get("shifted") or [], key=lambda s: (s.get("from"), s.get("cue")))
        if got != sorted(shifted, key=lambda s: (s["from"], s["cue"])):
            problems.append(f"shifted {o.get('shifted')}, the cues between the pads were {shifted}")
    elif op == "color":
        after[cue]["color"] = change["color"]
    elif op == "comment":
        after[cue]["comment"] = change["comment"]
    elif op == "active_loop":
        cleared = None
        if change["on"]:
            for i, c in before.items():
                if i != cue and c.get("active_loop"):
                    after[i]["active_loop"] = False
                    cleared = cleared or i
        after[cue]["active_loop"] = change["on"]
        if o.get("active_loop_cleared") != cleared:
            problems.append(f"active_loop_cleared {o.get('active_loop_cleared')!r}, the Active Loop before was {cleared!r}")
    elif op == "delete":
        after.pop(cue, None)
    return after, problems


def beats_shown(beats):
    """A beat length `n` or `a/b` as `cues` shows it: `(n, 1)` as `n`; none
    as None."""
    if not beats:
        return None
    numerator, _, denominator = beats.partition("/")
    return numerator if denominator in ("", "1") else beats


def beats_stored(beats):
    """`BeatLoopSize` as upstream stores a beat length: `(numerator << 16) |
    denominator`, 0 for none."""
    if not beats:
        return "0"
    numerator, _, denominator = beats.partition("/")
    return str((int(numerator) << 16) | int(denominator or 1))


def change_of(args):
    """A `cue` command line, as the checks read it."""
    op, flags = args[0], dict(zip(args[1::2], args[2::2]))
    change = {"op": "add_loop" if op == "loop" else op.replace("-", "_"), "cue": flags.get("--cue")}
    if op == "add":
        change.update(pad=flags["--pad"], at=int(flags["--at"]))
    elif op == "loop":
        change.update(pad=flags["--pad"], at=int(flags["--in"]), out=int(flags["--out"]), beats=flags.get("--beats"))
    elif op == "pad":
        change["pad"] = flags["--pad"]
    elif op == "color":
        change["color"] = None if flags["--color"] == "none" else int(flags["--color"])
    elif op == "comment":
        change["comment"] = flags["--comment"]
    elif op == "active-loop":
        change["on"] = flags["--state"] == "on"
    return change


def stored_color(kind, value):
    """`Color` (a memory cue) or `ColorTableIndex` (a hot one) as upstream
    stores a colour: none is 255 and 0."""
    if value is None:
        return "255" if kind == "memory" else "0"
    return str(value)


def check_cue_diff(plan, change, o, before, after, diff):
    """The diff against the step's snapshot: only the track's djmdCue rows
    the change writes, each in the columns it may write, and the counter."""
    if "tables" not in diff:
        return [f"no diff ({diff.get('error', 'the tool printed no tables')})"]
    if o.get("status") != "edited" or not o.get("rows"):
        if diff.get("identical"):
            return []
        names = [t["name"] for t in diff["tables"]] or ["the analysis files"]
        return [f"the library changed, but nothing was to be written: {', '.join(names)}"]
    problems = shape_problems(diff, CUE_TABLES, "a cue edit")
    tables = {t["name"]: t for t in diff["tables"]}
    problems += counter_problems(tables)
    rows = tables.get("djmdCue") or {}
    made, changed = rows.get("rows_added", []), rows.get("rows_changed", [])
    if rows.get("rows_removed"):
        problems.append("djmdCue: rows removed (a delete tombstones)")
    for r in made + [c.get("row") or {} for c in changed]:
        if r.get("ContentID") != plan["track"]:
            problems.append(f"djmdCue {r.get('ID')}: a row of track {r.get('ContentID')} written")
    op, cue = change["op"], change.get("cue")
    by_key = {c["key"]: c for c in changed}
    book = set(ROW_BOOKKEEPING)

    def only(c, columns):
        if not set(c["columns"]) <= columns | book:
            problems.append(f"djmdCue {c['key']}: {sorted(c['columns'])} changed, only {sorted(columns)} may")

    if op in ("add", "add_loop"):
        new = o.get("cue")
        kind = "memory" if change["pad"] == "memory" else "hot"
        loop = op == "add_loop"
        want = {"ID": new, "ContentID": plan["track"], "InMsec": str(change["at"]),
                "Kind": str(kind_number(change["pad"] if kind == "memory" else change["pad"].upper())),
                "OutMsec": str(change["out"]) if loop else None, "Comment": "",
                "Color": "255" if kind == "memory" else "-1", "ColorTableIndex": "0", "ActiveLoop": "0",
                "BeatLoopSize": beats_stored(change.get("beats")) if loop else None, "rb_local_deleted": "0"}
        if len(made) != 1 or changed:
            problems.append(f"djmdCue: {len(made)} rows made and {len(changed)} changed, expected one new row")
        else:
            got = {k: made[0].get(k) for k in want}
            if got != want:
                problems.append(f"djmdCue: the new row is {got}, expected {want}")
        written = len(made)
    else:
        if made:
            problems.append(f"djmdCue: {len(made)} rows made by a {op} change")
        if op == "pad":
            moved = {s["cue"]: s["to"] for s in o.get("shifted") or []}
            moved[cue] = change["pad"].upper()
            if set(by_key) != set(moved):
                problems.append(f"djmdCue: {sorted(by_key)} changed, the cue and the cues shifted are {sorted(moved)}")
            for k, c in by_key.items():
                only(c, {"Kind"})
                if k in moved and (c["columns"].get("Kind") or {}).get("db") != str(kind_number(moved[k])):
                    problems.append(f"djmdCue {k}: Kind {c['columns'].get('Kind')}, its pad is {moved[k]}")
        elif op in ("color", "comment"):
            kind = before[cue]["kind"]
            column = "Comment" if op == "comment" else "Color" if kind == "memory" else "ColorTableIndex"
            value = change["comment"] if op == "comment" else stored_color(kind, change["color"])
            if list(by_key) != [cue]:
                problems.append(f"djmdCue: {sorted(by_key)} changed, expected cue {cue} only")
            for c in by_key.values():
                only(c, {column})
                was = c["columns"].get(column)
                if o.get("changed") and (was or {}).get("db") != value:
                    problems.append(f"djmdCue {cue}: {column} {was}, expected {value!r}")
                if not o.get("changed") and was:
                    problems.append(f"djmdCue {cue}: {column} {was}, though nothing was to change")
        elif op == "active_loop":
            want = {cue: "4" if change["on"] else "0"}
            if o.get("active_loop_cleared"):
                want[o["active_loop_cleared"]] = "0"
            if set(by_key) != set(want):
                problems.append(f"djmdCue: {sorted(by_key)} changed, expected {sorted(want)}")
            for k, c in by_key.items():
                only(c, {"Kind"})
                if (c["columns"].get("Kind") or {}).get("db") != want.get(k):
                    problems.append(f"djmdCue {k}: Kind {c['columns'].get('Kind')}, expected {want.get(k)}")
        elif op == "delete":
            if list(by_key) != [cue] or not all(tombstoned(c) for c in by_key.values()):
                problems.append(f"djmdCue: {[(k, sorted(c['columns'])) for k, c in by_key.items()]} changed, expected cue {cue} tombstoned")
        written = len(changed)
    if o.get("rows") != written:
        problems.append(f"rows {o.get('rows')}, the diff shows {written} rows written")
    return problems


def cmd_check_cue(plan_path, index, reports):
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i]
    want = dict(step["expect"])
    printed = load_opt(os.path.join(reports, f"cue-{i}.json"))
    o = printed.get("outcome") or {}
    args = [resolved(plan, reports, a) for a in step["args"]]
    change = change_of(args)
    quick = load_opt(os.path.join(reports, f"cue-{i}-quick.json"))
    diff = load_opt(os.path.join(reports, f"cue-{i}-diff.json"))
    before = cues_read(os.path.join(reports, f"cue-{i}-cues-before.json"))
    after = cues_read(os.path.join(reports, f"cue-{i}-cues-after.json"))
    problems = []
    if "cue" in want:
        want["cue"] = resolved(plan, reports, want["cue"])
    if o.get("status") != want["status"]:
        detail = o.get("reason") or (o.get("error") or {}).get("message") or printed.get("error") or ""
        problems.append(f"expected {want['status']}, got {o.get('status')} {detail}".rstrip())
    for key in ("reason", "changed", "matched", "rows", "cue"):
        if key in want and o.get(key) != want[key]:
            problems.append(f"{key} is {o.get(key)!r}, expected {want[key]!r}")
    if o.get("status") == "edited" and change.get("cue") and o.get("cue") != change["cue"]:
        problems.append(f"the outcome names cue {o.get('cue')}, the change cue {change['cue']}")
    if not quick.get("ok"):
        problems.append(f"quick-check: {quick.get('quick_check') or quick.get('error') or 'no answer'}")
    problems += check_share(reports, f"cue-{i}")
    if before is None or after is None:
        problems.append("the track's cues were not read before and after the step")
    else:
        if o.get("status") == "edited":
            expect, wrong = expected_cues(change, o, before)
            problems += wrong
        else:
            expect = before
        shown_after = {k: shown_cue(c) for k, c in after.items()}
        shown_expect = {k: shown_cue(c) for k, c in expect.items()}
        if shown_after != shown_expect:
            moved = sorted(k for k in set(shown_after) | set(shown_expect) if shown_after.get(k) != shown_expect.get(k))
            problems.append(f"the track's cues read {[shown_after.get(k) for k in moved]}, "
                            f"expected {[shown_expect.get(k) for k in moved]}")
        if o.get("status") == "edited":
            cue = o.get("cue")
            adding = change["op"] in ("add", "add_loop")
            if not adding and o.get("before") != before.get(cue):
                problems.append(f"before is {o.get('before')}, the read before the step gives {before.get(cue)}")
            if adding and o.get("before") is not None:
                problems.append(f"an add's before is {o.get('before')}")
            # A match's after is the entry it matched; a delete's is none.
            if o.get("after") != after.get(cue):
                problems.append(f"after is {o.get('after')}, the read after the step gives {after.get(cue)}")
            # A hot colour reads as the picker names and paints it.
            got = after.get(cue) or {}
            if change["op"] == "color" and got.get("kind") == "hot" and change["color"] is not None:
                listed = next((c for c in plan.get("picker") or [] if c.get("color") == change["color"]), None)
                if not listed or (got.get("color_name"), got.get("color_rgb")) != (listed.get("color_name"),
                                                                                    listed.get("color_rgb")):
                    problems.append(f"the cue reads {got.get('color_name')!r} {got.get('color_rgb')!r}, "
                                    f"the picker gives {listed}")
        # The cue the step names (its outcome's), read on its own
        # (LibraryCopy::cue): the track's, as the list reads it; none when
        # the list has none.
        named = o.get("cue")
        if named:
            one = load_opt(os.path.join(reports, f"cue-{i}-cue.json"))
            info = after.get(named)
            if one.get("cue") != named or one.get("info") != info or \
                    one.get("track") != (plan["track"] if info else None):
                problems.append(f"cue {named} reads on its own as {one.get('info')} of track {one.get('track')!r}, "
                                f"the track's list gives {info}")
    problems += check_cue_diff(plan, change, o, before or {}, after or {}, diff)
    back = readback_by_id(load_opt(os.path.join(reports, f"cue-{i}-readback.json")))
    entry = back.get(plan["track"]) or {}
    if entry.get("details") is None:
        problems.append(f"track {plan['track']} no longer reads back as a track")
    elif after is not None and {c.get("id"): c for c in entry.get("cues") or []} != after:
        problems.append("the read-back's cues are not the cues read after the step")
    result = {"step": i, "name": step["name"], "about": step["about"], "outcome": o, "problems": problems}
    with open(os.path.join(reports, "cue-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(result, ensure_ascii=False) + "\n")
    print(f"{step['name']}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def survey_summary(survey):
    return {k: survey.get(k) for k in ("tracks_with_cues", "cue_rows", "cues_read", "hot", "memory", "loops",
                                        "unaddressable", "tracks_with_shared_pads")} | {
        "differences": sum(len(t.get("differences") or []) for t in survey.get("differences") or []),
        "unread": len(survey.get("unread") or [])}


def cmd_cue_report(plan_path, results_path, survey_before, survey_after, sums_before, sums_after, out, summary,
                   work, commit):
    """The cue report. The survey is a read of every track's cues: before the
    set, it says what the library held (on a copy of a real library, the
    rows rekordbox wrote: where they read differently from their columns,
    and the tracks whose live hot cues share a pad), and is reported only;
    after it, the set's track must read as its rows say."""
    plan, results = load(plan_path), load_lines(results_path)
    first, last = load(survey_before), load(survey_after)
    problems = [f"{r['name']}: {p}" for r in results for p in r["problems"]]
    if [r["name"] for r in results] != [s["name"] for s in plan["steps"]]:
        problems.append(f"the steps that ran: {[r['name'] for r in results]}")
    if load(sums_before) != load(sums_after):
        problems.append("a file under audio/ changed")
    for t in last.get("differences") or []:
        if t.get("track") == plan["track"]:
            problems.append(f"the survey after the set reads track {plan['track']}'s cues otherwise than its rows: "
                            f"{t.get('differences')}")
    for t in last.get("unread") or []:
        if t.get("track") == plan["track"]:
            problems.append(f"the survey after the set could not read track {plan['track']}'s cues: {t.get('error')}")
    report = {"work": work, "commit": commit, "track": plan["track"], "title": plan.get("title"),
              "pads": plan["pads"], "survey": {"before": survey_summary(first), "after": survey_summary(last),
                                               "differences": first.get("differences") or [],
                                               "shared_pads": first.get("shared_pads") or []},
              "steps": results, "problems": problems, "ok": not problems}
    dump(out, report)
    s = survey_summary(first)
    lines = [f"cue acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}",
             f"  track {plan['track']} ({plan.get('title')!r}), pads {', '.join(plan['pads'])}",
             f"  survey before the set: {s['tracks_with_cues']} tracks with cues, {s['cues_read']} cues "
             f"({s['hot']} hot, {s['memory']} memory, {s['loops']} loops); {s['differences']} read otherwise "
             f"than stored; {s['tracks_with_shared_pads']} tracks with two live hot cues on a pad"]
    for r in results:
        o = r["outcome"]
        if o.get("status") == "edited":
            what = f"{o.get('op')} cue {o.get('cue')} ({'changed' if o.get('changed') else 'unchanged'}, rows {o.get('rows')})"
            if o.get("matched"):
                what += ", matched"
            if o.get("shifted"):
                what += ", shifted " + ", ".join(f"{s['cue']} {s['from']}->{s['to']}" for s in o["shifted"])
        else:
            what = f"{o.get('status')} {o.get('reason') or ''}".rstrip()
        lines.append(f"  {r['name']}: {r['about']}")
        lines.append(f"    {what}")
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


# ---- USB export (usb.sh, take-stick.sh) -----------------------------------------------

USB_SECONDS = 10
USB_TRACKS = [("t1", 120.0), ("t2", 122.0), ("t3", 124.0), ("t4", 126.0), ("t5", 128.0), ("t6", 130.0),
              ("t7", 132.0), ("t8", 134.0)]
# The playlists usb.sh makes: the folder, two playlists in it, two at the top.
USB_PLAYLISTS = [("folder", "rbx-usb Folder", None, []), ("first", "rbx-usb First", "folder", ["t1", "t2", "t3"]),
                 ("second", "rbx-usb Second", "folder", ["t2", "t4"]), ("third", "rbx-usb Third", None, ["t6"]),
                 ("fourth", "rbx-usb Fourth", None, ["t7", "t8"])]
USB_STEPS = [
    ("empty-folder", "an empty folder: usb-show, the dry run, an export of the first playlist, usb-verify"),
    ("same-again", "the same export again: up to date, nothing written"),
    ("second-playlist", "a second playlist: the first re-exported with it"),
    ("export-track", "Export Track: a track in no playlist"),
    ("track-taken-out", "a track taken out of the first playlist in the copy, then an export: its audio removed"),
    ("cancel", "an export cancelled after a few progress events: the folder as before"),
    ("interrupted", "an export ended at publishing (its stage left), then at finalizing (its journal left): "
                    "usb-show says it needs recovery, the dry run would recover first, the next export recovers "
                    "and reads back"),
    ("refusals", "refusals that change nothing: a folder that is a link, the copy's own library/, a playlist "
                 "id not in the library"),
    ("missing-audio", "a track whose file is moved away, then an export: skipped and listed, the rest exported"),
]
# On a copy of a real stick (usb.sh --stick), steps 1 to 5.
USB_STICK_STEPS = 5


def cmd_usb_gen(folder, manifest):
    """usb.sh's tracks in audio/usb/: a short click track each, at its own
    tempo, each file new."""
    tracks = []
    for name, tempo in USB_TRACKS:
        path = os.path.join(folder, f"rbx usb {name[1:]}.wav")
        write_wav(path, click_pcm(tempo, USB_SECONDS))
        tracks.append({"name": name, "file": path, "bpm": tempo})
    dump(manifest, {"tracks": tracks})


def cmd_usb_files(manifest):
    for t in load(manifest)["tracks"]:
        print(f"{t['name']}\t{t['file']}")


def cmd_usb_playlists():
    """<key> TAB <name> TAB <parent key or -> TAB <track names, space-separated> per playlist usb.sh makes."""
    for key, name, parent, tracks in USB_PLAYLISTS:
        print(f"{key}\t{name}\t{parent or '-'}\t{' '.join(tracks)}")


def cmd_usb_plan(manifest, ids_path, tree_path, stick, out):
    """The USB set (usb.sh): the tracks and playlists it made, by name and
    id, an id no playlist or folder of the tree has, and the steps."""
    ids = {}
    for line in load_lines_tsv(ids_path):
        kind, name, value = line
        ids.setdefault(kind, {})[name] = value
    tracks = {}
    for t in load(manifest)["tracks"]:
        if t["name"] not in ids.get("track", {}):
            die(f"no id for track {t['name']}")
        tracks[t["name"]] = {"id": ids["track"][t["name"]], "file": t["file"],
                             "base": os.path.basename(t["file"])}
    playlists = {}
    for key, name, parent, members in USB_PLAYLISTS:
        if key not in ids.get("playlist", {}):
            die(f"no id for playlist {key}")
        playlists[key] = {"id": ids["playlist"][key], "name": name, "parent": parent, "tracks": members}
    taken = {str(n.get("id")) for n in load(tree_path).get("playlists") or []}
    unknown = 999999999
    while str(unknown) in taken:
        unknown -= 1
    steps = [{"name": n, "about": a} for n, a in USB_STEPS]
    if stick != "-":
        steps = steps[:USB_STICK_STEPS]
        steps[0]["about"] = ("the stick's copy: usb-show, the dry run, an export of the first playlist, "
                             "usb-verify")
    dump(out, {"stick": None if stick == "-" else stick, "tracks": tracks, "playlists": playlists,
               "unknown_playlist": str(unknown), "steps": steps})


def load_lines_tsv(path):
    with open(path, encoding="utf-8") as f:
        return [line.rstrip("\n").split("\t") for line in f if line.strip()]


def cmd_usb_steps(plan_path):
    for i, s in enumerate(load(plan_path)["steps"], 1):
        print(f"{i}\t{s['name']}")


def cmd_usb_value(plan_path, dotted):
    """One value of the plan (`tracks.t1.id`, `playlists.first.id`, ...)."""
    value = load(plan_path)
    for part in dotted.split("."):
        value = value[part]
    print(value)


def listing_of(path):
    """A usb-list answer by path; None when there is none."""
    entries = load_opt(path).get("entries")
    if entries is None:
        return None
    return {e["path"]: e for e in entries}


def entry_shown(e):
    """What a listing compares of an entry: a folder by its presence (its
    time moves when an export makes and removes its stage in it), anything
    else by type, size, time, SHA-256 and link target."""
    if e.get("type") == "dir":
        return ("dir",)
    return (e.get("type"), e.get("size"), e.get("mtime_ns"), e.get("sha256"), e.get("target"))


def listing_changes(before, after):
    added = sorted(set(after) - set(before))
    removed = sorted(set(before) - set(after))
    changed = sorted(p for p in set(before) & set(after) if entry_shown(before[p]) != entry_shown(after[p]))
    return {"added": added, "changed": changed, "removed": removed}


def audio_on(listing):
    """The audio files' names on the folder (under Contents/)."""
    return sorted(os.path.basename(p) for p, e in listing.items()
                  if e.get("type") == "file" and p.startswith("Contents/") and p.endswith(".wav"))


def cmd_check_usb(plan_path, index, reports):
    """One step of the USB set against its expectations (the files
    usb-<step>-*.json the step wrote); appends its result to
    usb-results.jsonl. On a stick's copy, what a stick held before is not
    known: each export must not fail and may be refused only as upstream
    refuses a folder as it is (`conflict`: another library's export, two
    libraries that disagree, edits made on a player), an export must read
    back, a refusal and an export with nothing to do must leave the folder
    as it was, and step 2 must be up to date when step 1 exported."""
    plan = load(plan_path)
    i = int(index)
    step = plan["steps"][i - 1]
    name = step["name"]
    stick = plan.get("stick") is not None
    tracks, lists = plan["tracks"], plan["playlists"]
    base = lambda t: tracks[t]["base"]
    problems = []

    def j(part):
        path = os.path.join(reports, f"usb-{i}-{part}.json")
        value = load_opt(path)
        if not value:
            problems.append(f"{part}: no JSON answer")
        return value

    def outcome(part):
        return j(part).get("outcome") or {}

    def status(o, want, part, **fields):
        if o.get("status") != want:
            detail = o.get("reason") or (o.get("error") or {}).get("message") or ""
            problems.append(f"{part}: expected {want}, got {o.get('status')} {detail}".rstrip())
            return
        for key, value in fields.items():
            if o.get(key) != value:
                problems.append(f"{part}: {key} is {o.get(key)!r}, expected {value!r}")

    def read_back(o, part):
        if o.get("status") != "exported":
            return
        rb = o.get("read_back") or {}
        if rb.get("problems"):
            problems.append(f"{part}: the read-back found {rb.get('problems')}")
        if rb.get("source") != "unchanged":
            problems.append(f"{part}: the read-back says the source is {rb.get('source')}")
        if rb.get("leftovers") != "none":
            problems.append(f"{part}: the read-back found leftovers")

    def no_failure(part):
        o = outcome(part)
        if o.get("status") == "failed":
            problems.append(f"{part}: failed: {(o.get('error') or {}).get('message')}")
        read_back(o, part)
        return o

    before = listing_of(os.path.join(reports, f"usb-{i}-before.json"))
    after = listing_of(os.path.join(reports, f"usb-{i}-after.json"))
    if before is None or after is None:
        problems.append("usb/ was not listed before and after the step")
        before, after = before or {}, after or {}
    changes = listing_changes(before, after)

    def unchanged(what="usb/", b=None, a=None):
        c = changes if b is None else listing_changes(b, a)
        if c["added"] or c["changed"] or c["removed"]:
            problems.append(f"{what} changed: {c}")

    def audio_is(want):
        got = audio_on(after)
        if got != sorted(base(t) for t in want):
            problems.append(f"the audio on the folder is {got}, expected {sorted(base(t) for t in want)}")

    if stick:
        exports = sorted(p[len(f"usb-{i}-"):-len(".json")] for p in os.listdir(reports)
                         if p.startswith(f"usb-{i}-export") and p.endswith(".json"))
        if not exports:
            problems.append("no export ran")
        outs = [no_failure(p) for p in exports]
        for part, o in zip(exports, outs):
            if o.get("status") == "refused" and o.get("reason") != "conflict":
                problems.append(f"{part}: refused {o.get('reason')}: {o.get('message')}")
            if o.get("status") not in ("exported", "refused"):
                problems.append(f"{part}: {o.get('status') or 'no outcome'}")
        if all(o.get("status") == "refused" or o.get("up_to_date") for o in outs):
            unchanged()
        if name == "same-again":
            first = load_opt(os.path.join(reports, "usb-1-export.json")).get("outcome") or {}
            if first.get("status") == "exported" and not (outs and outs[0].get("up_to_date")):
                problems.append("the same export again is not up to date")
        if name == "track-taken-out":
            status(j("remove").get("outcome") or {}, "edited", "remove", changed=True)
    elif name == "empty-folder":
        status({"status": j("show").get("state")}, "empty", "usb-show before")
        p = j("preview").get("preview") or {}
        if p.get("verdict") != "would_export" or (p.get("counts") or {}).get("tracks_new") != 3:
            problems.append(f"the dry run: {p.get('verdict')}, {p.get('counts')}")
        o = outcome("export")
        status(o, "exported", "export", up_to_date=False, tracks_added=3, skipped=[], recovered=False)
        read_back(o, "export")
        v = j("verify")
        if not v.get("ok") or v.get("tracks") != 3 or v.get("audio_present") != 3:
            problems.append(f"usb-verify: ok {v.get('ok')}, tracks {v.get('tracks')}, errors {v.get('errors')}")
        s = j("show-after")
        if (s.get("state"), s.get("writer"), s.get("this_library")) != ("export", "rbxport", True):
            problems.append(f"usb-show after: {s.get('state')}, {s.get('writer')}, this library {s.get('this_library')}")
        audio_is(["t1", "t2", "t3"])
    elif name == "same-again":
        status(outcome("export"), "exported", "export", up_to_date=True, tracks_added=0)
        unchanged()
    elif name == "second-playlist":
        sel = {p.get("id"): p.get("origin") for p in ((j("preview").get("preview") or {}).get("selection") or {})
               .get("playlists") or []}
        if sel.get(lists["first"]["id"]) != "held" or sel.get(lists["second"]["id"]) != "asked":
            problems.append(f"the dry run's selection: {sel}, expected the first held and the second asked")
        o = outcome("export")
        status(o, "exported", "export", up_to_date=False, tracks_added=1)
        read_back(o, "export")
        names = {p.get("name") for p in j("show-after").get("playlists") or []}
        for key in ("folder", "first", "second"):
            if lists[key]["name"] not in names:
                problems.append(f"usb-show after does not list {lists[key]['name']}")
        audio_is(["t1", "t2", "t3", "t4"])
    elif name == "export-track":
        o = outcome("export")
        status(o, "exported", "export", up_to_date=False, tracks_added=1)
        read_back(o, "export")
        if tracks["t5"]["id"] not in (j("show-after").get("loose") or []):
            problems.append(f"usb-show after: track {tracks['t5']['id']} is not in no playlist")
        audio_is(["t1", "t2", "t3", "t4", "t5"])
    elif name == "track-taken-out":
        status(j("remove").get("outcome") or {}, "edited", "remove", changed=True)
        o = outcome("export")
        status(o, "exported", "export", removed=1, tracks_added=0)
        read_back(o, "export")
        audio_is(["t1", "t2", "t4", "t5"])
    elif name == "cancel":
        o = outcome("export")
        status(o, "cancelled", "export", recovered=False, recovery_pending=False)
        if o.get("folder_changed") not in ({"added": [], "changed": [], "removed": []}, None):
            problems.append(f"the cancel reports a change: {o.get('folder_changed')}")
        unchanged()
    elif name == "interrupted":
        a = j("export-a")
        if a.get("aborted_at") != "publishing":
            problems.append(f"the first run was not ended at publishing: {a.get('aborted_at') or a.get('outcome')}")
        mid = listing_of(os.path.join(reports, f"usb-{i}-after-a.json")) or {}
        if not any(p.startswith(".rbxport-staging-") and "/" not in p for p in mid):
            problems.append("the run ended at publishing left no stage")
        if j("show-a").get("state") != "export":
            problems.append(f"usb-show after the first run: {j('show-a').get('state')}, expected export")
        b = j("export-b")
        if b.get("aborted_at") != "finalizing":
            problems.append(f"the second run was not ended at finalizing: {b.get('aborted_at') or b.get('outcome')}")
        if j("show-b").get("state") != "recovery_pending":
            problems.append(f"usb-show after the second run: {j('show-b').get('state')}, expected recovery_pending")
        if (j("preview-b").get("preview") or {}).get("verdict") != "would_recover_first":
            problems.append(f"the dry run after it: {(j('preview-b').get('preview') or {}).get('verdict')}")
        o = outcome("export-c")
        status(o, "exported", "export-c", recovered=True)
        read_back(o, "export-c")
        if any(p.startswith((".rbxport-staging-", ".rbxport-publication")) for p in after):
            problems.append("a stage or a journal is left")
        v = j("verify-c")
        if not v.get("ok"):
            problems.append(f"usb-verify after the recovery: {v.get('errors')}")
        audio_is(["t1", "t2", "t4", "t5", "t6"])
    elif name == "refusals":
        for part, reason in (("export-link", "target_unsafe"), ("export-library", "target_unsafe"),
                             ("export-unknown", "not_found")):
            status(outcome(part), "refused", part, reason=reason, recovered=False)
        lb = listing_of(os.path.join(reports, f"usb-{i}-library-before.json"))
        la = listing_of(os.path.join(reports, f"usb-{i}-library-after.json"))
        if lb is None or la is None:
            problems.append("library/ was not listed before and after the step")
        else:
            unchanged("library/", lb, la)
        unchanged()
    elif name == "missing-audio":
        missing = [m.get("id") for m in (j("preview").get("preview") or {}).get("missing") or []]
        if missing != [tracks["t7"]["id"]]:
            problems.append(f"the dry run's missing tracks: {missing}, expected [{tracks['t7']['id']}]")
        o = outcome("export")
        status(o, "exported", "export", tracks_added=1)
        read_back(o, "export")
        skipped = [s.get("id") for s in o.get("skipped") or []]
        if skipped != [tracks["t7"]["id"]]:
            problems.append(f"skipped: {skipped}, expected [{tracks['t7']['id']}]")
        if not j("verify").get("ok"):
            problems.append(f"usb-verify: {j('verify').get('errors')}")
        audio_is(["t1", "t2", "t4", "t5", "t6", "t8"])
    result = {"step": i, "name": name, "about": step["about"], "changes": changes, "problems": problems}
    with open(os.path.join(reports, "usb-results.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps(result, ensure_ascii=False) + "\n")
    print(f"{name}: {'ok' if not problems else 'MISMATCH: ' + '; '.join(problems)}")
    sys.exit(0 if not problems else 1)


def key_names(path):
    return {r.get("name") for r in load_opt(path).get("rows") or []}


def cmd_usb_report(plan_path, results_path, audio_before, audio_after, share_before, share_after, keys_before,
                   keys_after, out, summary, work, commit):
    """The USB report: each step's result, the djmdKey rows the adds made
    (an analysed click track may make one), and the audio and the share
    folder as they were before the first step."""
    plan, results = load(plan_path), load_lines(results_path)
    problems = [f"{r['name']}: {p}" for r in results for p in r["problems"]]
    if [r["name"] for r in results] != [s["name"] for s in plan["steps"]]:
        problems.append(f"the steps that ran: {[r['name'] for r in results]}")
    if load(audio_before) != load(audio_after):
        problems.append("a file under audio/ changed")
    if load(share_before) != load(share_after):
        problems.append("a file under library/share/ changed during the steps")
    made = sorted(key_names(keys_after) - key_names(keys_before))
    report = {"work": work, "commit": commit, "stick": plan.get("stick"),
              "tracks": {k: v["id"] for k, v in plan["tracks"].items()},
              "playlists": {k: v["id"] for k, v in plan["playlists"].items()},
              "djmd_key_rows_made": made, "steps": results, "problems": problems, "ok": not problems}
    dump(out, report)
    lines = [f"USB acceptance of {work} at {commit}: {'OK' if not problems else 'MISMATCH'}"]
    if plan.get("stick"):
        lines.append(f"  on a copy of the stick {plan['stick']}")
    for r in results:
        c = r["changes"]
        lines.append(f"  {r['name']}: {r['about']}")
        lines.append(f"    usb/: {len(c['added'])} added, {len(c['changed'])} changed, {len(c['removed'])} removed"
                     + ("" if not r["problems"] else f"; {len(r['problems'])} problem(s)"))
    lines += [f"  PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    write_text(summary, text)
    sys.stdout.write(text)
    sys.exit(0 if not problems else 1)


def cmd_stick_listing(folder, out):
    """Every entry under a stick's folder, nothing followed: its type, size,
    modification time and, for a file, its SHA-256 (take-stick.sh, before
    and after the copy, and of the copy). Exit 1 when it holds anything but
    files and folders: a link, a FIFO, a device."""
    entries, odd = [], []
    for here, dirs, files in os.walk(folder):
        dirs.sort()
        for name in sorted(dirs) + sorted(files):
            path = os.path.join(here, name)
            st = os.lstat(path)
            rel = os.path.relpath(path, folder)
            if stat.S_ISDIR(st.st_mode):
                entries.append({"path": rel, "type": "dir"})
            elif stat.S_ISREG(st.st_mode):
                entries.append({"path": rel, "type": "file", "size": st.st_size, "mtime_ns": st.st_mtime_ns,
                                "sha256": sha_file(path)})
            else:
                odd.append(rel)
        dirs[:] = [d for d in dirs if not os.path.islink(os.path.join(here, d))]
    entries.sort(key=lambda e: e["path"])
    dump(out, {"entries": entries, "not_copied": sorted(odd)})
    if odd:
        die(f"{folder} holds what is neither a file nor a folder: {sorted(odd)[:5]}")


def cmd_same_stick(before_path, after_path):
    """Two listings of a stick's folder, or of it and its copy, are equal:
    the same paths, types, sizes, times and SHA-256s."""
    if load(before_path)["entries"] != load(after_path)["entries"]:
        die("the listings differ")


def cmd_stick_json(out, name, source, listing_path, commit, taken):
    entries = load(listing_path)["entries"]
    files = [e for e in entries if e["type"] == "file"]
    roots = sorted(r for r in ("PIONEER", ".PIONEER") if any(e["path"] == r for e in entries))
    dump(out, {"name": name, "source": source, "taken": taken, "commit": commit, "folder": "folder",
               "roots": roots, "files": len(files), "bytes": sum(e["size"] for e in files),
               "entries": entries})


COMMANDS = {
    "field": (cmd_field, 2),
    "same-source": (cmd_same_source, 2),
    "base-json": (cmd_base_json, 8),
    "fixture-base-json": (cmd_fixture_base_json, 7),
    "gen-audio": (cmd_gen_audio, None),
    "steps": (cmd_steps, 1),
    "ids": (cmd_ids, 1),
    "check-add": (cmd_check_add, 4),
    "report": (cmd_report, 9),
    "layout": (cmd_layout, 1),
    "checklist": (cmd_checklist, 4),
    "returned-report": (cmd_returned_report, 3),
    "audio-sums": (cmd_audio_sums, 2),
    "audio-facts": (cmd_audio_facts, 2),
    "edit-plan": (cmd_edit_plan, 6),
    "edit-steps": (cmd_edit_steps, 1),
    "edit-args": (cmd_edit_args, 2),
    "key-tag": (cmd_key_tag, 3),
    "check-edit": (cmd_check_edit, 4),
    "edit-report": (cmd_edit_report, 8),
    "delete-status": (cmd_delete_status, 1),
    "check-delete": (cmd_check_delete, 4),
    "delete-report": (cmd_delete_report, 8),
    "playlist-plan": (cmd_playlist_plan, 4),
    "playlist-steps": (cmd_playlist_steps, 1),
    "playlist-args": (cmd_playlist_args, 3),
    "playlist-status": (cmd_playlist_status, 1),
    "check-playlist": (cmd_check_playlist, 3),
    "playlist-report": (cmd_playlist_report, 8),
    "gen-images": (cmd_gen_images, 1),
    "tree-sums": (cmd_tree_sums, 2),
    "trap-name": (cmd_trap_name, 1),
    "trap-listing": (cmd_trap_listing, 2),
    "artwork-tracks": (cmd_artwork_tracks, 3),
    "artwork-plan": (cmd_artwork_plan, 6),
    "artwork-steps": (cmd_artwork_steps, 1),
    "artwork-args": (cmd_artwork_args, 2),
    "artwork-check-paths": (cmd_artwork_check_paths, 1),
    "check-images": (cmd_check_images, 2),
    "artwork-status": (cmd_artwork_status, 1),
    "check-artwork": (cmd_check_artwork, 3),
    "artwork-report": (cmd_artwork_report, 10),
    "gen-reload": (cmd_gen_reload, 3),
    "reload-files": (cmd_reload_files, 1),
    "file-facts": (cmd_file_facts, 2),
    "watch": (cmd_watch, 3),
    "reload-plan": (cmd_reload_plan, 7),
    "reload-steps": (cmd_reload_steps, 1),
    "reload-prep": (cmd_reload_prep, 2),
    "reload-status": (cmd_reload_status, 1),
    "check-reload": (cmd_check_reload, 3),
    "reload-report": (cmd_reload_report, 9),
    "cue-track": (cmd_cue_track, 1),
    "cue-plan": (cmd_cue_plan, 4),
    "cue-steps": (cmd_cue_steps, 1),
    "cue-args": (cmd_cue_args, 3),
    "cue-status": (cmd_cue_status, 1),
    "check-cue": (cmd_check_cue, 3),
    "cue-report": (cmd_cue_report, 10),
    "usb-gen": (cmd_usb_gen, 2),
    "usb-files": (cmd_usb_files, 1),
    "usb-playlists": (cmd_usb_playlists, 0),
    "usb-plan": (cmd_usb_plan, 5),
    "usb-steps": (cmd_usb_steps, 1),
    "usb-value": (cmd_usb_value, 2),
    "check-usb": (cmd_check_usb, 3),
    "usb-report": (cmd_usb_report, 12),
    "stick-listing": (cmd_stick_listing, 2),
    "same-stick": (cmd_same_stick, 2),
    "stick-json": (cmd_stick_json, 6),
}


def main(argv):
    if not argv or argv[0] not in COMMANDS:
        die(__doc__, 2)
    fn, n = COMMANDS[argv[0]]
    args = argv[1:]
    if n is not None and len(args) != n:
        die(f"{argv[0]} takes {n} arguments", 2)
    if n is None and len(args) < 4:
        die(f"{argv[0]} takes at least 4 arguments", 2)
    fn(*args)


if __name__ == "__main__":
    main(sys.argv[1:])
