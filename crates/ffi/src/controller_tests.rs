use std::cell::RefCell;
use std::io;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use player_core::audio::{AudioSource, PlaySource};
use player_core::player::PlaybackEngine;

use super::*;
use crate::test_support::TempDir;

/// A real decoder without a sound card: it plays as fast as it is polled.
struct FastEngine {
    source: RefCell<AudioSource>,
    suspended: Arc<AtomicUsize>,
}

impl PlaybackEngine for FastEngine {
    fn play(&mut self, source: &PlaySource) -> io::Result<()> {
        self.source.get_mut().play(source)
    }
    fn pause(&mut self) {
        self.source.get_mut().pause();
    }
    fn resume(&mut self) {
        self.source.get_mut().resume();
    }
    fn stop(&mut self) {
        self.source.get_mut().stop();
    }
    fn seek(&mut self, seconds: f64) -> io::Result<()> {
        self.source.get_mut().seek(seconds)
    }
    fn position(&self) -> f64 {
        self.source.borrow().position()
    }
    fn is_playing(&self) -> bool {
        self.source.borrow().is_playing()
    }
    fn is_paused(&self) -> bool {
        self.source.borrow().is_paused()
    }
    fn is_connecting(&self) -> bool {
        self.source.borrow().is_connecting()
    }
    fn is_decoder_finished(&self) -> bool {
        self.source.borrow().is_decoder_finished()
    }
    fn is_finished(&self) -> bool {
        let mut source = self.source.borrow_mut();
        let mut buffer = [0.0; 4096];
        while source.read_samples(&mut buffer) > 0 {}
        source.is_finished()
    }
    fn duration_secs(&self) -> Option<f64> {
        self.source.borrow().duration_secs()
    }
    fn set_volume(&mut self, _volume: f32) {}
    fn set_eq(&mut self, _eq: &Equalizer) {}
    fn suspend_output(&mut self) {
        self.suspended.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<PlaybackState>>,
    notices: Mutex<Vec<PlayerNotice>>,
}

impl PlayerListener for Recorder {
    fn on_state(&self, state: PlaybackState) {
        self.states.lock().unwrap().push(state);
    }
    fn on_notice(&self, notice: PlayerNotice) {
        self.notices.lock().unwrap().push(notice);
    }
}

impl Recorder {
    fn last(&self) -> Option<PlaybackState> {
        self.states.lock().unwrap().last().cloned()
    }

    /// Titles in the order they were played.
    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = self
            .states
            .lock()
            .unwrap()
            .iter()
            .filter_map(|state| match &state.item {
                Some(PlaybackItem::Track { track }) => Some(track.title.clone()),
                _ => None,
            })
            .collect();
        titles.dedup();
        titles
    }
}

struct Setup {
    controller: PlayerController,
    recorder: Arc<Recorder>,
    library: Arc<Library>,
    suspended: Arc<AtomicUsize>,
    playlist: String,
    _dir: TempDir,
}

fn setup() -> Setup {
    let dir = TempDir::new();
    let paths = vec![
        dir.mp3("docs/A.mp3"),
        dir.mp3("docs/B.mp3"),
        dir.mp3("docs/C.mp3"),
    ];
    let library = Library::open(dir.sub("data"), dir.sub("docs")).expect("library");
    let playlist = library.create_playlist("P".into()).expect("create").id;
    library.add_tracks(playlist.clone(), paths).expect("add");
    let recorder = Arc::new(Recorder::default());
    let suspended = Arc::new(AtomicUsize::new(0));
    let engine_suspended = Arc::clone(&suspended);
    let controller = PlayerController::start(Arc::clone(&library), recorder.clone(), move || {
        Player::new(FastEngine {
            source: RefCell::new(AudioSource::new()),
            suspended: engine_suspended,
        })
    })
    .expect("thread");
    Setup {
        controller,
        recorder,
        library,
        suspended,
        playlist,
        _dir: dir,
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn status(recorder: &Recorder) -> Option<PlaybackStatus> {
    recorder.last().map(|state| state.status)
}

#[test]
fn titelwechsel_laeuft_ohne_abfrage_von_aussen() {
    let setup = setup();
    let second = setup.library.tracks(setup.playlist.clone()).unwrap()[1]
        .id
        .clone();
    setup
        .controller
        .play_playlist(setup.playlist.clone(), Some(second));

    wait_until("the queue plays to its end", || {
        setup.recorder.titles().len() == 3
            && status(&setup.recorder) == Some(PlaybackStatus::Stopped)
    });
    assert_eq!(setup.recorder.titles(), ["B", "C", "A"]);
}

#[test]
fn befehle_kehren_bei_haengendem_sender_sofort_zurueck() {
    let setup = setup();
    // Accepts connections but never answers.
    let server = TcpListener::bind("127.0.0.1:0").expect("server");
    let url = format!("http://{}/", server.local_addr().unwrap());
    let station = setup
        .library
        .add_station("Stumm".into(), url, "".into())
        .expect("station");

    let begun = Instant::now();
    setup.controller.play_station(station.id);
    assert!(begun.elapsed() < Duration::from_millis(50));
    wait_until("connecting is reported", || {
        status(&setup.recorder) == Some(PlaybackStatus::Connecting)
    });

    let begun = Instant::now();
    setup.controller.pause();
    assert!(begun.elapsed() < Duration::from_millis(50));
    wait_until("pause is reported", || {
        status(&setup.recorder) == Some(PlaybackStatus::Paused)
    });
    assert!(begun.elapsed() < Duration::from_secs(1));
}

#[test]
fn pause_meldet_nichts_mehr_und_haelt_die_ausgabe_an() {
    let setup = setup();
    setup.controller.play_playlist(setup.playlist.clone(), None);
    setup.controller.pause();
    wait_until("pause is reported", || {
        status(&setup.recorder) == Some(PlaybackStatus::Paused)
    });
    assert_eq!(setup.suspended.load(Ordering::SeqCst), 0, "not immediately");

    wait_until("the output is suspended", || {
        setup.suspended.load(Ordering::SeqCst) == 1
    });
    let reports = setup.recorder.states.lock().unwrap().len();
    std::thread::sleep(SUSPEND_AFTER * 3);
    assert_eq!(setup.recorder.states.lock().unwrap().len(), reports);
    assert_eq!(setup.suspended.load(Ordering::SeqCst), 1, "only once");
}

#[test]
fn unbekannte_oder_leere_auswahl_wird_gemeldet() {
    let setup = setup();
    setup.controller.play_station("weg".into());
    wait_until("notice", || {
        setup.recorder.notices.lock().unwrap().last() == Some(&PlayerNotice::NotFound)
    });

    let empty = setup.library.create_playlist("Leer".into()).unwrap().id;
    setup.controller.play_playlist(empty, None);
    wait_until("notice", || {
        setup.recorder.notices.lock().unwrap().last() == Some(&PlayerNotice::PlaylistEmpty)
    });
}

#[test]
fn thread_endet_mit_dem_controller() {
    let setup = setup();
    setup.controller.play_playlist(setup.playlist.clone(), None);
    let weak = Arc::downgrade(&setup.recorder);
    drop(setup);
    wait_until("the thread releases its listener", || {
        weak.upgrade().is_none()
    });
}

#[test]
fn echter_player_startet_ohne_geraet_und_ohne_fehlermeldung() {
    let dir = TempDir::new();
    let library = Library::open(dir.sub("data"), dir.sub("docs")).expect("library");
    let recorder = Arc::new(Recorder::default());
    let controller = PlayerController::new(library, recorder.clone()).expect("controller");
    wait_until("initial state", || recorder.last().is_some());
    controller.set_visualizer_active(true);
    wait_until("spectrum", || controller.spectrum(16).len() == 16);
    controller.set_repeat(RepeatMode::All);
    wait_until("repeat", || {
        recorder
            .last()
            .is_some_and(|state| state.repeat == RepeatMode::All)
    });
    assert!(recorder.notices.lock().unwrap().is_empty());
}
