#!/usr/bin/env python3
"""The test-copy scripts' helper: generated audio and the JSON the dev tool
prints (scripts/testcopy/, docs/library-edits.md, *Test copies*).

Standard library only. Run as `python3 -I -B tc.py <command> ...` (the
scripts' `tc_py`): isolated mode, no bytecode written. It writes only the
files named on its command line, which the scripts check are inside the
test-copy root.

Commands:
  field <json> <path>                    print one value (dotted path, list indexes as numbers)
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
"""
import json
from array import array
import math
import os
import struct
import sys
import unicodedata
import wave

RATE = 44100
SECONDS = 90


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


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
            value = value[int(part)]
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
    how the library was made and the passphrase file new-work.sh carries over.
    The fields new-work.sh and pack.sh read are the same as a copy's."""
    record, quick = load(record_path), load(quick_path)
    dump(out, {
        "name": name,
        "fixture": True,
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
