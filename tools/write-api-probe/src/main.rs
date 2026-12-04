//! Names every write entry point of `rbx-sdk`, behind the feature `probe`.
//! Without `write` on the SDK that body must not compile, and with it must:
//! `scripts/check-write-api.sh` requires both. Every write entry point added
//! later is added here in the same PR. This file never names the write-access
//! variant of `AccessMode`: options come from `Default`.

fn main() {}

#[cfg(feature = "probe")]
#[allow(dead_code, unused_imports)]
mod probe {
    // One `use` per item: rustc folds a braced list into a single E0432.
    use rbx_sdk::add_track;
    use rbx_sdk::write_tags;
    use rbx_sdk::write_tags_files;

    fn calls() {
        let path = std::path::Path::new("probe.mp3");
        let paths = vec![path.to_path_buf()];
        let changes = rbx_sdk::TagChanges::new();
        let options = rbx_sdk::WriteOptions::default();
        let _ = rbx_sdk::write_tags(path, &changes, &options);
        let _ = rbx_sdk::write_tags_files(&paths, &changes, &options).count();
        let master = std::path::Path::new("master.db");
        let add = rbx_sdk::AddTrackOptions::default();
        let _ = rbx_sdk::add_track(master, path, &add);
    }
}
