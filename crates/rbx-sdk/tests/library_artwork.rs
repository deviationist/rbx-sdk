//! The artwork reads: a track's artwork path (`TrackDetails::artwork_path`)
//! on a fixture library (`testing::fixture_library`, the `ImagePath` set
//! through `testing::fixture_sql`), and the image check
//! (`check_artwork_image`) on generated images in a temp folder, each of its
//! refusals and the facts of an image it takes. Nothing outside the temp
//! folders is read or written. Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use rbx_sdk::testing::{
    fixture_library, fixture_sql, jpeg_image, png_image, tiny_jpeg, tiny_png, LibrarySpec,
    FIXTURE_PASSPHRASE,
};
use rbx_sdk::{
    check_artwork_image, ArtworkFormat, ArtworkImageReason, ArtworkImageRefusal, LibraryCopy,
    LibraryOptions, TrackOutcome, LIBRARY_SCHEMA_VERSION, MAX_ARTWORK_BYTES,
};

// ---------------------------------------------------------------------------
// The artwork path
// ---------------------------------------------------------------------------

const ARTWORK: &str = "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png";

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

/// The fixture with its first track's `ImagePath` set, its second's `""`;
/// the third's stays `NULL`, as the fixture stores it. Returns the ids too.
fn fixture() -> (tempfile::TempDir, PathBuf, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let spec = LibrarySpec::default();
    let master = fixture_library(dir.path(), &spec).unwrap();
    let ids = [0, 1, 2].map(|i| spec.tracks[i].id.clone());
    fixture_sql(
        &master,
        &format!(
            "UPDATE djmdContent SET ImagePath = '{ARTWORK}' WHERE ID = '{}';
             UPDATE djmdContent SET ImagePath = '' WHERE ID = '{}';",
            ids[0], ids[1]
        ),
    )
    .unwrap();
    (dir, master, ids)
}

#[test]
fn the_details_give_the_stored_artwork_path_and_none_for_none() {
    let (_dir, master, ids) = fixture();
    let copy = LibraryCopy::open(&master, &options()).unwrap();
    let path = |id: &str| copy.track(id).unwrap().artwork_path;
    // As stored, share-relative; the file it names is not looked at (the
    // fixture's share has none).
    assert_eq!(path(&ids[0]).as_deref(), Some(ARTWORK));
    assert_eq!(path(&ids[1]), None, "an empty ImagePath");
    assert_eq!(path(&ids[2]), None, "a NULL ImagePath");
    // Every read of a track's details gives it.
    let outcomes = copy.tracks_by_id(&ids);
    let paths: Vec<Option<String>> = outcomes
        .into_iter()
        .map(|o| match o {
            TrackOutcome::Found(d) => d.artwork_path,
            TrackOutcome::Failed(f) => panic!("{f:?}"),
        })
        .collect();
    assert_eq!(paths, [Some(ARTWORK.to_string()), None, None]);
}

#[test]
fn the_artwork_path_is_upstreams_index_read() {
    let (_dir, master, ids) = fixture();
    // Upstream's own reads of the same library: the index the app's Artwork
    // tab asks (`artwork_path_of`), and the row as stored.
    let location = rbl_db::LibraryLocation {
        master_db: master.clone(),
        share_root: master.parent().unwrap().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _) = rbl_index::load(&db).unwrap();
    let copy = LibraryCopy::open(&master, &options()).unwrap();
    for id in &ids {
        let upstream = index.artwork_path_of(id).filter(|p| !p.is_empty());
        assert_eq!(
            copy.track(id).unwrap().artwork_path.as_deref(),
            upstream,
            "{id}"
        );
    }
    assert_eq!(index.artwork_path_of(&ids[0]), Some(ARTWORK));
}

// ---------------------------------------------------------------------------
// The image check
// ---------------------------------------------------------------------------

/// A 2×1 PNG (a red and a blue pixel), built by hand with its CRCs, so its
/// SHA-256 is known: `7c12c1f9…adfdfe`.
const FIXED_PNG: [u8; 70] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8,
    0xDD, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0xF8, 0xCF, 0x00, 0x04,
    0xFF, 0x01, 0x07, 0x00, 0x01, 0xFF, 0x3D, 0x7D, 0x8C, 0x49, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn refusal(path: &Path) -> ArtworkImageRefusal {
    match check_artwork_image(path) {
        Ok(image) => panic!("{} was taken: {image:?}", path.display()),
        Err(refusal) => refusal,
    }
}

fn reason(path: &Path) -> ArtworkImageReason {
    refusal(path).reason
}

#[test]
fn a_relative_path_is_refused_first() {
    for name in ["cover.png", "covers/cover.jpg", "./cover.gif", "../x"] {
        let r = refusal(Path::new(name));
        assert_eq!(r.reason, ArtworkImageReason::NotAbsolute, "{name}");
        assert!(r.message.starts_with(name), "{}", r.message);
    }
}

#[test]
fn an_extension_upstream_does_not_take_is_refused_with_its_message_before_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let gif = write(
        dir.path(),
        "cover.gif",
        b"GIF89a\x01\x00\x01\x00\x00\x00\x00;",
    );
    for path in [
        gif,
        // Not there, a folder, no extension: the name alone refuses them.
        dir.path().join("missing.webp"),
        dir.path().to_path_buf(),
        dir.path().join("cover"),
        dir.path().join("cover.png.txt"),
        dir.path().join(".png"),
    ] {
        let r = refusal(&path);
        assert_eq!(r.reason, ArtworkImageReason::NotJpegOrPng);
        // Upstream's message (`set_artwork`), word for word.
        assert_eq!(
            r.message,
            format!("{} is not a JPEG or PNG", path.display())
        );
    }
}

#[test]
fn what_is_not_a_regular_file_is_refused_from_its_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.png");
    assert_eq!(reason(&missing), ArtworkImageReason::NotAFile);
    assert!(refusal(&missing).message.contains("does not exist"));
    // Under a file, as if it were a folder.
    let file = write(dir.path(), "file.png", &FIXED_PNG);
    assert_eq!(
        reason(&file.join("inner.png")),
        ArtworkImageReason::NotAFile
    );
    let folder = dir.path().join("folder.jpg");
    fs::create_dir(&folder).unwrap();
    assert_eq!(reason(&folder), ArtworkImageReason::NotAFile);
    #[cfg(unix)]
    {
        // A link to a device: followed, and refused by its type.
        let device = dir.path().join("null.png");
        std::os::unix::fs::symlink("/dev/null", &device).unwrap();
        assert_eq!(reason(&device), ArtworkImageReason::NotAFile);
        // A dangling link.
        let dangling = dir.path().join("dangling.png");
        std::os::unix::fs::symlink(dir.path().join("gone.png"), &dangling).unwrap();
        assert_eq!(reason(&dangling), ArtworkImageReason::NotAFile);
    }
}

/// A FIFO named `x.jpg` is refused without being opened: an open for
/// reading would block until a writer came. The check runs on its own
/// thread, so a check that opened it fails this test instead of hanging it.
#[cfg(unix)]
#[test]
fn a_fifo_is_refused_without_being_opened() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("x.jpg");
    // `mkfifo(1)`: on Linux and macOS alike (rustix has no mkfifoat on macOS).
    assert!(std::process::Command::new("mkfifo")
        .arg("-m")
        .arg("600")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let (tx, rx) = mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        let _ = tx.send(check_artwork_image(&path));
    });
    let outcome = rx
        .recv_timeout(Duration::from_secs(20))
        .expect("the check of a FIFO returns without blocking");
    let r = outcome.unwrap_err();
    assert_eq!(r.reason, ArtworkImageReason::NotAFile);
    assert_eq!(
        r.message,
        format!("{} is not a regular file", fifo.display())
    );
}

#[test]
fn an_image_over_32_mib_is_refused_by_its_size() {
    let dir = tempfile::tempdir().unwrap();
    // Sparse: 32 MiB and one byte, a PNG signature first.
    let big = write(dir.path(), "big.png", b"\x89PNG\r\n\x1a\n");
    fs::OpenOptions::new()
        .write(true)
        .open(&big)
        .unwrap()
        .set_len(MAX_ARTWORK_BYTES + 1)
        .unwrap();
    let r = refusal(&big);
    assert_eq!(r.reason, ArtworkImageReason::TooLarge);
    assert!(
        r.message
            .contains(&format!("{} bytes", MAX_ARTWORK_BYTES + 1)),
        "{}",
        r.message
    );
    // At exactly 32 MiB the size passes, and the next check speaks: the
    // signature is there, the bytes do not decode.
    fs::OpenOptions::new()
        .write(true)
        .open(&big)
        .unwrap()
        .set_len(MAX_ARTWORK_BYTES)
        .unwrap();
    assert_eq!(reason(&big), ArtworkImageReason::Undecodable);
    assert_eq!(MAX_ARTWORK_BYTES, 32 * 1024 * 1024);
}

#[test]
fn bytes_that_are_not_the_extensions_format_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        ("png-bytes.jpg", png_image(30, 10)),
        ("png-bytes.JPEG", png_image(30, 10)),
        ("jpeg-bytes.png", jpeg_image(30, 10)),
        ("text.png", b"not an image\n".to_vec()),
        ("text.jpg", b"not an image\n".to_vec()),
        ("empty.png", Vec::new()),
        (
            "gif-bytes.png",
            b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec(),
        ),
    ] {
        let path = write(dir.path(), name, &bytes);
        assert_eq!(reason(&path), ArtworkImageReason::WrongSignature, "{name}");
    }
}

#[test]
fn a_signature_that_does_not_decode_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut broken_png = b"\x89PNG\r\n\x1a\n".to_vec();
    broken_png.extend_from_slice(b"not the chunks a PNG has");
    let mut cut_png = png_image(300, 100);
    cut_png.truncate(cut_png.len() / 2);
    for (name, bytes) in [
        ("broken.png", broken_png),
        ("cut.png", cut_png),
        // JPEG markers only: SOI, a JFIF APP0, EOI, no image.
        ("markers.jpg", tiny_jpeg()),
        // A PNG whose image data fails its CRC.
        ("crc.png", tiny_png()),
    ] {
        let path = write(dir.path(), name, &bytes);
        let r = refusal(&path);
        assert_eq!(r.reason, ArtworkImageReason::Undecodable, "{name}");
        assert!(r.message.contains("does not decode"), "{}", r.message);
    }
}

/// A PNG whose header claims 20000×20000 RGBA (1.6 GB decoded) and whose
/// image data is a few bytes: `image`'s default limit (512 MiB for the
/// decoded image, the limit upstream's own decode has) refuses it before
/// anything that size is allocated, so it is `undecodable`, at once.
#[test]
fn an_image_over_the_decode_limit_is_undecodable_without_allocating() {
    fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(&kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&kind, data).to_be_bytes());
        out
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&20_000_u32.to_be_bytes());
    ihdr.extend_from_slice(&20_000_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(*b"IHDR", &ihdr));
    // An empty zlib stream: header, one empty stored block, Adler-32 of none.
    png.extend(chunk(
        *b"IDAT",
        &[0x78, 0x01, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0, 0, 0, 1],
    ));
    png.extend(chunk(*b"IEND", &[]));
    assert!(png.len() < 100);
    // The CRC is PNG's: it gives the fixed PNG's own header CRC.
    assert_eq!(crc32(b"IHDR", &FIXED_PNG[16..29]), 0x7B40_E8DD);
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "huge.png", &png);
    let started = Instant::now();
    let r = refusal(&path);
    assert_eq!(r.reason, ArtworkImageReason::Undecodable);
    assert!(r.message.to_lowercase().contains("limit"), "{}", r.message);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// CRC-32 (ISO-HDLC, PNG's) of a chunk's type and data.
fn crc32(kind: &[u8], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in kind.iter().chain(data) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_is_unreadable() {
    use std::os::unix::fs::PermissionsExt as _;
    if rustix::process::geteuid().is_root() {
        return; // root reads a mode-000 file
    }
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "locked.png", &FIXED_PNG);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let r = refusal(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(r.reason, ArtworkImageReason::Unreadable);
    // A folder that cannot be searched hides the metadata: unreadable too.
    let hidden = dir.path().join("hidden");
    fs::create_dir(&hidden).unwrap();
    let inside = write(&hidden, "a.png", &FIXED_PNG);
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000)).unwrap();
    let r = refusal(&inside);
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(r.reason, ArtworkImageReason::Unreadable);
}

#[test]
fn an_image_it_takes_has_its_facts() {
    let dir = tempfile::tempdir().unwrap();
    let png = png_image(300, 100);
    let jpeg = jpeg_image(300, 100);
    for (name, bytes, format) in [
        ("cover.png", &png, ArtworkFormat::Png),
        ("cover.jpg", &jpeg, ArtworkFormat::Jpeg),
        ("UPPER.JPEG", &jpeg, ArtworkFormat::Jpeg),
        ("Mixed.Png", &png, ArtworkFormat::Png),
    ] {
        let path = write(dir.path(), name, bytes);
        let image = check_artwork_image(&path).unwrap();
        assert_eq!(image.schema_version, LIBRARY_SCHEMA_VERSION);
        assert_eq!(image.path, path.to_string_lossy());
        assert_eq!(image.format, format, "{name}");
        assert_eq!(image.size, bytes.len() as u64);
        assert_eq!((image.width, image.height), (300, 100));
        assert_eq!(image.sha256.len(), 64);
        assert!(image
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }
    // The digest is SHA-256 of the bytes: a known value.
    let fixed = write(dir.path(), "fixed.png", &FIXED_PNG);
    let image = check_artwork_image(&fixed).unwrap();
    assert_eq!(
        image.sha256,
        "7c12c1f9323964065d6b659ec1fe67544707644bf1ce287b9b1c195250adfdfe"
    );
    assert_eq!((image.size, image.width, image.height), (70, 2, 1));
    // The modification time is the file's, in nanoseconds since the epoch.
    let modified = fs::metadata(&fixed).unwrap().modified().unwrap();
    let since = modified.duration_since(UNIX_EPOCH).unwrap();
    assert_eq!(image.mtime_ns, i64::try_from(since.as_nanos()).unwrap());
    // The check reads; the file stays as it was.
    let before = fs::metadata(&fixed).unwrap();
    check_artwork_image(&fixed).unwrap();
    let after = fs::metadata(&fixed).unwrap();
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    assert_eq!(fs::read(&fixed).unwrap(), FIXED_PNG);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_good_image_is_taken_as_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = write(dir.path(), "cover.jpg", &jpeg_image(300, 100));
    let link = dir.path().join("link.jpg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let through = check_artwork_image(&link).unwrap();
    let direct = check_artwork_image(&target).unwrap();
    // The path as given, the facts the target's.
    assert_eq!(through.path, link.to_string_lossy());
    assert_eq!(
        (through.size, &through.sha256, through.width, through.height),
        (direct.size, &direct.sha256, direct.width, direct.height)
    );
    // The link's own name decides the format: a link named `.png` to a JPEG
    // is a JPEG named as a PNG.
    let misnamed = dir.path().join("link.png");
    std::os::unix::fs::symlink(&target, &misnamed).unwrap();
    assert_eq!(reason(&misnamed), ArtworkImageReason::WrongSignature);
}
