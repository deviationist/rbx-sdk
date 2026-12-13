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
    use rbx_sdk::delete_tracks;
    use rbx_sdk::edit_cue;
    use rbx_sdk::edit_my_tags;
    use rbx_sdk::edit_playlist;
    use rbx_sdk::edit_track;
    use rbx_sdk::export_to_folder;
    use rbx_sdk::reload_tags;
    use rbx_sdk::swap_key;
    use rbx_sdk::write_key;

    fn calls() {
        let path = std::path::Path::new("probe.mp3");
        let options = rbx_sdk::KeyWriteOptions::default();
        let _ = rbx_sdk::write_key(path, "8A", &options);
        let _ = rbx_sdk::swap_key(path, Some(Some("Am")), Some("8A"), &options);
        let master = std::path::Path::new("master.db");
        let add = rbx_sdk::AddTrackOptions::default();
        let _ = rbx_sdk::add_track(master, path, &add);
        let edit = rbx_sdk::FieldEdit {
            field: rbx_sdk::EditField::Genre,
            value: String::new(),
        };
        let edit_options = rbx_sdk::EditTrackOptions::default();
        let _ = rbx_sdk::edit_track(master, "1", &edit, &edit_options);
        let delete_options = rbx_sdk::DeleteTracksOptions::default();
        let _ = rbx_sdk::delete_tracks(master, &["1".to_string()], &delete_options);
        let my_tags = rbx_sdk::MyTagEdit {
            op: rbx_sdk::MyTagOp::Add,
            tags: Vec::new(),
        };
        let _ = rbx_sdk::edit_my_tags(master, "1", &my_tags, &edit_options);
        let _ = rbx_sdk::reload_tags(master, "1", &edit_options);
        let change = rbx_sdk::PlaylistChange::Delete { id: "1".into() };
        let playlist_options = rbx_sdk::EditPlaylistOptions::default();
        let _ = rbx_sdk::edit_playlist(master, &change, &playlist_options);
        let cue = rbx_sdk::CueChange::Delete { cue: "1".into() };
        let cue_options = rbx_sdk::EditCueOptions::default();
        let _ = rbx_sdk::edit_cue(master, &cue, &cue_options);
        let request = rbx_sdk::ExportRequest::add(vec!["1".to_string()], Vec::new());
        let export_options = rbx_sdk::ExportToFolderOptions::default();
        let folder = std::path::Path::new("usb");
        let _ = rbx_sdk::export_to_folder(
            master,
            folder,
            &request,
            &export_options,
            &mut |_| {},
            &|| false,
        );
    }
}
