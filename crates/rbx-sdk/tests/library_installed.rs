//! The installed library is refused. Its own test binary: it points upstream's
//! detection at a fixture through `RBXPORT_OPTIONS` before any open, and the
//! variable must not leak into the other library tests. Needs the feature
//! `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use rbx_sdk::testing::{
    fixture_library, fixture_sql, installed_options_json, LibrarySpec, FIXTURE_PASSPHRASE,
};
use rbx_sdk::{
    check_library, library_in_use, ErrorKind, LibraryCopy, LibraryError, LibraryOptions,
};

#[test]
fn the_installed_library_is_refused_and_a_copy_of_it_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let options_json = installed_options_json(dir.path(), &master).unwrap();
    // Before any open in this binary. This is the only test here, so nothing
    // runs beside it.
    std::env::set_var(rbl_db::OPTIONS_ENV, &options_json);
    assert_eq!(
        rbl_db::detect().unwrap().master_db,
        master,
        "upstream finds the fixture as the installed library"
    );

    let options = LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    };
    let before = fs::read(&master).unwrap();

    // The live file, by its own path and by another spelling of it.
    for source in [master.clone(), dir.path().join(".").join("master.db")] {
        let err = LibraryCopy::open(&source, &options).unwrap_err();
        assert!(matches!(err, LibraryError::InstalledLibrary(_)), "{err}");
        assert_eq!(err.info().kind, ErrorKind::Refused);
        assert!(err.to_string().contains("installed library"), "{err}");
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("link.db");
        std::os::unix::fs::symlink(&master, &link).unwrap();
        let err = LibraryCopy::open(&link, &options).unwrap_err();
        assert_eq!(err.info().kind, ErrorKind::Refused, "{err}");
    }
    // The check refuses it as the open does: the folder is listed first (a
    // listing opens no database, so the in-use read answers for it), the
    // copy is never made, nothing is read from it.
    let check = check_library(&master, &options);
    assert!(!check.opened);
    assert!(!check.at_rest_and_intact);
    let error = check.error.as_ref().unwrap();
    assert_eq!(error.kind, ErrorKind::Refused);
    assert!(
        error.message.contains("installed library"),
        "{}",
        error.message
    );
    assert_eq!(
        (check.tracks, check.quick_check, check.intact),
        (None, None, None)
    );
    // The testing helper refuses it too, before it opens anything.
    let err = fixture_sql(&master, "CREATE TABLE never(x);").unwrap_err();
    assert!(err.to_string().contains("installed library"), "{err}");
    assert_eq!(fs::read(&master).unwrap(), before);
    assert_eq!(check.in_use, Some(library_in_use(&master).unwrap()));
    assert_eq!(
        fs::read(&master).unwrap(),
        before,
        "the live file is untouched"
    );

    // A different copy of the same file is not refused.
    let other_dir = tempfile::tempdir().unwrap();
    let other = other_dir.path().join("copy.db");
    fs::copy(&master, &other).unwrap();
    let copy = LibraryCopy::open(&other, &options).unwrap();
    assert_eq!(copy.info().tracks, 12);
    drop(copy);
    assert_eq!(fs::read(&other).unwrap(), before);

    // A malformed options.json beside a real library: `detect()` fails, but
    // the library rekordbox would use (the default folder under the home)
    // is still the live one and is refused.
    fs::write(&options_json, b"{ this is not json").unwrap();
    assert!(rbl_db::detect().is_err());
    let home = tempfile::tempdir().unwrap();
    let live_dir = home.path().join("Library/Pioneer/rekordbox");
    fs::create_dir_all(&live_dir).unwrap();
    let live = live_dir.join("master.db");
    fs::copy(&master, &live).unwrap();
    std::env::set_var("HOME", home.path());
    let err = LibraryCopy::open(&live, &options).unwrap_err();
    assert_eq!(err.info().kind, ErrorKind::Refused, "{err}");
    assert_eq!(fs::read(&live).unwrap(), before);
    // Another copy is still fine.
    assert!(LibraryCopy::open(&other, &options).is_ok());
}
