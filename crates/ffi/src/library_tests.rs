use super::*;
use crate::test_support::TempDir;

fn open(dir: &TempDir) -> Arc<Library> {
    Library::open(dir.sub("data"), dir.sub("docs")).expect("library")
}

#[test]
fn playlists_ueberleben_neustart_und_umzug_des_app_ordners() {
    let dir = TempDir::new();
    let song = dir.mp3("app1/docs/Musik/A - B.mp3");
    let library = Library::open(dir.sub("app1/data"), dir.sub("app1/docs")).expect("library");
    let list = library.create_playlist(" Meine ".into()).expect("create");
    assert_eq!(list.name, "Meine");
    let result = library
        .add_tracks(list.id.clone(), vec![song])
        .expect("add");
    assert_eq!(result.added, 1);

    std::fs::rename(dir.sub("app1"), dir.sub("app2")).expect("move app");
    let library = Library::open(dir.sub("app2/data"), dir.sub("app2/docs")).expect("library");

    assert_eq!(library.playlists()[0].track_count, 1);
    let tracks = library.tracks(list.id).expect("tracks");
    assert_eq!(tracks[0].title, "B");
    assert!(!tracks[0].missing);
}

#[cfg(unix)]
#[test]
fn verlinkter_dokumente_ordner_bleibt_relativ() {
    // iOS reports the same folder as /var/… and /private/var/….
    let dir = TempDir::new();
    let song = dir.mp3("docs/A.mp3");
    std::os::unix::fs::symlink(dir.sub("docs"), dir.sub("link")).expect("symlink");
    let library = Library::open(dir.sub("data"), dir.sub("link")).expect("library");
    let list = library.create_playlist("P".into()).expect("create");
    library
        .add_tracks(list.id, vec![song, dir.sub("link/A.mp3")])
        .expect("add");

    let json = std::fs::read_to_string(dir.sub("data/playlists.json")).expect("file");
    assert_eq!(json.matches("\"A.mp3\"").count(), 2, "{json}");
}

#[test]
fn defekte_dateien_werden_uebersprungen() {
    let dir = TempDir::new();
    let good = dir.mp3("docs/A.mp3");
    let bad = dir.sub("docs/B.mp3");
    std::fs::write(&bad, "no audio").expect("file");
    let library = open(&dir);
    let list = library.create_playlist("P".into()).expect("create");

    let result = library
        .add_tracks(list.id.clone(), vec![bad.clone(), good])
        .expect("add");

    assert_eq!(result.added, 1);
    assert_eq!(result.skipped, vec![bad]);
    assert_eq!(library.tracks(list.id).expect("tracks").len(), 1);
}

#[test]
fn wiederholter_import_ergaenzt_nur_neue_titel() {
    let dir = TempDir::new();
    let (first, second) = (dir.mp3("docs/A.mp3"), dir.mp3("docs/B.mp3"));
    let library = open(&dir);
    let id = library.create_playlist("P".into()).expect("create").id;
    library
        .add_new_tracks(id.clone(), vec![first.clone()])
        .expect("add");

    let result = library
        .add_new_tracks(id.clone(), vec![first, second])
        .expect("add");

    assert_eq!((result.added, result.skipped.len()), (1, 0));
    let titles: Vec<_> = library.tracks(id).expect("tracks");
    assert_eq!(titles.len(), 2);
}

#[test]
fn verwaiste_datei_wird_erst_mit_dem_letzten_eintrag_gemeldet() {
    let dir = TempDir::new();
    let inside = dir.mp3("docs/A.mp3");
    let outside = dir.mp3("elsewhere/B.mp3");
    let library = open(&dir);
    let first = library.create_playlist("1".into()).expect("create").id;
    let second = library.create_playlist("2".into()).expect("create").id;
    for list in [&first, &second] {
        library
            .add_tracks(list.clone(), vec![inside.clone(), outside.clone()])
            .expect("add");
    }

    let ids = |list: &String| -> Vec<String> {
        let tracks = library.tracks(list.clone()).expect("tracks");
        tracks.into_iter().map(|track| track.id).collect()
    };
    let orphans = library
        .remove_tracks(first.clone(), ids(&first))
        .expect("remove");
    assert!(orphans.is_empty(), "still used by the second playlist");

    let orphans = library.delete_playlist(second).expect("delete");
    let inside = std::fs::canonicalize(&inside).expect("the file is not deleted");
    assert_eq!(orphans, vec![inside.to_str().unwrap().to_owned()]);
}

#[test]
fn umbenennen_und_umordnen() {
    let dir = TempDir::new();
    let paths = vec![
        dir.mp3("docs/A.mp3"),
        dir.mp3("docs/B.mp3"),
        dir.mp3("docs/C.mp3"),
    ];
    let library = open(&dir);
    let id = library.create_playlist("P".into()).expect("create").id;
    library.add_tracks(id.clone(), paths).expect("add");

    library.move_track(id.clone(), 0, 2).expect("move");
    library
        .rename_playlist(id.clone(), "Neu".into())
        .expect("rename");

    let library = open(&dir);
    assert_eq!(library.playlists()[0].name, "Neu");
    let titles: Vec<String> = library
        .tracks(id.clone())
        .expect("tracks")
        .into_iter()
        .map(|track| track.title)
        .collect();
    assert_eq!(titles, ["B", "C", "A"]);
    assert_eq!(
        library.rename_playlist(id.clone(), "  ".into()),
        Err(AppError::EmptyName)
    );
    assert_eq!(library.move_track(id, 0, 9), Err(AppError::NotFound));
    assert_eq!(library.tracks("x".into()), Err(AppError::NotFound));
}

#[test]
fn sender_werden_geprueft_und_gespeichert() {
    let dir = TempDir::new();
    let library = open(&dir);
    let station = library
        .add_station(" Eins ".into(), "http://a".into(), "".into())
        .expect("add");
    assert_eq!(station.name, "Eins");
    let duplicate = library.add_station("Zwei".into(), "http://a".into(), "".into());
    assert_eq!(duplicate, Err(AppError::DuplicateUrl));

    library
        .update_station(
            station.id.clone(),
            "Neu".into(),
            "http://a".into(),
            "Jazz".into(),
        )
        .expect("keeping its own URL is fine");
    let stations = open(&dir).stations();
    assert_eq!(stations.len(), 1);
    assert_eq!(stations[0].name, "Neu");
    assert_eq!(stations[0].genre.as_deref(), Some("Jazz"));

    library.delete_station(station.id).expect("delete");
    assert!(open(&dir).stations().is_empty());
}

#[test]
fn equalizer_und_visualizer_ueberleben_neustart() {
    let dir = TempDir::new();
    let library = open(&dir);
    assert_eq!(library.eq_gains(), vec![0.0; 10]);
    library
        .save_preset("Mein".into(), vec![4.0; 10])
        .expect("preset");
    library
        .set_default_preset(Some("Mein".into()))
        .expect("default");
    assert_eq!(open(&dir).eq_gains(), vec![4.0; 10], "default preset");

    library.save_eq_gains(vec![2.0; 10]).expect("gains");
    library
        .set_visualizer(VisualizerSettings {
            bars: 64,
            gradient: true,
        })
        .expect("visualizer");

    let library = open(&dir);
    assert_eq!(library.eq_gains(), vec![2.0; 10], "last curve wins");
    assert_eq!(library.default_gains(), vec![4.0; 10]);
    assert_eq!(library.visualizer().bars, 64);
    let mine = library.presets().pop().expect("preset");
    assert!(!mine.builtin && mine.is_default);
    assert_eq!(
        library.save_eq_gains(vec![1.0]),
        Err(AppError::InvalidValue)
    );
    assert_eq!(
        library.set_visualizer(VisualizerSettings {
            bars: 5,
            gradient: true
        }),
        Err(AppError::InvalidValue)
    );
    assert_eq!(
        library.set_default_preset(Some("x".into())),
        Err(AppError::NotFound)
    );
}

#[test]
fn unlesbare_datei_wird_gemeldet_und_aufgehoben() {
    let dir = TempDir::new();
    std::fs::create_dir_all(dir.sub("data")).expect("folder");
    std::fs::write(dir.sub("data/radios.json"), "{kaputt").expect("file");

    let library = open(&dir);

    assert_eq!(library.unreadable_files(), vec![StoreKind::Stations]);
    assert!(Path::new(&dir.sub("data/radios.json.corrupt")).exists());
}

#[test]
fn fehlgeschlagenes_speichern_aendert_nichts() {
    let dir = TempDir::new();
    let library = open(&dir);
    std::fs::write(dir.sub("data"), "a file blocks the folder").expect("file");

    let result = library.create_playlist("P".into());

    assert!(matches!(result, Err(AppError::Storage { .. })));
    assert!(library.playlists().is_empty());
}
