//! MP3 decoding and the decoder thread feeding the output ring buffer.
//!
//! [`Decoder`] is a single-file, single-threaded Symphonia decoder. It
//! always delivers stereo-interleaved `f32` samples at the file's native
//! sample rate: mono input is duplicated to both channels and inputs with
//! more than two channels contribute their first two. Resampling is left
//! to the output layer (Task 9), which knows the device rate; decoding at
//! a guessed target rate would be wrong for files of differing rates.
//!
//! [`AudioSource`] owns a decoder thread. The thread decodes into a
//! [`ringbuf::HeapRb`] producer; the consumer end stays in the
//! [`AudioSource`] so the output callback can pull samples with
//! [`AudioSource::read_samples`]. Commands travel over an `mpsc` channel.
//! `play` and `seek` wait for an acknowledgement, so their `io::Result`
//! reflects the actual open/seek outcome instead of a fire-and-forget
//! request. Network I/O runs on a separate thread per connection (see
//! [`StreamReader`]), so a slow server never delays a command. Position is the decoded frame count minus what is still
//! buffered, i.e. approximately what has actually been consumed.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::Time;

/// Capacity of the decoder-to-output ring buffer, in stereo-interleaved
/// `f32` samples (about 3 s at 44.1 kHz).
const RING_BUFFER_CAPACITY: usize = 262_144;

/// Maximum failed attempts for a URL that never played stably before it
/// is reported as failed.
const MAX_URL_ATTEMPTS: u32 = 3;
/// Backoff before the second URL attempt; doubles for each later retry up
/// to [`URL_RETRY_MAX`].
#[cfg(not(test))]
const URL_RETRY_BASE: Duration = Duration::from_secs(1);
#[cfg(test)]
const URL_RETRY_BASE: Duration = Duration::from_millis(500);
const URL_RETRY_MAX: Duration = Duration::from_secs(8);
/// How long a station that has played stably is retried after a drop.
/// Bridges dead spots and the switch from Wi-Fi to mobile data.
#[cfg(not(test))]
const URL_RECONNECT_WINDOW: Duration = Duration::from_secs(60);
#[cfg(test)]
const URL_RECONNECT_WINDOW: Duration = Duration::from_secs(3);
/// A URL connection that lasted this long counts as stable: its drop
/// starts a fresh [`RetryBudget`]. Dropping earlier counts as a failed
/// attempt, so a server that keeps hanging up is not retried forever.
#[cfg(not(test))]
const URL_STABLE_AFTER: Duration = Duration::from_secs(10);
#[cfg(test)]
const URL_STABLE_AFTER: Duration = Duration::from_secs(1);
/// A stream that delivers no data for this long is considered dead.
#[cfg(not(test))]
const STREAM_STALL_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(test)]
const STREAM_STALL_TIMEOUT: Duration = Duration::from_secs(1);
/// How often a waiting [`StreamReader`] checks for cancellation.
const CANCEL_POLL: Duration = Duration::from_millis(20);
/// Size and number of the chunks buffered between network and decoder.
const STREAM_CHUNK_BYTES: usize = 4_096;
const STREAM_CHUNKS: usize = 16;

/// Scratch buffer for one decoded packet, in stereo-interleaved samples
/// (2048 stereo frames, above the MP3 maximum of 1152 frames per packet).
const PACKET_BUFFER_SAMPLES: usize = 4_096;

fn to_io_error(error: SymphoniaError) -> io::Error {
    match error {
        SymphoniaError::IoError(inner) => inner,
        other => io::Error::new(io::ErrorKind::InvalidData, other.to_string()),
    }
}

fn to_io_error_ureq(error: ureq::Error) -> io::Error {
    io::Error::other(error.to_string())
}

/// Where a track is decoded from: a local file or a live HTTP(S) stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaySource {
    File(PathBuf),
    Url(String),
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(10)))
            .timeout_per_read(Some(Duration::from_secs(15)))
            .build()
            .new_agent()
    })
}

/// Tells a blocked stream read to give up.
type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// Reads a live stream fetched by its own network thread.
///
/// HTTP connects and reads can block for many seconds. Keeping them off
/// the decoder thread lets a read end as soon as `cancelled` reports
/// `true`, or with `TimedOut` after [`STREAM_STALL_TIMEOUT`] without data.
/// The network thread exits once this reader is dropped.
struct StreamReader {
    // `MediaSource` requires `Sync`, which a bare `Receiver` is not.
    chunks: Mutex<Receiver<io::Result<Vec<u8>>>>,
    current: io::Cursor<Vec<u8>>,
    cancelled: Cancelled,
}

impl StreamReader {
    fn open(url: &str, cancelled: Cancelled) -> StreamReader {
        let (sender, chunks) = mpsc::sync_channel(STREAM_CHUNKS);
        let url = url.to_owned();
        thread::spawn(move || {
            if let Err(error) = fetch_stream(&url, &sender) {
                let _ = sender.send(Err(error));
            }
        });
        StreamReader {
            chunks: Mutex::new(chunks),
            current: io::Cursor::new(Vec::new()),
            cancelled,
        }
    }
}

impl Read for StreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + STREAM_STALL_TIMEOUT;
        loop {
            if (self.cancelled)() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let read = self.current.read(out)?;
            if read > 0 {
                return Ok(read);
            }
            let chunks = self
                .chunks
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match chunks.recv_timeout(CANCEL_POLL) {
                Ok(chunk) => self.current = io::Cursor::new(chunk?),
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(RecvTimeoutError::Timeout) => return Err(io::ErrorKind::TimedOut.into()),
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
    }
}

/// Network thread body: forwards the response body until it ends or the
/// receiving [`StreamReader`] is gone.
fn fetch_stream(url: &str, sender: &SyncSender<io::Result<Vec<u8>>>) -> io::Result<()> {
    let response = http_agent()
        .get(url)
        .header("User-Agent", "mp3_player/0.1")
        .call()
        .map_err(to_io_error_ureq)?;
    let mut body = response.into_body().into_reader();
    loop {
        let mut chunk = vec![0_u8; STREAM_CHUNK_BYTES];
        match body.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => {
                chunk.truncate(read);
                if sender.send(Ok(chunk)).is_err() {
                    return Ok(());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Rewrites `input` (interleaved, `channels` per frame) as stereo-interleaved
/// samples into `out`, returning the number of samples written.
///
/// Mono input is duplicated to left and right; inputs with more than two
/// channels contribute their first two channels. Only whole stereo frames
/// are written, so an odd-length `out` loses its last element.
fn interleave_to_stereo(input: &[f32], channels: usize, out: &mut [f32]) -> usize {
    if channels == 0 || input.is_empty() {
        return 0;
    }
    let usable = out.len() & !1;
    let input_frames = input.len() / channels;
    let frames = input_frames.min(usable / 2);
    for frame in 0..frames {
        let base = frame * channels;
        let left = input[base];
        let right = if channels == 1 { left } else { input[base + 1] };
        out[frame * 2] = left;
        out[frame * 2 + 1] = right;
    }
    frames * 2
}

/// Opens `source` with Symphonia's MP3 probe/decoder registries and returns
/// the format reader, decoder and audio track for it.
/// A format reader, decoder and track id for one opened source.
type OpenDecoder = (Box<dyn FormatReader>, Box<dyn AudioDecoder>, u32);

fn open_decoder_source(source: &PlaySource, cancelled: Cancelled) -> io::Result<OpenDecoder> {
    let mss = match source {
        PlaySource::File(path) => {
            MediaSourceStream::new(Box::new(File::open(path)?), Default::default())
        }
        PlaySource::Url(url) => MediaSourceStream::new(
            Box::new(ReadOnlySource::new(StreamReader::open(url, cancelled))),
            Default::default(),
        ),
    };
    let mut hint = symphonia::core::formats::probe::Hint::new();
    hint.with_extension("mp3");

    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(to_io_error)?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no audio track"))?;
    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no audio codec parameters"))?
        .clone();

    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(to_io_error)?;

    Ok((format, decoder, track_id))
}

/// A single MP3 source opened for decoding.
pub struct Decoder {
    /// Native sample rate of the file in Hz.
    pub sample_rate: u32,
    /// Native channel count of the file (1 or 2 for MP3 in practice).
    pub channels: u16,
    /// Total duration in seconds, when the container states one.
    pub duration_secs: Option<f64>,
    source: PlaySource,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    /// Decoded frames not yet handed out via [`Decoder::read_samples`],
    /// stereo-interleaved.
    pending: Vec<f32>,
    /// Frames delivered via [`Decoder::read_samples`] since open/seek.
    position_frames: u64,
    finished: bool,
}

impl Decoder {
    /// Opens `path` for decoding. Returns `Err` for missing files, files
    /// that are not MP3, and files without a usable audio track.
    pub fn open(path: &Path) -> io::Result<Decoder> {
        Decoder::open_source(&PlaySource::File(path.to_path_buf()))
    }

    /// Opens `source` (a local file or an HTTP(S) stream) for decoding.
    /// Returns `Err` for missing files, unreachable or non-MP3 sources,
    /// and sources without a usable audio track.
    pub fn open_source(source: &PlaySource) -> io::Result<Decoder> {
        Decoder::open_cancellable(source, Arc::new(|| false))
    }

    /// Like [`Decoder::open_source`]; opening and later reads of a URL
    /// fail promptly once `cancelled` returns `true`.
    fn open_cancellable(source: &PlaySource, cancelled: Cancelled) -> io::Result<Decoder> {
        let (format, decoder, track_id) = open_decoder_source(source, cancelled)?;

        let params = decoder.codec_params().clone();
        let sample_rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |c| c.count() as u16);
        if sample_rate == 0 || channels == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "decoder reported no sample rate or channels",
            ));
        }

        // Duration is only known if the track carries both a duration and
        // a time base to convert it with.
        let duration_secs = format
            .tracks()
            .iter()
            .find(|track| track.id == track_id)
            .and_then(|track| {
                track.time_base.and_then(|time_base| {
                    track
                        .duration
                        .and_then(|duration| time_base.calc_duration(duration))
                        .map(|time| time.as_secs_f64())
                })
            })
            .filter(|duration| duration.is_finite() && *duration > 0.0);

        // Live streams have no known duration: a container header may
        // still carry one (e.g. an MP3 Xing frame count), but it does
        // not describe an open-ended stream.
        let duration_secs = if matches!(source, PlaySource::Url(_)) {
            None
        } else {
            duration_secs
        };

        Ok(Decoder {
            source: source.clone(),
            sample_rate,
            channels,
            duration_secs,
            format,
            decoder,
            track_id,
            pending: Vec::new(),
            position_frames: 0,
            finished: false,
        })
    }

    /// Whether this decoder reads a live HTTP(S) stream rather than a file.
    pub fn is_url(&self) -> bool {
        matches!(self.source, PlaySource::Url(_))
    }

    /// Current playback position in seconds (frames delivered so far).
    pub fn position_secs(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.position_frames as f64 / self.sample_rate as f64
        }
    }

    /// Current playback position in frames (stereo frames delivered so far).
    pub fn position_frames(&self) -> u64 {
        self.position_frames
    }

    /// Seeks to `seconds`, clamped to `0.0` (negative values) and, when the
    /// duration is known, to the end of the track. Non-finite values are
    /// rejected.
    ///
    /// Uses Symphonia's accurate seek on the format reader when it can
    /// position the stream, resetting the decoder afterwards, then discards
    /// decoded frames until the target is reached. If the seek fails, the
    /// file is reopened and frames are discarded from the start instead.
    pub fn seek_to(&mut self, seconds: f64) -> io::Result<()> {
        if matches!(self.source, PlaySource::Url(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek is not supported for live streams",
            ));
        }
        if !seconds.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek target must be finite",
            ));
        }
        let target = seconds.max(0.0);
        let target = match self.duration_secs {
            Some(duration) => target.min(duration),
            None => target,
        };
        let target_frames = (target * self.sample_rate as f64).round() as u64;

        if self.try_seek(target_frames).is_ok() {
            return Ok(());
        }

        // Fallback when the format reader cannot seek: reopen from scratch
        // and discard frames from the beginning. The file is the same, so
        // sample rate, channels and duration carry over unchanged.
        let (format, decoder, track_id) = open_decoder_source(&self.source, Arc::new(|| false))?;
        self.format = format;
        self.decoder = decoder;
        self.track_id = track_id;
        self.pending.clear();
        self.position_frames = 0;
        self.finished = false;
        if !self.discard_frames(target_frames) {
            self.finished = true;
        }
        self.position_frames = target_frames;
        Ok(())
    }

    /// Seeks via the format reader and discards the remaining frames up
    /// to `target_frames`. `Err` only when the format reader itself
    /// rejects the seek; hitting end of stream while discarding is not
    /// an error (the decoder is left finished).
    fn try_seek(&mut self, target_frames: u64) -> io::Result<()> {
        let target_secs = target_frames as f64 / self.sample_rate as f64;
        let time = Time::try_from_secs_f64(target_secs).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "seek target out of range")
        })?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(to_io_error)?;
        self.decoder.reset();
        self.pending.clear();

        // Accurate seeks land at or before the target; discard the rest.
        let actual_frames = self
            .format
            .tracks()
            .iter()
            .find(|track| track.id == self.track_id)
            .and_then(|track| {
                track.time_base.and_then(|time_base| {
                    time_base
                        .calc_time(seeked.actual_ts)
                        .map(|time| time.as_secs_f64())
                })
            })
            .map_or(target_frames, |secs| {
                (secs * self.sample_rate as f64).round() as u64
            });
        self.finished = false;
        if target_frames > actual_frames && !self.discard_frames(target_frames - actual_frames) {
            self.finished = true;
        }
        self.position_frames = target_frames;
        Ok(())
    }

    /// Discards `count` stereo frames, decoding as needed. Returns `false`
    /// when the stream ends before the count is discarded.
    fn discard_frames(&mut self, mut count: u64) -> bool {
        while count > 0 {
            let pending_frames = (self.pending.len() / 2) as u64;
            if pending_frames > 0 {
                let skip = count.min(pending_frames) as usize;
                self.pending.drain(..skip * 2);
                count -= skip as u64;
                if count == 0 {
                    return true;
                }
                continue;
            }
            if !self.fill_pending().unwrap_or(false) {
                return false;
            }
        }
        true
    }

    /// Decodes one packet into `pending` (stereo-interleaved), skipping
    /// packets for other tracks and undecodable packets. Returns `Ok(false)`
    /// at end of stream and `Err` on an unrecoverable error.
    fn fill_pending(&mut self) -> io::Result<bool> {
        loop {
            match self.format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != self.track_id {
                        continue;
                    }
                    match self.decode_packet(&packet) {
                        Ok(()) => return Ok(true),
                        Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => {
                            continue
                        }
                        Err(SymphoniaError::ResetRequired) => {
                            self.decoder.reset();
                            continue;
                        }
                        Err(error) => {
                            self.finished = true;
                            return Err(to_io_error(error));
                        }
                    }
                }
                Ok(None) => {
                    self.finished = true;
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::DecodeError(_)) => continue,
                // Reading the source failed (dead stream, disk error);
                // retrying here would loop forever.
                Err(error) => {
                    self.finished = true;
                    return Err(to_io_error(error));
                }
            }
        }
    }

    fn decode_packet(&mut self, packet: &Packet) -> Result<(), SymphoniaError> {
        let buffer = self.decoder.decode(packet)?;
        let channels = buffer.spec().channels().count();
        if channels == 0 || buffer.frames() == 0 {
            return Ok(());
        }
        let mut raw = Vec::with_capacity(buffer.samples_interleaved());
        buffer.copy_to_vec_interleaved(&mut raw);
        let mut stereo = vec![0.0_f32; buffer.frames() * 2];
        interleave_to_stereo(&raw, channels, &mut stereo);
        self.pending.extend_from_slice(&stereo);
        Ok(())
    }

    /// Fills `out` with stereo-interleaved `f32` samples at the native
    /// sample rate and returns the number of samples written. Returns
    /// `Ok(0)` at end of stream. An odd-length `out` receives only whole
    /// stereo frames.
    pub fn read_samples(&mut self, out: &mut [f32]) -> io::Result<usize> {
        let usable = out.len() & !1;
        if usable == 0 {
            return Ok(0);
        }
        let mut written = 0;
        while written < usable {
            if self.pending.is_empty() {
                if self.finished {
                    break;
                }
                match self.fill_pending() {
                    Ok(true) => {}
                    Ok(false) => break,
                    // Hand out what was decoded before the error; the
                    // decoder is finished now.
                    Err(_) if written > 0 => break,
                    Err(error) => return Err(error),
                }
                if self.pending.is_empty() {
                    // Decoded packet produced no samples; keep going
                    // until data arrives or the stream ends.
                    if self.finished {
                        break;
                    }
                    continue;
                }
            }
            let take = (usable - written).min(self.pending.len());
            out[written..written + take].copy_from_slice(&self.pending[..take]);
            self.pending.drain(..take);
            written += take;
            self.position_frames += (take / 2) as u64;
        }
        Ok(written)
    }
}

/// State shared between [`AudioSource`] and the decoder thread.
struct SharedState {
    /// Bumped by `play`/`stop`/`seek` before the command is sent. The
    /// decoder thread only pushes while the generation matches the one
    /// it last observed, so stale samples cannot leak into a new track
    /// or after a seek.
    generation: u64,
    playing: bool,
    /// The decoder reached the end of the stream (or an unrecoverable
    /// decode error). Samples may still be buffered; see
    /// [`AudioSource::is_finished`].
    finished: bool,
    /// Frames decoded and pushed into the ring buffer since open/seek.
    decoded_frames: u64,
    sample_rate: u32,
    channels: u16,
    duration_secs: Option<f64>,
    /// Current source is a live URL (never `finished`; failures surface
    /// via `stream_failed` instead).
    is_url: bool,
    /// A URL initial connect is in progress (async, `play` already returned).
    connecting: bool,
    /// A URL decoder hit end-of-stream/error and is reconnecting.
    reconnecting: bool,
    /// URL connect/reconnect attempts were exhausted; taken by
    /// [`AudioSource::take_stream_failed`].
    stream_failed: bool,
}

enum Command {
    Play {
        source: PlaySource,
        reply: Sender<io::Result<()>>,
    },
    Seek {
        seconds: f64,
        reply: Sender<io::Result<()>>,
    },
    /// Re-check the shared `paused` flag after a resume.
    Wake,
    Stop {
        reply: Sender<()>,
    },
}

fn reset_track_state(state: &mut SharedState) {
    state.playing = false;
    state.finished = false;
    state.decoded_frames = 0;
    state.sample_rate = 0;
    state.channels = 0;
    state.duration_secs = None;
    state.is_url = false;
    state.connecting = false;
    state.reconnecting = false;
    state.stream_failed = false;
}

/// Outcome of [`connect_url_with_retries`].
enum ConnectOutcome {
    Connected(Decoder),
    /// A newer generation or a queued command superseded this connect;
    /// the command (if any) sits in `pending_command`.
    Aborted,
    /// All attempts failed.
    Exhausted,
    /// Command channel closed; the decoder thread should exit.
    Disconnected,
}

/// Takes the next queued command that is not a mere [`Command::Wake`].
fn try_next_command(rx: &Receiver<Command>) -> Result<Command, TryRecvError> {
    loop {
        match rx.try_recv() {
            Ok(Command::Wake) => {}
            other => return other,
        }
    }
}

/// Waits up to `timeout` for a command that is not [`Command::Wake`].
fn wait_for_command(
    rx: &Receiver<Command>,
    timeout: Duration,
) -> Result<Command, RecvTimeoutError> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Command::Wake) => {}
            other => return other,
        }
    }
}

/// How often and how long a URL is still retried.
#[derive(Default)]
struct RetryBudget {
    failures: u32,
    /// Set once the station has played stably: retry until then instead
    /// of counting failures.
    until: Option<Instant>,
}

impl RetryBudget {
    fn after_stable_connection() -> RetryBudget {
        RetryBudget {
            failures: 0,
            until: Some(Instant::now() + URL_RECONNECT_WINDOW),
        }
    }

    fn is_exhausted(&self) -> bool {
        match self.until {
            Some(until) => self.failures > 0 && Instant::now() >= until,
            None => self.failures >= MAX_URL_ATTEMPTS,
        }
    }

    /// Wait before the next attempt.
    fn backoff(&self) -> Duration {
        if self.failures == 0 {
            return Duration::ZERO;
        }
        let doublings = (self.failures - 1).min(16);
        URL_RETRY_BASE
            .saturating_mul(1 << doublings)
            .min(URL_RETRY_MAX)
    }
}

/// Tries to open `url` until `budget` is exhausted, waiting longer after
/// each failure. The caller keeps the budget across short-lived
/// connections. A newer generation or a queued command aborts the connect
/// at any point; the command is parked in `pending_command`.
fn connect_url_with_retries(
    url: &str,
    shared: &Arc<Mutex<SharedState>>,
    generation: u64,
    rx: &Receiver<Command>,
    pending_command: &mut Option<Command>,
    budget: &mut RetryBudget,
) -> ConnectOutcome {
    let cancelled: Cancelled = {
        let shared = Arc::clone(shared);
        Arc::new(move || shared.lock().unwrap().generation != generation)
    };
    while !budget.is_exhausted() {
        match wait_for_command(rx, budget.backoff()) {
            Ok(command) => {
                *pending_command = Some(command);
                return ConnectOutcome::Aborted;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return ConnectOutcome::Disconnected,
        }
        let opened =
            Decoder::open_cancellable(&PlaySource::Url(url.to_owned()), Arc::clone(&cancelled));
        // Do not install a decoder the caller has already replaced.
        if cancelled() {
            return ConnectOutcome::Aborted;
        }
        match opened {
            Ok(opened) => return ConnectOutcome::Connected(opened),
            Err(_) => budget.failures += 1,
        }
    }
    ConnectOutcome::Exhausted
}

/// Decoder thread: decodes into the ring buffer, handling commands
/// between packets. Exits when the command channel closes.
fn run_decoder_thread(
    rx: Receiver<Command>,
    mut producer: HeapProd<f32>,
    shared: Arc<Mutex<SharedState>>,
    paused: Arc<AtomicBool>,
) {
    let mut decoder: Option<Decoder> = None;
    // The decoder reached the end of its file. It is kept so that a seek
    // still works while the buffered tail plays out.
    let mut ended = false;
    let mut generation: u64 = 0;
    let mut scratch = vec![0.0_f32; PACKET_BUFFER_SAMPLES];
    let mut pending_command: Option<Command> = None;
    // When the current URL connection was established.
    let mut connected_at = Instant::now();
    let mut url_budget = RetryBudget::default();

    loop {
        // Commands take priority over decoding.
        if let Some(command) = pending_command
            .take()
            .or_else(|| try_next_command(&rx).ok())
        {
            match command {
                Command::Play { source, reply } => {
                    generation = shared.lock().unwrap().generation;
                    ended = false;
                    url_budget = RetryBudget::default();
                    match source {
                        PlaySource::File(path) => match Decoder::open(&path) {
                            Ok(opened) => {
                                let mut state = shared.lock().unwrap();
                                state.sample_rate = opened.sample_rate;
                                state.channels = opened.channels;
                                state.duration_secs = opened.duration_secs;
                                state.decoded_frames = 0;
                                state.playing = !paused.load(Ordering::SeqCst);
                                state.finished = false;
                                state.is_url = false;
                                state.connecting = false;
                                state.reconnecting = false;
                                state.stream_failed = false;
                                decoder = Some(opened);
                                let _ = reply.send(Ok(()));
                            }
                            Err(error) => {
                                decoder = None;
                                let mut state = shared.lock().unwrap();
                                reset_track_state(&mut state);
                                let _ = reply.send(Err(error));
                            }
                        },
                        PlaySource::Url(url) => {
                            decoder = None;
                            {
                                let mut state = shared.lock().unwrap();
                                state.is_url = true;
                                state.connecting = true;
                                state.reconnecting = false;
                                state.stream_failed = false;
                                state.decoded_frames = 0;
                                state.sample_rate = 0;
                                state.channels = 0;
                                state.duration_secs = None;
                                state.playing = false;
                                state.finished = false;
                            }
                            // Acceptance only: connecting happens below,
                            // asynchronously from the caller's view.
                            let _ = reply.send(Ok(()));
                            match connect_url_with_retries(
                                &url,
                                &shared,
                                generation,
                                &rx,
                                &mut pending_command,
                                &mut url_budget,
                            ) {
                                ConnectOutcome::Connected(opened) => {
                                    let mut state = shared.lock().unwrap();
                                    state.sample_rate = opened.sample_rate;
                                    state.channels = opened.channels;
                                    state.duration_secs = opened.duration_secs;
                                    state.decoded_frames = 0;
                                    state.playing = !paused.load(Ordering::SeqCst);
                                    state.finished = false;
                                    state.connecting = false;
                                    state.reconnecting = false;
                                    decoder = Some(opened);
                                    connected_at = Instant::now();
                                }
                                ConnectOutcome::Aborted => {
                                    shared.lock().unwrap().connecting = false;
                                }
                                ConnectOutcome::Exhausted => {
                                    let mut state = shared.lock().unwrap();
                                    state.stream_failed = true;
                                    state.sample_rate = 0;
                                    state.connecting = false;
                                    state.playing = false;
                                    decoder = None;
                                }
                                ConnectOutcome::Disconnected => return,
                            }
                        }
                    }
                }
                Command::Seek { seconds, reply } => match decoder.as_mut() {
                    Some(decoder) => match decoder.seek_to(seconds) {
                        Ok(()) => {
                            generation = shared.lock().unwrap().generation;
                            let mut state = shared.lock().unwrap();
                            state.decoded_frames = decoder.position_frames();
                            state.playing = !paused.load(Ordering::SeqCst);
                            ended = false;
                            state.finished = false;
                            let _ = reply.send(Ok(()));
                        }
                        Err(error) => {
                            // The seek bumped the generation and cleared
                            // the ring; resync so decoding can continue
                            // instead of discarding every later packet.
                            generation = shared.lock().unwrap().generation;
                            let _ = reply.send(Err(error));
                        }
                    },
                    None => {
                        let _ = reply.send(Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "no track loaded",
                        )));
                    }
                },
                Command::Wake => {}
                Command::Stop { reply } => {
                    decoder = None;
                    let mut state = shared.lock().unwrap();
                    reset_track_state(&mut state);
                    let _ = reply.send(());
                }
            }
            continue;
        }

        if decoder.is_none() || ended || paused.load(Ordering::SeqCst) {
            match rx.recv() {
                Ok(command) => pending_command = Some(command),
                Err(_) => return,
            }
            continue;
        }

        let read = {
            let Some(decoder) = decoder.as_mut() else {
                continue;
            };
            decoder.read_samples(&mut scratch)
        };
        match read {
            Ok(0) | Err(_) => {
                // URLs: drop is a disconnect, not end of track — never
                // set `finished`, keep ring buffer and decoded_frames,
                // and try the same URL again.
                let url = match decoder.as_ref() {
                    Some(d) if d.is_url() => match &d.source {
                        PlaySource::Url(url) => Some(url.clone()),
                        PlaySource::File(_) => None,
                    },
                    _ => None,
                };
                if let Some(url) = url {
                    decoder = None;
                    if shared.lock().unwrap().generation != generation {
                        // Cancelled by a command that is on its way.
                        continue;
                    }
                    if connected_at.elapsed() >= URL_STABLE_AFTER {
                        url_budget = RetryBudget::after_stable_connection();
                    } else {
                        url_budget.failures += 1;
                    }
                    {
                        let mut state = shared.lock().unwrap();
                        state.reconnecting = true;
                        state.playing = false;
                    }
                    match connect_url_with_retries(
                        &url,
                        &shared,
                        generation,
                        &rx,
                        &mut pending_command,
                        &mut url_budget,
                    ) {
                        ConnectOutcome::Connected(opened) => {
                            let mut state = shared.lock().unwrap();
                            state.sample_rate = opened.sample_rate;
                            state.channels = opened.channels;
                            state.duration_secs = opened.duration_secs;
                            state.playing = !paused.load(Ordering::SeqCst);
                            state.finished = false;
                            state.reconnecting = false;
                            state.connecting = false;
                            decoder = Some(opened);
                            connected_at = Instant::now();
                        }
                        ConnectOutcome::Aborted => {
                            shared.lock().unwrap().reconnecting = false;
                        }
                        ConnectOutcome::Exhausted => {
                            let mut state = shared.lock().unwrap();
                            state.stream_failed = true;
                            state.sample_rate = 0;
                            state.reconnecting = false;
                            state.playing = false;
                            decoder = None;
                        }
                        ConnectOutcome::Disconnected => return,
                    }
                } else {
                    // End of stream / unrecoverable error for a file:
                    // keep buffered samples; `is_finished` turns true
                    // once the ring is drained.
                    let mut state = shared.lock().unwrap();
                    state.playing = false;
                    state.finished = true;
                    ended = true;
                }
            }
            Ok(written) => {
                // Push only while the generation is unchanged, under the
                // shared lock so a concurrent play/seek cannot clear the
                // buffer between the check and the push.
                let mut remaining = &scratch[..written];
                while !remaining.is_empty() {
                    // Check for commands / disconnect before pushing, so
                    // a dropped sender cannot leave this loop spinning
                    // once the ring is full and no consumer drains it.
                    match try_next_command(&rx) {
                        Ok(command) => {
                            pending_command = Some(command);
                            break;
                        }
                        Err(TryRecvError::Disconnected) => return,
                        Err(TryRecvError::Empty) => {}
                    }
                    let mut state = shared.lock().unwrap();
                    if state.generation != generation {
                        break;
                    }
                    let pushed = producer.push_slice(remaining);
                    if pushed > 0 {
                        state.decoded_frames += (pushed / 2) as u64;
                    }
                    drop(state);
                    remaining = &remaining[pushed..];
                    if remaining.is_empty() {
                        break;
                    }
                    // Paused: keep the undelivered samples and sleep
                    // until the next command instead of polling.
                    if paused.load(Ordering::SeqCst) {
                        match rx.recv() {
                            Ok(Command::Wake) => continue,
                            Ok(command) => {
                                pending_command = Some(command);
                                break;
                            }
                            Err(_) => return,
                        }
                    }
                    // Buffer full: wait briefly and re-check commands.
                    // A disconnected channel must exit, not fall through
                    // and busy-spin.
                    match wait_for_command(&rx, Duration::from_millis(5)) {
                        Ok(command) => {
                            pending_command = Some(command);
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        }
    }
}

/// Thread interface to MP3 playback: a decoder thread plus the consumer
/// end of its ring buffer. See the module documentation for position
/// semantics and the channel-convention for `play`/`seek`.
pub struct AudioSource {
    sender: Option<Sender<Command>>,
    handle: Option<JoinHandle<()>>,
    consumer: Mutex<HeapCons<f32>>,
    shared: Arc<Mutex<SharedState>>,
    /// Set by `pause`/`resume`, read by the decoder thread (stops
    /// decoding) and `read_samples` (keeps buffered samples back).
    paused: Arc<AtomicBool>,
}

impl AudioSource {
    /// Creates a stopped source with no track loaded. The decoder thread
    /// starts immediately and idles until `play` is called.
    pub fn new() -> AudioSource {
        let rb = HeapRb::<f32>::new(RING_BUFFER_CAPACITY);
        let (producer, consumer) = rb.split();
        let shared = Arc::new(Mutex::new(SharedState {
            generation: 0,
            playing: false,
            finished: false,
            decoded_frames: 0,
            sample_rate: 0,
            channels: 0,
            duration_secs: None,
            is_url: false,
            connecting: false,
            reconnecting: false,
            stream_failed: false,
        }));
        let (sender, rx) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let paused = Arc::new(AtomicBool::new(false));
        let thread_paused = Arc::clone(&paused);
        let handle = thread::spawn(move || {
            run_decoder_thread(rx, producer, thread_shared, thread_paused);
        });
        AudioSource {
            sender: Some(sender),
            handle: Some(handle),
            consumer: Mutex::new(consumer),
            shared,
            paused,
        }
    }

    /// Starts decoding `source`, replacing any current track. For a
    /// file this waits until the decoder thread has opened it, so `Err`
    /// means the file could not be opened or decoded. For a URL the
    /// connection is attempted asynchronously in the decoder thread:
    /// `Ok(())` only means the request was accepted (see
    /// [`AudioSource::is_connecting`] and
    /// [`AudioSource::take_stream_failed`]).
    pub fn play(&mut self, source: &PlaySource) -> io::Result<()> {
        self.bump_generation_and_clear();
        self.paused.store(false, Ordering::SeqCst);
        let (reply_tx, reply_rx) = mpsc::channel();
        self.sender
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?
            .send(Command::Play {
                source: source.clone(),
                reply: reply_tx,
            })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?;
        reply_rx
            .recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?
    }

    /// Pauses decoding and stops [`AudioSource::read_samples`] from
    /// draining the buffer. Never waits for the decoder thread. While a
    /// stream is still connecting, the connect goes on in the background.
    pub fn pause(&mut self) {
        self.paused.store(true, Ordering::SeqCst);
        self.shared.lock().unwrap().playing = false;
    }

    /// Resumes a paused track. Never waits for the decoder thread.
    pub fn resume(&mut self) {
        self.paused.store(false, Ordering::SeqCst);
        {
            let mut state = self.shared.lock().unwrap();
            state.playing = state.sample_rate != 0
                && !state.finished
                && !state.connecting
                && !state.reconnecting;
        }
        if let Some(sender) = &self.sender {
            let _ = sender.send(Command::Wake);
        }
    }

    /// Whether playback is paused, even while connecting or in the
    /// buffered tail of a finished track.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Seeks the current track to `seconds`. Waits for the decoder
    /// thread to apply the seek; `Err` when no track is loaded or the
    /// seek fails.
    pub fn seek(&mut self, seconds: f64) -> io::Result<()> {
        // Live streams cannot seek; reject before bumping the generation
        // or clearing the ring, so a playing URL stream is undisturbed.
        if self.shared.lock().unwrap().is_url {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek is not supported for live streams",
            ));
        }
        self.bump_generation_and_clear();
        let (reply_tx, reply_rx) = mpsc::channel();
        self.sender
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?
            .send(Command::Seek {
                seconds,
                reply: reply_tx,
            })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?;
        reply_rx
            .recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "decoder thread gone"))?
    }

    /// Stops decoding and drops the current track. Waits until the
    /// decoder thread has stopped.
    pub fn stop(&mut self) {
        self.bump_generation_and_clear();
        self.paused.store(false, Ordering::SeqCst);
        self.send_ack(|reply| Command::Stop { reply });
    }

    /// Sends a command that carries an acknowledgement channel and waits
    /// for it. A missing reply (decoder thread gone) is ignored: the
    /// source is already in the requested state as far as the caller can
    /// observe, and the thread will exit on drop.
    fn send_ack<F: FnOnce(Sender<()>) -> Command>(&self, build: F) {
        let (reply_tx, reply_rx) = mpsc::channel();
        if let Some(sender) = &self.sender {
            if sender.send(build(reply_tx)).is_ok() {
                let _ = reply_rx.recv();
            }
        }
    }

    /// Approximate playback position in seconds: decoded frames minus
    /// frames still sitting in the ring buffer, over the sample rate.
    /// `0.0` when no track is loaded.
    pub fn position(&self) -> f64 {
        let state = self.shared.lock().unwrap();
        if state.sample_rate == 0 {
            return 0.0;
        }
        let occupied = self.consumer.lock().unwrap().occupied_len() as u64;
        let frames = state.decoded_frames.saturating_sub(occupied / 2);
        frames as f64 / state.sample_rate as f64
    }

    /// Native sample rate of the current track, or `0` when none is loaded.
    pub fn sample_rate(&self) -> u32 {
        self.shared.lock().unwrap().sample_rate
    }

    /// Native channel count of the current track, or `0` when none is loaded.
    pub fn channels(&self) -> u16 {
        self.shared.lock().unwrap().channels
    }

    /// Duration of the current track in seconds, when known.
    pub fn duration_secs(&self) -> Option<f64> {
        self.shared.lock().unwrap().duration_secs
    }

    /// Whether the decoder thread is currently decoding (not paused,
    /// stopped, or at end of stream). This goes `false` as soon as the
    /// decoder reaches the end of the stream, even while samples remain
    /// buffered — advance to the next track on [`AudioSource::is_finished`],
    /// not on `!is_playing()`.
    pub fn is_playing(&self) -> bool {
        self.shared.lock().unwrap().playing
    }

    /// Whether a URL initial connect is in progress (accepted by
    /// `play`, not yet playing or failed).
    pub fn is_connecting(&self) -> bool {
        self.shared.lock().unwrap().connecting
    }

    /// Whether a URL decoder dropped and is reconnecting to the same URL.
    pub fn is_reconnecting(&self) -> bool {
        self.shared.lock().unwrap().reconnecting
    }

    /// Whether URL connect/reconnect attempts were exhausted. Consumes
    /// the flag: a `true` result is reported exactly once.
    pub fn take_stream_failed(&self) -> bool {
        let mut state = self.shared.lock().unwrap();
        let failed = state.stream_failed;
        state.stream_failed = false;
        failed
    }

    /// Whether the decoder has reached the end of the stream (or an
    /// unrecoverable decode error), regardless of whether buffered
    /// samples still remain in the ring buffer. `false` when no track
    /// is loaded, and while paused, so a paused buffered tail does not
    /// look like a pending track change. This is the phase between
    /// `is_playing` going `false` and [`AudioSource::is_finished`]
    /// turning `true`; callers that poll lazily (e.g. on GUI frames)
    /// must keep polling in this phase or the next track never starts
    /// until the next input event.
    pub fn is_decoder_finished(&self) -> bool {
        if self.paused.load(Ordering::SeqCst) {
            return false;
        }
        let state = self.shared.lock().unwrap();
        !state.is_url && state.finished && state.sample_rate != 0
    }

    /// Whether the current track has fully played out: the decoder
    /// reached the end of the stream *and* the ring buffer has been
    /// drained by [`AudioSource::read_samples`]. `false` when no track is
    /// loaded (never played, stopped, or failed to open). Callers
    /// advancing to the next track should wait for this, otherwise they
    /// would clear the buffered tail with `play`. `false` while paused.
    pub fn is_finished(&self) -> bool {
        if self.is_paused() {
            return false;
        }
        let state = self.shared.lock().unwrap();
        if !state.finished || state.sample_rate == 0 {
            return false;
        }
        self.consumer.lock().unwrap().occupied_len() == 0
    }

    /// Pulls up to `out.len()` stereo-interleaved samples from the ring
    /// buffer and returns the count (fewer than requested on underrun).
    /// Returns `0` while paused or when no track is loaded. Only whole
    /// stereo frames are returned.
    pub fn read_samples(&mut self, out: &mut [f32]) -> usize {
        if self.paused.load(Ordering::SeqCst) {
            return 0;
        }
        let usable = out.len() & !1;
        if usable == 0 {
            return 0;
        }
        self.consumer.lock().unwrap().pop_slice(&mut out[..usable])
    }

    /// Bumps the generation and empties the ring buffer, under the shared
    /// lock so the decoder thread cannot push stale samples into the
    /// cleared buffer.
    fn bump_generation_and_clear(&mut self) {
        let mut state = self.shared.lock().unwrap();
        state.generation += 1;
        self.consumer.lock().unwrap().clear();
    }
}

impl Default for AudioSource {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AudioSource {
    fn drop(&mut self) {
        // Cancel a pending stream read, close the command channel and
        // wait for the thread to exit.
        self.bump_generation_and_clear();
        drop(self.sender.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempFile {
        path: PathBuf,
        dir: PathBuf,
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_dir(&self.dir);
        }
    }

    fn unique_dir() -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "mp3_player_audio_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&dir).expect("temp dir should be creatable");
        dir
    }

    fn write_temp_file(file_name: &str, contents: &[u8]) -> TempFile {
        let dir = unique_dir();
        let path = dir.join(file_name);
        std::fs::write(&path, contents).expect("temp file should be writable");
        TempFile { path, dir }
    }

    /// Committed 10 s stereo silence fixture (44.1 kHz, 128 kbit/s),
    /// resolved relative to this crate so the audio chain is exercised
    /// in CI without ffmpeg.
    fn fixture_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/silence-10s.mp3")
            .canonicalize()
            .expect("10 s silence fixture should exist at tests/fixtures/silence-10s.mp3")
    }

    /// Reads until at least one sample arrives or the deadline passes.
    fn read_some(source: &mut AudioSource, out: &mut [f32]) -> usize {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let read = source.read_samples(out);
            if read > 0 || Instant::now() >= deadline {
                return read;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn read_http_request(stream: &mut std::net::TcpStream) {
        use std::io::Read as _;
        let mut buf = [0_u8; 1];
        let mut request = Vec::new();
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    request.push(buf[0]);
                    if request.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
    }

    fn serve_fixture_once() -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write as _;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("test listener should bind");
        let port = listener
            .local_addr()
            .expect("listener should have an address")
            .port();
        let bytes = std::fs::read(fixture_path()).expect("fixture should be readable");
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                read_http_request(&mut stream);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&bytes);
            }
        });
        (format!("http://127.0.0.1:{port}/stream.mp3"), handle)
    }

    fn serve_fixture_via_redirect() -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write as _;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("test listener should bind");
        let port = listener
            .local_addr()
            .expect("listener should have an address")
            .port();
        let bytes = std::fs::read(fixture_path()).expect("fixture should be readable");
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                read_http_request(&mut stream);
                let header = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/stream.mp3\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(header.as_bytes());
            }
            if let Ok((mut stream, _)) = listener.accept() {
                read_http_request(&mut stream);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&bytes);
            }
        });
        (format!("http://127.0.0.1:{port}/start.mp3"), handle)
    }

    fn closed_port() -> u16 {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("test listener should bind");
        let port = listener
            .local_addr()
            .expect("listener should have an address")
            .port();
        drop(listener);
        port
    }

    fn serve_404() -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write as _;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("test listener should bind");
        let port = listener
            .local_addr()
            .expect("listener should have an address")
            .port();
        let handle = std::thread::spawn(move || {
            for _ in 0..3 {
                if let Ok((mut stream, _)) = listener.accept() {
                    read_http_request(&mut stream);
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            }
        });
        (format!("http://127.0.0.1:{port}/missing.mp3"), handle)
    }

    #[test]
    fn open_nonexistierender_pfad_gibt_err() {
        let path = std::env::temp_dir()
            .join("mp3_player_audio_test_missing")
            .join("Gone.mp3");
        assert!(!path.exists());

        let result = Decoder::open(&path);

        assert!(result.is_err());
    }

    #[test]
    fn open_nicht_mp3_datei_gibt_err_ohne_panic() {
        let file = write_temp_file("junk.mp3", b"this is not mp3 data at all");

        let result = Decoder::open(&file.path);

        assert!(result.is_err());
    }

    #[test]
    fn open_source_url_dekodiert_mp3_stream() {
        let (url, _server) = serve_fixture_once();
        let mut decoder =
            Decoder::open_source(&PlaySource::Url(url)).expect("URL-Stream sollte dekodieren");
        assert_eq!(decoder.sample_rate, 44_100);
        assert_eq!(decoder.duration_secs, None);
        let mut out = vec![0.0_f32; 1024];
        assert!(decoder.read_samples(&mut out).expect("read should succeed") > 0);
    }

    #[test]
    fn open_source_ueber_http_redirect() {
        // Server leitet auf /stream.mp3 um, dort liegt die Fixture.
        let (url, _server) = serve_fixture_via_redirect();
        let decoder =
            Decoder::open_source(&PlaySource::Url(url)).expect("redirect sollte verfolgt werden");
        assert_eq!(decoder.sample_rate, 44_100);
    }

    #[test]
    fn open_source_url_seek_gibt_err() {
        let (url, _server) = serve_fixture_once();
        let mut decoder = Decoder::open_source(&PlaySource::Url(url)).expect("should open");
        assert!(decoder.seek_to(1.0).is_err());
    }

    #[test]
    fn open_source_url_verbindung_verweigert_gibt_err() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("test listener should bind");
        let port = listener
            .local_addr()
            .expect("listener should have an address")
            .port();
        drop(listener);
        let result =
            Decoder::open_source(&PlaySource::Url(format!("http://127.0.0.1:{port}/s.mp3")));
        assert!(result.is_err());
    }

    #[test]
    fn stereo_umwandlung_mono_dupliziert() {
        let mut out = [0.0_f32; 6];

        let written = interleave_to_stereo(&[0.1, 0.2, 0.3], 1, &mut out);

        assert_eq!(written, 6);
        assert_eq!(out, [0.1, 0.1, 0.2, 0.2, 0.3, 0.3]);
    }

    #[test]
    fn stereo_umwandlung_stereo_uebernimmt_und_beendet_bei_ungerader_laenge() {
        let mut out = [0.0_f32; 5];

        let written = interleave_to_stereo(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 2, &mut out);

        // Only whole stereo frames fit into an odd-length output buffer.
        assert_eq!(written, 4);
        assert_eq!(&out[..4], &[0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn stereo_umwandlung_mehr_als_zwei_kanäle_nimmt_die_ersten_zwei() {
        let mut out = [0.0_f32; 4];

        let written = interleave_to_stereo(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 3, &mut out);

        assert_eq!(written, 4);
        assert_eq!(out, [0.1, 0.2, 0.4, 0.5]);
    }

    #[test]
    fn seek_to_ist_idempotent() {
        let path = fixture_path();

        let mut first = Decoder::open(&path).expect("fixture should decode");
        assert_eq!(first.sample_rate, 44_100);
        assert_eq!(first.channels, 2);
        let duration = first.duration_secs.expect("duration should be known");
        assert!(
            (9.0..=11.0).contains(&duration),
            "unexpected duration {duration}"
        );

        first.seek_to(0.5).expect("first seek should succeed");
        let mut first_samples = vec![0.0_f32; 1024];
        let first_read = first
            .read_samples(&mut first_samples)
            .expect("first read should succeed");
        assert!(first_read > 0 && first_read.is_multiple_of(2));

        let mut second = Decoder::open(&path).expect("fixture should decode");
        second.seek_to(0.5).expect("second seek should succeed");
        let mut second_samples = vec![0.0_f32; 1024];
        let second_read = second
            .read_samples(&mut second_samples)
            .expect("second read should succeed");

        assert_eq!(first_read, second_read);
        assert_eq!(&first_samples[..first_read], &second_samples[..second_read]);
    }

    #[test]
    fn seek_to_nan_gibt_err_und_negative_position_wird_auf_null_geklammert() {
        let mut decoder = Decoder::open(&fixture_path()).expect("fixture should decode");

        assert!(decoder.seek_to(f64::NAN).is_err());
        assert!(decoder.seek_to(-1.0).is_ok());
        let mut out = vec![0.0_f32; 512];
        assert!(decoder.read_samples(&mut out).expect("read should succeed") > 0);
    }

    #[test]
    fn read_samples_am_ende_gibt_null() {
        let mut decoder = Decoder::open(&fixture_path()).expect("fixture should decode");
        decoder.seek_to(9.9).expect("seek near end should succeed");

        let mut out = vec![0.0_f32; 1024];
        let mut total = 0;
        // Drain until EOF; the last read must report 0, not an error.
        for _ in 0..200 {
            let read = decoder.read_samples(&mut out).expect("read should succeed");
            if read == 0 {
                break;
            }
            total += read;
        }
        assert!(total > 0, "expected some samples before EOF");
        assert_eq!(decoder.read_samples(&mut out).expect("read at EOF"), 0);
    }

    #[test]
    fn audio_source_ohne_titel_hat_position_null_und_liest_stille() {
        let mut source = AudioSource::new();

        assert_eq!(source.position(), 0.0);
        assert_eq!(source.sample_rate(), 0);
        assert_eq!(source.channels(), 0);
        assert_eq!(source.duration_secs(), None);
        assert!(!source.is_playing());

        let mut out = [0.0_f32; 256];
        assert_eq!(source.read_samples(&mut out), 0);

        // Pause/resume/stop before any track are harmless.
        source.pause();
        source.resume();
        source.stop();
        assert_eq!(source.position(), 0.0);
    }

    #[test]
    fn audio_source_play_nonexistierender_pfad_gibt_err() {
        let mut source = AudioSource::new();
        let path = std::env::temp_dir()
            .join("mp3_player_audio_test_missing")
            .join("Gone.mp3");

        let result = source.play(&PlaySource::File(path.clone()));

        assert!(result.is_err());
        assert!(!source.is_playing());
        assert_eq!(source.position(), 0.0);
    }

    #[test]
    fn audio_source_seek_ohne_titel_gibt_err() {
        let mut source = AudioSource::new();

        assert!(source.seek(1.0).is_err());
    }

    #[test]
    fn audio_source_spielt_pausiert_fortsetzt_seekt_und_stoppt() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        assert!(source.is_playing());
        assert_eq!(source.sample_rate(), 44_100);
        assert_eq!(source.channels(), 2);
        assert!(source.duration_secs().is_some());

        let mut out = vec![0.0_f32; 2048];
        assert!(read_some(&mut source, &mut out) > 0);

        source.pause();
        assert!(!source.is_playing());
        assert_eq!(source.read_samples(&mut out), 0);

        source.resume();
        assert!(source.is_playing());
        assert!(read_some(&mut source, &mut out) > 0);

        source.seek(0.5).expect("seek should succeed");
        assert!(read_some(&mut source, &mut out) > 0);

        source.stop();
        assert!(!source.is_playing());
        assert_eq!(source.read_samples(&mut out), 0);
    }

    #[test]
    fn audio_source_drop_waehrend_wiedergabe_beendet_prompt() {
        let start = Instant::now();
        {
            let mut source = AudioSource::new();
            source
                .play(&PlaySource::File(fixture_path()))
                .expect("play should succeed");
            // Let the decoder fill the ring buffer without any consumer
            // draining it, so Drop must close a full, actively decoding
            // thread rather than an idle one.
            std::thread::sleep(Duration::from_millis(200));
            drop(source);
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "dropping a playing AudioSource should terminate promptly"
        );
    }

    #[test]
    fn audio_source_is_finished_nur_nach_entleerung_des_ringpuffers() {
        let mut source = AudioSource::new();
        assert!(!source.is_finished(), "no track loaded yet");
        assert!(
            !source.is_decoder_finished(),
            "no track loaded yet: decoder has not finished"
        );

        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        // Nothing has been consumed, so the ring holds samples: not
        // finished, even once the decoder has reached the end of the
        // stream.
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !source.is_finished(),
            "buffered samples must not count as finished"
        );

        // Drain until the track is fully played out.
        let mut out = vec![0.0_f32; 2048];
        let mut total = 0;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !source.is_finished() && Instant::now() < deadline {
            total += source.read_samples(&mut out);
            if total == 0 && !source.is_finished() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(total > 0, "expected samples while draining");
        assert!(source.is_finished(), "ring drained after EOF");
        assert!(
            source.is_decoder_finished(),
            "decoder reached end of stream once the ring is drained"
        );

        source.stop();
        assert!(!source.is_finished(), "stopped track is not finished");
        assert!(
            !source.is_decoder_finished(),
            "stopped track: decoder has not finished"
        );
    }

    #[test]
    fn audio_source_decoder_finished_wird_vor_entleerung_des_ringpuffers_true() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");

        // Poll without consuming more than a small chunk per round: the
        // decoder fills the ring faster than the test drains it, so the
        // first observation of `is_decoder_finished` must still find
        // buffered samples (unlike `is_finished`).
        let mut out = vec![0.0_f32; 1024];
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source.is_decoder_finished() && Instant::now() < deadline {
            if source.read_samples(&mut out) == 0 && !source.is_decoder_finished() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            source.is_decoder_finished(),
            "decoder should reach end of stream"
        );
        assert!(
            !source.is_finished(),
            "ring still holds the buffered tail when the decoder finishes"
        );
    }

    #[test]
    fn audio_source_url_verbindung_verweigert_meldet_stream_failed() {
        let mut source = AudioSource::new();
        let url = format!("http://127.0.0.1:{}/s.mp3", closed_port());
        let result = source.play(&PlaySource::Url(url));
        assert!(result.is_ok(), "URL-play meldet nur Annahme des Auftrags");
        assert!(!source.is_finished());
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut saw_failed = false;
        while Instant::now() < deadline {
            if source.take_stream_failed() {
                saw_failed = true;
                break;
            }
            assert!(!source.is_finished(), "URL-Fehler darf nie finished sein");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_failed, "expected stream_failed after retries");
        assert!(!source.is_playing());
    }

    #[test]
    fn audio_source_url_404_wird_nach_wiederholungen_als_fehler_gemeldet() {
        let (url, _server) = serve_404();
        let mut source = AudioSource::new();
        assert!(source.play(&PlaySource::Url(url)).is_ok());
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut saw_failed = false;
        while Instant::now() < deadline {
            if source.take_stream_failed() {
                saw_failed = true;
                break;
            }
            assert!(!source.is_finished(), "404 darf nie finished sein");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_failed, "expected stream_failed after 404 retries");
        assert!(!source.is_playing());
    }

    #[test]
    fn audio_source_url_abruch_mitten_im_strom_versucht_wiederholung() {
        // serve_fixture_once liefert die Fixture und schließt dann.
        let (url, _server) = serve_fixture_once();
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        let mut out = vec![0.0_f32; 2048];
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut saw_reconnect_or_failure = false;
        while Instant::now() < deadline {
            assert!(!source.is_finished());
            if source.is_reconnecting() || source.take_stream_failed() {
                saw_reconnect_or_failure = true;
                break;
            }
            if source.read_samples(&mut out) == 0 && !source.is_playing() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(
            saw_reconnect_or_failure,
            "Abbruch muss Wiederholung auslösen, nicht finished"
        );
    }

    #[test]
    fn audio_source_url_seek_gibt_err() {
        let (url, _server) = serve_fixture_once();
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source.is_playing() && Instant::now() < deadline {
            assert!(!source.is_finished());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(source.is_playing(), "URL should become playing");
        assert!(source.seek(1.0).is_err());
        // The rejected seek must not disturb the playing stream:
        // decoding keeps filling the ring buffer afterwards.
        let mut out = vec![0.0_f32; 2048];
        assert!(
            read_some(&mut source, &mut out) > 0,
            "URL playback must continue after a rejected seek"
        );
        assert!(
            source.is_playing(),
            "URL stream must still be playing after a rejected seek"
        );
    }

    /// Serves every connection with `handler(connection_index, stream)`
    /// and counts the connections.
    fn serve(
        handler: impl Fn(usize, std::net::TcpStream) + Send + Sync + 'static,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener should bind");
        let port = listener.local_addr().expect("address").port();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let connections = Arc::clone(&count);
        let handler = Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let index = connections.fetch_add(1, Ordering::SeqCst);
                let handler = Arc::clone(&handler);
                std::thread::spawn(move || handler(index, stream));
            }
        });
        (format!("http://127.0.0.1:{port}/stream.mp3"), count)
    }

    /// Answers with the first `bytes` of the fixture; the announced
    /// length is far larger, like a live stream.
    fn send_stream_part(stream: &mut std::net::TcpStream, bytes: usize) {
        use std::io::Write as _;
        read_http_request(stream);
        let fixture = std::fs::read(fixture_path()).expect("fixture should be readable");
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 99999999\r\n\r\n",
        );
        let _ = stream.write_all(&fixture[..bytes.min(fixture.len())]);
    }

    /// Drains `source` until `done` holds; `false` after `timeout`.
    fn drain_until(
        source: &mut AudioSource,
        timeout: Duration,
        done: impl Fn(&AudioSource) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        let mut out = vec![0.0_f32; 8192];
        while Instant::now() < deadline {
            if done(source) {
                return true;
            }
            source.read_samples(&mut out);
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn haengender_stream_wird_neu_verbunden() {
        let (url, connections) = serve(|_, mut stream| {
            send_stream_part(&mut stream, 100_000);
            std::thread::sleep(Duration::from_secs(60));
        });
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");

        assert!(
            drain_until(&mut source, Duration::from_secs(20), |_| connections
                .load(Ordering::SeqCst)
                >= 2),
            "a stalled stream must trigger a reconnect"
        );
    }

    #[test]
    fn stop_blockiert_nicht_waehrend_der_server_schweigt() {
        let (url, _) = serve(|_, _stream| std::thread::sleep(Duration::from_secs(60)));
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        std::thread::sleep(Duration::from_millis(200));

        let start = Instant::now();
        source.stop();

        assert!(start.elapsed() < Duration::from_secs(1), "stop blocked");
        assert!(!source.is_connecting());
    }

    #[test]
    fn neuer_titel_startet_sofort_trotz_haengendem_stream() {
        let (url, _) = serve(|_, mut stream| {
            send_stream_part(&mut stream, 20_000);
            std::thread::sleep(Duration::from_secs(60));
        });
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        assert!(drain_until(&mut source, Duration::from_secs(5), |s| s.is_playing()));
        std::thread::sleep(Duration::from_millis(200));

        let start = Instant::now();
        source.pause();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("file should play");

        assert!(start.elapsed() < Duration::from_secs(1), "play blocked");
        assert!(source.is_playing());
        assert!(source.duration_secs().is_some());
    }

    #[test]
    fn resume_bricht_verbindungsaufbau_nicht_ab() {
        // The first connection is dropped, the retry succeeds.
        let (url, _) = serve(|index, mut stream| {
            if index > 0 {
                send_stream_part(&mut stream, usize::MAX);
                std::thread::sleep(Duration::from_secs(60));
            }
        });
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        std::thread::sleep(Duration::from_millis(200));
        assert!(source.is_connecting());

        source.resume();

        assert!(
            drain_until(&mut source, Duration::from_secs(8), |s| s.is_playing()),
            "resume must not cancel the pending connect"
        );
    }

    #[test]
    fn pause_beim_verbinden_haelt_an_und_resume_spielt() {
        let (url, _) = serve(|_, mut stream| {
            std::thread::sleep(Duration::from_millis(400));
            send_stream_part(&mut stream, usize::MAX);
            std::thread::sleep(Duration::from_secs(60));
        });
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        std::thread::sleep(Duration::from_millis(100));

        source.pause();
        assert!(
            drain_until(&mut source, Duration::from_secs(5), |s| !s.is_connecting()
                && s.sample_rate() != 0),
            "connecting continues while paused"
        );
        assert!(!source.is_playing());

        source.resume();
        assert!(source.is_playing());
        let mut out = vec![0.0_f32; 2048];
        assert!(read_some(&mut source, &mut out) > 0);
    }

    #[test]
    fn sofort_abbrechender_stream_wird_begrenzt_wiederholt() {
        let (url, connections) = serve(|_, mut stream| send_stream_part(&mut stream, 5_000));
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");

        assert!(
            drain_until(&mut source, Duration::from_secs(10), |s| s
                .take_stream_failed()),
            "a stream that keeps dropping must be reported as failed"
        );
        assert!(connections.load(Ordering::SeqCst) <= MAX_URL_ATTEMPTS as usize);
    }

    #[test]
    fn seek_nach_decoder_ende_spult_zurueck() {
        let mut source = AudioSource::new();
        source
            .play(&PlaySource::File(fixture_path()))
            .expect("play should succeed");
        assert!(drain_until(&mut source, Duration::from_secs(5), |s| s
            .is_decoder_finished()));

        source
            .seek(2.0)
            .expect("seek in the buffered tail should work");

        assert!(!source.is_finished(), "seek must not end the track");
        assert!(source.is_playing());
        assert!((1.5..4.0).contains(&source.position()));
    }

    #[test]
    fn pause_verliert_keine_samples() {
        let count = |pauses: bool| {
            let mut source = AudioSource::new();
            source
                .play(&PlaySource::File(fixture_path()))
                .expect("play should succeed");
            let mut out = vec![0.0_f32; 8192];
            let mut total = 0;
            while !source.is_finished() {
                total += source.read_samples(&mut out);
                if pauses {
                    source.pause();
                    source.resume();
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            total
        };
        assert_eq!(count(true), count(false));
    }

    /// Streams for a bit longer than `URL_STABLE_AFTER`, then drops every
    /// connection until `outage` has passed, then streams again.
    fn serve_with_outage(outage: Duration) -> String {
        let started = Mutex::new(None::<Instant>);
        let (url, _) = serve(move |index, mut stream| {
            if index == 0 {
                send_stream_part(&mut stream, usize::MAX);
                std::thread::sleep(URL_STABLE_AFTER + Duration::from_millis(200));
                *started.lock().unwrap() = Some(Instant::now());
            } else if started
                .lock()
                .unwrap()
                .is_some_and(|at| at.elapsed() >= outage)
            {
                send_stream_part(&mut stream, usize::MAX);
                std::thread::sleep(Duration::from_secs(60));
            }
        });
        url
    }

    #[test]
    fn stabiler_sender_uebersteht_laengeren_netzausfall() {
        let url = serve_with_outage(URL_RETRY_BASE * 4);
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        assert!(drain_until(&mut source, Duration::from_secs(10), |s| s
            .is_reconnecting()));

        assert!(
            drain_until(&mut source, Duration::from_secs(10), |s| s.is_playing()),
            "a stable station must survive a longer outage"
        );
        assert!(!source.take_stream_failed());
    }

    #[test]
    fn dauerhaft_verlorener_sender_wird_irgendwann_gemeldet() {
        let url = serve_with_outage(Duration::from_secs(3600));
        let mut source = AudioSource::new();
        source.play(&PlaySource::Url(url)).expect("accepted");
        assert!(drain_until(&mut source, Duration::from_secs(10), |s| s
            .is_reconnecting()));

        assert!(drain_until(&mut source, Duration::from_secs(20), |s| s
            .take_stream_failed()));
    }
}
