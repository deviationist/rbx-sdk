# Audio fixtures

One second of a 440 Hz sine, mono, 44.1 kHz, **no tags**. Generated with
ffmpeg from the distribution's packages (a one-off tool, not a dependency).
No recorded or copyrighted audio. WAV and AIFF are 8-bit to keep the folder
small. `tests/fixtures_untagged.rs` asserts from the raw bytes that none of
them carries a tag; ffmpeg writes an ID3v2 header into an MP3 unless told not
to, so the MP3 flags below matter.

Every command shares:

```
c=(-hide_banner -loglevel error -y -f lavfi -i sine=frequency=440:duration=1:sample_rate=44100
   -ac 1 -map_metadata -1 -fflags +bitexact -flags:a +bitexact)
```

then, one per file:

```
ffmpeg "${c[@]}" -c:a libmp3lame -b:a 64k -id3v2_version 0 -write_id3v1 0 tone.mp3
ffmpeg "${c[@]}" -c:a pcm_s8 -write_id3v2 0 -f aiff tone.aiff
ffmpeg "${c[@]}" -c:a flac tone.flac
ffmpeg "${c[@]}" -c:a pcm_u8 -write_bext 0 tone.wav
ffmpeg "${c[@]}" -c:a aac -b:a 64k tone-aac.m4a
ffmpeg "${c[@]}" -c:a alac tone-alac.m4a
```

`tone-aac.mp4` is not encoded again: it is a **stream copy** of
`tone-aac.m4a` into an MP4 container, so both files hold the same AAC packets
and decode to the same samples:

```
ffmpeg -hide_banner -loglevel error -y -i tone-aac.m4a -map_metadata -1 -fflags +bitexact -c copy -f mp4 tone-aac.mp4
```

It is there for the name: upstream's import reads tags only from the
extensions it lists, and `.mp4` is not one of them, while the decoder goes by
content.

The bytes are embedded in `rbx_sdk::testing::audio_fixture` (feature
`test-support`), so a crate that depends on the SDK by git can use them.
